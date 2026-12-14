//! 目標語言解析與各翻譯服務的語言代碼對應。

/// 已正規化的翻譯目標語言。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Language {
    code: LangCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LangCode {
    ZhTw,
    ZhCn,
    Ja,
    En,
    Ko,
    Fr,
    De,
    Es,
    Pt,
    Ru,
    It,
    Vi,
    Th,
    Id,
}

impl Language {
    /// 解析使用者輸入的目標語言名稱或 BCP-47 代碼。
    ///
    /// 支援繁中、簡中、日、英四種介面寫法與常見原名、簡稱、BCP-47 標籤；
    /// 忽略前後空白、重複空白與 ASCII 大小寫。無法辨識時回傳 `None`。
    pub fn parse(name: &str) -> Option<Language> {
        let normalized = normalize_name(name);
        if normalized.is_empty() {
            return None;
        }
        parse_exact(&normalized)
            .or_else(|| parse_bcp47(&normalized))
            .map(|code| Language { code })
    }

    /// 供記錄與顯示用的標準 BCP-47 代碼。
    pub const fn code(self) -> &'static str {
        match self.code {
            LangCode::ZhTw => "zh-TW",
            LangCode::ZhCn => "zh-CN",
            LangCode::Ja => "ja",
            LangCode::En => "en",
            LangCode::Ko => "ko",
            LangCode::Fr => "fr",
            LangCode::De => "de",
            LangCode::Es => "es",
            LangCode::Pt => "pt",
            LangCode::Ru => "ru",
            LangCode::It => "it",
            LangCode::Vi => "vi",
            LangCode::Th => "th",
            LangCode::Id => "id",
        }
    }

    /// Google 端點（`translate_a/t`）使用的目標語言代碼。
    pub(crate) const fn google_code(self) -> &'static str {
        self.code()
    }

    /// Microsoft Edge 與 Bing 使用的目標語言代碼（中文採 `zh-Hant`／`zh-Hans`）。
    pub(crate) const fn microsoft_code(self) -> &'static str {
        match self.code {
            LangCode::ZhTw => "zh-Hant",
            LangCode::ZhCn => "zh-Hans",
            _ => self.code(),
        }
    }
}

/// 統一大小寫、全半形括號與多餘空白，讓不同介面或手打變體都能命中同一張表。
fn normalize_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.trim().chars() {
        let mapped = match ch {
            '（' => '(',
            '）' => ')',
            '_' => '-',
            c if c.is_whitespace() => ' ',
            c => c.to_ascii_lowercase(),
        };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    // 去掉括號內外多餘空白，例如 "chinese ( traditional )" -> "chinese(traditional)"。
    out.replace(" (", "(")
        .replace("( ", "(")
        .replace(" )", ")")
}

fn parse_exact(s: &str) -> Option<LangCode> {
    let code = match s {
        // 繁體中文
        "繁體中文"
        | "正體中文"
        | "繁中"
        | "正體"
        | "繁體"
        | "台灣中文"
        | "臺灣中文"
        | "台灣繁體"
        | "臺灣繁體"
        | "香港繁體"
        | "繁体中文"
        | "正体中文"
        | "台湾中文"
        | "台湾繁体"
        | "香港繁体"
        | "繁体"
        | "繁体字中国語"
        | "繁体中国語"
        | "中国語(繁体字)"
        | "中国語(繁体)"
        | "繁体字"
        | "traditional chinese"
        | "chinese(traditional)"
        | "chinese traditional"
        | "chinese, traditional"
        | "taiwanese mandarin"
        | "cht" => LangCode::ZhTw,

        // 簡體中文
        "簡體中文"
        | "簡中"
        | "簡體"
        | "大陸簡體"
        | "简体中文"
        | "简中"
        | "简体"
        | "大陆简体"
        | "中文"
        | "汉语"
        | "漢語"
        | "普通话"
        | "簡体字中国語"
        | "簡体中国語"
        | "中国語(簡体字)"
        | "中国語(簡体)"
        | "簡体字"
        | "中国語"
        | "simplified chinese"
        | "chinese(simplified)"
        | "chinese simplified"
        | "chinese, simplified"
        | "chinese"
        | "mandarin"
        | "chs" => LangCode::ZhCn,

        // 日文
        "日文" | "日語" | "日语" | "日本語" | "にほんご" | "japanese" | "jp" | "jpn" => {
            LangCode::Ja
        }

        // 英文
        "英文"
        | "英語"
        | "英语"
        | "美式英文"
        | "英式英文"
        | "美式英語"
        | "英式英語"
        | "美式英语"
        | "英式英语"
        | "英語(アメリカ)"
        | "英語(イギリス)"
        | "english"
        | "english(us)"
        | "english(uk)"
        | "eng" => LangCode::En,

        // 韓文
        "韓文"
        | "韓語"
        | "韩文"
        | "韩语"
        | "朝鮮語"
        | "朝鲜语"
        | "韓国語"
        | "한국어"
        | "korean"
        | "kr"
        | "kor" => LangCode::Ko,

        // 法文
        "法文" | "法語" | "法语" | "フランス語" | "français" | "francais" | "french" | "fra"
        | "fre" => LangCode::Fr,

        // 德文
        "德文" | "德語" | "德语" | "ドイツ語" | "deutsch" | "german" | "deu" | "ger" => {
            LangCode::De
        }

        // 西班牙文
        "西班牙文"
        | "西班牙語"
        | "西班牙语"
        | "西文"
        | "西語"
        | "西语"
        | "スペイン語"
        | "español"
        | "espanol"
        | "spanish"
        | "spa" => LangCode::Es,

        // 葡萄牙文
        "葡萄牙文"
        | "葡萄牙語"
        | "葡萄牙语"
        | "葡文"
        | "葡語"
        | "葡语"
        | "巴西葡萄牙文"
        | "巴西葡萄牙語"
        | "巴西葡萄牙语"
        | "ポルトガル語"
        | "português"
        | "portugues"
        | "portuguese"
        | "por" => LangCode::Pt,

        // 俄文
        "俄文"
        | "俄語"
        | "俄语"
        | "俄羅斯文"
        | "俄羅斯語"
        | "俄罗斯文"
        | "俄罗斯语"
        | "ロシア語"
        | "русский"
        | "russian"
        | "rus" => LangCode::Ru,

        // 義大利文
        "義大利文"
        | "義大利語"
        | "義文"
        | "意大利文"
        | "意大利语"
        | "意文"
        | "意语"
        | "イタリア語"
        | "italiano"
        | "italian"
        | "ita" => LangCode::It,

        // 越南文
        "越南文"
        | "越南語"
        | "越南语"
        | "越文"
        | "越語"
        | "越语"
        | "ベトナム語"
        | "tiếng việt"
        | "tieng viet"
        | "vietnamese"
        | "vie" => LangCode::Vi,

        // 泰文
        "泰文" | "泰語" | "泰语" | "タイ語" | "ไทย" | "ภาษาไทย" | "thai" | "tha" => LangCode::Th,

        // 印尼文
        "印尼文"
        | "印尼語"
        | "印尼语"
        | "印度尼西亞文"
        | "印度尼西亞語"
        | "印度尼西亚文"
        | "印度尼西亚语"
        | "インドネシア語"
        | "bahasa indonesia"
        | "indonesian"
        | "ind" => LangCode::Id,

        _ => return None,
    };
    Some(code)
}

/// 處理 BCP-47 標籤（如 `zh-Hant-TW`、`en-US`、`pt-BR`），避免漏掉帶地區子標籤的寫法。
fn parse_bcp47(s: &str) -> Option<LangCode> {
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let mut parts = s.split('-');
    let primary = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    if rest.iter().any(|part| part.is_empty()) {
        return None;
    }
    match primary {
        "zh" => {
            for part in rest {
                match part {
                    "hant" | "tw" | "hk" | "mo" => return Some(LangCode::ZhTw),
                    "hans" | "cn" | "sg" | "my" => return Some(LangCode::ZhCn),
                    _ => {}
                }
            }
            Some(LangCode::ZhCn)
        }
        "ja" => Some(LangCode::Ja),
        "en" => Some(LangCode::En),
        "ko" => Some(LangCode::Ko),
        "fr" => Some(LangCode::Fr),
        "de" => Some(LangCode::De),
        "es" => Some(LangCode::Es),
        "pt" => Some(LangCode::Pt),
        "ru" => Some(LangCode::Ru),
        "it" => Some(LangCode::It),
        "vi" => Some(LangCode::Vi),
        "th" => Some(LangCode::Th),
        "id" => Some(LangCode::Id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_four_ui_languages_and_bcp47_codes() {
        let cases = [
            // 繁中
            ("繁體中文", "zh-TW", "zh-Hant"),
            ("  繁体中文 ", "zh-TW", "zh-Hant"),
            ("中国語（繁体字）", "zh-TW", "zh-Hant"),
            ("Traditional Chinese", "zh-TW", "zh-Hant"),
            ("Chinese (Traditional)", "zh-TW", "zh-Hant"),
            ("zh-TW", "zh-TW", "zh-Hant"),
            ("zh_Hant_TW", "zh-TW", "zh-Hant"),
            ("zh-HK", "zh-TW", "zh-Hant"),
            // 簡中
            ("簡體中文", "zh-CN", "zh-Hans"),
            ("简体中文", "zh-CN", "zh-Hans"),
            ("中国語（簡体字）", "zh-CN", "zh-Hans"),
            ("Simplified Chinese", "zh-CN", "zh-Hans"),
            ("zh-CN", "zh-CN", "zh-Hans"),
            ("zh-Hans", "zh-CN", "zh-Hans"),
            ("zh", "zh-CN", "zh-Hans"),
            // 日、英、韓
            ("日文", "ja", "ja"),
            ("日语", "ja", "ja"),
            ("日本語", "ja", "ja"),
            ("Japanese", "ja", "ja"),
            ("ja-JP", "ja", "ja"),
            ("英文", "en", "en"),
            ("英语", "en", "en"),
            ("英語", "en", "en"),
            ("English", "en", "en"),
            ("EN-US", "en", "en"),
            ("韓文", "ko", "ko"),
            ("韩语", "ko", "ko"),
            ("韓国語", "ko", "ko"),
            ("Korean", "ko", "ko"),
            ("ko-KR", "ko", "ko"),
            // 其餘 9 種語言
            ("法文", "fr", "fr"),
            ("法语", "fr", "fr"),
            ("フランス語", "fr", "fr"),
            ("French", "fr", "fr"),
            ("fr-CA", "fr", "fr"),
            ("德文", "de", "de"),
            ("德语", "de", "de"),
            ("ドイツ語", "de", "de"),
            ("German", "de", "de"),
            ("de-DE", "de", "de"),
            ("西班牙文", "es", "es"),
            ("西班牙语", "es", "es"),
            ("スペイン語", "es", "es"),
            ("Spanish", "es", "es"),
            ("es-MX", "es", "es"),
            ("葡萄牙文", "pt", "pt"),
            ("葡萄牙语", "pt", "pt"),
            ("ポルトガル語", "pt", "pt"),
            ("Portuguese", "pt", "pt"),
            ("pt-BR", "pt", "pt"),
            ("俄文", "ru", "ru"),
            ("俄语", "ru", "ru"),
            ("ロシア語", "ru", "ru"),
            ("Russian", "ru", "ru"),
            ("ru-RU", "ru", "ru"),
            ("義大利文", "it", "it"),
            ("意大利语", "it", "it"),
            ("イタリア語", "it", "it"),
            ("Italian", "it", "it"),
            ("it-IT", "it", "it"),
            ("越南文", "vi", "vi"),
            ("越南语", "vi", "vi"),
            ("ベトナム語", "vi", "vi"),
            ("Vietnamese", "vi", "vi"),
            ("vi-VN", "vi", "vi"),
            ("泰文", "th", "th"),
            ("泰语", "th", "th"),
            ("タイ語", "th", "th"),
            ("Thai", "th", "th"),
            ("th-TH", "th", "th"),
            ("印尼文", "id", "id"),
            ("印尼语", "id", "id"),
            ("インドネシア語", "id", "id"),
            ("Indonesian", "id", "id"),
            ("id-ID", "id", "id"),
        ];
        for (input, google, microsoft) in cases {
            let lang = Language::parse(input)
                .unwrap_or_else(|| panic!("expected to parse {input:?}"));
            assert_eq!(lang.google_code(), google, "{input:?}");
            assert_eq!(lang.microsoft_code(), microsoft, "{input:?}");
        }
    }

    #[test]
    fn rejects_unknown_or_empty_language_names() {
        for bad in ["", "   ", "火星文", "Klingon", "xx", "zh-", "en--US"] {
            assert_eq!(Language::parse(bad), None, "{bad:?}");
        }
    }
}
