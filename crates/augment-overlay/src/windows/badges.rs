use super::GameWindow;
use crate::{Grade, Label, render};
use std::{
    cell::RefCell,
    ffi::c_void,
    ptr::{null, null_mut},
    sync::Arc,
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, SIZE},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
            ReleaseDC, SelectObject,
        },
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

/// What a badge window currently shows; it is only redrawn when this changes.
#[derive(PartialEq)]
struct Drawn {
    grade: Grade,
    name: Arc<str>,
    scale: u32,
}

struct Badge {
    hwnd: HWND,
    drawn: Option<Drawn>,
}

impl Drop for Badge {
    fn drop(&mut self) {
        // SAFETY: badges are created, updated and destroyed on the owning UI thread.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

thread_local! {
    static BADGES: RefCell<Vec<Badge>> = const { RefCell::new(Vec::new()) };
}

/// Copies a premultiplied bitmap into the layered window, which gives it
/// per-pixel transparency, and moves it to `(x, y)`.
///
/// SAFETY: `hwnd` is a live `WS_EX_LAYERED` window owned by this thread that
/// never had `SetLayeredWindowAttributes` called on it.
unsafe fn update(hwnd: HWND, x: i32, y: i32, bitmap: &render::Bitmap) -> bool {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: bitmap.width as i32,
        // Negative height: rows run top-down like the bitmap.
        biHeight: -(bitmap.height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..Default::default()
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut ok = false;
        if !memory.is_null() && !dib.is_null() && !bits.is_null() {
            // A 32bpp DIB has no row padding, so the buffers match byte for byte.
            std::ptr::copy_nonoverlapping(bitmap.bgra.as_ptr(), bits.cast(), bitmap.bgra.len());
            let previous = SelectObject(memory, dib);
            let origin = POINT { x: 0, y: 0 };
            let position = POINT { x, y };
            let size = SIZE {
                cx: bitmap.width as i32,
                cy: bitmap.height as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            ok = UpdateLayeredWindow(
                hwnd, screen, &position, &size, memory, &origin, 0, &blend, ULW_ALPHA,
            ) != 0;
            SelectObject(memory, previous);
        }
        if !dib.is_null() {
            DeleteObject(dib);
        }
        if !memory.is_null() {
            DeleteDC(memory);
        }
        ReleaseDC(null_mut(), screen);
        ok
    }
}

/// Called on Tauri's UI thread. Recheck the game and its origin after recognition,
/// so a queued update cannot place labels on a different foreground window.
pub fn present(target: Option<GameWindow>, cards: &[Label]) {
    BADGES.with_borrow_mut(|badges| {
        let Some(game) =
            target.filter(|g| !cards.is_empty() && Some(*g) == GameWindow::foreground())
        else {
            badges.clear();
            return;
        };
        badges.truncate(cards.len());
        for (i, label) in cards.iter().enumerate() {
            let (x, y, scale) = render::place(label.rect);
            let (x, y) = (game.x + x, game.y + y);
            // SAFETY: STATIC is a built-in class. These layered, non-activating
            // popups pass mouse input to the game, including directly over text.
            unsafe {
                if badges.len() == i {
                    let hwnd = CreateWindowExW(
                        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                        w!("STATIC"),
                        null(),
                        WS_POPUP,
                        x,
                        y,
                        1,
                        1,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null(),
                    );
                    if hwnd.is_null() {
                        break;
                    }
                    badges.push(Badge { hwnd, drawn: None });
                }
                let badge = &mut badges[i];
                let drawn = Drawn {
                    grade: label.grade,
                    name: Arc::clone(&label.name),
                    scale: scale.to_bits(),
                };
                if badge.drawn.as_ref() != Some(&drawn) {
                    let bitmap = render::render(&label.grade, &label.name, scale);
                    if !update(badge.hwnd, x, y, &bitmap) {
                        badges.truncate(i);
                        break;
                    }
                    badge.drawn = Some(drawn);
                }
                // A fast Alt+Tab can change Z order between two samples while
                // leaving both the foreground HWND and the badge bounds identical.
                if SetWindowPos(
                    badge.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                ) == 0
                {
                    badges.truncate(i);
                    break;
                }
            }
        }
    });
}
