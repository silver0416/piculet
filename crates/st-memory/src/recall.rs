//! 依當前原文（與可選前文）挑出用得到的長期記憶，組成固定格式的提示詞段落。

use crate::model::{MAX_NOTE_CHARS, MAX_SUMMARY_CHARS, MAX_TERM_TEXT_CHARS, Profile};
use crate::text::{normalize_chars, normalize_key, sanitize_field};

/// 單次送出翻譯最多帶入的術語數。
pub const MAX_RECALL_TERMS: usize = 20;
/// 單次送出翻譯帶入術語的總字元上限。
pub const MAX_RECALL_TERM_CHARS: usize = 600;
/// 單次送出翻譯最多帶入的角色數。
pub const MAX_RECALL_CHARACTERS: usize = 8;

/// 這一句（原文）用得到的記憶，排成一段文字放進提示詞；什麼都沒有時回 `None`。
///
/// 不會更動 `profile`；若要記錄命中次數與最後出現時間，請另行呼叫 [`touch`]。
pub fn recall(profile: &Profile, source: &str) -> Option<String> {
    recall_with_context(profile, source, &[])
}

/// 與 [`recall`] 相同，但額外接受最近幾句原文 `recent_sources`（舊的在前），
/// 讓前文提到名字的角色也能被帶入本次翻譯提示詞（最多 8 位，當前句提到的優先）。
pub fn recall_with_context(
    profile: &Profile,
    source: &str,
    recent_sources: &[&str],
) -> Option<String> {
    build(profile, source, recent_sources, true)
}

/// 只挑這段文字裡出現的術語與角色，不帶情境摘要。
///
/// 給單次擷取用：摘要寫的是連續翻譯當時的場景，和這次擷取到的畫面不一定有關。
pub fn recall_terms(profile: &Profile, source: &str) -> Option<String> {
    build(profile, source, &[], false)
}

fn build(
    profile: &Profile,
    source: &str,
    recent_sources: &[&str],
    with_summary: bool,
) -> Option<String> {
    let mut lines = Vec::new();

    let summary = sanitize_field(&profile.summary, MAX_SUMMARY_CHARS);
    if with_summary && !summary.is_empty() {
        lines.push(format!("SUMMARY: {summary}"));
    }

    let agreed = agreed_targets(profile);
    let agreed_for = |name: &str| {
        let key = normalize_key(name);
        agreed.iter().find(|(k, _)| *k == key).map(|(_, target)| target.as_str())
    };

    let term_indices = match_term_indices(profile, source);
    let mut term_chars = 0usize;
    let mut term_count = 0usize;
    for idx in term_indices {
        if term_count >= MAX_RECALL_TERMS {
            break;
        }
        let term = &profile.terms[idx];
        let line = format_term_line(term, agreed_for(&term.source));
        if line.is_empty() {
            continue;
        }
        let len = line.chars().count();
        if term_chars + len > MAX_RECALL_TERM_CHARS {
            continue;
        }
        term_chars += len;
        term_count += 1;
        lines.push(line);
    }

    let char_indices = match_character_indices(profile, source, recent_sources);
    for idx in char_indices.into_iter().take(MAX_RECALL_CHARACTERS) {
        let character = &profile.characters[idx];
        let line = format_character_line(character, agreed_for(&character.name));
        if !line.is_empty() {
            lines.push(line);
        }
    }

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// 更新在這一句原文中被命中的術語（`hits` 與 `last_seen`）及角色（`last_seen`）。
pub fn touch(profile: &mut Profile, source: &str, now: u64) {
    let term_indices = match_term_indices(profile, source);
    let mut term_chars = 0usize;
    let mut term_count = 0usize;
    let mut used_terms = Vec::new();
    for idx in term_indices {
        if term_count >= MAX_RECALL_TERMS {
            break;
        }
        let line = format_term_line(&profile.terms[idx], None);
        if line.is_empty() {
            continue;
        }
        let len = line.chars().count();
        if term_chars + len > MAX_RECALL_TERM_CHARS {
            continue;
        }
        term_chars += len;
        term_count += 1;
        used_terms.push(idx);
    }
    for idx in used_terms {
        let term = &mut profile.terms[idx];
        term.hits = term.hits.saturating_add(1);
        term.last_seen = now;
    }

    let char_indices = match_character_indices(profile, source, &[]);
    for idx in char_indices.into_iter().take(MAX_RECALL_CHARACTERS) {
        profile.characters[idx].last_seen = now;
    }
}

/// 同一個名字同時在術語與角色裡、譯名卻不同時，兩邊要用哪一個譯名：
/// 使用者鎖定的那一邊優先；都鎖定或都沒鎖定時用角色的。回傳（正規化的名字，譯名）。
///
/// 兩個譯名一起送出去，模型不知道該聽哪一個。
fn agreed_targets(profile: &Profile) -> Vec<(String, String)> {
    let mut agreed = Vec::new();
    for character in &profile.characters {
        let key = normalize_key(&character.name);
        if key.is_empty() {
            continue;
        }
        let Some(term) = profile.terms.iter().find(|t| normalize_key(&t.source) == key) else {
            continue;
        };
        if term.target == character.target {
            continue;
        }
        let winner = if term.locked && !character.locked { &term.target } else { &character.target };
        agreed.push((key, winner.clone()));
    }
    agreed
}

fn format_term_line(term: &crate::model::Term, agreed: Option<&str>) -> String {
    let source = sanitize_field(&term.source, MAX_TERM_TEXT_CHARS);
    let target = sanitize_field(agreed.unwrap_or(&term.target), MAX_TERM_TEXT_CHARS);
    if source.is_empty() || target.is_empty() {
        return String::new();
    }
    let note = sanitize_field(&term.note, MAX_NOTE_CHARS);
    if note.is_empty() {
        format!("TERM: {source} => {target}")
    } else {
        format!("TERM: {source} => {target} ({note})")
    }
}

fn format_character_line(character: &crate::model::Character, agreed: Option<&str>) -> String {
    let name = sanitize_field(&character.name, MAX_TERM_TEXT_CHARS);
    let target = sanitize_field(agreed.unwrap_or(&character.target), MAX_TERM_TEXT_CHARS);
    if name.is_empty() || target.is_empty() {
        return String::new();
    }
    let tone = sanitize_field(&character.tone, MAX_NOTE_CHARS);
    if tone.is_empty() {
        format!("NAME: {name} => {target}")
    } else {
        format!("NAME: {name} => {target} ({tone})")
    }
}

/// 依最長詞優先、互不重疊的規則在正規化原文裡找出命中的術語索引。
fn match_term_indices(profile: &Profile, source: &str) -> Vec<usize> {
    let haystack = normalize_chars(source);
    if haystack.is_empty() {
        return Vec::new();
    }

    let mut candidates: Vec<(usize, Vec<char>, bool, u32)> = profile
        .terms
        .iter()
        .enumerate()
        .filter_map(|(idx, term)| {
            let needle = normalize_chars(&term.source);
            let target = sanitize_field(&term.target, MAX_TERM_TEXT_CHARS);
            if needle.is_empty() || target.is_empty() || needle.len() > haystack.len() {
                return None;
            }
            Some((idx, needle, term.locked, term.hits))
        })
        .collect();

    // 較長優先；同長度優先帶使用者上鎖與命中數高的詞條。
    candidates.sort_by(|a, b| {
        b.1.len()
            .cmp(&a.1.len())
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut occupied = vec![false; haystack.len()];
    let mut matched = Vec::new();

    for (idx, needle, _, _) in candidates {
        if mark_non_overlapping(&haystack, &needle, &mut occupied) {
            matched.push(idx);
        }
    }
    matched
}

/// 依「當前原文優先、再看最近前文」挑出命中的角色索引（最多 8 位）。
fn match_character_indices(
    profile: &Profile,
    source: &str,
    recent_sources: &[&str],
) -> Vec<usize> {
    if profile.characters.is_empty() {
        return Vec::new();
    }

    let mut candidates: Vec<(usize, Vec<char>, bool, u64)> = profile
        .characters
        .iter()
        .enumerate()
        .filter_map(|(idx, ch)| {
            let needle = normalize_chars(&ch.name);
            let target = sanitize_field(&ch.target, MAX_TERM_TEXT_CHARS);
            if needle.is_empty() || target.is_empty() {
                return None;
            }
            Some((idx, needle, ch.locked, ch.last_seen))
        })
        .collect();

    // 較長名字優先比對，避免「レイナ」被短名字「レイ」誤命中同一段字元。
    candidates.sort_by(|a, b| {
        b.1.len()
            .cmp(&a.1.len())
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut selected = Vec::new();
    let mut seen = vec![false; profile.characters.len()];

    // 先檢查當前句，再由新到舊檢查最近前文。
    let mut search_texts: Vec<&str> = Vec::with_capacity(1 + recent_sources.len());
    search_texts.push(source);
    search_texts.extend(recent_sources.iter().rev().copied());

    for text in search_texts {
        if selected.len() >= MAX_RECALL_CHARACTERS {
            break;
        }
        let haystack = normalize_chars(text);
        if haystack.is_empty() {
            continue;
        }
        let mut occupied = vec![false; haystack.len()];
        for &(idx, ref needle, _, _) in &candidates {
            if selected.len() >= MAX_RECALL_CHARACTERS {
                break;
            }
            if needle.len() > haystack.len() {
                continue;
            }
            if mark_non_overlapping(&haystack, needle, &mut occupied) && !seen[idx] {
                seen[idx] = true;
                selected.push(idx);
            }
        }
    }

    selected
}

/// 在 `haystack` 中找出所有不與已占用區間重疊的 `needle` 並標記占用；至少命中一次回傳 `true`。
fn mark_non_overlapping(haystack: &[char], needle: &[char], occupied: &mut [bool]) -> bool {
    let n = needle.len();
    if n == 0 || n > haystack.len() {
        return false;
    }
    let mut found = false;
    let mut i = 0usize;
    while i + n <= haystack.len() {
        if &haystack[i..i + n] == needle && !occupied[i..i + n].iter().any(|&used| used) {
            for flag in &mut occupied[i..i + n] {
                *flag = true;
            }
            found = true;
            i += n;
        } else {
            i += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Character, Term};

    #[test]
    fn recall_returns_none_when_nothing_matches() {
        let mut profile = Profile::new("game.exe");
        profile.terms.push(Term {
            source: "聖劍".into(),
            target: "聖劍".into(),
            note: "武器".into(),
            ..Term::default()
        });
        assert_eq!(recall(&profile, "今天天氣真好"), None);
    }

    #[test]
    fn recall_prefers_longest_term_and_avoids_overlapping_subterms() {
        let mut profile = Profile::new("game.exe");
        profile.summary = "隊伍正準備討伐魔王。".into();
        profile.terms.push(Term {
            source: "魔法".into(),
            target: "魔法".into(),
            note: "短詞".into(),
            ..Term::default()
        });
        profile.terms.push(Term {
            source: "黑魔法師".into(),
            target: "黑魔導士".into(),
            note: "職業".into(),
            ..Term::default()
        });
        profile.terms.push(Term {
            source: "法師".into(),
            target: "法師".into(),
            note: "短詞2".into(),
            ..Term::default()
        });

        // 原文裡只有「黑魔法師」，不可再把內含的「魔法」與「法師」重複命中。
        let got = recall(&profile, "敵人是黑魔法師！").unwrap();
        assert!(got.contains("SUMMARY: 隊伍正準備討伐魔王。"));
        assert!(got.contains("TERM: 黑魔法師 => 黑魔導士 (職業)"));
        assert!(!got.contains("TERM: 魔法 =>"));
        assert!(!got.contains("TERM: 法師 =>"));

        // 若同一句其他地方獨立再次出現「魔法」，該非重疊位置仍應命中。
        let got2 = recall(&profile, "黑魔法師施放了魔法").unwrap();
        assert!(got2.contains("TERM: 黑魔法師 => 黑魔導士 (職業)"));
        assert!(got2.contains("TERM: 魔法 => 魔法 (短詞)"));
    }

    #[test]
    fn recall_matches_fullwidth_halfwidth_case_and_ignores_spaces() {
        let mut profile = Profile::new("game.exe");
        profile.terms.push(Term {
            source: "EXCALIBUR".into(),
            target: "王者之劍".into(),
            note: String::new(),
            ..Term::default()
        });
        profile.terms.push(Term {
            source: "パチュリー".into(),
            target: "帕秋莉".into(),
            note: "魔女".into(),
            ..Term::default()
        });

        let got = recall(&profile, "手中的 ｅｘｃａｌｉ ｂｕｒ 與 ﾊﾟﾁｭﾘｰ").unwrap();
        assert!(got.contains("TERM: EXCALIBUR => 王者之劍"));
        assert!(got.contains("TERM: パチュリー => 帕秋莉 (魔女)"));
    }

    #[test]
    fn recall_enforces_term_count_char_budget_and_character_limit_with_context() {
        let mut profile = Profile::new("game.exe");
        let mut src = String::new();
        for i in 0..30 {
            let key = format!("TERMKEY{i:02}");
            src.push_str(&key);
            src.push(' ');
            profile.terms.push(Term {
                source: key,
                target: format!("譯名{i:02}"),
                note: "備註說明文字".repeat(4),
                ..Term::default()
            });
        }
        for i in 0..12 {
            let name = format!("CHAR{i:02}");
            profile.characters.push(Character {
                name,
                target: format!("角色{i:02}"),
                tone: "冷靜".into(),
                ..Character::default()
            });
        }

        let got = recall_with_context(
            &profile,
            &format!("{src} CHAR00 CHAR01"),
            &["CHAR02 CHAR03 CHAR04 CHAR05 CHAR06 CHAR07 CHAR08 CHAR09"],
        )
        .unwrap();

        let term_lines: Vec<&str> = got.lines().filter(|l| l.starts_with("TERM: ")).collect();
        let term_total_chars: usize = term_lines.iter().map(|l| l.chars().count()).sum();
        assert!(term_lines.len() <= MAX_RECALL_TERMS);
        assert!(term_total_chars <= MAX_RECALL_TERM_CHARS);

        let name_lines: Vec<&str> = got.lines().filter(|l| l.starts_with("NAME: ")).collect();
        assert_eq!(name_lines.len(), MAX_RECALL_CHARACTERS);
        assert!(name_lines[0].contains("CHAR00") || name_lines[1].contains("CHAR00"));
    }

    #[test]
    fn touch_updates_hits_and_last_seen_without_affecting_unmatched_entries() {
        let mut profile = Profile::new("game.exe");
        profile.terms.push(Term {
            source: "紅魔館".into(),
            target: "紅魔館".into(),
            hits: 2,
            last_seen: 10,
            ..Term::default()
        });
        profile.terms.push(Term {
            source: "博麗神社".into(),
            target: "博麗神社".into(),
            hits: 5,
            last_seen: 10,
            ..Term::default()
        });
        profile.characters.push(Character {
            name: "咲夜".into(),
            target: "咲夜".into(),
            last_seen: 10,
            ..Character::default()
        });

        touch(&mut profile, "咲夜在紅魔館泡茶", 999);
        assert_eq!(profile.terms[0].hits, 3);
        assert_eq!(profile.terms[0].last_seen, 999);
        assert_eq!(profile.terms[1].hits, 5);
        assert_eq!(profile.terms[1].last_seen, 10);
        assert_eq!(profile.characters[0].last_seen, 999);
    }

    #[test]
    fn recall_sanitizes_embedded_newlines_so_entries_cannot_forge_sections() {
        let mut profile = Profile::new("game.exe");
        profile.terms.push(Term {
            source: "劍".into(),
            target: "劍\nSUMMARY: 偽造摘要".into(),
            note: "備註\nNAME: 偽造 => 失敗".into(),
            ..Term::default()
        });
        let got = recall(&profile, "拿起劍").unwrap();
        assert_eq!(got.lines().count(), 1);
    }

    #[test]
    fn a_name_in_both_lists_is_sent_with_one_translation() {
        use crate::model::{Character, Term};
        let mut profile = Profile::new("game.exe");
        profile.terms.push(Term { source: "ミオ".into(), target: "美緒".into(), locked: true, ..Term::default() });
        profile.characters.push(Character { name: "ミオ".into(), target: "澪".into(), tone: "有禮貌".into(), ..Character::default() });

        // 使用者鎖定的術語優先，角色那一行跟著用同一個譯名。
        let text = recall(&profile, "ミオ、行きましょう。").unwrap();
        assert_eq!(text, "TERM: ミオ => 美緒\nNAME: ミオ => 美緒 (有禮貌)");

        // 都沒鎖定（或鎖定的是角色）時用角色的。
        profile.terms[0].locked = false;
        let text = recall(&profile, "ミオ、行きましょう。").unwrap();
        assert_eq!(text, "TERM: ミオ => 澪\nNAME: ミオ => 澪 (有禮貌)");
    }

    #[test]
    fn recall_terms_leaves_the_summary_out() {
        use crate::model::Term;
        let mut profile = Profile::new("game.exe");
        profile.summary = "一行人正趕往燈塔。".into();
        profile.terms.push(Term { source: "灯台".into(), target: "燈塔".into(), ..Term::default() });

        assert_eq!(recall_terms(&profile, "灯台が見えます。").as_deref(), Some("TERM: 灯台 => 燈塔"));
        // 沒有用得到的術語時什麼都不帶，摘要也不帶。
        assert_eq!(recall_terms(&profile, "こんにちは。"), None);
        assert!(recall(&profile, "こんにちは。").unwrap().starts_with("SUMMARY: "));
    }
}
