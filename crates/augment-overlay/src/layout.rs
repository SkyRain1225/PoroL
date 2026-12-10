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
            y: self.y + (self.h as f32 * 0.43).round() as u32,
            w: (self.w as f32 * 0.83).round() as u32,
            h: (self.h as f32 * 0.072).round().max(2.) as u32,
        }
    }

    pub(super) fn near(self, other: Self) -> bool {
        let tolerance = (self.w as f32 * 0.065).max(3.) as u32;
        self.x
            .abs_diff(other.x)
            .max(self.y.abs_diff(other.y))
            .max((self.x + self.w).abs_diff(other.x + other.w))
            .max((self.y + self.h).abs_diff(other.y + other.h))
            <= tolerance
    }
}

pub fn preview_size(w: u32, h: u32) -> (u32, u32) {
    let scale = (900. / w as f32).min(360. / h as f32).min(1.);
    (
        (w as f32 * scale).round().max(1.) as u32,
        (h as f32 * scale).round().max(1.) as u32,
    )
}

// Flood-fill horizontal runs of dark pixels. Card text and icons leave small
// holes inside an otherwise connected rectangular panel.
fn panels(image: &GrayImage) -> Vec<Rect> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut mask: Vec<_> = image.as_raw().iter().map(|&v| v < 75).collect();
    let mut stack = Vec::new();
    let mut result = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] {
            continue;
        }
        stack.push(start);
        let (mut left, mut right, mut top, mut bottom, mut area) = (w, 0, h, 0, 0);
        while let Some(i) = stack.pop() {
            if !mask[i] {
                continue;
            }
            let y = i / w;
            let row = y * w;
            let mut a = i - row;
            let mut b = a + 1;
            while a > 0 && mask[row + a - 1] {
                a -= 1;
            }
            while b < w && mask[row + b] {
                b += 1;
            }
            mask[row + a..row + b].fill(false);
            left = left.min(a);
            right = right.max(b);
            top = top.min(y);
            bottom = bottom.max(y + 1);
            area += b - a;
            for next_y in [y.checked_sub(1), (y + 1 < h).then_some(y + 1)]
                .into_iter()
                .flatten()
            {
                let offset = next_y * w;
                let mut in_run = false;
                for x in a..b {
                    let dark = mask[offset + x];
                    if dark && !in_run {
                        stack.push(offset + x);
                    }
                    in_run = dark;
                }
            }
        }
        let (pw, ph) = (right - left, bottom - top);
        let aspect = pw as f32 / ph as f32;
        if (0.25..0.92).contains(&(ph as f32 / h as f32))
            && (0.50..0.62).contains(&aspect)
            && area as f32 >= 0.68 * (pw * ph) as f32
        {
            result.push(Rect {
                x: left as u32,
                y: top as u32,
                w: pw as u32,
                h: ph as u32,
            });
        }
    }
    result.sort_by_key(|p| p.x);
    result
}

fn centered_row(row: &[Rect], width: u32) -> bool {
    let w = row[0].w as f32;
    let center = |p: Rect| p.x as f32 + p.w as f32 / 2.;
    let gaps = row.windows(2).map(|p| center(p[1]) - center(p[0]));
    let (min, max) = gaps.fold((f32::MAX, 0f32), |(a, b), g| (a.min(g), b.max(g)));
    let last = row[row.len() - 1];
    let offset = (row[0].x + last.x + last.w) as f32 / 2. - width as f32 / 2.;
    min >= 1.06 * w && max <= 1.65 * w && max - min <= 0.12 * w && offset.abs() < 0.38 * w
}

// A highlight can split one dark panel. Fit the missing slot from the other
// panels and accept it only when the pointer is on that slot.
fn hovered_row(row: &[Rect], width: u32, cursor: (u32, u32)) -> Option<Vec<Rect>> {
    let last = row.len();
    let first = row[0];
    for missing in 0..=last {
        let start = usize::from(missing == 0);
        let end = last - usize::from(missing == last);
        let step = (row[last - 1].x - first.x) as f32 / (end - start) as f32;
        let x = first.x as f32 + (missing as f32 - start as f32) * step;
        if x < 0. || x + first.w as f32 > width as f32 {
            continue;
        }
        let panel = Rect {
            x: x.round() as u32,
            ..first
        };
        // Include the decorative border surrounding the detected dark interior.
        let (dx, dy) = (panel.w / 10, panel.h / 16);
        if !(panel.x.saturating_sub(dx)..panel.x + panel.w + dx).contains(&cursor.0)
            || !(panel.y.saturating_sub(dy)..panel.y + panel.h + dy).contains(&cursor.1)
        {
            continue;
        }
        let mut candidate = row.to_vec();
        candidate.insert(missing, panel);
        if centered_row(&candidate, width) {
            return Some(candidate);
        }
    }
    None
}

pub fn locate(preview: &GrayImage, full: (u32, u32)) -> Vec<Rect> {
    locate_with_cursor(preview, full, None)
}

/// Cursor coordinates, when available, are relative to the full game client.
pub fn locate_with_cursor(
    preview: &GrayImage,
    full: (u32, u32),
    cursor: Option<(u32, u32)>,
) -> Vec<Rect> {
    let cursor = cursor
        .filter(|&(x, y)| x < full.0 && y < full.1)
        .map(|(x, y)| (x * preview.width() / full.0, y * preview.height() / full.1));
    let panels = panels(preview);
    let mut best = Vec::new();
    for anchor in &panels {
        let row: Vec<_> = panels
            .iter()
            .copied()
            .filter(|p| {
                (p.y.abs_diff(anchor.y) as f32) < 0.055 * anchor.h as f32
                    && (p.h.abs_diff(anchor.h) as f32) < 0.08 * anchor.h as f32
                    && (p.w.abs_diff(anchor.w) as f32) < 0.12 * anchor.w as f32
            })
            .collect();
        if (3..=4).contains(&row.len()) && centered_row(&row, preview.width()) {
            if row.len() >= best.len() {
                best = row;
            }
        } else if (2..=3).contains(&row.len())
            && row.len() + 1 > best.len()
            && let Some(candidate) = cursor.and_then(|c| hovered_row(&row, preview.width(), c))
        {
            best = candidate;
        }
    }
    let sx = full.0 as f32 / preview.width() as f32;
    let sy = full.1 as f32 / preview.height() as f32;
    best.into_iter()
        .map(|p| {
            let x = ((p.x as f32 - 0.084 * p.w as f32) * sx).round() as u32;
            let y = ((p.y as f32 - 0.055 * p.h as f32) * sy).round() as u32;
            let rect = Rect {
                x,
                y,
                w: (1.168 * p.w as f32 * sx).round() as u32,
                h: (1.11 * p.h as f32 * sy).round() as u32,
            };
            (rect.x + rect.w <= full.0 && rect.y + rect.h <= full.1).then_some(rect)
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}
