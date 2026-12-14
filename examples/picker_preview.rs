//! Isolated model picker with synthetic data and no settings persistence.
//! Set both APPDATA and LOCALAPPDATA to temporary directories before running.
//! cargo run --example picker_preview -- [--kind chat|vision|decision] [--none]
//!   [--state loading|failed|loaded] [--empty-favorites] [--many]
//!   [--lang zh-TW|zh-CN|ja|en] [--size WxH] [--query TEXT]
//! Retry uses the application's normal model loading action.

#![allow(dead_code)] // The preview imports the shared application modules.

#[path = "../src/state.rs"]
mod state;

// Share the production picker and its UI modules without compiling the other windows.
#[path = "../src/ui"]
mod ui {
    mod anim;
    mod components;
    mod model_info;
    mod model_picker;
    mod provider;
    pub(super) mod theme;

    use std::borrow::Cow;
    use std::io::ErrorKind;
    use std::path::Path;

    use gpui::{AssetSource, Result, SharedString};

    pub(super) use model_picker::{ModelPicker, PickerKind, PickerRequest};

    const ASSET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

    pub(crate) struct Assets;

    impl AssetSource for Assets {
        fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
            let path = path.trim_start_matches('/');
            if let Some((_, bytes)) = provider::ASSETS.iter().find(|(name, _)| *name == path) {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
            if !path.strip_prefix("icons/").is_some_and(|icon| {
                Path::new(icon).file_name().is_some_and(|name| name == icon)
            }) {
                return Ok(None);
            }
            match std::fs::read(Path::new(ASSET_DIR).join(path)) {
                Ok(bytes) => Ok(Some(Cow::Owned(bytes))),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        }

        fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
            let prefix = prefix.trim_start_matches('/');
            let mut names: Vec<SharedString> = provider::ASSETS
                .iter()
                .map(|(path, _)| (*path).into())
                .collect();
            for entry in std::fs::read_dir(Path::new(ASSET_DIR).join("icons"))? {
                let entry = entry?;
                names.push(format!("icons/{}", entry.file_name().to_string_lossy()).into());
            }
            names.retain(|name| name.starts_with(prefix));
            Ok(names)
        }
    }
}

use anyhow::{Context as _, Result, anyhow, bail};
use gpui::*;
use gpui_component::Root;
use st_config::{Settings, UiLanguage};
use st_i18n::{Lang, tr};
use st_openrouter::ModelInfo;

use state::{AppState, ModelsState};
use ui::{ModelPicker, PickerKind, PickerRequest};

const CURRENT_CHAT: &str = "google/gemini-3.8-flash";
const CURRENT_DECISION: &str = "typesafe/jev-1.14";
const PROVIDERS: [&str; 20] = [
    "google",
    "openai",
    "anthropic",
    "deepseek",
    "qwen",
    "amazon",
    "cohere",
    "mistralai",
    "meta-llama",
    "microsoft",
    "x-ai",
    "perplexity",
    "nvidia",
    "minimax",
    "moonshotai",
    "z-ai",
    "bytedance",
    "nousresearch",
    "ai21",
    "ibm-granite",
];

struct Options {
    kind: PickerKind,
    none: bool,
    models: String,
    empty_favorites: bool,
    many: bool,
    language: UiLanguage,
    size: Size<Pixels>,
    query: String,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            kind: PickerKind::Chat { vision_only: false },
            none: false,
            models: "loaded".into(),
            empty_favorites: false,
            many: false,
            language: UiLanguage::System,
            size: size(px(880.), px(552.)),
            query: String::new(),
        };
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| anyhow!("Missing value for {flag}"))
            };
            match flag.as_str() {
                "--kind" => {
                    options.kind = match value()?.as_str() {
                        "chat" => PickerKind::Chat { vision_only: false },
                        "vision" => PickerKind::Chat { vision_only: true },
                        "decision" => PickerKind::Decision,
                        kind => bail!("Unknown picker kind {kind}"),
                    };
                }
                "--none" => options.none = true,
                "--state" => {
                    options.models = value()?;
                    if !matches!(options.models.as_str(), "loading" | "failed" | "loaded") {
                        bail!("Unknown model list state {}", options.models);
                    }
                }
                "--empty-favorites" => options.empty_favorites = true,
                "--many" => options.many = true,
                "--lang" => {
                    let tag = value()?;
                    let lang =
                        Lang::from_tag(&tag).ok_or_else(|| anyhow!("Unknown language {tag}"))?;
                    options.language = UiLanguage::ALL
                        .into_iter()
                        .find(|item| item.lang() == Some(lang))
                        .unwrap();
                }
                "--size" => {
                    let dimensions = value()?;
                    let (width, height) =
                        dimensions.split_once(['x', 'X']).context("Expected WxH")?;
                    options.size = size(
                        px(width.parse::<u32>()? as f32),
                        px(height.parse::<u32>()? as f32),
                    );
                }
                "--query" => options.query = value()?,
                _ => bail!("Unknown flag {flag}"),
            }
        }
        Ok(options)
    }
}

fn model(id: &str, name: &str, created: u64, vision: bool, input: f64, output: f64) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: name.into(),
        created: Some(created),
        vision,
        context_length: Some(1_000_000),
        prompt_price_per_m: Some(input),
        completion_price_per_m: Some(output),
        reasoning: None,
    }
}

fn fake_chat_models() -> Vec<ModelInfo> {
    vec![
        model(
            CURRENT_CHAT,
            "Google: Gemini 3.8 Flash",
            30,
            true,
            0.30,
            2.50,
        ),
        model(
            "google/gemini-3.5-flash-lite",
            "Google: Gemini 3.5 Flash Lite",
            18,
            true,
            0.10,
            0.40,
        ),
        model(
            "openai/gpt-5.6-luna",
            "OpenAI: GPT-5.6 Luna",
            29,
            true,
            1.25,
            10.0,
        ),
        model(
            "anthropic/claude-haiku-5.5",
            "Anthropic: Claude Haiku 5.5",
            24,
            true,
            1.0,
            5.0,
        ),
        model(
            "deepseek/deepseek-v4",
            "DeepSeek: DeepSeek V4",
            26,
            false,
            0.30,
            1.10,
        ),
        model(
            "qwen/qwen3.5-vl-72b",
            "Qwen: Qwen3.5 VL 72B",
            22,
            true,
            0.40,
            1.20,
        ),
    ]
}

fn fake_decision_models() -> Vec<ModelInfo> {
    vec![
        model(CURRENT_DECISION, "TypeSafe: Jev 1.14", 30, false, 0.042, 0.),
        model(
            "typesafe/jev-1.13",
            "TypeSafe: Jev 1.13",
            23,
            false,
            0.042,
            0.,
        ),
        model(
            "example/decider-free",
            "Example: Decider Free",
            10,
            false,
            0.,
            0.,
        ),
    ]
}

fn add_many_models(models: &mut Vec<ModelInfo>, kind: PickerKind) {
    let mut providers = PROVIDERS;
    if kind == PickerKind::Decision {
        providers[18..].copy_from_slice(&["typesafe", "example"]);
    }
    for index in models.len()..350 {
        let author = providers[index % providers.len()];
        models.push(model(
            &format!("{author}/preview-{index:03}"),
            &format!("{author}: Preview {index:03}"),
            (350 - index) as u64,
            kind != PickerKind::Decision && index % 4 != 0,
            0.15,
            0.60,
        ));
    }
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    st_i18n::set_current(options.language.resolve());
    Application::new().with_assets(ui::Assets).run(move |cx| {
        gpui_component::init(cx);
        ui::theme::apply(cx);
        state::set_component_locale(st_i18n::current());
        let settings = Settings {
            language: options.language,
            favorite_models: if options.empty_favorites {
                Vec::new()
            } else {
                [CURRENT_CHAT, "openai/gpt-5.6-luna", "deepseek/deepseek-v4", "anthropic/claude-haiku-5.5", "example/archived"]
                    .map(str::to_owned)
                    .to_vec()
            },
            ..Settings::default()
        };
        let request = PickerRequest {
            kind: options.kind,
            current: (!options.none).then(|| match options.kind {
                PickerKind::Chat { .. } => CURRENT_CHAT.into(),
                PickerKind::Decision => CURRENT_DECISION.into(),
            }),
            none_option: options.none.then(|| {
                let (title, subtitle) = match options.kind {
                    PickerKind::Chat { .. } => (
                        tr!(zh_tw: "使用預設模型", zh_cn: "使用默认模型", ja: "既定のモデルを使用", en: "Use default model"),
                        "Gemini 3.8 Flash",
                    ),
                    PickerKind::Decision => (
                        tr!(zh_tw: "未設定", zh_cn: "未设置", ja: "未設定", en: "Not set"),
                        "",
                    ),
                };
                (title.into(), subtitle.into())
            }),
        };
        // Construct the picker with a seeded catalog only. A failed fixture is applied
        // after construction so the automatic load-on-open rule cannot make a real request.
        let mut app_state = AppState::new(settings, None, None).without_persistence();
        let (catalog, mut models) = match options.kind {
            PickerKind::Chat { .. } => (&mut app_state.models, fake_chat_models()),
            PickerKind::Decision => (&mut app_state.decision_models, fake_decision_models()),
        };
        if options.many {
            add_many_models(&mut models, options.kind);
        }
        *catalog = ModelsState::Loaded(models);
        let state = cx.new(|_| app_state);
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(options.size, cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("Piculet Picker Preview".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_min_size: Some(size(px(720.), px(472.))),
            focus: false,
            ..Default::default()
        };
        cx.open_window(window_options, |window, cx| {
            window.on_window_should_close(cx, |_, cx| { cx.quit(); true });
            let picker = cx.new(|cx| ModelPicker::new(state.clone(), request, window, cx));
            cx.subscribe(&picker, |_, event, cx| {
                eprintln!("{event:?}");
                cx.quit();
            }).detach();
            if options.models != "loaded" {
                state.update(cx, |state, cx| {
                    let models = match options.kind {
                        PickerKind::Chat { .. } => &mut state.models,
                        PickerKind::Decision => &mut state.decision_models,
                    };
                    *models = if options.models == "loading" {
                        ModelsState::Loading
                    } else {
                        ModelsState::Failed(tr!(
                            zh_tw: "無法連線至 OpenRouter。",
                            zh_cn: "无法连接至 OpenRouter。",
                            ja: "OpenRouter に接続できません。",
                            en: "Could not connect to OpenRouter.",
                        ).into())
                    };
                    cx.notify();
                });
            }
            picker.update(cx, |picker, cx| picker.preview_query(&options.query, window, cx));
            cx.new(|cx| Root::new(picker, window, cx))
        }).expect("Open picker preview");
    });
    Ok(())
}
