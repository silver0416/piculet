//! 模型供應商（OpenRouter id 斜線前那段）的名稱與圖示。

use gpui::SharedString;
use st_config::Translator;

macro_rules! provider_assets {
    ($($name:literal),* $(,)?) => {
        &[$(
            (
                concat!("providers/", $name, ".svg"),
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/providers/", $name, ".svg")) as &[u8],
            ),
        )*]
    };
}

/// 內嵌的供應商圖示（單色 SVG，`assets/providers/*.svg`），由 [`super::Assets`] 提供。
pub static ASSETS: &[(&str, &[u8])] = provider_assets![
    "antgroup",
    "anthropic",
    "aws",
    "baidu",
    "baseten",
    "bytedance",
    "cloudflare",
    "cohere",
    "deepseek",
    "fireworks",
    "google",
    "ibm",
    "inference",
    "ling",
    "liquid",
    "meta",
    "microsoft",
    "minimax",
    "mistral",
    "moonshot",
    "morph",
    "nvidia",
    "openai",
    "openrouter",
    "perceptron",
    "perplexity",
    "qwen",
    "reflection",
    "reka",
    "relace",
    "sakana",
    "stepfun",
    "tencent",
    "together",
    "typesafeai",
    "upstage",
    "xai",
    "xiaomimimo",
    "zai",
];

/// 供應商代號：「google/gemini-3.8-flash」→「google」。OpenRouter 的變體前綴 `~` 去掉。沒有斜線時是 None。
/// 翻譯服務是提供它的公司，圖示與搜尋才對得上。
pub fn slug(model_id: &str) -> Option<&str> {
    if let Some(translator) = Translator::from_model(model_id) {
        return Some(match translator {
            Translator::Google => "google",
            Translator::Microsoft => "microsoft",
        });
    }
    let (provider, _) = model_id.split_once('/')?;
    Some(provider.trim_start_matches('~')).filter(|p| !p.is_empty())
}

/// 供應商顯示名稱：「x-ai」→「xAI」。不認得的把代號以 `-` 斷字、字首大寫。名稱不翻譯。
pub fn name(slug: &str) -> SharedString {
    let known = match slug.to_ascii_lowercase().as_str() {
        "aion-labs" => Some("AionLabs"),
        "amazon" => Some("Amazon"),
        "antdigital" => Some("Ant Digital"),
        "anthropic" | "claude" => Some("Anthropic"),
        "aws" => Some("AWS"),
        "azure" => Some("Azure"),
        "baidu" => Some("Baidu"),
        "baseten" => Some("Baseten"),
        "bytedance" => Some("ByteDance"),
        "bytedance-seed" => Some("ByteDance Seed"),
        "cloudflare" => Some("Cloudflare"),
        "cognitivecomputations" => Some("Cognitive Computations"),
        "cohere" => Some("Cohere"),
        "deepseek" => Some("DeepSeek"),
        "elorian" => Some("Elorian"),
        "fireworks" => Some("Fireworks AI"),
        "google" | "google-vertex" => Some("Google"),
        "gryphe" => Some("Gryphe"),
        "heygen" => Some("HeyGen"),
        "ibm" | "ibm-granite" => Some("IBM"),
        "inclusionai" => Some("inclusionAI"),
        "inference" | "inference-net" => Some("Inference.net"),
        "jaredpalmer" => Some("Jared Palmer"),
        "kt" => Some("KT"),
        "liquid" => Some("Liquid AI"),
        "meta" | "meta-llama" => Some("Meta"),
        "microsoft" => Some("Microsoft"),
        "minimax" => Some("MiniMax"),
        "mistral" | "mistralai" => Some("Mistral AI"),
        "moonshot" | "moonshotai" => Some("Moonshot AI"),
        "morph" => Some("Morph"),
        "motif-technologies" => Some("Motif Technologies"),
        "nace-ai" => Some("Nace.AI"),
        "nousresearch" | "nous-research" => Some("Nous Research"),
        "nvidia" => Some("NVIDIA"),
        "openai" | "openai-chatgpt" => Some("OpenAI"),
        "openrouter" => Some("OpenRouter"),
        "parallel" => Some("Parallel"),
        "particle-ai" => Some("Particle AI"),
        "perceptron" => Some("Perceptron"),
        "perplexity" => Some("Perplexity"),
        "prism-ml" => Some("PrismML"),
        "qwen" | "alibaba" => Some("Qwen"),
        "radixark" => Some("RadixArk"),
        "recursive" => Some("Recursive"),
        "reflection" => Some("Reflection"),
        "reka" | "rekaai" => Some("Reka"),
        "relace" => Some("Relace"),
        "respan" => Some("Respan"),
        "ricursiveai" => Some("Ricursive"),
        "sakana" => Some("Sakana AI"),
        "sao10k" => Some("Sao10K"),
        "scaledown" => Some("ScaleDown"),
        "stepfun" => Some("StepFun"),
        "tencent" | "hunyuan" => Some("Tencent"),
        "thedrummer" => Some("TheDrummer"),
        "thinkingmachines" => Some("Thinking Machines"),
        "tngtech" => Some("TNG"),
        "together" | "togethercomputer" => Some("Together AI"),
        "typesafe" | "typesafeai" => Some("TypeSafe"),
        "unbiased" => Some("Unbiased"),
        "upstage" => Some("Upstage"),
        "writer" => Some("Writer"),
        "x-ai" | "xai" => Some("xAI"),
        "xiaomi" | "mimo" => Some("Xiaomi"),
        "z-ai" | "zai" => Some("Z.AI"),
        _ => None,
    };

    if let Some(official) = known {
        SharedString::from(official)
    } else {
        title_case_slug(slug).into()
    }
}

/// 供應商圖示的資源路徑（給 `svg().path(..)`）；沒有圖示時 None，畫面改顯示名稱第一個字。
pub fn logo(slug: &str) -> Option<&'static str> {
    match slug.to_ascii_lowercase().as_str() {
        "amazon" | "aws" => Some("providers/aws.svg"),
        "antdigital" => Some("providers/antgroup.svg"),
        "anthropic" | "claude" => Some("providers/anthropic.svg"),
        "baidu" => Some("providers/baidu.svg"),
        "baseten" => Some("providers/baseten.svg"),
        "bytedance" | "bytedance-seed" => Some("providers/bytedance.svg"),
        "cloudflare" => Some("providers/cloudflare.svg"),
        "cohere" => Some("providers/cohere.svg"),
        "deepseek" => Some("providers/deepseek.svg"),
        "fireworks" => Some("providers/fireworks.svg"),
        "google" | "google-vertex" => Some("providers/google.svg"),
        "ibm" | "ibm-granite" => Some("providers/ibm.svg"),
        "inclusionai" => Some("providers/ling.svg"),
        "inference" | "inference-net" => Some("providers/inference.svg"),
        "liquid" => Some("providers/liquid.svg"),
        "meta" | "meta-llama" => Some("providers/meta.svg"),
        "microsoft" | "azure" => Some("providers/microsoft.svg"),
        "minimax" => Some("providers/minimax.svg"),
        "mistral" | "mistralai" => Some("providers/mistral.svg"),
        "moonshot" | "moonshotai" => Some("providers/moonshot.svg"),
        "morph" => Some("providers/morph.svg"),
        "nvidia" => Some("providers/nvidia.svg"),
        "openai" | "openai-chatgpt" => Some("providers/openai.svg"),
        "openrouter" => Some("providers/openrouter.svg"),
        "perceptron" => Some("providers/perceptron.svg"),
        "perplexity" => Some("providers/perplexity.svg"),
        "qwen" | "alibaba" => Some("providers/qwen.svg"),
        "reflection" => Some("providers/reflection.svg"),
        "reka" | "rekaai" => Some("providers/reka.svg"),
        "relace" => Some("providers/relace.svg"),
        "sakana" => Some("providers/sakana.svg"),
        "stepfun" => Some("providers/stepfun.svg"),
        "tencent" | "hunyuan" => Some("providers/tencent.svg"),
        "together" | "togethercomputer" => Some("providers/together.svg"),
        "typesafe" | "typesafeai" => Some("providers/typesafeai.svg"),
        "upstage" => Some("providers/upstage.svg"),
        "x-ai" | "xai" => Some("providers/xai.svg"),
        "xiaomi" | "mimo" => Some("providers/xiaomimimo.svg"),
        "z-ai" | "zai" => Some("providers/zai.svg"),
        _ => None,
    }
}

fn title_case_slug(slug: &str) -> String {
    slug.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut word = first.to_uppercase().to_string();
                    word.push_str(chars.as_str());
                    word
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui::AssetSource;

    use super::{ASSETS, logo, name, slug};
    use crate::ui::Assets;
    use st_config::Translator;

    const LOGO_SLUGS: &[&str] = &[
        "amazon",
        "antdigital",
        "anthropic",
        "aws",
        "azure",
        "baidu",
        "baseten",
        "bytedance",
        "bytedance-seed",
        "claude",
        "cloudflare",
        "cohere",
        "deepseek",
        "fireworks",
        "google",
        "google-vertex",
        "hunyuan",
        "ibm",
        "ibm-granite",
        "inclusionai",
        "inference",
        "inference-net",
        "liquid",
        "meta",
        "meta-llama",
        "microsoft",
        "mimo",
        "minimax",
        "mistral",
        "mistralai",
        "moonshot",
        "moonshotai",
        "morph",
        "nvidia",
        "openai",
        "openai-chatgpt",
        "openrouter",
        "perceptron",
        "perplexity",
        "qwen",
        "alibaba",
        "reflection",
        "reka",
        "rekaai",
        "relace",
        "sakana",
        "stepfun",
        "tencent",
        "together",
        "togethercomputer",
        "typesafe",
        "typesafeai",
        "upstage",
        "x-ai",
        "xai",
        "xiaomi",
        "z-ai",
        "zai",
    ];

    #[test]
    fn every_logo_path_is_embedded_and_valid_svg() {
        let mut asset_paths = HashSet::new();
        for &(path, bytes) in ASSETS {
            assert!(asset_paths.insert(path), "重複的供應商圖示資源：{path}");
            assert!(bytes.len() <= 12 * 1024, "圖示超過 12 KB：{path} ({} B)", bytes.len());

            let text = std::str::from_utf8(bytes)
                .unwrap_or_else(|e| panic!("圖示不是合法 UTF-8：{path}: {e}"));
            let trimmed = text.trim_start();
            assert!(trimmed.starts_with("<svg"), "圖示沒有以 <svg 開頭：{path}");
            assert!(trimmed.contains("viewBox="), "圖示缺少 viewBox：{path}");
            assert!(trimmed.contains(r#"fill="currentColor""#), "圖示缺少 fill=\"currentColor\"：{path}");

            let lower = trimmed.to_ascii_lowercase();
            assert!(!lower.contains("<script"), "圖示不可含 <script：{path}");
            assert!(!lower.contains("<style"), "圖示不可含 <style：{path}");
            assert!(!lower.contains("style="), "圖示不可含內聯 style：{path}");
            assert!(!lower.contains("<title"), "圖示不可含 <title：{path}");
            assert!(!lower.contains("opacity"), "單色圖示不可含透明度分層：{path}");

            let without_xmlns = trimmed.replace(r#"xmlns="http://www.w3.org/2000/svg""#, "");
            assert!(
                !without_xmlns.to_ascii_lowercase().contains("http"),
                "圖示含外部連結：{path}"
            );

            let loaded = Assets.load(path).unwrap();
            assert_eq!(loaded.as_deref(), Some(bytes), "Assets 無法載入 {path}");
        }

        let mut referenced = HashSet::new();
        for &s in LOGO_SLUGS {
            let path = logo(s).unwrap_or_else(|| panic!("預期 {s} 有圖示"));
            assert!(asset_paths.contains(path), "logo({s:?}) 回傳的路徑不在 ASSETS 裡：{path}");
            referenced.insert(path);
        }

        for &path in &asset_paths {
            assert!(referenced.contains(path), "ASSETS 裡的 {path} 沒有任何供應商對應");
        }

        // 確認共用圖示與未收錄供應商
        assert_eq!(logo("meta"), logo("meta-llama"));
        assert_eq!(logo("bytedance"), logo("bytedance-seed"));
        assert_eq!(logo("x-ai"), logo("xai"));
        assert_eq!(logo("OPENAI"), logo("openai"));
        assert_eq!(logo("aion-labs"), None);
        assert_eq!(logo("nousresearch"), None);
        assert_eq!(logo("unknown-provider"), None);
    }

    #[test]
    fn slug_extracts_provider_and_strips_tilde() {
        assert_eq!(slug("google/gemini-3.8-flash"), Some("google"));
        assert_eq!(slug("~google/gemini-hydrogen-latest"), Some("google"));
        assert_eq!(slug("~~openai/gpt-6"), Some("openai"));
        assert_eq!(slug("x-ai/grok-4.7:batch"), Some("x-ai"));
        assert_eq!(slug("meta-llama/llama-4/extra"), Some("meta-llama"));
        assert_eq!(slug("no-slash"), None);
        assert_eq!(slug(""), None);
        assert_eq!(slug("/model"), None);
        assert_eq!(slug("~/model"), None);
        for translator in Translator::ALL {
            assert!(slug(translator.id()).and_then(logo).is_some(), "{translator:?} 沒有圖示");
        }
    }

    #[test]
    fn name_returns_official_names_and_title_cases_unknown() {
        for (input, expected) in [
            ("openai", "OpenAI"),
            ("anthropic", "Anthropic"),
            ("google", "Google"),
            ("meta", "Meta"),
            ("meta-llama", "Meta"),
            ("mistralai", "Mistral AI"),
            ("deepseek", "DeepSeek"),
            ("qwen", "Qwen"),
            ("x-ai", "xAI"),
            ("microsoft", "Microsoft"),
            ("nvidia", "NVIDIA"),
            ("moonshotai", "Moonshot AI"),
            ("z-ai", "Z.AI"),
            ("typesafe", "TypeSafe"),
            ("inclusionai", "inclusionAI"),
            ("inference-net", "Inference.net"),
            ("nace-ai", "Nace.AI"),
            ("bytedance-seed", "ByteDance Seed"),
            ("ibm-granite", "IBM"),
            ("togethercomputer", "Together AI"),
            ("OpenAI", "OpenAI"),
            ("X-AI", "xAI"),
        ] {
            assert_eq!(name(input).as_ref(), expected, "slug={input}");
        }

        assert_eq!(name("acme-ai-lab").as_ref(), "Acme Ai Lab");
        assert_eq!(name("single").as_ref(), "Single");
        assert_eq!(name("foo--bar").as_ref(), "Foo Bar");
        assert_eq!(name("").as_ref(), "");
    }
}
