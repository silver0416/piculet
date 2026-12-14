use crate::Block;
use std::fmt::Write;

/// 各區塊一行，從 1 編號，原文換行折成空白。
pub fn numbered(blocks: &[Block]) -> String {
    let mut result = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            result.push('\n');
        }
        let _ = write!(result, "[{}] {}", index + 1, fold_whitespace(&block.text));
    }
    result
}

pub(crate) fn fold_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 保留還未收完的一行，並依編號記下第一個有效譯文。
pub struct NumberedParser {
    seen: Vec<bool>,
    line: String,
}

impl NumberedParser {
    pub fn new(count: usize) -> Self {
        Self {
            seen: vec![false; count],
            line: String::new(),
        }
    }

    pub fn push(&mut self, delta: &str) -> Vec<(usize, String)> {
        let mut results = Vec::new();
        for part in delta.split_inclusive('\n') {
            if let Some(end) = part.strip_suffix('\n') {
                self.line.push_str(end);
                results.extend(parse_line(&mut self.seen, &self.line));
                self.line.clear();
            } else {
                self.line.push_str(part);
            }
        }
        results
    }

    pub fn finish(&mut self) -> Vec<(usize, String)> {
        let result = parse_line(&mut self.seen, &self.line);
        self.line.clear();
        result.into_iter().collect()
    }

    pub fn missing(&self) -> Vec<usize> {
        self.seen
            .iter()
            .enumerate()
            .filter_map(|(index, seen)| (!seen).then_some(index))
            .collect()
    }
}

fn parse_line(seen: &mut [bool], line: &str) -> Option<(usize, String)> {
    let line = line
        .trim_start()
        .trim_start_matches('\u{feff}')
        .trim_start();
    let (number, text) = if let Some(line) = line.strip_prefix('[') {
        line.split_once(']')?
    } else if let Some(line) = line.strip_prefix('【') {
        line.split_once('】')?
    } else {
        let (number, text) = line.split_once('.')?;
        // Keep decimal numbers in a preamble from being parsed as list markers.
        if text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        (number, text)
    };
    let number = number.trim();
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index = number.parse::<usize>().ok()?.checked_sub(1)?;
    let text = text.trim();
    let slot = seen.get_mut(index)?;
    if *slot || text.is_empty() {
        return None;
    }
    *slot = true;
    Some((index, text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_a_newline_even_when_number_and_text_span_chunks() {
        let mut parser = NumberedParser::new(2);
        assert!(parser.push("[").is_empty());
        assert!(parser.push("2] 多").is_empty());
        assert_eq!(
            parser.push("行\r\n[1] 甲\n"),
            [(1, "多行".into()), (0, "甲".into())]
        );
        assert!(parser.missing().is_empty());
    }

    #[test]
    fn flushes_the_last_unterminated_line_once() {
        let mut parser = NumberedParser::new(1);
        assert!(parser.push("[1] 結尾").is_empty());
        assert_eq!(parser.finish(), [(0, "結尾".into())]);
        assert!(parser.finish().is_empty());
    }

    #[test]
    fn ignores_empty_lines() {
        let mut parser = NumberedParser::new(2);
        assert_eq!(parser.push("\n  \r\n[2] 乙\n\n"), [(1, "乙".into())]);
        assert_eq!(parser.missing(), [0]);
    }

    #[test]
    fn accepts_number_and_dot_with_or_without_space() {
        let mut parser = NumberedParser::new(4);
        assert_eq!(
            parser.push("  1. 甲\n2.乙\n3.14 不是標記\n4. 42\n"),
            [(0, "甲".into()), (1, "乙".into()), (3, "42".into())]
        );
        assert_eq!(parser.missing(), [2]);
    }

    #[test]
    fn accepts_fullwidth_brackets() {
        let mut parser = NumberedParser::new(1);
        assert_eq!(parser.push("【1】甲\n"), [(0, "甲".into())]);
    }

    #[test]
    fn ignores_a_preamble() {
        let mut parser = NumberedParser::new(1);
        assert!(parser.push("以下是 [1] 的結果：\n").is_empty());
        assert_eq!(parser.missing(), [0]);
    }

    #[test]
    fn does_not_parse_brackets_inside_translation() {
        let mut parser = NumberedParser::new(2);
        assert_eq!(
            parser.push("[1] 保留 [2] 與【1】\n"),
            [(0, "保留 [2] 與【1】".into())]
        );
        assert_eq!(parser.missing(), [1]);
    }

    #[test]
    fn reports_missing_numbers_in_index_order() {
        let mut parser = NumberedParser::new(4);
        assert_eq!(
            parser.push("[2] 二\n[4] 四\n"),
            [(1, "二".into()), (3, "四".into())]
        );
        assert_eq!(parser.missing(), [0, 2]);
    }

    #[test]
    fn accepts_the_first_nonempty_result_for_a_number() {
        let mut parser = NumberedParser::new(1);
        assert_eq!(
            parser.push("[1] \n[1] 首次\n【1】略過\n1. 再次\n"),
            [(0, "首次".into())]
        );
        assert!(parser.missing().is_empty());
    }

    #[test]
    fn ignores_out_of_range_zero_and_overflowing_numbers() {
        let mut parser = NumberedParser::new(1);
        assert!(
            parser
                .push("[2] 太大\n[0] 太小\n[-1] 負數\n[9999999999999999999999999999] 溢位\n")
                .is_empty()
        );
        assert_eq!(parser.missing(), [0]);
    }
}
