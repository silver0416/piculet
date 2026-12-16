use super::{Bounds, Line, near};
use crate::stability::{InkSignature, luma_plane};
use st_ocr::{BgraImage, OcrLine, OcrOutput};
use std::{collections::VecDeque, time::Duration};

const FIXED_AFTER: Duration = Duration::from_secs(15);
const MAX_POSITIONS: usize = 512;
const HOT_BLOCKS: usize = 8;
const ABSENT_READS: u8 = 2;
const INITIAL_INK_SAMPLES: usize = 256;
pub(crate) const MIN_READ_INTERVAL: Duration = Duration::from_millis(375);
/// Everything read this soon after the first read was on screen before the watch began.
/// One read is not enough: a moving object can hide a label from it.
const WARMUP: Duration = Duration::from_secs(3);
/// Earlier frames kept to tell text that just appeared from text that was merely unreadable for a while.
const REFERENCE_EVERY: Duration = Duration::from_secs(2);
const REFERENCES: usize = 5;
/// A subtitle is normally read well within this time of appearing, so ink found in a frame this old
/// belongs to something that was already there.
const REFERENCE_MIN_AGE: Duration = Duration::from_millis(3500);
/// A selected block that has not changed for this long no longer outranks text that just appeared.
const STALE_AFTER: Duration = FIXED_AFTER;
/// A place that held text from the start, or fixed text, only counts as changed once the new text
/// has been read the same way for this long. A label over a bright moving background reads
/// differently for a moment and then comes back.
const QUIET_CHANGE_AFTER: Duration = Duration::from_millis(350);

#[derive(Default)]
pub(crate) struct Finder {
    started: Option<Duration>,
    references: VecDeque<(Duration, Vec<u8>)>,
    slots: Vec<Slot>,
    hot: VecDeque<Bounds>,
    selected: Option<Bounds>,
}

struct Slot {
    line: Line,
    initial: bool,
    initial_ink: Option<InkSignature>,
    changed: bool,
    fixed: bool,
    numeric: bool,
    misses: u8,
    /// A different reading of a quiet place, waiting to be seen again: when, and what it said.
    pending: Option<(Duration, Vec<char>)>,
}

impl Slot {
    fn observe(&mut self, line: Line) {
        let same = near(&self.line.key, &line.key);
        self.changed |= !same;
        self.fixed &= same;
        self.numeric = pure_number(&line.key) || (self.numeric && mostly_numeric(&line.key));
        if self.misses >= ABSENT_READS {
            self.initial = false;
            self.initial_ink = None;
            self.line = line;
        } else if same {
            self.line.bounds = line.bounds;
            self.line.last_seen = line.last_seen;
        } else {
            self.initial = false;
            self.initial_ink = None;
            self.line = line;
        }
        self.misses = 0;
        self.fixed |= !self.changed
            && self.line.last_seen.saturating_sub(self.line.first_seen) >= FIXED_AFTER;
    }

    fn eligible(&self) -> bool {
        !self.initial && !self.fixed && !self.numeric && self.line.key.len() > 1
    }
}

impl Finder {
    pub(crate) fn select(
        &mut self,
        at: Duration,
        original: &BgraImage,
        mut output: OcrOutput,
    ) -> OcrOutput {
        let started = *self.started.get_or_insert(at);
        let warming_up = at.saturating_sub(started) < WARMUP;
        let mut seen = vec![false; self.slots.len()];
        let original_ink: Vec<_> = self
            .slots
            .iter()
            .map(|slot| {
                slot.initial_ink
                    .as_ref()
                    .is_some_and(|ink| ink.appears_in(original))
            })
            .collect();
        let mut candidates = Vec::new();
        for line in output.lines.drain(..) {
            let Some(observation) = Line::new(at, &line) else {
                continue;
            };
            let mut initial = false;
            {
                for ((slot, &present), seen) in
                    self.slots.iter_mut().zip(&original_ink).zip(&mut seen)
                {
                    if !slot.initial {
                        continue;
                    }
                    let same_text = near(&slot.line.key, &observation.key)
                        || contains_fragment(&slot.line.key, &observation.key)
                        || shares_half(&slot.line.key, &observation.key);
                    let nearby = center_distance(slot.line.bounds, observation.bounds)
                        <= 2.5 * slot.line.bounds.height.max(observation.bounds.height);
                    if (present || slot.misses < ABSENT_READS)
                        && ((same_text && nearby)
                            || (present && same_position(slot.line.bounds, observation.bounds)))
                    {
                        *seen = true;
                        slot.misses = 0;
                        slot.pending = None;
                        slot.line.last_seen = at;
                        initial = true;
                    }
                }
            }
            if initial {
                continue;
            }
            let index = self
                .slots
                .iter()
                .enumerate()
                .filter(|(i, slot)| {
                    !seen[*i] && same_position(slot.line.bounds, observation.bounds)
                })
                .min_by(|(_, a), (_, b)| {
                    (b.line.key == observation.key)
                        .cmp(&(a.line.key == observation.key))
                        .then_with(|| {
                            center_distance(a.line.bounds, observation.bounds)
                                .total_cmp(&center_distance(b.line.bounds, observation.bounds))
                        })
                })
                .map(|(index, _)| index);
            // Ink that an earlier frame already shows was there before: a label that a moving
            // object hid from the first reads, or one whose text was misread while partly covered.
            // The block being shown is exempt, or a re-split reading of it would look like its end.
            let shown = self
                .selected
                .is_some_and(|selected| intersects(selected, observation.bounds));
            let ink = InkSignature::with_budget(
                original,
                std::slice::from_ref(&line),
                INITIAL_INK_SAMPLES,
            );
            let was_there = !shown
                && self.references.iter().any(|(taken, plane)| {
                    at.saturating_sub(*taken) >= REFERENCE_MIN_AGE && ink.appears_in_luma(plane)
                });
            if was_there {
                // Whatever this place was taken for, it now holds text that has been on screen
                // for a while without being the subtitle: keep it quiet from here on.
                let ink = Some(ink);
                if let Some(index) = index {
                    seen[index] = true;
                    let slot = &mut self.slots[index];
                    slot.misses = 0;
                    slot.pending = None;
                    if !slot.initial && !slot.fixed {
                        slot.initial = true;
                        slot.initial_ink = ink;
                        slot.line = observation;
                    } else {
                        slot.line.last_seen = at;
                    }
                } else {
                    seen.push(true);
                    self.slots.push(Slot {
                        numeric: pure_number(&observation.key),
                        line: observation,
                        initial: true,
                        initial_ink: ink,
                        changed: false,
                        fixed: false,
                        misses: 0,
                        pending: None,
                    });
                }
                continue;
            }
            let slot = if let Some(index) = index {
                seen[index] = true;
                let slot = &mut self.slots[index];
                let quiet = slot.initial || slot.fixed;
                if quiet && !near(&slot.line.key, &observation.key) {
                    // Not yet a change of content. Ink from an earlier frame, or half of the old
                    // text, means the same label read badly. Anything else has to be read the same
                    // way again later: a misreading differs from one read to the next.
                    let same_label = shares_half(&slot.line.key, &observation.key);
                    let repeated = slot
                        .pending
                        .as_ref()
                        .is_some_and(|(_, key)| near(key, &observation.key));
                    let settled = !same_label
                        && repeated
                        && slot.pending.as_ref().is_some_and(|(since, _)| {
                            at.saturating_sub(*since) >= QUIET_CHANGE_AFTER
                        });
                    if !settled {
                        if !same_label && !repeated {
                            slot.pending = Some((at, observation.key.clone()));
                        }
                        slot.misses = 0;
                        slot.line.last_seen = at;
                        continue;
                    }
                }
                slot.pending = None;
                slot.observe(observation);
                slot
            } else {
                seen.push(true);
                self.slots.push(Slot {
                    numeric: pure_number(&observation.key),
                    line: observation,
                    initial: warming_up,
                    initial_ink: warming_up.then_some(ink),
                    changed: false,
                    fixed: false,
                    misses: 0,
                    pending: None,
                });
                self.slots.last_mut().unwrap()
            };
            if slot.eligible() {
                candidates.push((
                    line,
                    slot.line.bounds,
                    slot.line.key.len(),
                    slot.line.first_seen,
                ));
            }
        }
        if self
            .references
            .back()
            .is_none_or(|(taken, _)| at.saturating_sub(*taken) >= REFERENCE_EVERY)
        {
            if self.references.len() == REFERENCES {
                self.references.pop_front();
            }
            self.references.push_back((at, luma_plane(original)));
        }
        for (index, (slot, seen)) in self.slots.iter_mut().zip(seen).enumerate() {
            if !seen && !original_ink.get(index).copied().unwrap_or(false) {
                slot.misses = slot.misses.saturating_add(1);
            }
        }
        if self.slots.len() > MAX_POSITIONS {
            self.slots.sort_by_key(|slot| {
                (
                    slot.misses < ABSENT_READS,
                    slot.changed,
                    slot.line.last_seen,
                )
            });
            self.slots.drain(..self.slots.len() - MAX_POSITIONS);
        }

        let mut blocks = Vec::<Block>::new();
        candidates
            .sort_by(|(_, a, _, _), (_, b, _, _)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        for (line, bounds, chars, since) in candidates {
            let mut block = Block {
                bounds,
                parts: vec![bounds],
                chars,
                since,
                lines: vec![line],
            };
            // A line can connect two groups that were previously disjoint.
            let mut index = 0;
            while index < blocks.len() {
                if blocks[index]
                    .parts
                    .iter()
                    .any(|&part| adjacent(part, bounds))
                {
                    block.merge(blocks.swap_remove(index));
                } else {
                    index += 1;
                }
            }
            blocks.push(block);
        }
        let center = original.width as f32 / 2.0;
        if let Some(block) = blocks.into_iter().max_by(|a, b| {
            self.priority(at, a)
                .cmp(&self.priority(at, b))
                .then(a.chars.cmp(&b.chars))
                .then_with(|| {
                    (b.bounds.center() - center)
                        .abs()
                        .total_cmp(&(a.bounds.center() - center).abs())
                })
        }) {
            output.lines = block.lines;
        }
        output.text = st_ocr::layout(&output.lines);
        output
    }

    pub(crate) fn same_selected_position(&self, lines: &[OcrLine]) -> bool {
        block_bounds(lines).is_none_or(|bounds| {
            self.selected
                .is_none_or(|selected| intersects(selected, bounds))
        })
    }

    pub(crate) fn sent(&mut self, lines: &[OcrLine], revision: u32) {
        let Some(bounds) = block_bounds(lines) else {
            return;
        };
        self.selected = Some(bounds);
        if revision > 0 {
            self.hot.pop_back();
        } else if self.hot.len() == HOT_BLOCKS {
            self.hot.pop_front();
        }
        self.hot.push_back(bounds);
    }

    pub(crate) fn cleared(&mut self) {
        self.selected = None;
    }

    /// The block being shown keeps its place while it is recent. Once it has sat unchanged for a long
    /// time, text that just appeared goes first: a mistaken pick must not hide every later subtitle.
    fn priority(&self, at: Duration, block: &Block) -> u8 {
        let selected = self
            .selected
            .is_some_and(|selected| intersects(selected, block.bounds));
        let hot = self.hot.iter().any(|&hot| intersects(hot, block.bounds));
        let recent = at.saturating_sub(block.since) < STALE_AFTER;
        match (selected, recent, hot) {
            (true, true, _) => 5,
            (false, true, true) => 4,
            (false, true, false) => 3,
            (true, false, _) => 2,
            (false, false, true) => 1,
            (false, false, false) => 0,
        }
    }
}

struct Block {
    bounds: Bounds,
    parts: Vec<Bounds>,
    chars: usize,
    /// When its newest line appeared or last changed.
    since: Duration,
    lines: Vec<OcrLine>,
}

impl Block {
    fn merge(&mut self, other: Self) {
        self.bounds = self.bounds.union(other.bounds);
        self.parts.extend(other.parts);
        self.chars += other.chars;
        self.since = self.since.max(other.since);
        self.lines.extend(other.lines);
    }
}

fn block_bounds(lines: &[OcrLine]) -> Option<Bounds> {
    lines
        .iter()
        .filter_map(Bounds::from_line)
        .reduce(Bounds::union)
}

impl Bounds {
    fn center(self) -> f32 {
        self.x + self.width / 2.0
    }

    fn right(self) -> f32 {
        self.x + self.width
    }

    fn bottom(self) -> f32 {
        self.y + self.height
    }

    fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }
}

fn center_distance(a: Bounds, b: Bounds) -> f32 {
    (a.center() - b.center()).abs() + (a.y - b.y).abs()
}

fn intersects(a: Bounds, b: Bounds) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn same_position(a: Bounds, b: Bounds) -> bool {
    let overlap = a.right().min(b.right()) - a.x.max(b.x);
    a.height.min(b.height) >= a.height.max(b.height) * 0.6
        && (a.same_line(b)
            || a.same_center(b)
            || (a.same_row(b) && overlap >= a.width.min(b.width) * 0.6))
}

fn contains_fragment(a: &[char], b: &[char]) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    short.len() >= 2 && long.windows(short.len()).any(|segment| segment == short)
}

/// A run of characters at least half as long as the shorter text appears in both.
fn shares_half(a: &[char], b: &[char]) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let need = short.len().div_ceil(2).max(2);
    short.len() >= need
        && short
            .windows(need)
            .any(|run| long.windows(need).any(|other| other == run))
}

fn adjacent(a: Bounds, b: Bounds) -> bool {
    let height = a.height.min(b.height);
    if height < 0.65 * a.height.max(b.height) {
        return false;
    }
    let dx = a.x.max(b.x) - a.right().min(b.right());
    let dy = a.y.max(b.y) - a.bottom().min(b.bottom());
    if a.same_row(b) {
        dx <= height * 0.75
    } else {
        dy <= height * 0.75 && -dx >= a.width.min(b.width) * 0.25
    }
}

fn pure_number(key: &[char]) -> bool {
    let number = key.strip_prefix(&['l', 'v']).unwrap_or(key);
    number.iter().any(|c| c.is_numeric())
        && number
            .iter()
            .all(|c| c.is_numeric() || matches!(c, '+' | '-' | '−' | '%' | '÷' | '×'))
}

fn mostly_numeric(key: &[char]) -> bool {
    let digits = key.iter().filter(|c| c.is_numeric()).count();
    digits >= 2 && key.len() - digits <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, width: f32) -> OcrLine {
        OcrLine {
            text: text.into(),
            x,
            y,
            width,
            height: 30.0,
            score: None,
        }
    }

    fn read(finder: &mut Finder, time: u64, lines: &[OcrLine]) -> OcrOutput {
        let image = BgraImage {
            width: 1280,
            height: 720,
            data: vec![0; 1280 * 720 * 4],
        };
        finder.select(
            Duration::from_millis(time),
            &image,
            OcrOutput {
                lines: lines.to_vec(),
                text: "原始 OCR 排版".into(),
                language: None,
                elapsed: Duration::ZERO,
            },
        )
    }

    #[test]
    fn startup_lines_and_numeric_labels_are_skipped_and_old_positions_can_reappear() {
        let mut finder = Finder::default();
        let hud = line("HP 120/120", 20.0, 30.0, 100.0);
        let first = line("開場的字幕", 540.0, 600.0, 200.0);
        let timer = line("03:45", 620.0, 20.0, 40.0);
        assert!(
            read(&mut finder, 0, &[hud.clone(), first.clone(), timer])
                .lines
                .is_empty()
        );
        for at in [375, 750] {
            assert!(
                read(
                    &mut finder,
                    at,
                    &[
                        hud.clone(),
                        line("03:4莠", 620.0, 20.0, 40.0),
                        line("Lv.50", 40.0, 80.0, 60.0),
                        line("120/120", 120.0, 80.0, 100.0),
                        line("９９．５％", 220.0, 80.0, 100.0),
                        line("あ", 220.0, 180.0, 22.0),
                    ]
                )
                .lines
                .is_empty()
            );
        }
        let chosen = read(&mut finder, 1125, &[hud, first.clone()]);
        assert_eq!(chosen.text, first.text);
        assert_eq!(chosen.lines, vec![first]);
    }

    /// A frame with bright "text" strokes inside each given box, on a dark ground.
    fn frame(boxes: &[&OcrLine]) -> BgraImage {
        let (width, height) = (1280usize, 720usize);
        let mut data = vec![20u8; width * height * 4];
        for line in boxes {
            let (x0, y0) = (line.x as usize, line.y as usize);
            for y in y0..y0 + line.height as usize {
                for x in x0..x0 + line.width as usize {
                    // Vertical strokes four pixels wide, eight apart, unique to the box position.
                    if (x + x0 + y0) % 8 < 4 {
                        data[(y * width + x) * 4..][..3].copy_from_slice(&[240, 240, 240]);
                    }
                }
            }
        }
        BgraImage {
            width: width as u32,
            height: height as u32,
            data,
        }
    }

    fn read_frame(
        finder: &mut Finder,
        time: u64,
        drawn: &[&OcrLine],
        lines: &[OcrLine],
    ) -> OcrOutput {
        finder.select(
            Duration::from_millis(time),
            &frame(drawn),
            OcrOutput {
                lines: lines.to_vec(),
                text: String::new(),
                language: None,
                elapsed: Duration::ZERO,
            },
        )
    }

    #[test]
    fn a_label_hidden_from_the_first_reads_is_not_taken_for_a_new_subtitle() {
        let mut finder = Finder::default();
        let label = line("目標：村長を探す", 900.0, 30.0, 300.0);
        let subtitle = line("今日はいい天気ですね", 440.0, 600.0, 400.0);
        // The label is on screen from the start, but something covers it whenever it is read.
        for at in [0, 2_000, 4_000] {
            assert!(read_frame(&mut finder, at, &[&label], &[]).lines.is_empty());
        }
        // Long after the warm-up it is finally read: its ink is in the earlier frames.
        assert!(
            read_frame(&mut finder, 8_000, &[&label], std::slice::from_ref(&label))
                .lines
                .is_empty()
        );
        // A subtitle that really is new is in none of them.
        let out = read_frame(
            &mut finder,
            8_500,
            &[&label, &subtitle],
            &[label.clone(), subtitle.clone()],
        );
        assert_eq!(out.lines, vec![subtitle]);
    }

    #[test]
    fn a_misread_label_does_not_count_as_changed() {
        let mut finder = Finder::default();
        let label = line("HP 120/120", 30.0, 30.0, 160.0);
        assert!(
            read_frame(&mut finder, 0, &[&label], std::slice::from_ref(&label))
                .lines
                .is_empty()
        );
        // Half covered: the strokes are gone from the frame and the text comes out wrong.
        let garbled = line("HP 1Z0ノ", 30.0, 30.0, 150.0);
        for at in [4_000, 4_400] {
            assert!(
                read_frame(&mut finder, at, &[], std::slice::from_ref(&garbled))
                    .lines
                    .is_empty()
            );
        }
        assert!(
            read_frame(&mut finder, 5_000, &[&label], std::slice::from_ref(&label))
                .lines
                .is_empty()
        );
        // Over something bright and still nothing moves, and the reading differs each time.
        for (at, text) in [(6_000, "旧調べ"), (6_400, "調べるノ"), (7_500, "HP I20")] {
            let odd = line(text, 30.0, 30.0, 150.0);
            assert!(
                read_frame(&mut finder, at, &[], std::slice::from_ref(&odd))
                    .lines
                    .is_empty()
            );
        }
    }

    #[test]
    fn text_that_just_appeared_outranks_a_block_shown_unchanged_for_a_long_time() {
        let mut finder = Finder::default();
        read(&mut finder, 0, &[]);
        let stuck = line("間違って選ばれた表示", 30.0, 30.0, 300.0);
        let out = read(&mut finder, 4_000, std::slice::from_ref(&stuck));
        assert_eq!(out.lines, vec![stuck.clone()]);
        finder.sent(&out.lines, 0);
        // While recent it keeps its place against a longer line elsewhere.
        let other = line("これは別の場所に出た長い通知です", 700.0, 300.0, 500.0);
        assert_eq!(
            read(&mut finder, 5_000, &[stuck.clone(), other]).lines,
            vec![stuck.clone()]
        );
        // Much later a subtitle appears: it must not be hidden behind the old pick,
        // on the read that first sees it or on the reads that confirm it.
        let subtitle = line("やっと字幕が出た", 440.0, 600.0, 400.0);
        for at in [30_000, 30_400, 31_000] {
            let out = read(&mut finder, at, &[stuck.clone(), subtitle.clone()]);
            assert_eq!(out.lines, vec![subtitle.clone()]);
        }
    }

    #[test]
    fn rollover_never_marks_a_changed_position_fixed() {
        let mut finder = Finder::default();
        let first = line("原本的介面", 20.0, 30.0, 100.0);
        let long = line("這句對話會停很久", 20.0, 30.0, 160.0);
        let next = line("輪到下一句了", 25.0, 30.0, 146.0);
        assert!(
            read(&mut finder, 0, std::slice::from_ref(&first))
                .lines
                .is_empty()
        );
        // A place that held text from the start changes only once the new text has stayed.
        assert!(
            read(&mut finder, 1000, std::slice::from_ref(&long))
                .lines
                .is_empty()
        );
        assert_eq!(
            read(&mut finder, 2000, std::slice::from_ref(&long)).text,
            long.text
        );
        assert_eq!(
            read(&mut finder, 41_000, std::slice::from_ref(&long)).text,
            long.text
        );
        assert_eq!(
            read(&mut finder, 41_375, std::slice::from_ref(&next)).text,
            next.text
        );
        assert!(finder.slots[0].changed);
        assert!(!finder.slots[0].fixed);
    }

    #[test]
    fn an_unchanged_location_stays_fixed_until_its_text_changes() {
        let mut finder = Finder::default();
        let info = line("顯示說明", 20.0, 30.0, 100.0);
        read(&mut finder, 0, &[]);
        assert_eq!(
            read(&mut finder, 3_500, std::slice::from_ref(&info)).text,
            info.text
        );
        assert!(
            read(&mut finder, 18_500, std::slice::from_ref(&info))
                .lines
                .is_empty()
        );
        read(&mut finder, 19_000, &[]);
        read(&mut finder, 19_500, &[]);
        assert!(read(&mut finder, 20_000, &[info]).lines.is_empty());
        let dialogue = line("真正換了的對話", 20.0, 30.0, 140.0);
        assert!(
            read(&mut finder, 20_500, std::slice::from_ref(&dialogue))
                .lines
                .is_empty()
        );
        assert_eq!(
            read(&mut finder, 21_500, std::slice::from_ref(&dialogue)).text,
            dialogue.text
        );
    }

    #[test]
    fn hot_position_keeps_adjacent_rows_and_wins_against_a_long_notification() {
        let mut finder = Finder::default();
        let first = line("短い台詞", 520.0, 550.0, 200.0);
        let rest = line("次の行", 530.0, 587.0, 120.0);
        let notification = line("薬草と貴重な道具を手に入れた", 900.0, 330.0, 300.0);
        read(&mut finder, 0, &[]);
        let centered = read(
            &mut finder,
            3_375,
            &[line("同じ文字", 20.0, 100.0, 100.0), first.clone()],
        );
        assert_eq!(centered.lines, vec![first.clone()]);
        finder.sent(&centered.lines, 0);
        let result = read(
            &mut finder,
            3_750,
            &[notification, rest.clone(), first.clone()],
        );
        assert_eq!(result.lines.len(), 2);
        assert_eq!(result.text, st_ocr::layout(&[first, rest]));
    }
}
