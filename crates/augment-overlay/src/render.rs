//! Pixels for one badge, kept apart from the native window so it can be tested.
//! Sizes are the mockup's CSS pixels (`v8.html`, `#c`) times `scale`.

use crate::{Grade, Rect};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use ab_glyph_rasterizer::Rasterizer;
use std::sync::OnceLock;

/// The 196x62 tip, plus the 추천 chip reaching 9 above its top edge.
const WIDTH: f32 = 196.;
const TIP: f32 = 62.;
const ABOVE: f32 = 9.;

/// Premultiplied BGRA, top-down rows, ready for `UpdateLayeredWindow`.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Window origin relative to the game window, and the scale for [`render`].
/// The tip sits in the empty strip under the description, 337/416 of the way
/// down the card, like the mockup's 250x416 cards.
pub fn place(card: Rect) -> (i32, i32, f32) {
    // Shrunk so the whole badge stays inside the empty strip under the
    // description, whose lower corners are cut by the card frame.
    let scale = card.w.max(1) as f32 / 250. * 0.8;
    let width = (WIDTH * scale).round() as i32;
    let x = card.x as i32 + card.w as i32 / 2 - width / 2 + (card.w as f32 * 0.02).round() as i32; // content is left-heavy
    let tip = card.y as f32 + card.h as f32 * 337. / 416.;
    let y = (tip - ABOVE * scale).round() as i32;
    (x, y, scale)
}

struct Fonts {
    regular: FontRef<'static>,
    bold: FontRef<'static>,
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| Fonts {
        regular: FontRef::try_from_slice(include_bytes!("../assets/Pretendard-Regular.otf"))
            .expect("bundled Pretendard Regular"),
        bold: FontRef::try_from_slice(include_bytes!("../assets/Pretendard-Bold.otf"))
            .expect("bundled Pretendard Bold"),
    })
}

/// CSS font sizes are em sizes; ab_glyph scales by ascent - descent.
fn px_scale(font: &FontRef<'_>, px: f32) -> PxScale {
    PxScale::from(px * font.height_unscaled() / font.units_per_em().unwrap_or(1000.))
}

fn rgb(hex: u32) -> [f32; 3] {
    [
        (hex >> 16 & 0xff) as f32 / 255.,
        (hex >> 8 & 0xff) as f32 / 255.,
        (hex & 0xff) as f32 / 255.,
    ]
}

/// Shield color and letter. Tiers are 0 (OP) and 1 (S) to 6 (E); anything else
/// was "기타" in the old text badge.
fn shield(tier: u8) -> (u32, &'static str) {
    match tier {
        0 => (0xEB5757, "OP"),
        1 => (0xEB5757, "S"),
        2 => (0x0093FF, "A"),
        3 => (0x00BBA3, "B"),
        4 => (0xFAB519, "C"),
        5 => (0x8D8F99, "D"),
        6 => (0x4A5164, "E"),
        _ => (0x4A5164, "-"),
    }
}

struct Canvas {
    width: usize,
    height: usize,
    /// Premultiplied RGBA in 0..=1.
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn put(&mut self, x: i32, y: i32, color: [f32; 3], alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let a = alpha.clamp(0., 1.);
        if a <= 0. {
            return;
        }
        let p = &mut self.pixels[y as usize * self.width + x as usize];
        for i in 0..3 {
            p[i] = color[i] * a + p[i] * (1. - a);
        }
        p[3] = a + p[3] * (1. - a);
    }

    fn fill(&mut self, shape: Rasterizer, color: [f32; 3]) {
        shape.for_each_pixel_2d(|x, y, v| self.put(x as i32, y as i32, color, v.min(1.)));
    }

    fn shape(&self) -> Rasterizer {
        Rasterizer::new(self.width, self.height)
    }

    fn advance(font: &FontRef<'_>, px: f32, text: &str, tabular: bool) -> f32 {
        let scaled = font.as_scaled(px_scale(font, px));
        let digit = tabular.then(|| digit_cell(font, px));
        let mut x = 0.;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(prev) = previous {
                x += scaled.kern(prev, id);
            }
            x += match digit {
                Some(cell) if c.is_ascii_digit() => cell,
                _ => scaled.h_advance(id),
            };
            previous = Some(id);
        }
        x
    }

    /// Draws one run and returns its advance.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        font: &FontRef<'_>,
        px: f32,
        x: f32,
        baseline: f32,
        text: &str,
        color: u32,
        tabular: bool,
    ) -> f32 {
        let scale = px_scale(font, px);
        let scaled = font.as_scaled(scale);
        let digit = tabular.then(|| digit_cell(font, px));
        let color = rgb(color);
        let mut pen = x;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(prev) = previous {
                pen += scaled.kern(prev, id);
            }
            let advance = scaled.h_advance(id);
            let (offset, step) = match digit {
                Some(cell) if c.is_ascii_digit() => ((cell - advance) / 2., cell),
                _ => (0., advance),
            };
            let glyph = id.with_scale_and_position(scale, point(pen + offset, baseline));
            if let Some(outline) = font.outline_glyph(glyph) {
                let min = outline.px_bounds().min;
                outline.draw(|gx, gy, v| {
                    self.put(min.x as i32 + gx as i32, min.y as i32 + gy as i32, color, v)
                });
            }
            pen += step;
            previous = Some(id);
        }
        pen - x
    }
}

/// Stand-in for `font-variant-numeric: tabular-nums`: every digit gets the
/// widest digit's advance.
fn digit_cell(font: &FontRef<'_>, px: f32) -> f32 {
    let scaled = font.as_scaled(px_scale(font, px));
    ('0'..='9')
        .map(|c| scaled.h_advance(scaled.glyph_id(c)))
        .fold(0., f32::max)
}

/// The baseline of a CSS line box, with the font's ascent and descent centered.
fn baseline(font: &FontRef<'_>, px: f32, top: f32, line_height: f32) -> f32 {
    let scaled = font.as_scaled(px_scale(font, px));
    (top + (line_height - (scaled.ascent() - scaled.descent())) / 2. + scaled.ascent()).round()
}

/// `white-space: nowrap` with an ellipsis instead of overflowing.
fn ellipsized(font: &FontRef<'_>, px: f32, text: &str, max: f32) -> String {
    if Canvas::advance(font, px, text, false) <= max {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let shorter: String = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        if Canvas::advance(font, px, &shorter, false) <= max {
            return shorter;
        }
    }
    "…".to_owned()
}

/// Draws the badge: shield and pick rank on the left, name and comment on the
/// right, a fading divider on top and, for the recommended card, a 추천 chip.
/// There is no background box; uncovered pixels stay fully transparent.
pub fn render(grade: &Grade, name: &str, scale: f32) -> Bitmap {
    let s = if scale.is_finite() { scale.clamp(0.25, 8.) } else { 1. };
    let Fonts { regular, bold } = fonts();
    let width = (WIDTH * s).round().max(1.) as usize;
    let height = ((ABOVE + TIP) * s).round().max(1.) as usize;
    let mut canvas = Canvas {
        width,
        height,
        pixels: vec![[0.; 4]; width * height],
    };
    let top = ABOVE * s;

    // Divider along the tip's top edge, inset 8px on both sides.
    let (x0, x1) = (8. * s, (WIDTH - 8.) * s);
    let thickness = if grade.best { (2. * s).round().max(2.) } else { s.round().max(1.) } as i32;
    let line_y = top.round() as i32;
    let (line_color, line_alpha) = if grade.best { (0x00B0FF, 1.) } else { (0xFFFFFF, 85. / 255.) };
    for px in x0.floor() as i32..x1.ceil() as i32 {
        let u = ((px as f32 + 0.5 - x0) / (x1 - x0)).clamp(0., 1.);
        if grade.best {
            // Soft light: smooth horizontal falloff, thin bright core, and a
            // gaussian halo spreading above and below it.
            let h = (std::f32::consts::PI * u).sin().powf(0.8);
            let reach = (4. * s).ceil() as i32;
            for dy in -reach..=reach {
                let d = dy as f32 / (2.2 * s);
                let halo = (-d * d).exp() * 0.55;
                let core = if dy == 0 { 0.9 } else { 0. };
                let a = (halo + core).min(1.) * h;
                let color = if dy == 0 { 0x8FDCFF } else { 0x00B0FF };
                canvas.put(px, line_y + dy, rgb(color), a);
            }
            continue;
        }
        let ramp = 1. - (2. * u - 1.).abs();
        for dy in 0..thickness {
            canvas.put(px, line_y + dy, rgb(line_color), ramp * line_alpha);
        }
    }

    // Left column: 46 wide from x=4, shield 28x31 over the rank (gap 3, line 13),
    // centered in the 62 tall tip.
    let column_top = top + (TIP - (31. + 3. + 13.)) / 2. * s;
    let column_center = (4. + 23.) * s;
    let (fill, letter) = shield(grade.tier);
    // viewBox 18x20 fit into 28x31: scale 1.55, 0.05 inset on the sides.
    let (sx, sy, unit) = (column_center - 14. * s + 0.05 * s, column_top, 1.55 * s);
    let path = [
        (9., 0.),
        (18., 5.),
        (18., 15.),
        (13.67, 19.17),
        (13.67, 17.36),
        (9., 20.),
        (4.33, 17.36),
        (4.33, 19.17),
        (0., 15.),
        (0., 5.),
    ];
    let mut shape = canvas.shape();
    for (i, &(ax, ay)) in path.iter().enumerate() {
        let (bx, by) = path[(i + 1) % path.len()];
        shape.draw_line(
            point(sx + ax * unit, sy + ay * unit),
            point(sx + bx * unit, sy + by * unit),
        );
    }
    canvas.fill(shape, rgb(fill));
    // SVG text: x=9 centered, baseline 13.6, font-size 10.5, weight 800.
    let mut letter_px = 10.5 * unit;
    let letter_width = Canvas::advance(bold, letter_px, letter, false);
    if letter_width > 22. * s {
        letter_px *= 22. * s / letter_width;
    }
    let letter_width = Canvas::advance(bold, letter_px, letter, false);
    canvas.text(
        bold,
        letter_px,
        sx + 9. * unit - letter_width / 2.,
        (sy + 13.6 * unit).round(),
        letter,
        0xFFFFFF,
        false,
    );
    if grade.pick_rank != 0 && grade.pick_total != 0 {
        let px = 11. * s;
        let rank = grade.pick_rank.to_string();
        let rest = format!(" / {}", grade.pick_total);
        let total = Canvas::advance(bold, px, &rank, true) + Canvas::advance(regular, px, &rest, true);
        let line = baseline(regular, px, column_top + 34. * s, 13. * s);
        let x = column_center - total / 2.;
        let x = x + canvas.text(bold, px, x, line, &rank, 0xE9ECF1, true);
        canvas.text(regular, px, x, line, &rest, 0x9FACC6, true);
    }

    // Right column from x=57 to the 8px right padding: name (line 20) over the
    // comment (line 18), centered in the tip.
    let left = 57. * s;
    let room = (WIDTH - 8. - 57.) * s;
    let text_top = top + (TIP - (20. + 18.)) / 2. * s;
    let mut name_px = 14. * s;
    let name_width = Canvas::advance(bold, name_px, name, false);
    if name_width > room {
        name_px = (name_px * room / name_width).max(12. * s);
    }
    let name = ellipsized(bold, name_px, name, room);
    let line = baseline(bold, name_px, text_top, 20. * s);
    canvas.text(bold, name_px, left, line, &name, 0xE9ECF1, false);
    let comment_px = 12. * s;
    let comment = ellipsized(regular, comment_px, grade.comment(), room);
    let line = baseline(regular, comment_px, text_top + 20. * s, 18. * s);
    canvas.text(regular, comment_px, left, line, &comment, 0xC9D1E0, false);

    // 추천 chip centered on the top edge: a pill with a thin blue rim over a dark
    // fill, so it reads as part of the glowing line instead of a pasted label.
    if grade.best {
        let px = 10.5 * s;
        let label = "추천";
        let label_width = Canvas::advance(bold, px, label, false);
        let (w, h) = (label_width + 16. * s, 15. * s);
        let x = ((width as f32 - w) / 2.).round();
        let y = (top - 7.5 * s).round().max(0.);
        let pill = |canvas: &mut Canvas, l: f32, t: f32, rr: f32, b: f32, color: u32| {
            let r = (b - t) / 2.;
            let p = |x, y| point(x, y);
            let mut shape = canvas.shape();
            shape.draw_line(p(l + r, t), p(rr - r, t));
            shape.draw_quad(p(rr - r, t), p(rr, t), p(rr, t + r));
            shape.draw_quad(p(rr, t + r), p(rr, b), p(rr - r, b));
            shape.draw_line(p(rr - r, b), p(l + r, b));
            shape.draw_quad(p(l + r, b), p(l, b), p(l, t + r));
            shape.draw_quad(p(l, t + r), p(l, t), p(l + r, t));
            canvas.fill(shape, rgb(color));
        };
        pill(&mut canvas, x, y, x + w, y + h, 0x2FB8FF);
        let m = s.max(1.);
        pill(&mut canvas, x + m, y + m, x + w - m, y + h - m, 0x0B1A2A);
        let line = baseline(bold, px, y, h);
        canvas.text(bold, px, x + 8. * s, line, label, 0xBFEAFF, false);
    }

    let mut bgra = Vec::with_capacity(width * height * 4);
    for [r, g, b, a] in canvas.pixels {
        let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        let alpha = byte(a);
        // Premultiplied channels never exceed alpha after rounding.
        bgra.extend([byte(b).min(alpha), byte(g).min(alpha), byte(r).min(alpha), alpha]);
    }
    Bitmap {
        width: width as u32,
        height: height as u32,
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grade(tier: u8, pick_rank: u16, best: bool) -> Grade {
        Grade {
            tier,
            pick_rank,
            pick_total: 208,
            performance_rank: 50,
            performance_total: 208,
            best,
        }
    }

    #[test]
    fn every_tier_and_odd_numbers_render_inside_the_bitmap() {
        for tier in 0..=u8::MAX {
            let bitmap = render(&grade(tier, 23, tier % 2 == 0), "우르프의 챔피언", 1.);
            assert_eq!(bitmap.bgra.len(), (bitmap.width * bitmap.height * 4) as usize);
        }
        let mut odd = grade(1, 0, false);
        odd.pick_total = 0;
        render(&odd, "", 1.);
        render(&grade(3, u16::MAX, true), &"아주 긴 증강 이름".repeat(8), 1.7);
        render(&grade(3, 7, true), "보석 건틀릿", 0.);
        render(&grade(3, 7, true), "보석 건틀릿", f32::NAN);
    }

    #[test]
    fn background_stays_transparent_and_premultiplied() {
        let bitmap = render(&grade(3, 23, false), "양손잡이", 1.);
        assert_eq!((bitmap.width, bitmap.height), (196, 71));
        // Above the divider, without a chip, nothing is drawn.
        assert!(bitmap.bgra[..196 * 4 * 8].iter().all(|&v| v == 0));
        assert!(
            bitmap
                .bgra
                .chunks(4)
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3])
        );
        // The middle of the tip, between the columns, is still see-through.
        let row = 40 * 196 * 4;
        assert_eq!(&bitmap.bgra[row + 53 * 4..row + 54 * 4], [0, 0, 0, 0]);
    }

    #[test]
    fn long_names_are_cut_with_an_ellipsis() {
        let fonts = fonts();
        let cut = ellipsized(&fonts.bold, 12., &"아주 긴 증강 이름".repeat(4), 131.);
        assert!(cut.ends_with('…'));
        assert!(Canvas::advance(&fonts.bold, 12., &cut, false) <= 131.);
        assert_eq!(ellipsized(&fonts.bold, 14., "양손잡이", 131.), "양손잡이");
    }

    #[test]
    fn badge_sits_in_the_lower_card_panel() {
        let (x, y, scale) = place(Rect {
            x: 591,
            y: 147,
            w: 250,
            h: 416,
        });
        assert_eq!((x, y, scale), (591 + 125 - 78 + 5, 477, 0.8));
    }

    /// Writes `.codex-runs/mockup-augment-badge/render-rust.png` to compare
    /// with the `#c` mockup over the same game screenshot.
    #[test]
    #[ignore]
    fn composite_onto_the_mockup_background() {
        use image::{Rgba, imageops};
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.codex-runs/mockup-augment-badge");
        let mut bg = image::open(format!("{dir}/bg.png")).unwrap().to_rgba8();
        let (w, h) = bg.dimensions();
        let (pw, ph) = crate::preview_size(w, h);
        let preview = imageops::resize(
            &image::DynamicImage::ImageRgba8(bg.clone()).to_luma8(),
            pw,
            ph,
            imageops::FilterType::Triangle,
        );
        let cards = crate::locate(&preview, (w, h));
        assert_eq!(cards.len(), 3, "{cards:?}");
        // Performance ranks chosen for the mockup's comments where reachable:
        // 무난해서 자주 고름, 성능과 인기가 모두 좋음. Tier E at pick rank 164
        // cannot say 조합 보고 선택, so it shows 조합 맞으면 좋음.
        let samples = [
            (grade(3, 23, false), "우르프의 챔피언", 114),
            (grade(2, 7, true), "보석 건틀릿", 7),
            (grade(6, 164, false), "양손잡이", 113),
        ];
        for (card, (mut grade, name, performance)) in cards.iter().zip(samples) {
            grade.performance_rank = performance;
            let (x, y, scale) = place(*card);
            let bitmap = render(&grade, name, scale);
            for row in 0..bitmap.height {
                for col in 0..bitmap.width {
                    let i = ((row * bitmap.width + col) * 4) as usize;
                    let [b, g, r, a] = bitmap.bgra[i..i + 4] else {
                        unreachable!()
                    };
                    let (px, py) = (x + col as i32, y + row as i32);
                    if px < 0 || py < 0 || px as u32 >= w || py as u32 >= h {
                        continue;
                    }
                    let dst = bg.get_pixel_mut(px as u32, py as u32);
                    let keep = 255 - u16::from(a);
                    let over = |src: u8, dst: u8| (u16::from(src) + (u16::from(dst) * keep + 127) / 255) as u8;
                    *dst = Rgba([over(r, dst[0]), over(g, dst[1]), over(b, dst[2]), 255]);
                }
            }
        }
        // The mockup's stage shows this 960x510 window of the screenshot.
        let stage = imageops::crop_imm(&bg, 520, 130, 960, 510).to_image();
        stage.save(format!("{dir}/render-rust.png")).unwrap();
    }
}
