/// PP-OCRv5 字典解析與 CTC greedy 解碼。
///
/// 字典結構遵循 PaddleOCR `CTCLabelDecode`：
/// - index `0`：CTC blank（`""`）
/// - index `1..=N`：`rec.yml` 裡 `character_dict` 的字元（照原順序）
/// - index `N + 1`：半形空白 `" "`（`use_space_char: true`）
use crate::PaddleError;

#[derive(Clone, Debug)]
pub(crate) struct CtcDecoder {
    /// index 0 為 blank ("")，其餘為字元。
    tokens: Vec<String>,
}

impl CtcDecoder {
    /// 從官方 `PP-OCRv5_mobile_rec_onnx/inference.yml` 解析 `character_dict`。
    pub(crate) fn from_inference_yml(yml: &str) -> Result<Self, PaddleError> {
        let mut in_dict = false;
        let mut tokens = Vec::with_capacity(18_400);
        tokens.push(String::new()); // index 0 = CTC blank

        for raw_line in yml.lines() {
            let line = raw_line.trim_end_matches('\r');
            if !in_dict {
                if line.trim() == "character_dict:" {
                    in_dict = true;
                }
                continue;
            }
            let Some(rest) = line.strip_prefix("  - ") else {
                // 遇到非清單項表示 character_dict 區塊結束
                if !line.is_empty() && !line.starts_with(' ') {
                    break;
                }
                continue;
            };
            tokens.push(unescape_yaml_scalar(rest));
        }

        if tokens.len() <= 1 {
            return Err(PaddleError::Model("character_dict 為空".to_string()));
        }

        // PaddleOCR 預設 use_space_char: true，在字元表尾端補上半形空白
        tokens.push(" ".to_string());
        Ok(Self { tokens })
    }

    #[cfg(test)]
    pub(crate) fn from_chars(chars: &[&str]) -> Self {
        let mut tokens = Vec::with_capacity(chars.len() + 2);
        tokens.push(String::new());
        for &c in chars {
            tokens.push(c.to_string());
        }
        tokens.push(" ".to_string());
        Self { tokens }
    }

    #[cfg(test)]
    pub(crate) fn num_classes(&self) -> usize {
        self.tokens.len()
    }

    /// 對單一序列（形狀 `[seq_len, classes]` 攤平）做 CTC greedy 解碼，回傳 `(text, avg_score)`。
    pub(crate) fn decode_sequence(
        &self,
        probs: &[f32],
        seq_len: usize,
        classes: usize,
    ) -> (String, f32) {
        if seq_len == 0 || classes == 0 || probs.len() < seq_len * classes {
            return (String::new(), 0.0);
        }

        let mut text = String::new();
        let mut score_sum = 0.0f32;
        let mut count = 0usize;
        let mut prev_idx = 0usize;

        for t in 0..seq_len {
            let row = &probs[t * classes..(t + 1) * classes];
            let mut best_idx = 0usize;
            let mut best_val = f32::NEG_INFINITY;
            for (i, &v) in row.iter().enumerate() {
                if v > best_val {
                    best_val = v;
                    best_idx = i;
                }
            }

            if best_idx != 0
                && best_idx != prev_idx
                && let Some(tok) = self.tokens.get(best_idx)
            {
                text.push_str(tok);
                score_sum += best_val.clamp(0.0, 1.0);
                count += 1;
            }
            prev_idx = best_idx;
        }

        let avg = if count > 0 {
            score_sum / count as f32
        } else {
            0.0
        };
        (text, avg)
    }
}

fn unescape_yaml_scalar(s: &str) -> String {
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'' {
        // YAML single-quoted string: '' represents a single '
        return s[1..s.len() - 1].replace("''", "'");
    }
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_character_dict_with_yaml_quotes_and_appends_space() {
        let yml = "\
Global:
  model_name: PP-OCRv5_mobile_rec
PostProcess:
  name: CTCLabelDecode
  character_dict:
  - 中
  - '!'
  - ''''
  - '0'
  - A
";
        let dec = CtcDecoder::from_inference_yml(yml).unwrap();
        // blank + 5 chars + trailing space = 7
        assert_eq!(dec.num_classes(), 7);
        assert_eq!(dec.tokens[0], "");
        assert_eq!(dec.tokens[1], "中");
        assert_eq!(dec.tokens[2], "!");
        assert_eq!(dec.tokens[3], "'");
        assert_eq!(dec.tokens[4], "0");
        assert_eq!(dec.tokens[5], "A");
        assert_eq!(dec.tokens[6], " ");
    }

    #[test]
    fn ctc_greedy_collapses_repeats_and_preserves_blank_separated_duplicates() {
        // dict: 0=blank, 1="H", 2="e", 3="l", 4="o", 5=" "
        let dec = CtcDecoder::from_chars(&["H", "e", "l", "o"]);
        let classes = dec.num_classes();
        // Sequence: [H, H, e, blank, l, l, blank, l, o, blank, " ", H]
        let steps: &[(usize, f32)] = &[
            (1, 0.9),
            (1, 0.8),
            (2, 0.95),
            (0, 0.99),
            (3, 0.85),
            (3, 0.80),
            (0, 0.99),
            (3, 0.90),
            (4, 0.92),
            (5, 0.88),
            (1, 0.96),
        ];
        let mut probs = vec![0.0f32; steps.len() * classes];
        for (t, &(idx, p)) in steps.iter().enumerate() {
            probs[t * classes + idx] = p;
        }
        let (text, score) = dec.decode_sequence(&probs, steps.len(), classes);
        assert_eq!(text, "Hello H");
        let expected_avg = (0.9 + 0.95 + 0.85 + 0.90 + 0.92 + 0.88 + 0.96) / 7.0;
        assert!((score - expected_avg).abs() < 1e-5);
    }
}
