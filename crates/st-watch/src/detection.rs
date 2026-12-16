use crate::Thresholds;
use crate::stability::View;
use crate::track::{self, Band, Reading};
use st_ocr::OcrOutput;
use std::collections::VecDeque;
use std::time::Duration;

#[cfg(test)]
mod tests;

pub(crate) const SAMPLE_STEP: usize = 4;
pub(crate) const TILE_SAMPLES: usize = 4;
/// 同一個位置的文字一直讀不出一字不差的兩次時，過了這麼久就接受相近的兩次。
const DISPUTE_AFTER: Duration = Duration::from_millis(1500);
const DISPUTED_READINGS: usize = 6;
const EDGE_DISTANCE: usize = 3;
const WEAK_CONTRAST: i16 = 4;
const BAND_HISTORY: usize = 3;

#[derive(Default)]
struct Changes {
    inside: bool,
    gain: bool,
    outside: bool,
}

pub(crate) struct Features {
    columns: usize,
    edges: Vec<u8>,
    tile_luma: Vec<Option<u8>>,
    mostly_stable: bool,
}

impl Features {
    #[cfg(test)]
    pub(crate) fn from_bgra(width: u32, height: u32, bgra: &[u8], thresholds: Thresholds) -> Self {
        Self::sample(width, height, thresholds, false, |offset| {
            let [b, g, r, _] = bgra[offset..][..4] else {
                unreachable!()
            };
            (
                ((29 * u16::from(b) + 150 * u16::from(g) + 77 * u16::from(r)) >> 8) as u8,
                true,
            )
        })
    }

    pub(crate) fn stable(width: u32, height: u32, view: &View<'_>, thresholds: Thresholds) -> Self {
        Self::sample(width, height, thresholds, true, |offset| view.luma(offset))
    }

    fn sample(
        width: u32,
        height: u32,
        thresholds: Thresholds,
        strokes: bool,
        pixel: impl Fn(usize) -> (u8, bool),
    ) -> Self {
        let width = width as usize;
        let height = height as usize;
        let columns = width.div_ceil(SAMPLE_STEP);
        let rows = height.div_ceil(SAMPLE_STEP);
        let tile_columns = columns.div_ceil(TILE_SAMPLES);
        let tiles = tile_columns * rows.div_ceil(TILE_SAMPLES);
        let mut edges = Vec::with_capacity(columns * rows);
        let mut raw = Vec::with_capacity(columns * rows);
        let mut tile_sums = vec![(0u16, 0u16); tiles];
        let luma = |x: usize, y: usize| pixel((y * width + x) * 4);
        for (row, y) in (0..height).step_by(SAMPLE_STEP).enumerate() {
            for (column, x) in (0..width).step_by(SAMPLE_STEP).enumerate() {
                let (value, stable) = luma(x, y);
                let (left, left_stable) = luma(x.saturating_sub(EDGE_DISTANCE), y);
                let (above, above_stable) = luma(x, y.saturating_sub(EDGE_DISTANCE));
                let horizontal = edge(value, left, thresholds);
                let vertical = edge(value, above, thresholds) << 2;
                raw.push(horizontal | vertical);
                edges.push(if stable {
                    (if left_stable { horizontal } else { 0 })
                        | (if above_stable { vertical } else { 0 })
                } else {
                    0
                });
                let tile = row / TILE_SAMPLES * tile_columns + column / TILE_SAMPLES;
                // Bright glyphs already have an edge signature. Leaving them out here
                // lets the dim-text fallback subtract uniform shifts in the backdrop.
                if stable && value < thresholds.edge_brightness {
                    tile_sums[tile].0 += u16::from(value);
                    tile_sums[tile].1 += 1;
                }
            }
        }
        let tile_luma = tile_sums
            .into_iter()
            .map(|(sum, count)| (count != 0).then(|| (sum / count) as u8))
            .collect();
        let mostly_stable = if strokes {
            let raw = stroke_edges(&raw, columns);
            edges = stroke_edges(&edges, columns);
            let reference = raw.iter().filter(|&&edge| edge != 0).count();
            let stable = edges.iter().filter(|&&edge| edge != 0).count();
            stable * 4 >= reference * 3
        } else {
            true
        };
        Self {
            columns,
            edges,
            tile_luma,
            mostly_stable,
        }
    }

    fn update_edges(
        &self,
        previous: &mut Self,
        minimum: u8,
        bands: &VecDeque<Vec<Band>>,
    ) -> Changes {
        let mut changes = Changes::default();
        if self.edges == previous.edges {
            return changes;
        }
        let rows = self.edges.len() / self.columns;
        let stride = self.columns.div_ceil(TILE_SAMPLES);
        let inside: Vec<_> = (0..rows)
            .map(|row| in_band(bands, row * SAMPLE_STEP))
            .collect();
        let mut counts = vec![[0u8; 3]; self.tile_luma.len()];
        for (row, (new, old)) in self
            .edges
            .chunks_exact(self.columns)
            .zip(previous.edges.chunks_exact(self.columns))
            .enumerate()
        {
            let area = usize::from(inside[row]);
            for (column, (a, b)) in new.iter().zip(old).enumerate() {
                if a != b {
                    let tile = row / TILE_SAMPLES * stride + column / TILE_SAMPLES;
                    counts[tile][area] += 1;
                    if area == 1 && a & !b != 0 {
                        counts[tile][2] += 1;
                    }
                }
            }
        }
        changes.inside = counts.iter().any(|counts| counts[1] >= minimum);
        changes.outside = counts.iter().any(|counts| counts[0] >= minimum);
        changes.gain = counts.iter().any(|counts| counts[2] >= minimum);

        // Keep independent baselines so outside motion can't erase accumulating subtitle changes.
        for (row, (new, old)) in self
            .edges
            .chunks_exact(self.columns)
            .zip(previous.edges.chunks_exact_mut(self.columns))
            .enumerate()
        {
            if (inside[row] && changes.inside) || (!inside[row] && changes.outside) {
                old.copy_from_slice(new);
            }
        }
        changes
    }

    fn luma_changes(
        &self,
        current: &[Option<u8>],
        previous: &[Option<u8>],
        bands: &VecDeque<Vec<Band>>,
    ) -> Changes {
        let stride = self.columns.div_ceil(TILE_SAMPLES);
        let tile_height = SAMPLE_STEP * TILE_SAMPLES;
        let differences =
            current
                .iter()
                .zip(previous)
                .enumerate()
                .filter_map(|(index, (&new, &old))| {
                    let area = usize::from(in_band(
                        bands,
                        index / stride * tile_height + tile_height / 2,
                    ));
                    Some((area, i16::from(new?) - i16::from(old?)))
                });
        let mut totals = [(0i64, 0i64); 2];
        for (area, diff) in differences.clone() {
            totals[area].0 += i64::from(diff);
            totals[area].1 += 1;
        }
        let means = totals.map(|(sum, count)| sum.checked_div(count).unwrap_or(0) as i16);
        let mut changes = Changes::default();
        for (area, diff) in differences {
            if (diff - means[area]).abs() >= WEAK_CONTRAST {
                if area == 1 {
                    changes.inside = true;
                } else {
                    changes.outside = true;
                }
            }
        }
        changes
    }
}

fn in_band(bands: &VecDeque<Vec<Band>>, y: usize) -> bool {
    bands.is_empty() || bands.iter().flatten().any(|band| band.contains(y))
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

fn stroke_edges(edges: &[u8], columns: usize) -> Vec<u8> {
    let mut strokes = vec![0; edges.len()];
    for (index, &edge) in edges.iter().enumerate() {
        for (mask, shift, step, available) in [
            (3, 0, 1, columns - index % columns - 1),
            (12, 2, columns, (edges.len() - index - 1) / columns),
        ] {
            let first = edge & mask;
            if first == 0 {
                continue;
            }
            let opposite = (3 << shift) ^ first;
            if let Some(next) = (1..=available.min(3))
                .map(|delta| index + delta * step)
                .find(|&next| edges[next] & mask == opposite)
            {
                strokes[index] |= first;
                strokes[next] |= opposite;
            }
        }
    }
    strokes
}

pub(crate) struct Detector {
    thresholds: Thresholds,
    whole_region: bool,
    previous: Option<Features>,
    candidate: Option<Candidate>,
    epoch: u64,
    last_read: Option<(Duration, Vec<Option<u8>>)>,
    outside_changed: Option<Duration>,
    first_empty: Option<Duration>,
    mostly_stable: bool,
    shown: Option<Shown>,
    uncertain: Option<(Duration, Reading)>,
    /// 同一個位置連續幾次讀到、彼此沒有一字不差的文字（背景從字後面經過，每次讀錯的地方不一樣）。
    disputed: Vec<(Duration, Reading)>,
    bands: VecDeque<Vec<Band>>,
    seq: u64,
}

struct Candidate {
    since: Duration,
    gains: u8,
}

struct Shown {
    revision: u32,
    reading: Reading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadCause {
    Settled,
    MaxWait,
    Probe,
    Confirm,
}

#[derive(Clone, Copy)]
pub(crate) struct ReadStamp {
    pub(crate) cause: ReadCause,
    epoch: u64,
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
            whole_region: false,
            previous: None,
            candidate: None,
            epoch: 0,
            last_read: None,
            outside_changed: None,
            first_empty: None,
            mostly_stable: false,
            shown: None,
            uncertain: None,
            disputed: Vec::new(),
            bands: VecDeque::new(),
            seq: 0,
        }
    }

    pub(crate) fn use_whole_region(&mut self) {
        self.whole_region = true;
    }

    pub(crate) fn reset_visual(&mut self) {
        self.previous = None;
        self.candidate = None;
        self.last_read = None;
        self.outside_changed = None;
        self.first_empty = None;
        self.mostly_stable = false;
        self.bands.clear();
        self.uncertain = None;
        self.disputed.clear();
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(shown) = &mut self.shown {
            shown.reading.forget_positions();
        }
    }

    /// Observes features of the latest cropped frame.
    /// Returns its luma summary so a dispatched recognition uses that frame's own baseline.
    pub(crate) fn observe(&mut self, at: Duration, features: Features) -> Vec<Option<u8>> {
        let tile_luma = features.tile_luma.clone();
        self.mostly_stable = features.mostly_stable;
        let changes = match &mut self.previous {
            Some(previous)
                if previous.columns == features.columns
                    && previous.edges.len() == features.edges.len() =>
            {
                features.update_edges(
                    previous,
                    self.thresholds.changed_samples_per_tile,
                    &self.bands,
                )
            }
            _ => {
                let gain = features.edges.iter().any(|&edge| edge != 0);
                self.previous = Some(features);
                Changes {
                    inside: true,
                    gain,
                    outside: false,
                }
            }
        };
        if changes.outside {
            self.outside_changed = Some(at);
        }
        if changes.inside {
            let candidate = self.candidate.get_or_insert(Candidate {
                since: at,
                gains: 0,
            });
            candidate.gains = candidate.gains.saturating_add(u8::from(changes.gain));
        }
        tile_luma
    }

    pub(crate) fn ready(&self, at: Duration, tile_luma: &[Option<u8>]) -> Option<ReadCause> {
        if let Some((last, _)) = &self.last_read
            && self.uncertain.is_some()
            && at.saturating_sub(*last) >= self.thresholds.active_interval
        {
            return Some(ReadCause::Confirm);
        }
        let motion_due = self
            .last_read
            .as_ref()
            .is_none_or(|(last, _)| at.saturating_sub(*last) >= self.thresholds.motion_interval);
        if let Some(candidate) = &self.candidate {
            if self.mostly_stable
                && (candidate.gains > 0
                    || at.saturating_sub(candidate.since) >= self.thresholds.settle)
            {
                return Some(ReadCause::Settled);
            }
            return (candidate.gains > 1
                && motion_due
                && at.saturating_sub(candidate.since) >= self.thresholds.max_wait)
                .then_some(ReadCause::MaxWait);
        }
        if let Some(first) = self.first_empty {
            return (at.saturating_sub(first) >= self.thresholds.empty_confirmation)
                .then_some(ReadCause::Settled);
        }
        let (last, baseline) = self.last_read.as_ref()?;
        let weak_inside_due = at.saturating_sub(*last) >= self.thresholds.fallback_interval;
        let weak = if motion_due || weak_inside_due {
            self.previous
                .as_ref()?
                .luma_changes(tile_luma, baseline, &self.bands)
        } else {
            Changes::default()
        };
        if weak_inside_due && weak.inside && self.mostly_stable {
            return Some(ReadCause::Settled);
        }
        if motion_due && self.mostly_stable && (self.outside_changed.is_some() || weak.outside) {
            return Some(ReadCause::Probe);
        }
        None
    }

    pub(crate) fn submitted(
        &mut self,
        at: Duration,
        tile_luma: Vec<Option<u8>>,
        cause: ReadCause,
    ) -> ReadStamp {
        self.candidate = None;
        self.outside_changed = None;
        self.last_read = Some((at, tile_luma));
        ReadStamp {
            cause,
            epoch: self.epoch,
        }
    }

    pub(crate) fn accepts(&self, stamp: ReadStamp) -> bool {
        stamp.epoch == self.epoch
    }

    pub(crate) fn can_reread_visible_ink(&self, at: Duration, cause: ReadCause) -> bool {
        cause == ReadCause::Confirm
            || self
                .last_read
                .as_ref()
                .is_none_or(|(last, _)| at.saturating_sub(*last) >= self.thresholds.motion_interval)
    }

    pub(crate) fn recognized(
        &mut self,
        at: Duration,
        output: OcrOutput,
        ink_still_visible: bool,
        confirm_for: Duration,
    ) -> Option<(TextChange, OcrOutput)> {
        let output = track::filter(output, self.thresholds.min_line_confidence_percent);
        let reading = Reading::new(at, &output.text, &output.lines);
        let change = self.update_reading(at, reading, ink_still_visible, confirm_for)?;
        Some((change, output))
    }

    fn update_reading(
        &mut self,
        at: Duration,
        reading: Reading,
        ink_still_visible: bool,
        confirm_for: Duration,
    ) -> Option<TextChange> {
        if reading.is_empty() {
            self.uncertain = None;
            self.disputed.clear();
            if ink_still_visible {
                return None;
            }
            self.shown.as_ref()?;
            let first = *self.first_empty.get_or_insert(at);
            if at.saturating_sub(first) < self.thresholds.empty_confirmation {
                return None;
            }
            self.first_empty = None;
            self.shown = None;
            self.bands.clear();
            return Some(TextChange::Cleared { seq: self.seq });
        }

        self.first_empty = None;
        let bands = reading.bands();
        if let Some(shown) = &mut self.shown {
            let revision = shown.reading.extends(&reading);
            if revision || shown.reading.matches(&reading) {
                if revision {
                    let wait = if ink_still_visible
                        && shown.reading.adds_one_after_sentence_end(&reading)
                    {
                        confirm_for.max(self.thresholds.settle)
                    } else {
                        confirm_for
                    };
                    if let Some(since) = unconfirmed_since(&self.uncertain, &reading, at, wait) {
                        self.uncertain = Some((since, reading));
                        return None;
                    }
                }
                self.disputed.clear();
                shown.reading.observe_again(reading, revision);
                shown.revision += u32::from(revision);
                let change = revision.then_some(TextChange::Utterance {
                    seq: self.seq,
                    revision: shown.revision,
                });
                self.uncertain = None;
                self.remember_band(bands, false);
                return change;
            }
            if ink_still_visible {
                self.uncertain = None;
                return None;
            }
        }

        if let Some(since) = unconfirmed_since(&self.uncertain, &reading, at, confirm_for) {
            // 一字不差的確認等不到時的退路：同一個位置已經讀了至少三次、前後超過 DISPUTE_AFTER，
            // 而這一次和先前某一次只差少數幾個字，就送出這一次。帶一兩個錯字的原文還能翻，整句漏掉不行。
            if self
                .disputed
                .last()
                .is_some_and(|(_, prior)| !prior.same_place(&reading))
            {
                self.disputed.clear();
            }
            let settled = self.disputed.len() >= 2
                && at.saturating_sub(self.disputed[0].0) >= DISPUTE_AFTER
                && self
                    .disputed
                    .iter()
                    .any(|(_, prior)| prior.matches(&reading));
            if !settled {
                if self.disputed.len() == DISPUTED_READINGS {
                    self.disputed.remove(0);
                }
                self.disputed.push((at, reading.clone()));
                self.uncertain = Some((since, reading));
                return None;
            }
        }
        self.uncertain = None;
        self.disputed.clear();
        self.seq += 1;
        self.shown = Some(Shown {
            revision: 0,
            reading,
        });
        self.remember_band(bands, true);
        Some(TextChange::Utterance {
            seq: self.seq,
            revision: 0,
        })
    }

    fn remember_band(&mut self, band: Vec<Band>, new_layout: bool) {
        if self.whole_region {
            return;
        }
        if band.is_empty() {
            self.bands.clear();
            return;
        }
        if !new_layout {
            self.bands.pop_back();
        } else if self.bands.len() == BAND_HISTORY {
            self.bands.pop_front();
        }
        self.bands.push_back(band);
    }
}

fn unconfirmed_since(
    pending: &Option<(Duration, Reading)>,
    reading: &Reading,
    at: Duration,
    wait: Duration,
) -> Option<Duration> {
    let since = pending
        .as_ref()
        .filter(|(_, prior)| prior.confirms(reading))
        .map_or(at, |(since, _)| *since);
    (at.saturating_sub(since) < wait).then_some(since)
}
