use st_ocr::{OcrLine, OcrOutput};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

pub(crate) mod find;
mod punctuation;

const SAME_LINE_PIXELS: f32 = 16.0;
const SAME_LINE_HEIGHT_FRACTION: f32 = 0.5;
const SAME_ROW_OVERLAP: f32 = 0.3;

pub(crate) fn filter(mut output: OcrOutput, min_percent: u8) -> OcrOutput {
    let minimum = f32::from(min_percent) / 100.0;
    let count = output.lines.len();
    output
        .lines
        .retain(|line| line.score.is_none_or(|score| score >= minimum));
    if output.lines.len() != count {
        output.text = st_ocr::layout(&output.lines);
    }
    output
}

#[derive(Clone, Copy)]
pub(crate) struct Band {
    top: f32,
    bottom: f32,
}

impl Band {
    pub(crate) fn contains(self, y: usize) -> bool {
        (self.top..self.bottom).contains(&(y as f32))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Bounds {
    fn from_line(line: &OcrLine) -> Option<Self> {
        [line.x, line.y, line.width, line.height]
            .iter()
            .all(|v| v.is_finite())
            .then(|| Self {
                x: line.x,
                y: line.y,
                width: line.width.max(0.0),
                height: line.height.max(0.0),
            })
    }

    fn same_row(self, other: Self) -> bool {
        let smaller = self.height.min(other.height);
        // A short fragment may have a taller box than the completed line.
        let overlap = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        if smaller > 0.0 {
            overlap >= smaller * SAME_ROW_OVERLAP
        } else {
            (self.y - other.y).abs() <= SAME_LINE_PIXELS
        }
    }

    fn same_line(self, other: Self) -> bool {
        let tolerance =
            (self.height.min(other.height) * SAME_LINE_HEIGHT_FRACTION).max(SAME_LINE_PIXELS);
        (self.x - other.x).abs() <= tolerance && self.same_row(other)
    }

    fn same_center(self, other: Self) -> bool {
        let tolerance =
            (self.height.min(other.height) * SAME_LINE_HEIGHT_FRACTION).max(SAME_LINE_PIXELS);
        let shift = (self.x + self.width / 2.0) - (other.x + other.width / 2.0);
        self.same_row(other) && shift.abs() <= tolerance
    }
}

#[derive(Clone)]
struct Line {
    key: Vec<char>,
    bounds: Bounds,
    first_seen: Duration,
    last_seen: Duration,
}

impl Line {
    fn new(at: Duration, line: &OcrLine) -> Option<Self> {
        let key = key(&line.text);
        (!key.is_empty()).then_some(Self {
            key,
            bounds: Bounds::from_line(line)?,
            first_seen: at,
            last_seen: at,
        })
    }
}

#[derive(Clone)]
struct Row {
    // Keep the comparison key stable across OCR jitter, including split and merged fragments.
    key: Vec<char>,
    lines: Vec<Line>,
    anchor: Bounds,
}

impl Row {
    fn new(mut lines: Vec<Line>) -> Self {
        lines.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
        let mut anchor = lines[0].bounds;
        for line in &lines[1..] {
            anchor.y = anchor.y.min(line.bounds.y);
            anchor.height = anchor.height.max(line.bounds.height);
            anchor.width = anchor
                .width
                .max(line.bounds.x + line.bounds.width - anchor.x);
        }
        let key = lines
            .iter()
            .flat_map(|line| line.key.iter().copied())
            .collect();
        Self { key, lines, anchor }
    }
}

#[derive(Clone)]
pub(crate) struct Reading {
    key: Vec<char>,
    transcription: String,
    rows: Vec<Row>,
}

impl Reading {
    pub(crate) fn new(at: Duration, text: &str, lines: &[OcrLine]) -> Self {
        let mut lines: Vec<Line> = lines
            .iter()
            .filter_map(|line| Line::new(at, line))
            .collect();
        lines.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y));
        let mut groups: Vec<Vec<Line>> = Vec::new();
        for line in lines {
            if let Some(row) = groups
                .last_mut()
                .filter(|row| row[0].bounds.same_row(line.bounds))
            {
                row.push(line);
            } else {
                groups.push(vec![line]);
            }
        }
        Self {
            key: key(text),
            transcription: text.nfkc().filter(|c| !c.is_whitespace()).collect(),
            rows: groups.into_iter().map(Row::new).collect(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.key.is_empty()
    }

    pub(crate) fn forget_positions(&mut self) {
        self.rows.clear();
    }

    pub(crate) fn bands(&self) -> Vec<Band> {
        self.rows
            .iter()
            .flat_map(|row| &row.lines)
            .filter_map(|line| {
                let Bounds { y, height, .. } = line.bounds;
                (height > 0.0).then_some(Band {
                    top: y - height,
                    bottom: y + 2.0 * height,
                })
            })
            .collect()
    }

    pub(crate) fn matches(&self, next: &Self) -> bool {
        if self.rows.is_empty() || next.rows.is_empty() {
            return self.key == next.key;
        }
        self.rows.len() == next.rows.len()
            && self
                .rows
                .iter()
                .zip(&next.rows)
                .all(|(a, b)| a.anchor.same_line(b.anchor) && near(&a.key, &b.key))
    }

    /// The same rows in the same place, whatever they say.
    pub(crate) fn same_place(&self, next: &Self) -> bool {
        !self.rows.is_empty()
            && self.rows.len() == next.rows.len()
            && self.rows.iter().zip(&next.rows).all(|(a, b)| {
                let (a, b) = (a.anchor, b.anchor);
                let overlap = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                a.same_row(b) && overlap >= a.width.min(b.width) * 0.5
            })
    }

    pub(crate) fn confirms(&self, next: &Self) -> bool {
        self.transcription == next.transcription && self.matches(next)
    }

    pub(crate) fn adds_one_after_sentence_end(&self, next: &Self) -> bool {
        self.transcription.ends_with(['。', '.', '!', '?', '…'])
            && self.key.len() + 1 == next.key.len()
    }

    pub(crate) fn extends(&self, next: &Self) -> bool {
        if self.rows.is_empty()
            || self.rows.len() > next.rows.len()
            || self.key.len() >= next.key.len()
        {
            return false;
        }
        let last = self.rows.len() - 1;
        self.rows
            .iter()
            .zip(&next.rows)
            .enumerate()
            .all(|(i, (a, b))| {
                if i == last && a.key.len() < b.key.len() {
                    (a.anchor.same_line(b.anchor) || a.anchor.same_center(b.anchor))
                        && extends(&a.key, &b.key)
                } else {
                    a.anchor.same_line(b.anchor) && near(&a.key, &b.key)
                }
            })
            && (next.rows.len() > self.rows.len()
                || self.rows[last].key.len() < next.rows[last].key.len())
    }

    pub(crate) fn observe_again(&mut self, mut next: Self, revision: bool) {
        for (old, new) in self.rows.iter().zip(&mut next.rows) {
            for line in &mut new.lines {
                if let Some(previous) = old.lines.iter().find(|previous| {
                    previous.bounds.same_line(line.bounds)
                        && previous.last_seen <= line.last_seen
                        && (near(&previous.key, &line.key) || extends(&previous.key, &line.key))
                }) {
                    line.first_seen = previous.first_seen;
                }
            }
            if !revision {
                new.key.clone_from(&old.key);
            }
        }
        if !revision {
            next.key.clone_from(&self.key);
        }
        *self = next;
    }
}

fn key(text: &str) -> Vec<char> {
    text.nfkc()
        .filter(|c| !c.is_whitespace() && !punctuation::contains(*c))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn extends(before: &[char], after: &[char]) -> bool {
    before.len() < after.len() && near(before, &after[..before.len()])
}

fn near(a: &[char], b: &[char]) -> bool {
    let limit = match a.len().max(b.len()) {
        0..=4 => 0,
        5..=10 => 1,
        length => length / 5,
    };
    if a == b {
        return true;
    }
    if limit == 0 || a.len().abs_diff(b.len()) > limit {
        return false;
    }

    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; previous.len()];
    for (i, left) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            current[j + 1] = (previous[j] + usize::from(left != right))
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        if current.iter().all(|&distance| distance > limit) {
            return false;
        }
        std::mem::swap(&mut current, &mut previous);
    }
    previous[b.len()] <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_rows_keep_their_first_and_last_seen_times_through_a_revision() {
        let line = |text: &str, y| OcrLine {
            text: text.to_owned(),
            x: 16.0,
            y,
            width: 64.0,
            height: 20.0,
            score: None,
        };
        let first = line("現在", 0.0);
        let partial = line("我們要離開", 24.0);
        let complete = line("我們要離開這裡", 25.0);
        let at = Duration::from_millis(500);
        let mut reading = Reading::new(
            Duration::ZERO,
            "現在\n我們要離開",
            &[first.clone(), partial],
        );
        let next = Reading::new(at, "現在\n我們要離開這裡", &[complete, first]);
        assert!(reading.extends(&next));
        reading.observe_again(next, true);
        assert_eq!(reading.rows.len(), 2);
        for row in &reading.rows {
            let [line] = row.lines.as_slice() else {
                panic!("expected one line per row")
            };
            assert_eq!(line.first_seen, Duration::ZERO);
            assert_eq!(line.last_seen, at);
        }
        assert_eq!(reading.rows[1].lines[0].bounds.y, 25.0);
    }

    #[test]
    fn unicode_punctuation_drops_out_and_symbols_keep_their_meaning() {
        assert_eq!(key(" Ａ？　།—！+ "), key("a+"));
        assert_ne!(key("＋３"), key("３"));
        assert!(!near(&key("兩個字"), &key("四個字")));
        assert!(near(&key("abcdefghij"), &key("abcdefghix")));
        assert!(!near(&key("abcdefghij"), &key("abcdefghxy")));
        assert!(near(&key("abcdefghijk"), &key("abcdefghixx")));
    }
}
