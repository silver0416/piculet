use crate::geometry::{Bitmap, Bounds, Rgb, distance};
use std::cmp::Reverse;
use std::collections::HashMap;

const INK: u8 = 2;
const DISCARDED: u8 = 3;
const CANDIDATE: u8 = 1;
const MAX_RGB_DISTANCE: usize = 3 * 255;

pub(crate) struct Style {
    pub ink: Bounds,
    pub background: Rgb,
    pub ink_color: Rgb,
    pub font_px: f32,
    pub bold: bool,
}

pub(crate) fn measure(image: Bitmap<'_>, ocr: Bounds) -> Style {
    let padding = (ocr.height() / 5).clamp(3, 12);
    let crop = ocr.expand(padding, image);
    let ring: Vec<_> = crop
        .xy()
        .filter(|&(x, y)| !ocr.contains(x, y))
        .map(|(x, y)| image.rgb(x, y))
        .collect();
    // When the OCR rectangle fills the image, its perimeter is our only background hint.
    let ring = if ring.is_empty() {
        perimeter(crop).map(|(x, y)| image.rgb(x, y)).collect()
    } else {
        ring
    };
    let seed = dominant(ring.iter().copied()).unwrap_or([0; 3]);

    let mut spread = [0; MAX_RGB_DISTANCE + 1];
    for &pixel in &ring {
        spread[usize::from(distance(pixel, seed))] += 1;
    }
    // A robust ring percentile tolerates a little gradient and ignores thin borders.
    let cutoff = (quantile(spread, ring.len() * 3 / 4) + 12).clamp(18, 108) as u16;
    let colors: Vec<_> = crop.xy().map(|(x, y)| image.rgb(x, y)).collect();
    let mask = ink_mask(image, ocr, crop, &colors, seed, cutoff);
    let background =
        dominant(
            ring.iter()
                .copied()
                .chain(crop.xy().zip(&colors).zip(&mask).filter_map(
                    |(((x, y), &color), &kind)| {
                        (ocr.contains(x, y) && kind != INK && distance(color, seed) < cutoff)
                            .then_some(color)
                    },
                )),
        )
        .unwrap_or(seed);

    let shape = ink_shape(crop, &mask);
    let ink_color = foreground(&colors, &mask, background).unwrap_or(background);
    let (ink, stroke_width) = shape.unwrap_or((ocr, 0));
    let font_px = ink.height() as f32;
    Style {
        ink,
        background,
        ink_color,
        font_px,
        // 實機量到的筆畫寬÷筆畫高（Meiryo、125% 縮放）：一般字重 0.14–0.17，粗體 0.20–0.21。
        bold: stroke_width >= 3 && stroke_width as f32 / font_px > BOLD_STROKE_RATIO,
    }
}

fn perimeter(rect: Bounds) -> impl Iterator<Item = (usize, usize)> {
    rect.xy().filter(move |&(x, y)| {
        x == rect.x || y == rect.y || x + 1 == rect.right || y + 1 == rect.bottom
    })
}

fn dominant(pixels: impl Iterator<Item = Rgb>) -> Option<Rgb> {
    let mut votes = HashMap::new();
    let mut shades = HashMap::new();
    for color in pixels {
        *votes.entry(bucket(color)).or_insert(0usize) += 1;
        *shades.entry(color).or_insert(0usize) += 1;
    }
    let (winner, _) = votes
        .into_iter()
        .max_by_key(|&(color, count)| (count, Reverse(color)))?;
    // Keep an actual pixel color from the winning quantized bin.
    shades
        .into_iter()
        .filter(|(color, _)| bucket(*color) == winner)
        .max_by_key(|&(color, count)| (count, Reverse(color)))
        .map(|(color, _)| color)
}

fn bucket([r, g, b]: Rgb) -> u16 {
    (u16::from(r >> 4) << 8) | (u16::from(g >> 4) << 4) | u16::from(b >> 4)
}

fn quantile(counts: [usize; MAX_RGB_DISTANCE + 1], rank: usize) -> usize {
    let mut remaining = rank;
    for (value, count) in counts.into_iter().enumerate() {
        if count > remaining {
            return value;
        }
        remaining -= count;
    }
    0
}

fn ink_mask(
    image: Bitmap<'_>,
    ocr: Bounds,
    crop: Bounds,
    colors: &[Rgb],
    seed: Rgb,
    cutoff: u16,
) -> Vec<u8> {
    let width = crop.width();
    let height = crop.height();
    let mut mask: Vec<_> = colors
        .iter()
        .map(|&color| u8::from(distance(seed, color) >= cutoff))
        .collect();
    let mut component = Vec::new();
    for start in 0..mask.len() {
        if mask[start] != CANDIDATE {
            continue;
        }
        mask[start] = DISCARDED;
        component.clear();
        component.push(start);
        let mut cursor = 0;
        let mut touches_border = false;
        let mut intersects_text = false;
        while let Some(&index) = component.get(cursor) {
            cursor += 1;
            let (x, y) = (index % width, index / width);
            // Physical image boundaries can crop real glyphs. The analysis window's
            // artificial boundaries expose long rules and bubble edges crossing it.
            touches_border |= (x == 0 && crop.x > 0)
                || (y == 0 && crop.y > 0)
                || (x + 1 == width && crop.right < image.width)
                || (y + 1 == height && crop.bottom < image.height);
            intersects_text |= ocr.contains(crop.x + x, crop.y + y);
            for row in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let neighbor = row * width + col;
                    if mask[neighbor] == CANDIDATE {
                        mask[neighbor] = DISCARDED;
                        component.push(neighbor);
                    }
                }
            }
        }
        if !touches_border && intersects_text {
            for &index in &component {
                mask[index] = INK;
            }
        }
    }
    mask
}

fn ink_shape(crop: Bounds, mask: &[u8]) -> Option<(Bounds, usize)> {
    // Row projection estimates the glyph height and the median horizontal run gives
    // a stroke-weight estimate without letting a single wide crossbar dominate it.
    let mut left = crop.right;
    let mut top = crop.bottom;
    let mut right = crop.x;
    let mut bottom = crop.y;
    let mut widths = vec![0usize; crop.height().min(crop.width()) + 1];
    let cap = widths.len() - 1;
    for (row, pixels) in mask.chunks_exact(crop.width()).enumerate() {
        let mut offset = crop.x;
        for run in pixels.chunk_by(|a, b| a == b) {
            let end = offset + run.len();
            if run[0] == INK {
                left = left.min(offset);
                right = right.max(end);
                top = top.min(crop.y + row);
                bottom = crop.y + row + 1;
                widths[run.len().min(cap)] += 1;
            }
            offset = end;
        }
    }
    if left >= right {
        return None;
    }
    let half = widths.iter().sum::<usize>() / 2;
    let mut cumulative = 0;
    let stroke = widths
        .iter()
        .position(|n| {
            cumulative += n;
            cumulative > half
        })
        .unwrap_or(0);
    Some((
        Bounds {
            x: left,
            y: top,
            right,
            bottom,
        },
        stroke,
    ))
}

fn foreground(colors: &[Rgb], mask: &[u8], background: Rgb) -> Option<Rgb> {
    let pixels = colors
        .iter()
        .copied()
        .zip(mask)
        .filter_map(|(color, &kind)| (kind == INK).then_some(color));
    let mut distances = [0; MAX_RGB_DISTANCE + 1];
    for pixel in pixels.clone() {
        distances[usize::from(distance(pixel, background))] += 1;
    }
    let cutoff = quantile(distances, distances.iter().sum::<usize>() * 3 / 4) as u16;
    dominant(pixels.filter(|&color| distance(color, background) >= cutoff))
}

/// 筆畫寬相對筆畫高超過這個比例才算粗體。
const BOLD_STROKE_RATIO: f32 = 0.185;

/// WCAG 2.2 uses relative sRGB luminance: 4.5:1 for normal text, 3:1 for large text.
/// https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html
///
/// 大字（標題、按鈕）用 3:1：白字配彩色按鈕通常落在 3 到 4.5 之間，照 4.5 會被換成黑字，樣子就變了。
pub(crate) fn legible(background: Rgb, foreground: Rgb, large: bool) -> Rgb {
    if contrast(background, foreground) >= if large { 3.0 } else { 4.5 } {
        return foreground;
    }
    let dark = [3; 3];
    let light = [253; 3];
    if contrast(background, dark) >= contrast(background, light) {
        dark
    } else {
        light
    }
}

/// 算不算大字。`font_px` 是筆畫高（約字級的 0.73 倍）：18 px 約等於 WCAG 的 24 px 字級，粗體 14 px 約等於 19 px。
pub(crate) fn is_large(font_px: f32, bold: bool) -> bool {
    font_px >= 18.0 || (bold && font_px >= 14.0)
}

pub(crate) fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |rgb: Rgb| {
        let [r, g, b] = rgb.map(|value| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
