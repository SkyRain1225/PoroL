use crate::GrayImage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn title(self) -> Self {
        Self {
            x: self.x + (self.w as f32 * 0.085).round() as u32,
            y: self.y + (self.h as f32 * 0.447).round() as u32,
            w: (self.w as f32 * 0.83).round() as u32,
            // A tooltip can start immediately below the last title glyph.
            h: (self.h as f32 * 0.048).round().max(2.) as u32,
        }
    }
}

pub fn preview_size(w: u32, h: u32) -> (u32, u32) {
    let scale = (900. / w as f32).min(360. / h as f32).min(1.);
    (
        (w as f32 * scale).round().max(1.) as u32,
        (h as f32 * scale).round().max(1.) as u32,
    )
}

// In both 1440p references, cards are 428 x 704 with a 62 px gap.
// The 1080p reference scales each length by 3/4, including the top margin.
pub struct CardLayouts {
    pub(crate) viewport: (u32, u32),
    three: Option<[Rect; 3]>,
    four: Option<[Rect; 4]>,
    pub(crate) band: Rect,
    /// Interior of the bottom-centre button that shows while cards are open.
    pub(crate) button: Rect,
}

pub(crate) const BUTTON_SIZE: (u32, u32) = (44, 12);

/// True when most of the sampled button interior is its teal gradient.
pub(crate) fn button_visible(image: &image::RgbImage) -> bool {
    let total = image.width() * image.height();
    if total == 0 {
        return false;
    }
    let teal = image
        .pixels()
        .filter(|p| {
            let [r, g, b] = p.0.map(i32::from);
            r < 40 && (50..=135).contains(&g) && (65..=150).contains(&b) && g - r > 40 && b - r > 50
        })
        .count() as u32;
    teal * 2 >= total
}

impl CardLayouts {
    pub fn new(width: u32, height: u32) -> Self {
        let scale = f64::from(height) / 1440.;
        let pixels = |reference: f64| (reference * scale).round() as u32;
        let card = Rect {
            x: 0,
            y: pixels(257.),
            w: pixels(428.),
            h: pixels(704.),
        };
        // Capture only the upper frame and the dark strip immediately below it.
        let w = pixels(1920.).min(width);
        Self {
            viewport: (width, height),
            three: fixed_row(width, scale, card, [-490, 0, 490]),
            four: fixed_row(width, scale, card, [-735, -245, 245, 735]),
            band: Rect {
                x: (width - w) / 2,
                y: pixels(258.),
                w,
                h: pixels(68.),
            },
            button: Rect {
                x: (f64::from(width) / 2. - 110. * scale).round() as u32,
                y: pixels(1112.),
                w: pixels(220.),
                h: pixels(60.),
            },
        }
    }

    pub(crate) fn band_size(&self) -> (u32, u32) {
        (self.band.w.clamp(1, 480), self.band.h.clamp(1, 17))
    }

    pub(crate) fn detect(&self, preview: &GrayImage, area: Rect) -> &[Rect] {
        if preview.is_empty() || area.w == 0 || area.h == 0 {
            return &[];
        }
        let pixel = |x: u32, y: u32| {
            let px =
                u64::from(x.checked_sub(area.x)?) * u64::from(preview.width()) / u64::from(area.w);
            let py =
                u64::from(y.checked_sub(area.y)?) * u64::from(preview.height()) / u64::from(area.h);
            preview
                .get_pixel_checked(px as u32, py as u32)
                .map(|p| p[0])
        };
        // The middle probe lies in a gap for the opposite layout. The two
        // flanking probes also require a bright rim over a dark interior.
        let has_frame = |card: &Rect| {
            let rim_y = card.y + (f64::from(card.h) * 0.017).round() as u32;
            let inside_y = card.y + (f64::from(card.h) * 0.082).round() as u32;
            [0.28, 0.50, 0.72].into_iter().all(|fraction| {
                let x = card.x + (f64::from(card.w) * fraction).round() as u32;
                match (pixel(x, rim_y), pixel(x, inside_y)) {
                    // The centre art can be bright, so only the flanks check the inside.
                    (Some(rim), _) if fraction == 0.50 => rim >= 145,
                    (Some(rim), Some(inside)) => {
                        rim >= 145 && inside < 105 && rim.saturating_sub(inside) >= 95
                    }
                    _ => false,
                }
            })
        };
        // Art or a badge can hide one card's rim, so one miss is tolerated.
        // A wrong layout never fully matches any card, so this stays unambiguous.
        let matches =
            |row: &&[Rect]| row.iter().filter(|card| has_frame(card)).count() + 1 >= row.len();
        match (
            self.three.as_ref().map(|row| &row[..]).filter(matches),
            self.four.as_ref().map(|row| &row[..]).filter(matches),
        ) {
            (Some(row), None) => row,
            (None, Some(row)) => row,
            _ => &[],
        }
    }
}

fn fixed_row<const N: usize>(
    width: u32,
    scale: f64,
    card: Rect,
    offsets: [i32; N],
) -> Option<[Rect; N]> {
    let mut row = [card; N];
    for (rect, offset) in row.iter_mut().zip(offsets) {
        let center = f64::from(width) / 2. + f64::from(offset) * scale;
        let left = (center - f64::from(card.w) / 2.).round();
        if left < 0. || left + f64::from(card.w) > f64::from(width) {
            return None;
        }
        rect.x = left as u32;
    }
    Some(row)
}

pub fn locate(preview: &GrayImage, (w, h): (u32, u32)) -> Vec<Rect> {
    CardLayouts::new(w, h)
        .detect(preview, Rect { x: 0, y: 0, w, h })
        .to_vec()
}

pub fn locate_with_cursor(
    preview: &GrayImage,
    full: (u32, u32),
    _cursor: Option<(u32, u32)>,
) -> Vec<Rect> {
    locate(preview, full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Grade, Matcher, Reader};
    use image::imageops::{FilterType, resize};
    use std::{fs, path::Path};

    #[test]
    fn reference_frames_select_fixed_slots_including_when_titles_are_covered() {
        let grade = Grade {
            tier: 1,
            pick_rank: 1,
            pick_total: 8,
            performance_rank: 1,
            performance_total: 8,
            best: false,
        };
        let four_names = ["양손잡이", "탭 댄서", "RISE", "난공불락"];
        let rows = four_names
            .into_iter()
            .chain(["처형 시간", "감쇠 광선", "신난다!", "돌진"])
            .map(|name| (name.to_owned(), grade))
            .collect::<Vec<_>>();
        let matcher = Matcher::new(&rows).unwrap();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/references");
        let mut checked = 0;
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) != Some("png") {
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap();
            let image = image::open(&path).unwrap();
            let layouts = CardLayouts::new(image.width(), image.height());
            let band = layouts.band;
            let (w, h) = layouts.band_size();
            let sample = |y| {
                resize(
                    &image.crop_imm(band.x, y, band.w, band.h).to_luma8(),
                    w,
                    h,
                    FilterType::Triangle,
                )
            };
            let cards = layouts.detect(&sample(band.y), band);
            let four = name.contains("_4장_");
            assert_eq!(cards.len(), if four { 4 } else { 3 }, "{name}");
            let samples = crate::sample::sample_cards(cards, layouts.viewport, None, |r| {
                Some(image.crop_imm(r.x, r.y, r.w, r.h).to_rgb8())
            })
            .unwrap();
            for sample in &samples {
                assert_eq!(sample.covered, name.contains("이름가림"), "{name}");
            }
            // A strip of game scenery from the same frame must not open a row.
            assert!(layouts.detect(&sample(0), band).is_empty(), "{name}");
            if four {
                let centers = match (image.width(), image.height()) {
                    (1920, 1080) => [408, 776, 1144, 1512],
                    (2560, 1440) => [545, 1035, 1525, 2015],
                    (3440, 1440) => [985, 1475, 1965, 2455],
                    other => panic!("unmeasured viewport {other:?}"),
                };
                let mut titles = Vec::new();
                for (&rect, center) in cards.iter().zip(centers) {
                    assert!((rect.x + rect.w / 2).abs_diff(center) <= 1, "{name}");
                    let t = rect.title();
                    titles.push((rect, image.crop_imm(t.x, t.y, t.w, t.h).to_luma8()));
                }
                let mut reader = Reader::default();
                reader.observe(&titles, &matcher);
                let badges = reader.observe(&titles, &matcher);
                let names: Vec<_> = badges.iter().map(|b| b.name.as_ref()).collect();
                assert_eq!(names, four_names, "{name}");
            }
            if !four {
                for (rect, center) in cards.iter().zip([1230, 1720, 2210]) {
                    assert!((rect.x + rect.w / 2).abs_diff(center) <= 1, "{name}");
                }
            }
            checked += 1;
        }
        assert!(checked >= 21);
    }
}
