use crate::Grade;
use std::sync::Arc;
use ab_glyph::{Font, FontRef, ScaleFont, point};
use image::{
    GrayImage, Luma,
    imageops::{self, FilterType::Triangle},
};

// Estimate the glow behind each column from the upper and lower margins of
// the title strip. Keep the original cutoff on the normal dark background.
pub(super) fn title_ink(image: &GrayImage) -> GrayImage {
    if image.is_empty() {
        return GrayImage::default();
    }
    let bottom = image.height() - 1;
    let thresholds: Vec<_> = (0..image.width())
        .map(|x| {
            let bg = image.get_pixel(x, 0)[0].min(image.get_pixel(x, bottom)[0]) as u16;
            (bg + (255 - bg) * 2 / 5).max(105) as u8
        })
        .collect();
    ink(image, |x| thresholds[x as usize])
}

fn ink(image: &GrayImage, threshold: impl Fn(u32) -> u8) -> GrayImage {
    let mut mask = image.clone();
    let (mut x0, mut y0, mut x1, mut y1) = (mask.width(), mask.height(), 0, 0);
    for (x, y, p) in mask.enumerate_pixels_mut() {
        if p[0] > threshold(x) {
            p[0] = 255;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        } else {
            p[0] = 0;
        }
    }
    if x1 == 0 {
        return GrayImage::default();
    }
    imageops::crop_imm(&mask, x0, y0, x1 - x0, y1 - y0).to_image()
}

pub(super) fn fingerprint(ink: &GrayImage) -> GrayImage {
    let mut key = GrayImage::new(64, 12);
    if !ink.is_empty() {
        let scale = (64. / ink.width() as f32)
            .min(12. / ink.height() as f32)
            .min(1.);
        let w = (scale * ink.width() as f32).round().max(1.) as u32;
        let h = (scale * ink.height() as f32).round().max(1.) as u32;
        let small = imageops::resize(ink, w, h, Triangle);
        imageops::replace(&mut key, &small, (64 - w) as i64 / 2, (12 - h) as i64 / 2);
    }
    key
}

pub(super) fn similar(previous: Option<&GrayImage>, key: &GrayImage) -> bool {
    previous.is_some_and(|p| {
        p.iter()
            .zip(key.iter())
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum::<u32>()
            < 6 * 64 * 12
    })
}

fn render(font: &FontRef<'_>, name: &str) -> GrayImage {
    let scale = font.as_scaled(48. * font.height_unscaled() / font.units_per_em().unwrap_or(1000.));
    let mut glyphs = Vec::new();
    let mut x = 3.;
    let mut previous = None;
    for c in name.chars() {
        let id = scale.glyph_id(c);
        if id.0 == 0 {
            return GrayImage::default();
        }
        if let Some(prev) = previous {
            x += scale.kern(prev, id);
        }
        let mut glyph = scale.scaled_glyph(c);
        glyph.position = point(x, 60.);
        if let Some(outline) = font.outline_glyph(glyph) {
            glyphs.push(outline);
        }
        previous = Some(id);
        x += scale.h_advance(id);
    }
    let mut tile = GrayImage::new(x.ceil() as u32 + 5, 90);
    for glyph in glyphs {
        let origin = glyph.px_bounds().min;
        glyph.draw(|x, y, v| {
            let x = origin.x as i32 + x as i32;
            let y = origin.y as i32 + y as i32;
            if let Some(p) = tile.get_pixel_mut_checked(x as u32, y as u32) {
                *p = Luma([p[0].max((v * 255.).round() as u8)]);
            }
        });
    }
    ink(&tile, |_| 104)
}

#[cfg(test)]
pub(super) fn title_image(name: &str) -> GrayImage {
    let font =
        FontRef::try_from_slice(include_bytes!("../assets/SpoqaHanSansNeo-Regular.ttf")).unwrap();
    let title = render(&font, name);
    // A captured title strip has background above and below the letters.
    let mut strip = GrayImage::new(title.width(), title.height() + 8);
    imageops::replace(&mut strip, &title, 0, 4);
    strip
}

fn normalized(mask: &GrayImage) -> Option<GrayImage> {
    if mask.is_empty() {
        return None;
    }
    let width = (32. * mask.width() as f32 / mask.height() as f32).round() as u32;
    // Single-line Korean titles. Ignore cursor artifacts and horizontal separators.
    (1..=1536)
        .contains(&width)
        .then(|| imageops::resize(mask, width, 32, Triangle))
}

fn vector(mask: &GrayImage) -> Vec<f32> {
    let blurred = imageops::blur(mask, 1.2);
    let mean = blurred.iter().map(|&v| v as f32).sum::<f32>() / blurred.len() as f32;
    let mut values: Vec<_> = blurred.iter().map(|&v| v as f32 - mean).collect();
    let norm = values.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-8);
    for v in &mut values {
        *v /= norm;
    }
    values
}

pub struct Matcher {
    templates: Vec<(GrayImage, Grade, Arc<str>)>,
}

impl Matcher {
    /// Render the current champion's localized names once per game.
    pub fn new(rows: &[(String, Grade)]) -> Option<Self> {
        let font = FontRef::try_from_slice(include_bytes!("../assets/SpoqaHanSansNeo-Regular.ttf"))
            .ok()?;
        let templates: Vec<_> = rows
            .iter()
            .filter_map(|(name, grade)| {
                normalized(&render(&font, name)).map(|tile| (tile, *grade, Arc::from(name.as_str())))
            })
            .collect();
        (!templates.is_empty()).then_some(Self { templates })
    }

    pub(super) fn grade(&self, mask: &GrayImage) -> Option<(Grade, Arc<str>)> {
        let query = normalized(mask)?;
        let q = vector(&query);
        let width = query.width();
        let mut candidates: Vec<_> = self
            .templates
            .iter()
            .map(|(tile, grade, name)| {
                let ratio = tile.width().min(width) as f32 / tile.width().max(width) as f32;
                (ratio * ratio, tile, (*grade, name))
            })
            .collect();
        candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let (mut first, mut second, mut best) = (-2., -2., None);
        for (penalty, tile, grade) in candidates {
            if penalty < second {
                break;
            }
            let resized = imageops::resize(tile, width, 32, Triangle);
            let score = vector(&resized)
                .iter()
                .zip(&q)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                * penalty;
            if score > first {
                second = first;
                first = score;
                best = Some(grade);
            } else if score > second {
                second = score;
            }
        }
        best.filter(|_| first >= 0.30 && first - second >= 0.07)
            .map(|(grade, name)| (grade, Arc::clone(name)))
    }
}
