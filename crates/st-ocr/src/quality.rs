pub(crate) fn score(text: &str) -> f32 {
    let mut chars = 0;
    let mut readable = 0;
    let mut han = 0;
    let mut kana = 0;
    let mut traditional = 0;
    let mut japanese_forms = 0;
    let mut penalty = 0.0;

    for line in text.lines() {
        let tokens: Vec<_> = line.split_whitespace().collect();
        for (index, token) in tokens.iter().enumerate() {
            let mut previous = None;
            let mut symbols = 0;
            let mut word_len = 0;
            for c in token.chars() {
                chars += 1;
                let weight = match c {
                    '\u{fffd}' | '\u{fffc}' | '乚' | '∕' => 2.5,
                    '℃' | '℉' if !tokens_near_measurement(&tokens, index) => 2.0,
                    c if c.is_control() => 2.5,
                    c if c.is_alphanumeric() => {
                        readable += 1;
                        0.0
                    }
                    c if natural_punctuation(c) => 0.0,
                    _ => 0.55,
                };
                penalty += weight;
                symbols = if c.is_alphanumeric() { 0 } else { symbols + 1 };
                if symbols >= 3 && matches!(c, '<' | '>' | '|' | '^' | '~') {
                    penalty += 0.5;
                }
                han += usize::from(is_han(c));
                kana += usize::from(is_kana(c));
                traditional += usize::from(
                    "這個麼說會應體識讀處過開關長畫螢幕後歡與擷測請檔網連選設顯關轉點".contains(c),
                );
                japanese_forms += usize::from(
                    "読図辺駅応気関経徳転浜訳弁単変戦沢黒発実済売続総乗団図県検観観録写欠"
                        .contains(c),
                );

                if c.is_ascii_alphabetic() {
                    word_len += 1;
                    if word_len > 15 {
                        penalty += 0.24;
                    }
                    if previous.is_some_and(|last: char| last.is_ascii_lowercase())
                        && c.is_ascii_uppercase()
                    {
                        penalty += 0.65;
                    }
                } else {
                    word_len = 0;
                }
                previous = Some(c);
            }
            if matches!(*token, "<" | ">" | "|" | "^" | "~") {
                penalty += 0.8;
            }
        }

        for pair in tokens.windows(2) {
            if cjk_ends(pair[0], pair[1]) {
                penalty += 0.7;
            }
            if pair
                .iter()
                .all(|token| token.len() == 1 && token.as_bytes()[0].is_ascii_alphabetic())
            {
                penalty += 1.25;
            }
        }
        for triple in tokens.windows(3) {
            if matches!(triple[1], "0" | "O" | "o" | "○" | "〇") && cjk_ends(triple[0], triple[2])
            {
                penalty += 2.6;
            }
        }
    }
    if chars == 0 {
        return 0.0;
    }

    // Kanji-only output with Japanese-specific forms can be a Chinese sentence run
    // through the Japanese engine. With normal amounts of kana the forms are expected.
    let mut script_adjustment = 0.0;
    if han >= 4 && kana <= han / 8 {
        script_adjustment = traditional as f32 * 0.18 - japanese_forms as f32 * 0.5;
        script_adjustment -= kana as f32 * 1.4;
    }
    let coverage = readable.min(100) as f32 / 100.0 * 0.05;
    (0.25 + (0.75 * readable as f32 + script_adjustment - penalty) / chars as f32 + coverage)
        .clamp(0.01, 1.2)
}

fn tokens_near_measurement(tokens: &[&str], index: usize) -> bool {
    tokens[index].chars().any(|c| c.is_ascii_digit())
        || (index > 0
            && tokens[index - 1]
                .trim_end_matches(['°', '.', ','])
                .ends_with(|c: char| c.is_ascii_digit()))
}

fn cjk_ends(left: &str, right: &str) -> bool {
    let cjk = |c| is_han(c) || is_kana(c);
    left.ends_with(cjk) && right.starts_with(cjk)
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{ff66}'..='\u{ff9d}')
}

fn natural_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || "、。！？：；（）「」『』《》【】〈〉・…–—“”‘’°±×％，．／".contains(c)
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn ranks_the_contracts_japanese_ocr_errors_below_clean_text() {
        assert!(score("画面の文字") > score("画面 0 文字"));
        assert!(score("この文章を翻訳してください。") > score("℃ 翻訳乚 ℃ <"));
    }

    #[test]
    fn ranks_recorded_outputs_from_synthetic_traditional_and_japanese_images() {
        assert!(score("今是個晴朗的好日子") > score("今チ是個晴朗的好日子"));
        assert!(score("画面の文字を翻訳してくたさい。") > score("亘面 O 文字翻訳乚 - ( < \\ 。"));
    }

    #[test]
    fn penalizes_fragmented_and_merged_words() {
        assert!(
            score("The quick brown fox jumps") > score("T h e q u i c k b r o w n f o x j u m p s")
        );
        assert!(score("The quick brown fox jumps") > score("Thequickbrownfoxjumps"));
        assert!(score("今天是個晴朗的好日子") > score("今 天 是 個 晴 朗 的 好 日 子"));
    }

    #[test]
    fn keeps_empty_text_last_and_accepts_a_temperature_with_a_value() {
        assert_eq!(score(" \t\n"), 0.0);
        assert!(score("25 ℃，明天更暖。") > score("乚 ℃ <"));
        assert!(score("25 ℃") > score("25 < ℃"));
    }
}
