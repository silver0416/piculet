use crate::Thresholds;
use st_ocr::OcrLine;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
mod tests;

pub(crate) const SAMPLE_STEP: usize = 4;
pub(crate) const TILE_SAMPLES: usize = 4;
const EDGE_DISTANCE: usize = 3;
const WEAK_CONTRAST: i16 = 4;
const SAME_LINE_PIXELS: f32 = 16.0;
const SAME_LINE_HEIGHT_FRACTION: f32 = 0.5;
/// 兩次辨識的第一列，上下範圍至少要重疊較矮那一個的這個比例，才算同一列。
const SAME_ROW_OVERLAP: f32 = 0.3;

pub(crate) struct Features {
    columns: usize,
    edges: Vec<u8>,
    tile_luma: Vec<u8>,
}

impl Features {
    pub(crate) fn from_bgra(width: u32, height: u32, bgra: &[u8], thresholds: Thresholds) -> Self {
        let width = width as usize;
        let height = height as usize;
        let columns = width.div_ceil(SAMPLE_STEP);
        let rows = height.div_ceil(SAMPLE_STEP);
        let tile_columns = columns.div_ceil(TILE_SAMPLES);
        let tiles = tile_columns * rows.div_ceil(TILE_SAMPLES);
        let mut edges = Vec::with_capacity(columns * rows);
        let mut tile_sums = vec![(0u16, 0u16); tiles];
        let luma = |x: usize, y: usize| {
            let offset = (y * width + x) * 4;
            let [blue, green, red, _] = bgra[offset..offset + 4].try_into().unwrap();
            ((29 * u16::from(blue) + 150 * u16::from(green) + 77 * u16::from(red)) >> 8) as u8
        };
        for (row, y) in (0..height).step_by(SAMPLE_STEP).enumerate() {
            for (column, x) in (0..width).step_by(SAMPLE_STEP).enumerate() {
                let value = luma(x, y);
                let left = luma(x.saturating_sub(EDGE_DISTANCE), y);
                let above = luma(x, y.saturating_sub(EDGE_DISTANCE));
                edges.push(edge(value, left, thresholds) | (edge(value, above, thresholds) << 2));
                let tile = row / TILE_SAMPLES * tile_columns + column / TILE_SAMPLES;
                // Bright glyphs already have an edge signature. Leaving them out here
                // lets the dim-text fallback subtract uniform shifts in the backdrop.
                if value < thresholds.edge_brightness {
                    tile_sums[tile].0 += u16::from(value);
                    tile_sums[tile].1 += 1;
                }
            }
        }
        let tile_luma = tile_sums
            .into_iter()
            .map(|(sum, count)| sum.checked_div(count).map_or(255, |mean| mean as u8))
            .collect();
        Self {
            columns,
            edges,
            tile_luma,
        }
    }

    fn changed(&self, previous: &Self, minimum: u8) -> bool {
        if self.columns != previous.columns || self.edges.len() != previous.edges.len() {
            return true;
        }
        if self.edges == previous.edges {
            return false;
        }
        let stride = self.columns.div_ceil(TILE_SAMPLES);
        let mut changed = vec![0u8; self.tile_luma.len()];
        for (index, (new, old)) in self.edges.iter().zip(&previous.edges).enumerate() {
            if new != old {
                let row = index / self.columns;
                let column = index % self.columns;
                let tile = row / TILE_SAMPLES * stride + column / TILE_SAMPLES;
                changed[tile] += 1;
                if changed[tile] >= minimum {
                    return true;
                }
            }
        }
        false
    }

    fn luma_changed(current: &[u8], previous: &[u8]) -> bool {
        if current.len() != previous.len() {
            return true;
        }
        let differences = current
            .iter()
            .zip(previous)
            .map(|(&new, &old)| i16::from(new) - i16::from(old));
        let mean = differences.clone().map(i64::from).sum::<i64>() / previous.len() as i64;
        differences
            .into_iter()
            .any(|diff| (diff - mean as i16).abs() >= WEAK_CONTRAST)
    }
}

fn edge(value: u8, before: u8, thresholds: Thresholds) -> u8 {
    if value.max(before) < thresholds.edge_brightness
        || value.abs_diff(before) < thresholds.edge_contrast
    {
        0
    } else if value > before {
        1
    } else {
        2
    }
}

pub(crate) struct Detector {
    thresholds: Thresholds,
    previous: Option<Features>,
    candidate: Option<Candidate>,
    version: u64,
    last_read: Option<(Duration, Vec<u8>)>,
    first_empty: Option<Duration>,
    shown: Option<Shown>,
    seq: u64,
}

struct Candidate {
    since: Duration,
    last_change: Duration,
}

struct Shown {
    revision: u32,
    normalized: String,
    anchor: Option<TextAnchor>,
}

#[derive(Clone, Copy)]
struct TextAnchor {
    x: f32,
    y: f32,
    line_height: f32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TextChange {
    Utterance { seq: u64, revision: u32 },
    Cleared { seq: u64 },
}

impl Detector {
    pub(crate) fn new(thresholds: Thresholds) -> Self {
        Self {
            thresholds,
            previous: None,
            candidate: None,
            version: 0,
            last_read: None,
            first_empty: None,
            shown: None,
            seq: 0,
        }
    }

    pub(crate) fn reset_visual(&mut self) {
        self.previous = None;
        self.candidate = None;
        self.last_read = None;
        self.first_empty = None;
        self.version = self.version.wrapping_add(1);
        if let Some(shown) = &mut self.shown {
            shown.anchor = None;
        }
    }

    /// Observes features of the latest cropped frame.
    /// Returns its luma summary so a dispatched recognition uses that frame's own baseline.
    pub(crate) fn observe(&mut self, at: Duration, features: Features) -> Vec<u8> {
        let tile_luma = features.tile_luma.clone();
        if self.previous.as_ref().is_none_or(|previous| {
            features.changed(previous, self.thresholds.changed_samples_per_tile)
        }) {
            self.previous = Some(features);
            self.version = self.version.wrapping_add(1);
            self.candidate
                .get_or_insert(Candidate {
                    since: at,
                    last_change: at,
                })
                .last_change = at;
        }
        tile_luma
    }

    pub(crate) fn interval(&self) -> Duration {
        if self.candidate.is_some() || self.first_empty.is_some() {
            self.thresholds.active_interval
        } else {
            self.thresholds.idle_interval
        }
    }

    pub(crate) fn ready(&self, at: Duration, tile_luma: &[u8]) -> bool {
        if let Some(candidate) = &self.candidate {
            return at.saturating_sub(candidate.last_change) >= self.thresholds.settle
                || at.saturating_sub(candidate.since) >= self.thresholds.max_wait;
        }
        if let Some(first) = self.first_empty {
            return at.saturating_sub(first) >= self.thresholds.empty_confirmation;
        }
        self.last_read.as_ref().is_some_and(|(last, baseline)| {
            at.saturating_sub(*last) >= self.thresholds.fallback_interval
                && Features::luma_changed(tile_luma, baseline)
        })
    }

    pub(crate) fn submitted(&mut self, at: Duration, tile_luma: Vec<u8>) -> u64 {
        self.candidate = None;
        self.last_read = Some((at, tile_luma));
        self.version
    }

    pub(crate) fn accepts(&self, version: u64) -> bool {
        version == self.version
    }

    pub(crate) fn recognized(
        &mut self,
        at: Duration,
        text: &str,
        lines: &[OcrLine],
    ) -> Option<TextChange> {
        let normalized = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .nfc()
            .collect::<String>();
        if normalized.is_empty() {
            self.shown.as_ref()?;
            let first = *self.first_empty.get_or_insert(at);
            if at.saturating_sub(first) < self.thresholds.empty_confirmation {
                return None;
            }
            self.first_empty = None;
            self.shown = None;
            return Some(TextChange::Cleared { seq: self.seq });
        }

        self.first_empty = None;
        let anchor = text_anchor(lines);
        if let Some(shown) = &mut self.shown {
            if shown.normalized == normalized {
                shown.anchor = anchor;
                return None;
            }
            if normalized.starts_with(&shown.normalized) && same_line(shown.anchor, anchor) {
                shown.revision += 1;
                shown.normalized = normalized;
                shown.anchor = anchor;
                return Some(TextChange::Utterance {
                    seq: self.seq,
                    revision: shown.revision,
                });
            }
        }
        self.seq += 1;
        self.shown = Some(Shown {
            revision: 0,
            normalized,
            anchor,
        });
        Some(TextChange::Utterance {
            seq: self.seq,
            revision: 0,
        })
    }
}

fn text_anchor(lines: &[OcrLine]) -> Option<TextAnchor> {
    lines
        .iter()
        .filter(|line| !line.text.trim().is_empty() && line.x.is_finite() && line.y.is_finite())
        .map(|line| TextAnchor {
            x: line.x,
            y: line.y,
            line_height: if line.height.is_finite() {
                line.height.max(0.0)
            } else {
                0.0
            },
        })
        .reduce(|a, b| TextAnchor {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            line_height: a.line_height.max(b.line_height),
        })
}

fn same_line(before: Option<TextAnchor>, after: Option<TextAnchor>) -> bool {
    before.zip(after).is_some_and(|(before, after)| {
        // A text block may span multiple rows. Scale by glyph height rather than its total height.
        let smaller = before.line_height.min(after.line_height);
        let tolerance = (smaller * SAME_LINE_HEIGHT_FRACTION).max(SAME_LINE_PIXELS);
        // Windows OCR 對很短的一行給的框，上緣可以比補完後的同一行高出大半個字高（實測 23 對 48、
        // 高 44 對 33）：上緣不能直接相減。改看第一列的上下範圍有沒有重疊；換到下一列就不會重疊。
        let overlap = (before.y + before.line_height).min(after.y + after.line_height) - before.y.max(after.y);
        let same_row = if smaller > 0.0 {
            overlap >= smaller * SAME_ROW_OVERLAP
        } else {
            (before.y - after.y).abs() <= SAME_LINE_PIXELS
        };
        (before.x - after.x).abs() <= tolerance && same_row
    })
}
