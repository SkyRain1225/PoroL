#![deny(unsafe_code)]

mod layout;
mod render;
mod text;

use std::sync::Arc;

#[cfg(windows)]
#[allow(unsafe_code)] // GDI capture and native, click-through badge windows.
pub mod windows;

pub use image::GrayImage;
pub use layout::{Rect, locate, locate_with_cursor, preview_size};
pub use render::{Bitmap, place, render};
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

#[derive(Default)]
struct Slot {
    pending: Option<GrayImage>,
    confirmed: Option<GrayImage>,
    grade: Option<(Grade, Arc<str>)>,
    unsettled: u32,
}

#[derive(Default)]
pub struct Reader {
    last_boxes: Vec<Rect>,
    slots: Vec<Slot>,
    misses: u32,
    /// The one card top every badge hangs from.
    top: Option<u32>,
    /// The one card size every badge is scaled from.
    size: Option<(u32, u32)>,
}

impl Reader {
    pub fn interval_ms(&self) -> u64 {
        if self.last_boxes.is_empty() {
            1000
        } else {
            250
        }
    }

    /// Hover effects and the cursor disturb single samples, so badges survive a
    /// short miss, and a tier is only replaced once a different title reads the
    /// same twice.
    pub fn observe(
        &mut self,
        cards: &[(Rect, GrayImage)],
        matcher: &Matcher,
    ) -> Vec<Label> {
        if cards.is_empty() {
            if self.last_boxes.is_empty() {
                return Vec::new();
            }
            self.misses += 1;
            if self.misses > HELD_MISSES {
                *self = Self::default();
                return Vec::new();
            }
            for slot in &mut self.slots {
                slot.pending = None;
            }
            return self.badges();
        }
        self.misses = 0;
        // A hovered card grows and shifts, so position alone does not reset a
        // slot; its title decides whether it is still the same augment.
        if cards.len() != self.last_boxes.len() {
            self.slots = (0..cards.len()).map(|_| Slot::default()).collect();
        }
        self.last_boxes = cards.iter().map(|(rect, _)| *rect).collect();
        // The median ignores the one hovered card. Small changes are detection
        // jitter, so the top only follows when the whole row really moves.
        let median = |value: fn(&Rect) -> u32| {
            let mut values: Vec<_> = self.last_boxes.iter().map(value).collect();
            values.sort_unstable();
            values[values.len() / 2]
        };
        let row_top = median(|rect| rect.y);
        let row_size = (median(|rect| rect.w), median(|rect| rect.h));
        let jitter = self.last_boxes[0].h / 40;
        if self.top.is_none_or(|top| top.abs_diff(row_top) > jitter) {
            self.top = Some(row_top);
        }
        // The size follows the same rule, so badges are not redrawn for jitter.
        if self.size.is_none_or(|(w, h)| {
            w.abs_diff(row_size.0) > jitter || h.abs_diff(row_size.1) > jitter
        }) {
            self.size = Some(row_size);
        }
        for((_, title), slot) in cards.iter().zip(&mut self.slots) {
            let ink = text::title_ink(title);
            let key = text::fingerprint(&ink);
            if text::similar(slot.confirmed.as_ref(), &key) {
                slot.pending = None;
                slot.unsettled = 0;
            } else if text::similar(slot.pending.as_ref(), &key) {
                slot.grade = matcher.grade(&ink);
                slot.confirmed = Some(key);
                slot.pending = None;
                slot.unsettled = 0;
            } else {
                slot.pending = Some(key);
                slot.unsettled += 1;
                if slot.unsettled >= UNSETTLED_LIMIT {
                    slot.confirmed = None;
                    slot.grade = None;
                }
            }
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
                let (w, h) = self.size.unwrap_or((rect.w, rect.h));
                // Each badge stays centered on its own card.
                let x = (rect.x + rect.w / 2).saturating_sub(w / 2);
                let y = self.top.unwrap_or(rect.y);
                Some(Label {
                    rect: Rect { x, y, w, h },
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
    fn a_card_that_grows_keeps_every_badge_at_the_same_height() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        for card in 0..3 {
            let mut hovered = row([A, A, A]);
            hovered[card].0.y -= 40;
            hovered[card].0.h += 80;
            hovered[card].0.x -= 20;
            hovered[card].0.w += 40;
            let badges = reader.observe(&hovered, &matcher);
            for (i, label) in badges.iter().enumerate() {
                let rect = label.rect;
                assert_eq!((rect.y, rect.w, rect.h), (100, 240, 360));
                assert_eq!(rect.x, 100 + 300 * i as u32, "badge {i} left its card");
            }
            assert_eq!(&*badges[card].name, A);
            assert_eq!(tiers(badges), [1, 1, 1]);
        }
    }

    #[test]
    fn badge_height_ignores_jitter_and_follows_a_moved_row() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        let mut shifted = |dy: u32| {
            let mut cards = row([A, A, A]);
            for (rect, _) in &mut cards {
                rect.y += dy;
            }
            reader.observe(&cards, &matcher)[0].rect.y
        };
        assert_eq!(shifted(5), 100);
        assert_eq!(shifted(60), 160);
    }

    #[test]
    fn badge_size_ignores_jitter_and_follows_a_resized_row() {
        let matcher = matcher();
        let mut reader = settled(&matcher);
        let mut grown = |dw: u32, dh: u32| {
            let mut cards = row([A, A, A]);
            for (rect, _) in &mut cards {
                rect.w += dw;
                rect.h += dh;
            }
            let rect = reader.observe(&cards, &matcher)[0].rect;
            (rect.w, rect.h)
        };
        assert_eq!(grown(4, 6), (240, 360));
        assert_eq!(grown(60, 90), (300, 450));
    }
}
