use crate::{MAX_TEXT_CHARS, OcrLine};

pub(crate) fn layout(lines: &[OcrLine]) -> String {
    let mut lines: Vec<_> = lines
        .iter()
        .filter(|line| {
            !line.text.trim().is_empty()
                && [line.x, line.y, right(line), bottom(line)]
                    .into_iter()
                    .all(f32::is_finite)
                && line.width > 0.0
                && line.height > 0.0
        })
        .collect();
    let mut pending = vec![lines.as_mut_slice()];
    let mut text = String::new();
    while let Some(block) = pending.pop() {
        if block.is_empty() {
            continue;
        }
        let mut heights: Vec<_> = block.iter().map(|line| line.height).collect();
        let middle = heights.len() / 2;
        let height = *heights.select_nth_unstable_by(middle, f32::total_cmp).1;

        // Prefer a gutter that separates overlapping columns, even if their rows are widely spaced.
        if let Some(cut) = column_cut(block, height) {
            let (left, right) = block.split_at_mut(cut);
            if top(left) <= top(right) + height * 0.5 {
                pending.extend([right, left]);
            } else {
                pending.extend([left, right]);
            }
            continue;
        }

        block.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)));
        if let Some(cut) = horizontal_cut(block, height) {
            let (upper, lower) = block.split_at_mut(cut);
            pending.extend([lower, upper]);
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        write_block(block, &mut text);
    }
    if let Some((end, _)) = text.char_indices().nth(MAX_TEXT_CHARS) {
        text.truncate(end);
    }
    text
}

fn right(line: &OcrLine) -> f32 {
    line.x + line.width
}

fn bottom(line: &OcrLine) -> f32 {
    line.y + line.height
}

fn top(lines: &[&OcrLine]) -> f32 {
    lines
        .iter()
        .map(|line| line.y)
        .fold(f32::INFINITY, f32::min)
}

fn column_cut(lines: &mut [&OcrLine], height: f32) -> Option<usize> {
    lines.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut max_right = f32::NEG_INFINITY;
    let mut widest = height * 1.5;
    let mut cut = None;
    for (i, pair) in lines.windows(2).enumerate() {
        max_right = max_right.max(right(pair[0]));
        let gap = pair[1].x - max_right;
        if gap <= widest {
            continue;
        }
        let index = i + 1;
        let (left, right) = lines.split_at(index);
        let overlap = left
            .iter()
            .map(|line| bottom(line))
            .fold(f32::NEG_INFINITY, f32::max)
            .min(
                right
                    .iter()
                    .map(|line| bottom(line))
                    .fold(f32::NEG_INFINITY, f32::max),
            )
            - top(left).max(top(right));
        if overlap >= height * 0.4 {
            widest = gap;
            cut = Some(index);
        }
    }
    cut
}

fn horizontal_cut(lines: &[&OcrLine], height: f32) -> Option<usize> {
    let mut farthest = f32::NEG_INFINITY;
    let mut widest = height * 1.25;
    let mut cut = None;
    for (i, pair) in lines.windows(2).enumerate() {
        farthest = farthest.max(bottom(pair[0]));
        let gap = pair[1].y - farthest;
        if gap >= widest {
            widest = gap;
            cut = Some(i + 1);
        }
    }
    if cut.is_none()
        && lines.len() >= 3
        && lines[1].y - bottom(lines[0]) >= height * 0.3
        && column_cut(&mut lines[1..].to_vec(), height).is_some()
    {
        // A spanning heading can hide a gutter that runs down the body.
        return Some(1);
    }
    cut
}

fn write_block(mut lines: &mut [&OcrLine], out: &mut String) {
    let mut rows = 0;
    while !lines.is_empty() {
        let first = lines[0];
        let count = lines
            .iter()
            .take_while(|line| {
                bottom(first).min(bottom(line)) - line.y >= first.height.min(line.height) * 0.45
            })
            .count()
            .max(1);
        let (row, remainder) = lines.split_at_mut(count);
        lines = remainder;
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        if rows > 0 {
            out.push('\n');
        }
        out.push_str(row[0].text.trim());
        let mut end = right(row[0]);
        for pair in row.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let next = b.text.trim();
            if b.x - end <= a.height.max(b.height) * 1.5 {
                append_word(out, next);
            } else {
                out.push('\n');
                out.push_str(next);
            }
            end = end.max(right(b));
        }
        rows += 1;
    }
}

pub(crate) fn append_word(text: &mut String, word: &str) {
    if let (Some(last), Some(first)) = (text.chars().next_back(), word.chars().next())
        && !(is_cjk(last) && is_cjk(first))
    {
        text.push(' ');
    }
    text.push_str(word);
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{2fff}' | '\u{3000}'..='\u{303f}'
        | '\u{3040}'..='\u{30ff}' | '\u{3100}'..='\u{312f}' | '\u{3130}'..='\u{318f}'
        | '\u{31a0}'..='\u{31bf}' | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}'
        | '\u{f900}'..='\u{faff}' | '\u{ff61}'..='\u{ff9f}' | '\u{1aff0}'..='\u{1b16f}'
        | '\u{20000}'..='\u{2ffff}' | '\u{30000}'..='\u{323af}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, width: f32) -> OcrLine {
        OcrLine {
            score: None,
            text: text.into(),
            x,
            y,
            width,
            height: 20.0,
        }
    }

    #[test]
    fn sorts_a_single_column_and_separates_paragraphs() {
        let lines = [
            line("Third", 0.0, 85.0, 70.0),
            line("Second", 0.0, 28.0, 80.0),
            line("First", 0.0, 0.0, 110.0),
        ];
        assert_eq!(layout(&lines), "First\nSecond\n\nThird");
    }

    #[test]
    fn reads_columns_without_interleaving_them() {
        let lines = [
            line("Right 2", 240.0, 44.0, 90.0),
            line("Left 1", 10.0, 0.0, 150.0),
            line("Right 1", 240.0, 2.0, 120.0),
            line("Left 2", 10.0, 37.0, 130.0),
        ];
        assert_eq!(layout(&lines), "Left 1\nLeft 2\n\nRight 1\nRight 2");
    }

    #[test]
    fn spanning_header_precedes_both_columns() {
        let lines = [
            line("Left 2", 10.0, 55.0, 150.0),
            line("Title", 10.0, 0.0, 350.0),
            line("Right 2", 240.0, 55.0, 90.0),
            line("Right 1", 240.0, 26.0, 90.0),
            line("Left 1", 10.0, 26.0, 130.0),
        ];
        assert_eq!(
            layout(&lines),
            "Title\n\nLeft 1\nLeft 2\n\nRight 1\nRight 2"
        );
    }

    #[test]
    fn joins_adjacent_segments_of_a_line() {
        let lines = [
            line("world", 70.0, 2.0, 40.0),
            line("Hello", 5.0, 0.0, 55.0),
            line("日", 5.0, 28.0, 20.0),
            line("本語", 27.0, 29.0, 40.0),
        ];
        assert_eq!(layout(&lines), "Hello world\n日本語");
    }

    #[test]
    fn handles_blank_input_and_truncates_at_a_character_boundary() {
        assert!(layout(&[]).is_empty());
        assert!(layout(&[line(" ", 0.0, 0.0, 10.0)]).is_empty());
        let chinese = "字".repeat(MAX_TEXT_CHARS + 1);
        assert_eq!(
            layout(&[line(&chinese, 0.0, 0.0, 10.0)]).chars().count(),
            MAX_TEXT_CHARS
        );
    }
}
