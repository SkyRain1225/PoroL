use crate::{GrayImage, Rect};
use image::{Rgb, RgbImage, imageops::grayscale};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    Ready,
    Spent,
}

pub struct CardSample {
    pub(crate) rect: Rect,
    pub(crate) title: GrayImage,
    pub(crate) covered: bool,
    pub(crate) button: Option<Button>,
    pub(crate) heading: Option<GrayImage>,
}

fn tooltip_surface(Rgb([r, g, b]): Rgb<u8>) -> bool {
    r.abs_diff(8) <= 2 && g.abs_diff(12) <= 2 && b.abs_diff(16) <= 2
}

// Check the text line, excluding the strip's upper and lower padding. Even
// a partial overlap invalidates recognition of a neighbouring card's name.
fn title_covered(strip: &RgbImage) -> bool {
    let minimum_run = (strip.width() / 35).max(3);
    [45, 60, 75].into_iter().any(|percent| {
        let y = strip.height() * percent / 100;
        let mut run = 0;
        strip.rows().nth(y as usize).is_some_and(|mut row| {
            row.any(|p| {
                run = if tooltip_surface(*p) { run + 1 } else { 0 };
                run >= minimum_run
            })
        })
    })
}

// Stat-anvil cards carry a grey "stat anvil" chip below the name, and augment
// cards carry a shorter grey category chip at the same place. They differ in
// width: the anvil chip is about 21.9 % of the card, an augment chip 13-14 %.
fn anvil_band(rect: Rect) -> Rect {
    Rect {
        x: rect.x + rect.w / 5,
        y: rect.y + (f64::from(rect.h) * 0.49).round() as u32,
        w: rect.w * 3 / 5,
        h: (f64::from(rect.h) * 0.07).round().max(1.) as u32,
    }
}

fn is_anvil_chip(band: &RgbImage, card_w: u32) -> bool {
    let rows = band.height();
    let columns = (0..band.width()).filter(|&x| {
        let grey = (0..rows)
            .filter(|&y| {
                let Rgb([r, g, b]) = *band.get_pixel(x, y);
                r.abs_diff(160) <= 8 && g.abs_diff(155) <= 8 && b.abs_diff(140) <= 8
            })
            .count() as u32;
        grey * 100 >= rows * 25
    });
    let (mut first, mut last, mut any) = (u32::MAX, 0, false);
    for x in columns {
        first = first.min(x);
        last = x;
        any = true;
    }
    let width = f64::from(last.saturating_sub(first) + 1) / f64::from(card_w.max(1));
    any && (0.20..=0.24).contains(&width)
}

fn reroll_button(rect: Rect) -> Rect {
    // Interior of the 92 x 56 button below a 428 x 704 reference card.
    let px = |n: u32| (f64::from(n) * f64::from(rect.h) / 704.).round() as u32;
    Rect {
        x: rect.x + rect.w / 2 - px(28),
        y: rect.y + px(748),
        w: px(66).max(1),
        h: px(30).max(1),
    }
}

fn button_state(image: &RgbImage) -> Option<Button> {
    let mut ready = 0;
    let mut spent = 0;
    // Vote across the flat interior, avoiding the central arrow. A tooltip
    // or text covering the button should produce an unknown observation.
    for x in [10, 28, 72, 90] {
        for y in [15, 50, 85] {
            let Rgb([r, g, b]) =
                *image.get_pixel(image.width() * x / 100, image.height() * y / 100);
            if r >= 55 && r > g && g.saturating_sub(b) >= 14 {
                ready += 1;
            } else if r.abs_diff(31) <= 5
                && g.abs_diff(35) <= 5
                && b.abs_diff(41) <= 5
                && b > g
                && g >= r
            {
                spent += 1;
            }
        }
    }
    match (ready, spent) {
        (7.., 0) => Some(Button::Ready),
        (0, 7..) => Some(Button::Spent),
        _ => None,
    }
}

fn gold_edge(Rgb([r, g, b]): Rgb<u8>) -> bool {
    r >= 100 && r > g && g.saturating_sub(b) > 20
}

// The game centers the tooltip independently of the hovered slot. Find its
// horizontal top border, then crop just the name to the right of the icon.
fn tooltip_heading(
    viewport: (u32, u32),
    title: Rect,
    read: &mut impl FnMut(Rect) -> Option<RgbImage>,
) -> Option<GrayImage> {
    let (w, h) = viewport;
    let px = |n: u32| (f64::from(n) * f64::from(h) / 1440.).round() as u32;
    let center = w / 2;
    let column = read(Rect {
        x: center,
        y: 0,
        w: 1,
        h: title.y + title.h,
    })?;
    let top = (0..column.height()).rev().find(|&y| {
        gold_edge(*column.get_pixel(0, y))
            && column
                .get_pixel_checked(0, y + px(8))
                .is_some_and(|p| tooltip_surface(*p))
    })?;
    let line = read(Rect {
        x: 0,
        y: top,
        w,
        h: 1,
    })?;
    let left = (0..center)
        .rev()
        .find(|&x| !gold_edge(*line.get_pixel(x, 0)))?
        + 1;
    let right = (center..w).find(|&x| !gold_edge(*line.get_pixel(x, 0)))?;
    if right - left < px(210) || (center - left).abs_diff(right - center) > px(22) {
        return None;
    }
    let x = left + px(99);
    let y = top + px(10);
    let height = px(49);
    if y + height > h || height == 0 {
        return None;
    }
    Some(grayscale(&read(Rect {
        x,
        y,
        w: right - px(10) - x,
        h: height,
    })?))
}

pub(crate) fn sample_cards(
    cards: &[Rect],
    viewport: (u32, u32),
    cursor: Option<(u32, u32)>,
    mut read: impl FnMut(Rect) -> Option<RgbImage>,
) -> Option<Vec<CardSample>> {
    // Stat anvils reuse the card frame but are not augments: show nothing.
    let chips = cards
        .iter()
        .filter(|&&rect| read(anvil_band(rect)).is_some_and(|band| is_anvil_chip(&band, rect.w)))
        .count();
    let anvil = chips * 2 > cards.len();
    if anvil {
        return Some(Vec::new());
    }
    cards
        .iter()
        .map(|&rect| {
            let area = rect.title();
            let title = read(area)?;
            let covered = title_covered(&title);
            let button = button_state(&read(reroll_button(rect))?);
            let hovered = cursor.is_some_and(|(x, y)| {
                (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y)
            });
            let heading = if covered && button.is_some() && hovered {
                tooltip_heading(viewport, area, &mut read)
            } else {
                None
            };
            Some(CardSample {
                rect,
                title: grayscale(&title),
                covered,
                button,
                heading,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CardLayouts, Grade, Matcher, Reader};
    use std::path::Path;

    fn frame(name: &str, hover: Option<usize>) -> Vec<CardSample> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/references")
            .join(format!("{name}.png"));
        let image = image::open(path).unwrap();
        let viewport = (image.width(), image.height());
        let layouts = CardLayouts::new(viewport.0, viewport.1);
        let b = layouts.band;
        let row = layouts.detect(&image.crop_imm(b.x, b.y, b.w, b.h).to_luma8(), b);
        let cursor = hover.map(|i| (row[i].x + row[i].w / 2, row[i].y + row[i].h / 4));
        sample_cards(row, viewport, cursor, |r| {
            Some(image.crop_imm(r.x, r.y, r.w, r.h).to_rgb8())
        })
        .unwrap()
    }

    fn matcher() -> Matcher {
        let grade = Grade {
            tier: 2,
            pick_rank: 1,
            pick_total: 10,
            performance_rank: 1,
            performance_total: 10,
            best: false,
        };
        let names = [
            "처형 시간",
            "신난다!",
            "운명의 무기",
            "과충전",
            "유리 대포",
            "초월 의식",
            "난공불락",
            "죽음의 춤",
            "다중 공격",
        ];
        Matcher::new(&names.map(|name| (name.to_owned(), grade))).unwrap()
    }

    #[test]
    fn anvil_chip_is_wider_than_an_augment_chip() {
        let band = |w: u32| {
            RgbImage::from_fn(255, 30, |x, y| {
                if (80..80 + w).contains(&x) && (5..25).contains(&y) {
                    Rgb([160, 155, 140])
                } else {
                    Rgb([2, 16, 19])
                }
            })
        };
        assert!(is_anvil_chip(&band(93), 425));
        assert!(!is_anvil_chip(&band(57), 425));
        assert!(!is_anvil_chip(&RgbImage::from_pixel(255, 30, Rgb([2, 16, 19])), 425));
    }

    #[test]
    fn button_transition_invalidates_only_its_slot_even_if_the_old_title_lingers() {
        let before = frame("3440x1440_3장_골드_오른쪽호버_툴팁-하단_등장효과", Some(2));
        let mut after = frame("3440x1440_3장_골드와프리즘_가운데리롤소진", None);
        assert!(
            before
                .iter()
                .all(|c| c.button == Some(Button::Ready) && !c.covered)
        );
        assert_eq!(after[1].button, Some(Button::Spent));
        let mut reader = Reader::default();
        let matcher = matcher();
        reader.observe_cards(&before, &matcher);
        assert_eq!(reader.observe_cards(&before, &matcher).len(), 3);

        let new = std::mem::replace(&mut after[1].title, before[1].title.clone());
        for _ in 0..3 {
            let badges = reader.observe_cards(&after, &matcher);
            let names: Vec<_> = badges.iter().map(|b| b.name.as_ref()).collect();
            assert_eq!(names, ["처형 시간", "운명의 무기"]);
            assert!(badges.iter().all(|b| !b.grade.best));
        }
        after[1].title = new;
        assert_eq!(reader.observe_cards(&after, &matcher).len(), 2);
        assert_eq!(
            reader.observe_cards(&after, &matcher)[1].name.as_ref(),
            "과충전"
        );
    }

    #[test]
    fn covered_neighbours_keep_only_verified_slots_and_can_read_a_hovered_heading() {
        let clear = frame("3440x1440_3장_프리즘_가운데호버_툴팁-하단", Some(1));
        let covered = frame("3440x1440_3장_프리즘_오른쪽호버_툴팁-이름가림", Some(2));
        assert!(covered.iter().all(|c| c.covered));
        assert_eq!(
            covered.iter().map(|c| c.button).collect::<Vec<_>>(),
            [Some(Button::Ready), None, Some(Button::Ready)]
        );
        assert!(covered[2].heading.is_some());
        let matcher = matcher();
        let mut reader = Reader::default();
        reader.observe_cards(&covered, &matcher);
        let cold = reader.observe_cards(&covered, &matcher);
        assert_eq!(cold.len(), 1);
        assert_eq!(cold[0].name.as_ref(), "초월 의식");
        assert_eq!(cold[0].rect, covered[2].rect);

        reader.observe_cards(&clear, &matcher);
        assert_eq!(reader.observe_cards(&clear, &matcher).len(), 3);
        for _ in 0..8 {
            let badges = reader.observe_cards(&covered, &matcher);
            assert_eq!(
                badges.iter().map(|b| b.name.as_ref()).collect::<Vec<_>>(),
                ["유리 대포", "초월 의식"]
            );
        }
        assert_eq!(reader.observe_cards(&clear, &matcher).len(), 2);
        assert_eq!(
            reader.observe_cards(&clear, &matcher)[1].name.as_ref(),
            "난공불락"
        );
    }

    #[test]
    fn visible_titles_remain_readable_over_a_hidden_button_and_at_all_three_resolutions() {
        let frame_with_tooltip = frame("3440x1440_3장_프리즘_가운데호버_툴팁-설명가림", Some(1));
        assert!(!frame_with_tooltip[1].covered);
        assert_eq!(frame_with_tooltip[1].button, None);
        let mut reader = Reader::default();
        let matcher = matcher();
        reader.observe_cards(&frame_with_tooltip, &matcher);
        let badges = reader.observe_cards(&frame_with_tooltip, &matcher);
        assert!(
            badges
                .iter()
                .any(|b| b.rect == frame_with_tooltip[1].rect && b.name.as_ref() == "다중 공격")
        );
        for resolution in ["1920x1080", "2560x1440", "3440x1440"] {
            let row = frame(&format!("{resolution}_4장_프리즘_기본"), None);
            assert_eq!(row.len(), 4);
            assert!(
                row.iter()
                    .all(|c| c.button == Some(Button::Ready) && !c.covered)
            );
        }
    }
}
