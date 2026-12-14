use crate::geometry::{Bitmap, Bounds, distance};
use crate::numbered::fold_whitespace;
use crate::style::{Style, is_large, legible, measure};
use crate::{Align, Block, Options};
use st_ocr::OcrLine;

struct Row {
    text: String,
    source: Bounds,
    style: Style,
}

impl Row {
    fn from_line(line: &OcrLine, image: Bitmap<'_>, min_score: f32) -> Option<Self> {
        if line
            .score
            .is_some_and(|score| !score.is_finite() || score < min_score)
            || !line
                .text
                .chars()
                .any(|c| c.is_alphabetic() && !c.is_numeric())
        {
            return None;
        }
        let source = Bounds::from_line(line, image)?;
        Some(Self {
            text: fold_whitespace(&line.text),
            source,
            style: measure(image, source),
        })
    }

    fn joins_fragment(&self, next: &Self) -> bool {
        let a = self.style.ink;
        let b = next.style.ink;
        let overlap = a.bottom.min(b.bottom).saturating_sub(a.y.max(b.y)) as f32;
        let size = self.style.font_px.max(next.style.font_px);
        b.x as f32 - a.right as f32 <= size * 0.65
            && overlap >= self.style.font_px.min(next.style.font_px) * 0.55
            && compatible(&self.style, &next.style)
    }

    fn stitch(&mut self, fragment: Self) {
        let overlap = self.source.right.saturating_sub(fragment.source.x);
        let suffix = if overlap != 0 {
            trim_repeated_prefix(&self.text, &fragment.text)
        } else {
            &fragment.text
        };
        append(&mut self.text, suffix);
        self.source = self.source.union(fragment.source);
        self.style.ink = self.style.ink.union(fragment.style.ink);
        self.style.font_px = self.style.font_px.max(fragment.style.font_px);
        self.style.bold |= fragment.style.bold;
    }

    fn joins_paragraph(&self, next: &Self, first: &Self) -> bool {
        let previous = self.style.ink;
        let next_ink = next.style.ink;
        let alignment = first.style.ink;
        let font_px = self.style.font_px.max(next.style.font_px);
        let gap = next_ink.y as f32 - previous.bottom as f32;
        let tolerance = (font_px * 0.35).max(2.0);
        let same_left = alignment.x.abs_diff(next_ink.x) as f32 <= tolerance
            && previous.x.abs_diff(next_ink.x) as f32 <= tolerance;
        let same_center = (alignment.center_x() - next_ink.center_x()).abs() <= tolerance
            && (previous.center_x() - next_ink.center_x()).abs() <= tolerance;
        (-font_px * 0.2..=font_px * 0.95).contains(&gap)
            && (same_left || same_center)
            && is_prose(&self.text)
            && is_prose(&next.text)
            && compatible(&self.style, &next.style)
            && compatible(&first.style, &next.style)
    }
}

pub(crate) fn analyze(image: Bitmap<'_>, lines: &[OcrLine], options: &Options) -> Vec<Block> {
    let mut fragments: Vec<_> = lines
        .iter()
        .filter_map(|line| Row::from_line(line, image, options.min_score))
        .collect();
    fragments.sort_by_key(|row| (row.source.x, row.source.y));

    let mut rows: Vec<Row> = Vec::new();
    for fragment in fragments {
        let matching = rows.iter_mut().rfind(|row| row.joins_fragment(&fragment));
        match matching {
            Some(row) => row.stitch(fragment),
            None => rows.push(fragment),
        }
    }

    let mut paragraphs: Vec<Vec<Row>> = Vec::new();
    for row in reading_order(rows) {
        if let Some(group) = paragraphs.last_mut()
            && group.last().unwrap().joins_paragraph(&row, &group[0])
        {
            group.push(row);
        } else {
            paragraphs.push(vec![row]);
        }
    }
    paragraphs
        .into_iter()
        .map(|rows| block(image, rows))
        .collect()
}

fn reading_order(mut rows: Vec<Row>) -> impl Iterator<Item = Row> {
    // The OCR layout returns a string. Use unique labels to recover its geometric
    // order even when two rows contain identical text.
    rows.sort_by_key(|row| (row.source.y, row.source.x));
    let labels: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| OcrLine {
            text: index.to_string(),
            x: row.source.x as f32,
            y: row.source.y as f32,
            width: row.source.width() as f32,
            height: row.source.height() as f32,
            score: None,
        })
        .collect();
    let ordered = st_ocr::layout(&labels);
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    let mut result = Vec::with_capacity(rows.len());
    // A truncated final label can name a different row. Leave it to the fallback ordering.
    let ordered = if ordered.chars().count() == st_ocr::MAX_TEXT_CHARS {
        ordered
            .rsplit_once(char::is_whitespace)
            .map_or("", |(complete, _)| complete)
    } else {
        &ordered
    };
    for index in ordered
        .split_whitespace()
        .filter_map(|part| part.parse::<usize>().ok())
    {
        if let Some(row) = rows.get_mut(index).and_then(Option::take) {
            result.push(row);
        }
    }
    result.extend(rows.into_iter().flatten());
    result.into_iter()
}

fn compatible(a: &Style, b: &Style) -> bool {
    let largest = a.font_px.max(b.font_px);
    (a.font_px - b.font_px).abs() <= largest * 0.23
        && distance(a.background, b.background) <= 45
        && distance(a.ink_color, b.ink_color) <= 60
}

fn block(image: Bitmap<'_>, rows: Vec<Row>) -> Block {
    let first = &rows[0].style;
    let font_px = rows.iter().map(|row| row.style.font_px).sum::<f32>() / rows.len() as f32;
    let ink = rows
        .iter()
        .map(|row| row.style.ink)
        .reduce(Bounds::union)
        .unwrap();
    let align = alignment(image, &rows, ink, font_px);
    let bold = rows.iter().filter(|row| row.style.bold).count() * 2 > rows.len();
    let background = first.background;
    let foreground = legible(background, first.ink_color, is_large(font_px, bold));
    let lines = rows.len() as u32;
    let mut text = String::new();
    for row in rows {
        append(&mut text, &row.text);
    }
    let padding = ((font_px * 0.09).round() as usize).clamp(1, 4);
    let rect = ink.expand(padding, image);
    Block {
        x: rect.x as f32,
        y: rect.y as f32,
        width: rect.width() as f32,
        height: rect.height() as f32,
        text,
        background,
        foreground,
        font_px,
        bold,
        align,
        lines,
    }
}

fn alignment(image: Bitmap<'_>, rows: &[Row], ink: Bounds, font_px: f32) -> Align {
    if rows.len() > 1 {
        let first = rows[0].style.ink;
        let mut spread = [0.0f32; 3];
        for row in &rows[1..] {
            let bounds = row.style.ink;
            spread[0] = spread[0].max(first.x.abs_diff(bounds.x) as f32);
            spread[1] = spread[1].max((first.center_x() - bounds.center_x()).abs());
            spread[2] = spread[2].max(first.right.abs_diff(bounds.right) as f32);
        }
        let (index, tightest) = spread
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap();
        if spread
            .iter()
            .filter(|&&value| (value - tightest).abs() <= 1.0)
            .count()
            == 1
        {
            return [Align::Start, Align::Center, Align::End][index];
        }
    }

    let left = margin(image, ink, false);
    let right = margin(image, ink, true);
    if left.min(right) as f32 >= font_px * 0.5
        && left.abs_diff(right) as f32 <= (font_px * 0.25).max(3.0)
    {
        Align::Center
    } else if right as f32 <= font_px && left as f32 >= font_px * 2.0 {
        Align::End
    } else {
        Align::Start
    }
}

fn margin(image: Bitmap<'_>, ink: Bounds, right: bool) -> usize {
    let rows = [1, 2, 3].map(|quarter| ink.y + ink.height() * quarter / 4);
    let edge = |a: usize, b: usize| {
        rows.into_iter()
            .filter(|&y| distance(image.rgb(a, y), image.rgb(b, y)) >= 48)
            .count()
            >= 2
    };
    if right {
        (ink.right..image.width.saturating_sub(1))
            .find(|&x| edge(x, x + 1))
            .map_or(image.width - ink.right, |x| x + 1 - ink.right)
    } else {
        (1..ink.x)
            .rev()
            .find(|&x| edge(x, x - 1))
            .map_or(ink.x, |x| ink.x - x)
    }
}

fn trim_repeated_prefix<'a>(previous: &str, next: &'a str) -> &'a str {
    for (start, _) in previous.char_indices() {
        let ending = &previous[start..];
        let Some(remaining) = next.strip_prefix(ending) else {
            continue;
        };
        let first = ending.chars().next().unwrap();
        let last = ending.chars().next_back().unwrap();
        let left_boundary = previous[..start]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric() || is_cjk(before) || is_cjk(first));
        let right_boundary = remaining
            .chars()
            .next()
            .is_none_or(|after| !after.is_alphanumeric() || is_cjk(last) || is_cjk(after));
        if left_boundary && right_boundary {
            return remaining.trim_start();
        }
    }
    next
}

fn append(text: &mut String, next: &str) {
    if next.is_empty() {
        return;
    }
    if let (Some(last), Some(first)) = (text.chars().next_back(), next.chars().next())
        && !(is_cjk(last) && is_cjk(first) || ".,!?;:)]}、。！？：；》」』）".contains(first))
    {
        text.push(' ');
    }
    text.push_str(next);
}

fn is_prose(text: &str) -> bool {
    text.chars()
        .filter(|&c| is_cjk(c) && c.is_alphabetic())
        .take(8)
        .count()
        >= 8
        || text.split_whitespace().take(5).count() >= 5
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{2fff}' | '\u{3000}'..='\u{30ff}'
        | '\u{3100}'..='\u{318f}' | '\u{31a0}'..='\u{31bf}' | '\u{31f0}'..='\u{31ff}'
        | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{ff61}'..='\u{ff9f}'
        | '\u{20000}'..='\u{323af}'
    )
}
