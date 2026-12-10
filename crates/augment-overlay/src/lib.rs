#![deny(unsafe_code)]

mod layout;
mod text;

#[cfg(windows)]
#[allow(unsafe_code)] // GDI capture and native, click-through badge windows.
pub mod windows;

pub use image::GrayImage;
pub use layout::{Rect, locate, locate_with_cursor, preview_size};
pub use text::Matcher;

#[derive(Default)]
struct Slot {
    pending: Option<GrayImage>,
    confirmed: Option<GrayImage>,
    tier: Option<u8>,
}

#[derive(Default)]
pub struct Reader {
    last_boxes: Vec<Rect>,
    slots: Vec<Slot>,
    missing: bool,
}

impl Reader {
    pub fn interval_ms(&self) -> u64 {
        if self.last_boxes.is_empty() {
            1000
        } else {
            250
        }
    }

    /// A missing row hides every badge immediately. Keep the last fingerprints for
    /// one sample because a single reroll can flash across the whole card row.
    pub fn observe(&mut self, cards: &[(Rect, GrayImage)], matcher: &Matcher) -> Vec<(Rect, u8)> {
        if cards.is_empty() {
            if self.missing {
                self.last_boxes.clear();
                self.slots.clear();
            }
            self.missing = true;
            for slot in &mut self.slots {
                slot.pending = None;
            }
            return Vec::new();
        }
        let after_gap = std::mem::take(&mut self.missing);
        if cards.len() != self.last_boxes.len()
            || !cards
                .iter()
                .zip(&self.last_boxes)
                .all(|((a, _), b)| a.near(*b))
        {
            self.slots = (0..cards.len()).map(|_| Slot::default()).collect();
        }
        self.last_boxes = cards.iter().map(|(rect, _)| *rect).collect();
        let mut badges = Vec::new();
        for ((rect, title), slot) in cards.iter().zip(&mut self.slots) {
            let ink = text::title_ink(title);
            let key = text::fingerprint(&ink);
            if !text::similar(slot.confirmed.as_ref(), &key) {
                // Bridge one changed sample. A reroll or a persistent unreadable
                // title must stop displaying the old tier by the next sample.
                if after_gap || slot.pending.is_some() {
                    slot.confirmed = None;
                    slot.tier = None;
                }
                if text::similar(slot.pending.as_ref(), &key) {
                    slot.tier = matcher.tier(&ink);
                    slot.confirmed = Some(key);
                    slot.pending = None;
                } else {
                    slot.pending = Some(key);
                }
            } else {
                slot.pending = None;
            }
            if let Some(tier) = slot.tier {
                badges.push((*rect, tier));
            }
        }
        badges
    }
}
