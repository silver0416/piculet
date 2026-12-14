//! 依端點字元數與條數上限切分長文、組裝批次，並在翻譯後還原原本段落。

/// 一段原文切分後的小塊，保留原段落索引與尾端分隔符以精確還原換行或空白。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece<'a> {
    pub(crate) paragraph: usize,
    pub(crate) text: &'a str,
    pub(crate) trailing: &'a str,
}

/// 一批送往端點的片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Batch<'a> {
    pub(crate) pieces: Vec<Piece<'a>>,
}

/// 計算字元數以 UTF-16 code unit 計，對齊瀏覽器與 Microsoft／Google 端點的長度計算法。
pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 將多段原文依端點 `(max_items, max_chars)` 切成若干批次。
///
/// 空白段落不進入任何批次，呼叫端會直接原樣保留。
pub(crate) fn build_batches<'a>(
    texts: &[&'a str],
    max_items: usize,
    max_chars: usize,
) -> Vec<Batch<'a>> {
    let max_items = max_items.max(1);
    let max_chars = max_chars.max(2);

    let mut all_pieces = Vec::new();
    for (paragraph, &text) in texts.iter().enumerate() {
        if text.trim().is_empty() {
            continue;
        }
        split_text(paragraph, text, max_chars, &mut all_pieces);
    }

    let mut batches = Vec::new();
    let mut current: Vec<Piece<'a>> = Vec::new();
    let mut current_chars = 0usize;

    for piece in all_pieces {
        let piece_len = utf16_len(piece.text);
        let would_overflow = !current.is_empty()
            && (current.len() >= max_items || current_chars + piece_len > max_chars);
        if would_overflow {
            batches.push(Batch { pieces: current });
            current = Vec::new();
            current_chars = 0;
        }
        current_chars += piece_len;
        current.push(piece);
    }
    if !current.is_empty() {
        batches.push(Batch { pieces: current });
    }
    batches
}

/// 將超長單段在換行、句號或空白處切分，保證永遠落在 UTF-8 字元邊界且不切斷任何字元。
fn split_text<'a>(paragraph: usize, mut rest: &'a str, max_chars: usize, out: &mut Vec<Piece<'a>>) {
    while !rest.is_empty() {
        if utf16_len(rest) <= max_chars {
            if !rest.trim().is_empty() {
                out.push(Piece {
                    paragraph,
                    text: rest,
                    trailing: "",
                });
            }
            break;
        }

        let limit_byte = byte_index_at_utf16_limit(rest, max_chars);
        let window = &rest[..limit_byte];
        // 太靠開頭的切點會製造極碎小塊，優先在後 3/4 視窗找自然斷點。
        let min_preferred = limit_byte / 4;

        let (head, sep, tail) = if let Some((h, s, t)) = split_at_newline(window, rest, min_preferred)
        {
            (h, s, t)
        } else if let Some((h, s, t)) = split_at_sentence(window, rest, min_preferred) {
            (h, s, t)
        } else if let Some((h, s, t)) = split_at_whitespace(window, rest, min_preferred) {
            (h, s, t)
        } else {
            (&rest[..limit_byte], "", &rest[limit_byte..])
        };

        if head.trim().is_empty() {
            // 若斷點前全為空白，直接往下推進，避免送出空白片段或陷入無窮迴圈。
            if let Some(last) = out.last_mut().filter(|p| p.paragraph == paragraph) {
                // 無法把兩段借用合併成單一切片，安全起見若前一段沒有尾端分隔就保留 sep。
                if last.trailing.is_empty() {
                    last.trailing = sep;
                }
            }
            rest = tail;
            continue;
        }

        out.push(Piece {
            paragraph,
            text: head,
            trailing: sep,
        });
        rest = tail;
    }
}

/// 找到不超過 `max_utf16` 個 UTF-16 code unit 的最大 UTF-8 位元組邊界（至少推進 1 個字元）。
fn byte_index_at_utf16_limit(s: &str, max_utf16: usize) -> usize {
    let mut used = 0usize;
    let mut last_byte = 0usize;
    for (idx, ch) in s.char_indices() {
        let ch_u16 = ch.len_utf16();
        if used + ch_u16 > max_utf16 && last_byte > 0 {
            return idx;
        }
        used += ch_u16;
        last_byte = idx + ch.len_utf8();
        if used >= max_utf16 {
            return last_byte;
        }
    }
    s.len()
}

fn split_at_newline<'a>(
    window: &'a str,
    full: &'a str,
    min_byte: usize,
) -> Option<(&'a str, &'a str, &'a str)> {
    let pos = window.rfind('\n')?;
    if pos < min_byte {
        return None;
    }
    // 若換行前是 `\r\n`，一起納入分隔符，避免切開 CRLF。
    let sep_start = if pos > 0 && full.as_bytes()[pos - 1] == b'\r' {
        pos - 1
    } else {
        pos
    };
    let sep_end = pos + 1;
    Some((&full[..sep_start], &full[sep_start..sep_end], &full[sep_end..]))
}

fn split_at_sentence<'a>(
    window: &'a str,
    full: &'a str,
    min_byte: usize,
) -> Option<(&'a str, &'a str, &'a str)> {
    let mut split_end = None;
    for (idx, ch) in window.char_indices() {
        if matches!(ch, '。' | '！' | '？' | '．' | '；' | '.' | '!' | '?' | ';') {
            let end = idx + ch.len_utf8();
            if end >= min_byte {
                split_end = Some(end);
            }
        }
    }
    let head_end = split_end?;
    // 吸收句點後方緊接的橫向空白作為分隔符，還原英文句子間距。
    let mut sep_end = head_end;
    for ch in full[head_end..].chars() {
        if ch == ' ' || ch == '\t' {
            sep_end += ch.len_utf8();
        } else {
            break;
        }
    }
    Some((
        &full[..head_end],
        &full[head_end..sep_end],
        &full[sep_end..],
    ))
}

fn split_at_whitespace<'a>(
    window: &'a str,
    full: &'a str,
    min_byte: usize,
) -> Option<(&'a str, &'a str, &'a str)> {
    let (idx, ch) = window.char_indices().rev().find(|(_, c)| c.is_whitespace())?;
    if idx < min_byte {
        return None;
    }
    let sep_end = idx + ch.len_utf8();
    Some((&full[..idx], &full[idx..sep_end], &full[sep_end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_newline_and_sentence_without_breaking_multibyte_chars() {
        let text = "第一句話結束。\n第二句話也很長。第三句話在最後。";
        let batches = build_batches(&[text], 1, 14);
        assert!(batches.len() >= 3);
        let mut rebuilt = String::new();
        for batch in &batches {
            assert_eq!(batch.pieces.len(), 1);
            let piece = &batch.pieces[0];
            assert!(utf16_len(piece.text) <= 14);
            rebuilt.push_str(piece.text);
            rebuilt.push_str(piece.trailing);
        }
        assert_eq!(rebuilt, text);
    }

    #[test]
    fn hard_split_handles_unbroken_cjk_and_emoji_safely() {
        // 每個 emoji 佔 2 個 UTF-16 code unit，不可在字元中間切斷。
        let text = "😀😃😄😁😆😅😂🤣😊😇";
        let batches = build_batches(&[text], 5, 5);
        assert!(batches.len() >= 5);
        let mut rebuilt = String::new();
        for batch in &batches {
            let total: usize = batch.pieces.iter().map(|p| utf16_len(p.text)).sum();
            assert!(total <= 5);
            for p in &batch.pieces {
                rebuilt.push_str(p.text);
                rebuilt.push_str(p.trailing);
            }
        }
        assert_eq!(rebuilt, text);
    }

    #[test]
    fn packs_multiple_paragraphs_and_skips_blanks() {
        let inputs = ["hello", "   ", "world", "\n\t", "rust"];
        let batches = build_batches(&inputs, 2, 100);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].pieces.len(), 2);
        assert_eq!(batches[0].pieces[0].paragraph, 0);
        assert_eq!(batches[0].pieces[1].paragraph, 2);
        assert_eq!(batches[1].pieces.len(), 1);
        assert_eq!(batches[1].pieces[0].paragraph, 4);
    }
}
