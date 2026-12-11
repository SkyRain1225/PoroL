//! Windows desktop pixels and non-activating, click-through tier labels.
mod badges;
pub use badges::present;

use crate::{CardLayouts, CardSample, GrayImage, Rect, sample::sample_cards};
use image::{RgbImage, imageops::grayscale};
use std::{mem::size_of, ptr::null_mut, slice};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowTextW},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameWindow {
    handle: usize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl GameWindow {
    pub fn foreground() -> Option<Self> {
        // SAFETY: user32 only writes into the supplied title, point, and rectangle.
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut title = [0u16; 64];
            let mut client = RECT::default();
            let mut origin = POINT::default();
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), 64) as usize;
            if !title[..n]
                .iter()
                .copied()
                .eq("League of Legends (TM) Client".encode_utf16())
                || GetClientRect(hwnd, &mut client) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
                || GetForegroundWindow() != hwnd
            {
                return None;
            }
            let width = client.right - client.left;
            let height = client.bottom - client.top;
            (width > 0 && height > 0).then_some(Self {
                handle: hwnd as usize,
                x: origin.x,
                y: origin.y,
                width: width as u32,
                height: height as u32,
            })
        }
    }

    pub fn cards(self) -> Option<Vec<(Rect, GrayImage)>> {
        self.cards_cached(&mut None)
    }

    /// Rebuild the slot coordinates only when the client dimensions change.
    pub fn cards_cached(self, cache: &mut Option<CardLayouts>) -> Option<Vec<(Rect, GrayImage)>> {
        Some(
            self.samples(cache)?
                .into_iter()
                .map(|card| (card.rect, card.title))
                .collect(),
        )
    }

    /// Cheap check for the button that shows while augment cards are open.
    /// `None` means the capture failed, so callers should fall back to cards.
    pub fn card_button(self, cache: &mut Option<CardLayouts>) -> Option<bool> {
        let viewport = (self.width, self.height);
        if cache
            .as_ref()
            .is_none_or(|layouts| layouts.viewport != viewport)
        {
            *cache = Some(CardLayouts::new(self.width, self.height));
        }
        let area = cache.as_ref()?.button;
        let image = Desktop::open()?.read(self, area, crate::layout::BUTTON_SIZE)?;
        Some(crate::layout::button_visible(&image))
    }

    pub fn samples(self, cache: &mut Option<CardLayouts>) -> Option<Vec<CardSample>> {
        let viewport = (self.width, self.height);
        if cache
            .as_ref()
            .is_none_or(|layouts| layouts.viewport != viewport)
        {
            *cache = Some(CardLayouts::new(self.width, self.height));
        }
        let layouts = cache.as_ref()?;
        let desktop = Desktop::open()?;
        let preview = desktop.read(self, layouts.band, layouts.band_size())?;
        let row = layouts.detect(&grayscale(&preview), layouts.band);
        let cursor = || {
            let mut point = POINT::default();
            // SAFETY: GetCursorPos writes one screen-space point.
            if unsafe { GetCursorPos(&mut point) } == 0 {
                return None;
            }
            Some((
                u32::try_from(point.x - self.x).ok()?,
                u32::try_from(point.y - self.y).ok()?,
            ))
        };
        let before = cursor();
        let mut cards = sample_cards(row, viewport, before, |area| {
            desktop.read(self, area, (area.w, area.h))
        })?;
        if before != cursor() {
            for card in &mut cards {
                card.heading = None;
            }
        }
        (Some(self) == Self::foreground()).then_some(cards)
    }
}

struct Desktop {
    screen: HDC,
    memory: HDC,
}

impl Desktop {
    fn open() -> Option<Self> {
        // SAFETY: both DCs are used and released on this same thread.
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return None;
            }
            let memory = CreateCompatibleDC(screen);
            if memory.is_null() {
                ReleaseDC(null_mut(), screen);
                return None;
            }
            Some(Self { screen, memory })
        }
    }

    fn read(&self, window: GameWindow, area: Rect, (w, h): (u32, u32)) -> Option<RgbImage> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a top-down 32-bit DIB has exactly w*h contiguous BGRA pixels.
        // Flush GDI before reading it, restore the previous bitmap before deletion.
        unsafe {
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(self.screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                return None;
            }
            let old = SelectObject(self.memory, bitmap);
            let ok = !bits.is_null()
                && !old.is_null()
                && old as isize != -1
                && SetStretchBltMode(self.memory, HALFTONE) != 0
                && SetBrushOrgEx(self.memory, 0, 0, null_mut()) != 0
                && StretchBlt(
                    self.memory,
                    0,
                    0,
                    w as i32,
                    h as i32,
                    self.screen,
                    window.x + area.x as i32,
                    window.y + area.y as i32,
                    area.w as i32,
                    area.h as i32,
                    SRCCOPY,
                ) != 0
                && GdiFlush() != 0;
            let image = ok
                .then(|| {
                    let pixels =
                        slice::from_raw_parts(bits.cast::<u8>(), w as usize * h as usize * 4);
                    let rgb = pixels
                        .chunks_exact(4)
                        .flat_map(|p| [p[2], p[1], p[0]])
                        .collect();
                    RgbImage::from_raw(w, h, rgb)
                })
                .flatten();
            if !old.is_null() && old as isize != -1 {
                SelectObject(self.memory, old);
            }
            DeleteObject(bitmap);
            image
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: these are the DCs acquired in open().
        unsafe {
            DeleteDC(self.memory);
            ReleaseDC(null_mut(), self.screen);
        }
    }
}
