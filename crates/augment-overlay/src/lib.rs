#![deny(unsafe_code)]

mod layout;
mod render;
mod sample;
mod text;

use std::sync::Arc;

#[cfg(windows)]
#[allow(unsafe_code)] // GDI capture and native, click-through badge windows.
pub mod windows;

pub use image::GrayImage;
pub use layout::{CardLayouts, Rect, locate, locate_with_cursor, preview_size};
pub use render::{Bitmap, place, render};
use sample::Button;
pub use sample::CardSample;
pub use text::Matcher;

/// One badge to show: the card it belongs to and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// Card-sized box in game window coordinates. Every card in a row shares
    /// its top and size, so a hovered card's badge does not move or grow.
    pub rect: Rect,
    pub grade: Grade,
    pub name: Arc<str>,
}

/// What a badge says about one augment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub tier: u8,
    pub pick_rank: u16,
    pub pick_total: u16,
    /// 0 when OP.GG has no performance score.
    pub performance_rank: u16,
    pub performance_total: u16,
    /// Set by [`Reader`] on the one card to recommend among those offered.
    pub best: bool,
}

impl Grade {
    /// One line about the augment, with OP.GG overlay's conditions and wording.
    /// Tiers here are 1 (S) to 6 (E).
    pub fn comment(&self) -> &'static str {
        if self.pick_rank == 0
            || self.pick_total == 0
            || self.performance_rank == 0
            || self.performance_total == 0
        {
            return "통계 확인 중";
        }
        // Top fifth (at least 2), and the bottom 45%.
        let bands = |rank: u16, total: u16| {
            let total = u32::from(total);
            let top = total.div_ceil(5).max(2);
            let low = (total * 55 / 100).max(top + 1);
            (u32::from(rank) <= top, u32::from(rank) >= low)
        };
        let (popular, unpopular) = bands(self.pick_rank, self.pick_total);
        let (strong, weak) = bands(self.performance_rank, self.performance_total);
        if strong && popular {
            "성능과 인기가 모두 좋음"
        } else if strong && unpopular {
            "고점 높지만 덜 알려짐"
        } else if popular && weak {
            "무난해서 자주 고름"
        } else if self.tier == 1 || strong {
            "고성능 선택지"
        } else if self.tier == 2 || popular {
            "안정적으로 자주 고름"
        } else if self.tier >= 5 && weak {
            "상황 따라 선택"
        } else if unpopular && !weak {
            "조합 맞으면 좋음"
        } else {
            "조합 보고 선택"
        }
    }
}

/// Samples without a card row that still show the last badges (about 0.5s).
const HELD_MISSES: u32 = 2;
/// Samples a title may differ without settling before its old tier is dropped.
const UNSETTLED_LIMIT: u32 = 6;

struct TitleRead {
    ink: GrayImage,
    result: Option<(Grade, Arc<str>)>,
}

#[derive(Default)]
struct Slot {
    button: Option<Button>,
    retired: Option<Arc<str>>,
    pending: Option<TitleRead>,
    confirmed: Option<GrayImage>,
    grade: Option<(Grade, Arc<str>)>,
    unsettled: u32,
}

impl Slot {
    fn observe(&mut self, card: &CardSample, matcher: &Matcher) {
        let spent = self.button == Some(Button::Ready) && card.button == Some(Button::Spent);
        let reset = self.button == Some(Button::Spent) && card.button == Some(Button::Ready);
        // Without continuous button evidence a covered name may already have
        // rerolled. Drop it until a readable name is confirmed.
        if spent || reset || (card.covered && (card.button.is_none() || self.button.is_none())) {
            let retired = if spent {
                self.grade.take().map(|(_, name)| name)
            } else {
                None
            };
            *self = Self {
                retired,
                ..Self::default()
            };
        }
        self.button = card.button;
        let title = if card.covered {
            card.heading.as_ref()
        } else {
            Some(&card.title)
        };
        let Some(title) = title else {
            self.pending = None;
            self.unsettled = 0;
            return;
        };
        let ink = text::title_ink(title);
        let key = text::fingerprint(&ink);
        if text::similar(self.confirmed.as_ref(), &key) {
            self.pending = None;
            self.unsettled = 0;
            return;
        }

        let previous = self.pending.take();
        // Identical binary glyphs have an identical match. If a glow changes
        // them, read both samples and compare their recognized names.
        let result = match &previous {
            Some(read) if read.ink == ink => read.result.clone(),
            _ => matcher.grade(&ink),
        };
        if previous.is_some_and(|read| read.result == result) {
            match result {
                Some((grade, name)) if self.retired.as_ref() != Some(&name) => {
                    self.grade = Some((grade, name));
                    self.retired = None;
                    self.confirmed = Some(key);
                }
                None if !card.covered => {
                    self.grade = None;
                    self.confirmed = Some(key);
                }
                _ => {}
            }
            self.unsettled = 0;
        } else {
            self.pending = Some(TitleRead { ink, result });
            self.unsettled = self.unsettled.saturating_add(1);
            if self.unsettled >= UNSETTLED_LIMIT && !card.covered {
                self.confirmed = None;
                self.grade = None;
            }
        }
    }
}

#[derive(Default)]
pub struct Reader {
    last_boxes: Vec<Rect>,
    slots: Vec<Slot>,
    misses: u32,
}

impl Reader {
    /// No cards are being tracked, so only the cheap button check is needed.
    pub fn is_idle(&self) -> bool {
        self.last_boxes.is_empty()
    }

    /// Forget every card and badge, e.g. when the selection button is gone.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn interval_ms(&self) -> u64 {
        if self.last_boxes.is_empty() {
            1000
        } else if self
            .slots
            .iter()
            .all(|slot| slot.confirmed.is_none() && slot.unsettled == 1)
        {
            60
        } else {
            100
        }
    }

    /// Hover effects and the cursor disturb single samples, so badges survive a
    /// short miss, and a tier is only replaced once a different title reads the
    /// same twice.
    pub fn observe(&mut self, cards: &[(Rect, GrayImage)], matcher: &Matcher) -> Vec<Label> {
        let samples: Vec<_> = cards
            .iter()
            .map(|(rect, title)| CardSample {
                rect: *rect,
                title: title.clone(),
                covered: false,
                button: None,
                heading: None,
            })
            .collect();
        self.observe_cards(&samples, matcher)
    }

    /// A gap in captures breaks both title confirmation and button continuity.
    pub fn interrupted(&mut self) {
        for slot in &mut self.slots {
            slot.button = None;
            slot.pending = None;
        }
    }

    pub fn observe_cards(&mut self, cards: &[CardSample], matcher: &Matcher) -> Vec<Label> {
        if cards.is_empty() {
            if self.last_boxes.is_empty() {
                return Vec::new();
            }
            self.misses += 1;
            if self.misses > HELD_MISSES {
                *self = Self::default();
                return Vec::new();
            }
            self.interrupted();
            return self.badges();
        }
        self.misses = 0;
        if !self
            .last_boxes
            .iter()
            .copied()
            .eq(cards.iter().map(|card| card.rect))
        {
            self.slots = (0..cards.len()).map(|_| Slot::default()).collect();
            self.last_boxes = cards.iter().map(|card| card.rect).collect();
        }
        for (card, slot) in cards.iter().zip(&mut self.slots) {
            slot.observe(card, matcher);
        }
        self.badges()
    }

    fn badges(&self) -> Vec<Label> {
        let mut badges: Vec<_> = self
            .last_boxes
            .iter()
            .zip(&self.slots)
            .filter_map(|(rect, slot)| {
                let (grade, name) = slot.grade.as_ref()?;
                Some(Label {
                    rect: *rect,
                    grade: *grade,
                    name: Arc::clone(name),
                })
            })
            .collect();
        // An unread card could be the best one, so recommend only with all read.
        if badges.len() >= 3 && badges.len() == self.slots.len() {
            let best = badges.iter_mut().min_by_key(|label| {
                let performance = match label.grade.performance_rank {
                    0 => u16::MAX,
                    rank => rank,
                };
                (label.grade.tier, performance)
            });
            if let Some(label) = best {
                label.grade.best = true;
            }
        }
        badges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_needs_mostly_teal_pixels() {
        let teal = image::RgbImage::from_pixel(44, 12, image::Rgb([9, 81, 99]));
        assert!(layout::button_visible(&teal));
        let dark = image::RgbImage::from_pixel(44, 12, image::Rgb([20, 24, 30]));
        assert!(!layout::button_visible(&dark));
        let mut mixed = teal.clone();
        for x in 0..44 {
            for y in 0..8 {
                mixed.put_pixel(x, y, image::Rgb([90, 90, 90]));
            }
        }
        assert!(!layout::button_visible(&mixed));
    }

    const A: &str = "전술적 대비";
    const B: &str = "마도사의 주스 상자";

    fn matcher() -> Matcher {
        let grade = |tier| Grade {
            tier,
            pick_rank: 1,
            pick_total: 2,
            performance_rank: 1,
            performance_total: 2,
            best: false,
        };
        Matcher::new(&[(A.into(), grade(1)), (B.into(), grade(4))]).unwrap()
    }

    fn row(names: [&str; 3]) -> Vec<(Rect, GrayImage)> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let rect = Rect {
                    x: 100 + 300 * i as u32,
                    y: 100,
                    w: 240,
                    h: 360,
                };
                (rect, text::title_image(name))
            })
            .collect()
    }

    fn tiers(badges: Vec<Label>) -> Vec<u8> {
        badges.into_iter().map(|label| label.grade.tier).collect()
    }

    fn settled(matcher: &Matcher) -> Reader {
        let mut reader = Reader::default();
        reader.observe(&row([A, A, A]), matcher);
        assert_eq!(tiers(reader.observe(&row([A, A, A]), matcher)), [1, 1, 1]);
        reader
    }

    fn best(badges: &[Label]) -> Vec<bool> {
        badges.iter().map(|label| label.grade.best).collect()
    }

    #[test]
    fn exactly_one_card_is_recommended_once_all_are_read() {
        let matcher = matcher();
        let mut reader = Reader::default();
        reader.observe(&row([B, A, B]), &matcher);
        let badges = reader.observe(&row([B, A, B]), &matcher);
        assert_eq!(best(&badges), [false, true, false]);
        let unread = row([B, A, "목록에 없는 증강"]);
        reader.observe(&unread, &matcher);
        let badges = reader.observe(&unread, &matcher);
        assert_eq!(best(&badges), [false, false]);
    }

    #[test]
    fn comment_follows_opgg_bands() {
        // 208 augments: top is rank 42 or better, low is rank 114 or worse.
        let comment = |tier, pick_rank, performance_rank| {
            Grade {
                tier,
                pick_rank,
                pick_total: 208,
                performance_rank,
                performance_total: 208,
                best: false,
            }
            .comment()
        };
        assert_eq!(comment(3, 42, 42), "성능과 인기가 모두 좋음");
        assert_eq!(comment(3, 114, 42), "고점 높지만 덜 알려짐");
        assert_eq!(comment(3, 42, 114), "무난해서 자주 고름");
        assert_eq!(comment(1, 80, 80), "고성능 선택지");
        assert_eq!(comment(2, 80, 80), "안정적으로 자주 고름");
        assert_eq!(comment(6, 113, 163), "상황 따라 선택");
        assert_eq!(comment(3, 114, 113), "조합 맞으면 좋음");
        assert_eq!(comment(3, 113, 113), "조합 보고 선택");
        assert_eq!(comment(3, 80, 0), "통계 확인 중");
    }

    #[test]
    fn short_miss_keeps_badges_and_long_miss_clears_them() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        for _ in 0..HELD_MISSES {
            assert_eq!(tiers(reader.observe(&[], &matcher)), [1, 1, 1]);
        }
        assert!(reader.observe(&[], &matcher).is_empty());
        assert_eq!(reader.interval_ms(), 1000);
    }

    #[test]
    fn one_odd_sample_keeps_the_tier() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        assert_eq!(tiers(reader.observe(&row([A, B, A]), &matcher)), [1, 1, 1]);
        assert_eq!(tiers(reader.observe(&row([A, A, A]), &matcher)), [1, 1, 1]);
    }

    #[test]
    fn rerolled_title_replaces_the_tier_on_its_second_sample() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        reader.observe(&row([A, B, A]), &matcher);
        assert_eq!(tiers(reader.observe(&row([A, B, A]), &matcher)), [1, 4, 1]);
    }

    #[test]
    fn new_layout_uses_a_fast_confirmation_and_clears_previous_grades() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        let mut cards = row([B, A, B]);
        for (rect, _) in &mut cards {
            rect.x += 100;
        }
        assert!(reader.observe(&cards, &matcher).is_empty());
        assert_eq!(reader.interval_ms(), 60);
        let badges = reader.observe(&cards, &matcher);
        assert_eq!(badges[0].rect, cards[0].0);
        assert_eq!(tiers(badges), [4, 1, 4]);
        assert_eq!(reader.interval_ms(), 100);
    }
}
