use super::GameWindow;
use crate::Rect;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject},
        System::SystemServices::{SS_CENTER, SS_CENTERIMAGE},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

struct Badge {
    hwnd: HWND,
    bounds: (i32, i32, i32, i32),
    tier: u8,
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

/// Called on Tauri's UI thread. Recheck the game and its origin after recognition,
/// so a queued update cannot place labels on a different foreground window.
pub fn present(target: Option<GameWindow>, cards: &[(Rect, u8)]) {
    BADGES.with_borrow_mut(|badges| {
        let Some(game) =
            target.filter(|g| !cards.is_empty() && Some(*g) == GameWindow::foreground())
        else {
            badges.clear();
            return;
        };
        badges.truncate(cards.len());
        for (i, (rect, tier)) in cards.iter().enumerate() {
            let w = (rect.w / 3).clamp(58, 140) as i32;
            let h = (rect.h / 15).clamp(22, 44) as i32;
            let x = game.x + rect.x as i32 + (rect.w as i32 - w) / 2;
            let y = game.y + rect.y.saturating_sub(h as u32 + 3) as i32;
            let bounds = (x, y, w, h);
            // SAFETY: STATIC is a built-in class. These layered, non-activating
            // popups pass mouse input to the game, including directly over text.
            unsafe {
                if badges.len() == i {
                    let hwnd = CreateWindowExW(
                        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                        w!("STATIC"),
                        null(),
                        WS_POPUP | SS_CENTER | SS_CENTERIMAGE,
                        x,
                        y,
                        w,
                        h,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null(),
                    );
                    if hwnd.is_null() {
                        break;
                    }
                    let badge = Badge {
                        hwnd,
                        bounds: (0, 0, 0, 0),
                        tier: u8::MAX,
                    };
                    if SetLayeredWindowAttributes(hwnd, 0, 245, LWA_ALPHA) == 0 {
                        break;
                    }
                    SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        GetStockObject(DEFAULT_GUI_FONT) as usize,
                        0,
                    );
                    badges.push(badge);
                }
                let badge = &mut badges[i];
                if badge.tier != *tier {
                    let label = match tier {
                        0 => w!("OP 티어"),
                        1 => w!("S 티어"),
                        2 => w!("A 티어"),
                        3 => w!("B 티어"),
                        4 => w!("C 티어"),
                        5 => w!("D 티어"),
                        _ => w!("기타"),
                    };
                    SetWindowTextW(badge.hwnd, label);
                    badge.tier = *tier;
                }
                if badge.bounds != bounds
                    && SetWindowPos(
                        badge.hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        w,
                        h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    ) != 0
                {
                    badge.bounds = bounds;
                }
            }
        }
    });
}
