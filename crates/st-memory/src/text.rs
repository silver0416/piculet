//! 文字清洗、比對正規化與標籤中和工具。
//!
//! 所有從模型或磁碟進入記憶的字串都須經過清洗，避免控制字元或換行注入提示詞。

/// 移除控制字元與換行、合併連續空白並截斷至最多 `max_chars` 個字元。
///
/// 換行與定位字元會轉成單一空白，防止惡意或異常輸出藉換行偽造 `SUMMARY:`／`TERM:` 段落。
pub(crate) fn sanitize_field(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars * 4));
    let mut prev_space = true;
    let mut count = 0usize;

    for ch in raw.chars() {
        let is_line_or_space = matches!(
            ch,
            '\r' | '\n' | '\t' | '\u{0085}' | '\u{2028}' | '\u{2029}'
        ) || ch.is_whitespace();
        if is_line_or_space {
            if !prev_space {
                if count >= max_chars {
                    break;
                }
                out.push(' ');
                count += 1;
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if count >= max_chars {
            break;
        }
        out.push(ch);
        count += 1;
        prev_space = false;
    }

    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// 產生供比對與去重使用的正規化字串：
/// 全形 ASCII 轉半形、半形片假名轉全形、轉小寫、忽略所有空白。
pub fn normalize_key(text: &str) -> String {
    normalize_chars(text).into_iter().collect()
}

/// 與 [`normalize_key`] 相同的正規化規則，但回傳字元切片以便在原文上追蹤不重疊區間。
pub(crate) fn normalize_chars(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    let mut iter = text.chars().peekable();

    while let Some(ch) = iter.next() {
        if ch.is_whitespace() || ch.is_control() {
            continue;
        }

        // 全形 ASCII（！..～）轉半形（!..~）。
        if ('\u{FF01}'..='\u{FF5E}').contains(&ch) {
            let half = char::from_u32((ch as u32) - 0xFEE0).unwrap_or(ch);
            for lc in half.to_lowercase() {
                out.push(lc);
            }
            continue;
        }

        // 半形片假名（含濁點・半濁點組合）轉全形片假名，讓全半形日文專有名詞互通。
        if let Some(full_kana) = halfwidth_katakana_to_full(ch, iter.peek().copied()) {
            let (mapped, consumed_mark) = full_kana;
            if consumed_mark {
                let _ = iter.next();
            }
            out.push(mapped);
            continue;
        }

        for lc in ch.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

/// 將半形片假名轉為全形，必要時與後方的半形濁點（ﾞ）／半濁點（ﾟ）合併為單一全形字元。
fn halfwidth_katakana_to_full(ch: char, next: Option<char>) -> Option<(char, bool)> {
    let base = match ch {
        '｡' => '。',
        '｢' => '「',
        '｣' => '」',
        '､' => '、',
        '･' => '・',
        'ｦ' => 'ヲ',
        'ｧ' => 'ァ',
        'ｨ' => 'ィ',
        'ｩ' => 'ゥ',
        'ｪ' => 'ェ',
        'ｫ' => 'ォ',
        'ｬ' => 'ャ',
        'ｭ' => 'ュ',
        'ｮ' => 'ョ',
        'ｯ' => 'ッ',
        'ｰ' => 'ー',
        'ｱ' => 'ア',
        'ｲ' => 'イ',
        'ｳ' => 'ウ',
        'ｴ' => 'エ',
        'ｵ' => 'オ',
        'ｶ' => 'カ',
        'ｷ' => 'キ',
        'ｸ' => 'ク',
        'ｹ' => 'ケ',
        'ｺ' => 'コ',
        'ｻ' => 'サ',
        'ｼ' => 'シ',
        'ｽ' => 'ス',
        'ｾ' => 'セ',
        'ｿ' => 'ソ',
        'ﾀ' => 'タ',
        'ﾁ' => 'チ',
        'ﾂ' => 'ツ',
        'ﾃ' => 'テ',
        'ﾄ' => 'ト',
        'ﾅ' => 'ナ',
        'ﾆ' => 'ニ',
        'ﾇ' => 'ヌ',
        'ﾈ' => 'ネ',
        'ﾉ' => 'ノ',
        'ﾊ' => 'ハ',
        'ﾋ' => 'ヒ',
        'ﾌ' => 'フ',
        'ﾍ' => 'ヘ',
        'ﾎ' => 'ホ',
        'ﾏ' => 'マ',
        'ﾐ' => 'ミ',
        'ﾑ' => 'ム',
        'ﾒ' => 'メ',
        'ﾓ' => 'モ',
        'ﾔ' => 'ヤ',
        'ﾕ' => 'ユ',
        'ﾖ' => 'ヨ',
        'ﾗ' => 'ラ',
        'ﾘ' => 'リ',
        'ﾙ' => 'ル',
        'ﾚ' => 'レ',
        'ﾛ' => 'ロ',
        'ﾜ' => 'ワ',
        'ﾝ' => 'ン',
        'ﾞ' => '゛',
        'ﾟ' => '゜',
        _ => return None,
    };

    if next == Some('ﾞ') {
        let voiced = match base {
            'ウ' => Some('ヴ'),
            'カ' => Some('ガ'),
            'キ' => Some('ギ'),
            'ク' => Some('グ'),
            'ケ' => Some('ゲ'),
            'コ' => Some('ゴ'),
            'サ' => Some('ザ'),
            'シ' => Some('ジ'),
            'ス' => Some('ズ'),
            'セ' => Some('ゼ'),
            'ソ' => Some('ゾ'),
            'タ' => Some('ダ'),
            'チ' => Some('ヂ'),
            'ツ' => Some('ヅ'),
            'テ' => Some('デ'),
            'ト' => Some('ド'),
            'ハ' => Some('バ'),
            'ヒ' => Some('ビ'),
            'フ' => Some('ブ'),
            'ヘ' => Some('ベ'),
            'ホ' => Some('ボ'),
            _ => None,
        };
        if let Some(v) = voiced {
            return Some((v, true));
        }
    } else if next == Some('ﾟ') {
        let semi = match base {
            'ハ' => Some('パ'),
            'ヒ' => Some('ピ'),
            'フ' => Some('プ'),
            'ヘ' => Some('ペ'),
            'ホ' => Some('ポ'),
            _ => None,
        };
        if let Some(s) = semi {
            return Some((s, true));
        }
    }

    Some((base, false))
}

/// 把內容裡的 `</tag>`（不分 ASCII 大小寫）改成 `</tag_>`，防止資料提早關閉標籤注入指令。
pub(crate) fn neutralize_closing_tag(text: &str, tag: &str) -> String {
    let needle = format!("</{tag}>");
    let needle = needle.as_bytes();
    let replacement = format!("</{tag}_>");
    let bytes = text.as_bytes();
    if bytes.len() < needle.len() {
        return text.to_string();
    }

    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut last = 0;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            out.push_str(&text[last..i]);
            out.push_str(&replacement);
            i += needle.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_controls_newlines_and_truncates_safely() {
        let dirty = "  紅魔館\r\nTERM: 偽造 => 失敗\u{0000}\u{0007}\t角色\u{2028}結束  ";
        let clean = sanitize_field(dirty, 120);
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\0'));
        assert_eq!(clean, "紅魔館 TERM: 偽造 => 失敗 角色 結束");

        assert_eq!(sanitize_field("一二三四五六", 4), "一二三四");
    }

    #[test]
    fn normalize_key_folds_fullwidth_halfwidth_case_and_whitespace() {
        assert_eq!(normalize_key("Ｈｅｌｌｏ　World"), "helloworld");
        assert_eq!(normalize_key("ｴｸｽｶﾘﾊﾞｰ"), normalize_key("エクスカリバー"));
        assert_eq!(normalize_key("ﾊﾟﾁｭﾘｰ"), normalize_key("パチュリー"));
        assert_eq!(normalize_key("A B\tC"), normalize_key("abc"));
    }

    #[test]
    fn neutralize_closing_tag_handles_mixed_case_and_multiple_occurrences() {
        let input = "前置</recent_lines>中段</RECENT_LINES>後段";
        assert_eq!(
            neutralize_closing_tag(input, "recent_lines"),
            "前置</recent_lines_>中段</recent_lines_>後段"
        );
    }
}
