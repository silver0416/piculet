//! 模型在畫面上的文字：名稱、上下文長度、價格。模型頁、選擇模型、自訂快捷鍵共用。

use st_config::Translator;
use st_i18n::tr;
use st_openrouter::ModelInfo;

use crate::state::{AppState, ModelsState};

/// 去掉 OpenRouter 名稱前面的供應商：「Google: Gemini 3.8 Flash」→「Gemini 3.8 Flash」。供應商由圖示表示。
pub fn short_name(name: &str) -> &str {
    match name.split_once(": ") {
        Some((_, model)) if !model.trim().is_empty() => model.trim(),
        _ => name.trim(),
    }
}

/// 在已載入的清單（一般模型）裡找。
pub fn find<'a>(state: &'a AppState, id: &str) -> Option<&'a ModelInfo> {
    match &state.models {
        ModelsState::Loaded(list) => list.iter().find(|m| m.id == id),
        _ => None,
    }
}

/// 畫面上的名稱：翻譯服務是服務名稱；模型清單還沒載入或不在清單裡時顯示 id。
pub fn title(state: &AppState, id: &str) -> String {
    if let Some(translator) = Translator::from_model(id) {
        return translator.name().into();
    }
    find(state, id).map_or_else(|| id.to_string(), |m| short_name(&m.name).to_string())
}

/// 上下文長度：「1M」「128K」。
pub fn context_label(tokens: u32) -> String {
    match tokens {
        1_000_000.. => format!("{}M", trim_zeros(f64::from(tokens) / 1_000_000.0, 1)),
        1_000.. => format!("{}K", (f64::from(tokens) / 1_000.0).round()),
        _ => tokens.to_string(),
    }
}

pub fn free() -> &'static str {
    tr!(zh_tw: "免費", zh_cn: "免费", ja: "無料", en: "Free")
}

/// 「翻譯服務」：和模型放在一起選的那幾個是什麼。
pub fn translation_service() -> &'static str {
    tr!(zh_tw: "翻譯服務", zh_cn: "翻译服务", ja: "翻訳サービス", en: "Translation service")
}

/// 每百萬 token 的美元價格；0 是「免費」，不知道是「—」。
pub fn price_label(per_m: Option<f64>) -> String {
    match per_m {
        None => "—".into(),
        Some(v) if !v.is_finite() || v < 0.0 => "—".into(),
        Some(0.0) => free().into(),
        Some(v) if v >= 1.0 => format!("${v:.2}"),
        Some(v) => {
            let s = trim_zeros(v, 4);
            // 至少兩位小數：$0.30，不是 $0.3。
            if s.split_once('.').is_some_and(|(_, d)| d.len() < 2) { format!("${v:.2}") } else { format!("${s}") }
        }
    }
}

/// 「$0.30 / $2.50」；兩個都免費就只寫一次。
pub fn price_pair(m: &ModelInfo) -> String {
    let (input, output) = (price_label(m.prompt_price_per_m), price_label(m.completion_price_per_m));
    if input == output { input } else { format!("{input} / {output}") }
}

fn trim_zeros(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

#[cfg(test)]
mod tests {
    use super::{context_label, price_label, short_name};
    use st_i18n::Lang;

    #[test]
    fn names_drop_the_provider_prefix() {
        assert_eq!(short_name("Google: Gemini 3.8 Flash"), "Gemini 3.8 Flash");
        assert_eq!(short_name("Auto Router"), "Auto Router");
        assert_eq!(short_name("Meta: Llama 4: Scout"), "Llama 4: Scout");
        assert_eq!(short_name("Odd: "), "Odd:");
    }

    #[test]
    fn context_lengths_are_compact() {
        for (n, s) in [(1_000_000, "1M"), (1_048_576, "1M"), (1_500_000, "1.5M"), (128_000, "128K"), (131_072, "131K"), (512, "512")] {
            assert_eq!(context_label(n), s);
        }
    }

    #[test]
    fn prices_keep_at_least_two_decimals() {
        st_i18n::scoped(Lang::ZhTw, || {
            for (v, s) in [(Some(0.3), "$0.30"), (Some(2.5), "$2.50"), (Some(0.042), "$0.042"), (Some(15.0), "$15.00"), (Some(0.0), "免費"), (None, "—"), (Some(-1.0), "—")] {
                assert_eq!(price_label(v), s);
            }
        });
    }
}
