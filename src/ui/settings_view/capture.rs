//! 「擷取」頁：傳送內容；影像（有任何一處送截圖時）；文字辨識（有任何一處送文字時）。

use super::*;
use crate::state::{OcrInstall, PADDLE_DOWNLOAD_BYTES, PaddleState};
use st_config::OcrEngine;
use st_ocr::OcrLanguage;

const SEND_MODES: [SendMode; 2] = [SendMode::Image, SendMode::Text];
const ENGINES: [OcrEngine; 2] = [OcrEngine::Windows, OcrEngine::Paddle];
/// 截圖最大邊長的選項（0 = 原始大小）。
const MAX_EDGES: [u32; 5] = [1280, 1600, 1920, 2560, 0];
/// 由 PNG 改成 JPEG 時的品質。
const DEFAULT_JPEG_QUALITY: u8 = 85;

/// 辨識引擎還不能用的原因：PaddleOCR 的模型沒有下載（或下載失敗）、Windows 一個辨識語言都沒有。
pub(super) fn engine_problem(state: &AppState) -> Option<&'static str> {
    match state.settings.ocr.engine {
        OcrEngine::Paddle => {
            matches!(state.paddle, PaddleState::NotInstalled | PaddleState::Failed(_)).then(|| {
                tr!(
                    zh_tw: "PaddleOCR 模型檔案尚未下載",
                    zh_cn: "PaddleOCR 模型文件尚未下载",
                    ja: "PaddleOCR のモデルファイルがダウンロードされていません",
                    en: "PaddleOCR model files aren't downloaded",
                )
            })
        }
        OcrEngine::Windows => state.ocr_languages.is_empty().then(no_language_message),
    }
}

fn no_language_message() -> &'static str {
    tr!(
        zh_tw: "Windows 未安裝辨識語言",
        zh_cn: "Windows 未安装识别语言",
        ja: "Windows に認識言語がインストールされていません",
        en: "No Windows recognition language is installed",
    )
}

fn engine_label(engine: OcrEngine) -> &'static str {
    match engine {
        OcrEngine::Windows => words::windows_ocr(),
        OcrEngine::Paddle => "PaddleOCR",
    }
}

/// 辨識語言選單的「自動（日本語）」：括號裡是照介面語言 `ui` 會用的已安裝語言；一個都沒有就只寫「自動」。
fn auto_label(languages: &[OcrLanguage], ui: Lang) -> String {
    let now = st_ocr::resolve_windows_language("", ui, languages)
        .and_then(|tag| languages.iter().find(|l| l.tag == tag).map(|l| l.name.clone()));
    match now {
        Some(name) => tr!(
            zh_tw: format!("自動（{name}）"),
            zh_cn: format!("自动（{name}）"),
            ja: format!("自動（{name}）"),
            en: format!("Auto ({name})"),
        ),
        None => tr!(zh_tw: "自動", zh_cn: "自动", ja: "自動", en: "Auto").to_string(),
    }
}

/// 辨識語言選單的一項。
#[derive(Clone, Debug, PartialEq)]
enum LanguageItem {
    /// 自動（設定是空字串）。
    Auto,
    /// 已安裝的語言：tag 與 Windows 給的名稱。
    Installed { tag: String, name: String },
    /// 四種介面語言之一，Windows 還沒裝（點了就安裝）。
    Missing(Lang),
}

/// 選單的項目：自動 → 四種語言（裝了的用已安裝的那一個，同一種語言裝了好幾個時取第一個）→ 其他已安裝的語言。
fn language_items(languages: &[OcrLanguage]) -> Vec<LanguageItem> {
    let installed = |l: &OcrLanguage| LanguageItem::Installed { tag: l.tag.clone(), name: l.name.clone() };
    let mut out = vec![LanguageItem::Auto];
    let mut shown = vec![false; languages.len()];
    for lang in Lang::ALL {
        match languages.iter().position(|l| Lang::from_tag(&l.tag) == Some(lang)) {
            Some(i) => {
                shown[i] = true;
                out.push(installed(&languages[i]));
            }
            None => out.push(LanguageItem::Missing(lang)),
        }
    }
    out.extend(languages.iter().zip(&shown).filter(|(_, shown)| !**shown).map(|(l, _)| installed(l)));
    out
}

/// 多語言辨識時按鈕上的字：所有已安裝的語言。
fn all_languages_label(languages: &[OcrLanguage]) -> String {
    if languages.is_empty() {
        return words::not_set().into();
    }
    let names: Vec<&str> = languages.iter().map(|l| l.name.as_str()).collect();
    names.join(tr!(zh_tw: "、", zh_cn: "、", ja: "、", en: ", "))
}

/// 位元組換成「12.3 MB」（1 MB = 1024 × 1024，和檔案總管一樣）。
fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

impl SettingsView {
    /// 決策模型的名稱在清單裡：只有用得到（多語言辨識）時才載入。
    pub(super) fn load_decision_models(&self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let ocr = &state.settings.ocr;
        if recognizes_text(&state.settings)
            && ocr.engine == OcrEngine::Windows
            && ocr.windows_all
            && state.decision_models == ModelsState::NotLoaded
        {
            self.state.update(cx, |s, cx| s.load_decision_models(cx));
        }
    }

    pub(super) fn render_capture(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let settings = &self.state.read(cx).settings;
        let selected = SEND_MODES.iter().position(|m| *m == settings.ocr.send).unwrap_or(0);
        let (images, texts) = (sends_image(settings), recognizes_text(settings));
        // 翻譯服務只收文字、覆蓋原文要文字的位置：沒得選，直接寫出實際送的是什麼。設定的值留著，換回來時照舊。
        let settled = send_unused(settings);
        let on_send = cx.listener(|this, ix: &usize, _, cx| {
            let send = SEND_MODES[*ix];
            this.set(cx, |st| st.ocr.send = send);
            this.load_decision_models(cx);
        });
        let send = match settled {
            Some(reason) => settled_value(reason, send_mode_label(SendMode::Text)).into_any_element(),
            None => Seg::new("send-mode", SEND_MODES.map(send_mode_label))
                .selected(selected)
                .width(CONTROL_W)
                .on_change(move |ix, window, cx| on_send(&ix, window, cx))
                .into_any_element(),
        };
        let image = Reveal::new("image-group", images)
            .show(window, cx, |window, cx| self.render_image_group(window, cx).into_any_element());
        let text = Reveal::new("text-group", texts)
            .show(window, cx, |window, cx| self.render_text_group(window, cx).into_any_element());
        PageView::new(div().flex().flex_col().child(row(send_title(), send)).children(image).children(text))
    }

    // ───────────────────────── 影像 ─────────────────────────

    fn render_image_group(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let capture = self.state.read(cx).settings.capture.clone();
        // 設定檔裡是清單外的值：選最接近的一個顯示。
        let edge = MAX_EDGES.iter().position(|e| *e == capture.max_edge).unwrap_or_else(|| {
            (0..MAX_EDGES.len())
                .filter(|i| MAX_EDGES[*i] != 0)
                .min_by_key(|i| MAX_EDGES[*i].abs_diff(capture.max_edge))
                .unwrap_or(0)
        });
        let png = capture.jpeg_quality == 0;
        let quality = if png { DEFAULT_JPEG_QUALITY } else { capture.jpeg_quality };
        let st = self.state.clone();
        let edges = MAX_EDGES.map(|e| match e {
            0 => SharedString::from(tr!(zh_tw: "原始", zh_cn: "原始", ja: "元のサイズ", en: "Original")),
            e => e.to_string().into(),
        });
        let edges = Seg::new("max-edge", edges).selected(edge).mono().width(320.).on_change({
            let st = st.clone();
            move |ix, _, cx| st.update(cx, |s, cx| s.update_settings(cx, |c| c.capture.max_edge = MAX_EDGES[ix]))
        });
        let format = Seg::new("format", ["JPEG", "PNG"]).selected(usize::from(png)).width(168.).on_change({
            let st = st.clone();
            move |ix, _, cx| {
                let quality = if ix == 1 { 0 } else { DEFAULT_JPEG_QUALITY };
                st.update(cx, |s, cx| s.update_settings(cx, |c| c.capture.jpeg_quality = quality));
            }
        });
        let jpeg = Reveal::new("jpeg-quality-row", !png).show(window, cx, |_, _| {
            let quality = Stepper::new("jpeg-quality", quality.to_string(), quality > 40, quality < 100).on_step(
                move |dir, _, cx| {
                    st.update(cx, |s, cx| {
                        s.update_settings(cx, |c| {
                            c.capture.jpeg_quality = (c.capture.jpeg_quality as i32 + dir * 5).clamp(40, 100) as u8;
                        })
                    });
                },
            );
            row(tr!(zh_tw: "JPEG 品質", zh_cn: "JPEG 质量", ja: "JPEG 品質", en: "JPEG quality"), quality)
                .into_any_element()
        });
        group(group_title(tr!(zh_tw: "影像", zh_cn: "图像", ja: "画像", en: "Image")), false)
            .child(row(
                tr!(
                    zh_tw: "最大邊長（px）",
                    zh_cn: "最大边长（px）",
                    ja: "最大辺（px）",
                    en: "Max dimension (px)",
                ),
                edges,
            ))
            .child(row(tr!(zh_tw: "影像格式", zh_cn: "图像格式", ja: "画像形式", en: "Image format"), format))
            .children(jpeg)
    }

    // ───────────────────────── 文字辨識 ─────────────────────────

    fn render_text_group(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let engine = self.state.read(cx).settings.ocr.engine;
        let on_engine = cx.listener(|this, ix: &usize, _, cx| {
            let engine = ENGINES[*ix];
            this.set(cx, |st| st.ocr.engine = engine);
            this.load_decision_models(cx);
        });
        let seg = Seg::new("ocr-engine", ENGINES.map(engine_label))
            // 中日文的辨識比 Windows 內建準確，也一次認得多種語言。
            .tag(1, tr!(zh_tw: "推薦", zh_cn: "推荐", ja: "推奨", en: "Recommended"))
            .selected(ENGINES.iter().position(|e| *e == engine).unwrap_or(0))
            .width(CONTROL_W)
            .on_change(move |ix, window, cx| on_engine(&ix, window, cx));
        let windows = Reveal::new("windows-engine", engine == OcrEngine::Windows)
            .show(window, cx, |window, cx| self.render_windows_engine(window, cx).into_any_element());
        let paddle = Reveal::new("paddle-engine", engine == OcrEngine::Paddle)
            .show(window, cx, |window, cx| self.render_paddle_engine(window, cx).into_any_element());
        group(group_title(text_recognition_title()), false)
            .child(row(
                tr!(zh_tw: "辨識引擎", zh_cn: "识别引擎", ja: "認識エンジン", en: "Recognition engine"),
                seg,
            ))
            .children(windows)
            .children(paddle)
    }

    /// Windows 內建引擎：辨識語言（沒裝的在選單裡點了就安裝）、安裝的進度與錯誤、多語言辨識與它的決策模型。
    fn render_windows_engine(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let setting = state.settings.ocr.windows_language.clone();
        let all = state.settings.ocr.windows_all;
        let languages = state.ocr_languages.clone();
        let install = state.ocr_install.clone();
        let decision = state.settings.ocr.decision_model.clone();
        let decision_name = decision_title(state, &decision);
        // 全部都用翻譯服務、沒有金鑰：決策模型呼叫不了，實際用的是本機規則。
        let no_key = state.settings.api_key.trim().is_empty() && !needs_api_key(&state.settings);
        let name_of = |tag: &str| languages.iter().find(|l| l.tag == tag).map(|l| l.name.clone());

        let value = if all {
            all_languages_label(&languages)
        } else if setting.is_empty() {
            auto_label(&languages, st_i18n::current())
        } else {
            name_of(&setting).unwrap_or_else(|| setting.clone())
        };
        let installing = match &install {
            OcrInstall::Installing(lang) => Some(*lang),
            _ => None,
        };
        // 指定的語言已經移除，或一個都沒有；安裝中就先不說。
        let problem = if installing.is_some() {
            None
        } else if languages.is_empty() {
            Some(no_language_message().to_string())
        } else if !all && !setting.is_empty() && name_of(&setting).is_none() {
            Some(tr!(
                zh_tw: format!("辨識語言「{setting}」未安裝"),
                zh_cn: format!("识别语言“{setting}”未安装"),
                ja: format!("認識言語「{setting}」はインストールされていません"),
                en: format!("Recognition language \"{setting}\" isn't installed"),
            ))
        } else {
            None
        };

        let menu = self.dropdown(
            MenuId::OcrLanguage,
            Select::new("ocr-language", value).dim(all),
            |this, _, cx| this.open_menu(MenuId::OcrLanguage, cx),
            |window, cx| {
                let items = language_items(&languages)
                    .into_iter()
                    .map(|item| self.language_menu_item(item, &languages, &setting, all, installing, cx))
                    .collect();
                self.menu_list(items, window, cx)
            },
            window,
            cx,
        );
        let windows_settings = Btn::new("open-windows-language")
            .round()
            .icon(Icon::ExternalLink)
            .tooltip(tr!(
                zh_tw: "Windows 語言設定",
                zh_cn: "Windows 语言设置",
                ja: "Windows の言語設定",
                en: "Windows language settings",
            ))
            .on_click(|_, _, cx| cx.open_url("ms-settings:regionlanguage"));
        let st = self.state.clone();
        let all_switch = Switch::new("ocr-windows-all", all).on_toggle(cx.listener(move |this, on: &bool, _, cx| {
            let on = *on;
            st.update(cx, |s, cx| s.update_settings(cx, |c| c.ocr.windows_all = on));
            this.load_decision_models(cx);
        }));
        let decision_row = Reveal::new("decision-model-row", all).show(window, cx, |_, cx| {
            if no_key {
                return row(decision_model_label(), settled_value(missing_key_label(), words::local_rule()))
                    .into_any_element();
            }
            let button = Select::new("decision-model", decision_name)
                .leading(provider_glyph(&decision, 15.0))
                .screen()
                .on_click(cx.listener(|this, _, window, cx| this.open_picker(PickTarget::Decision, window, cx)));
            row(decision_model_label(), button).into_any_element()
        });

        div()
            .child(row(
                tr!(zh_tw: "辨識語言", zh_cn: "识别语言", ja: "認識言語", en: "Recognition language"),
                div().flex().items_center().gap(px(SPACE_2)).child(windows_settings).child(menu),
            ))
            .children(reveal_error("ocr-language-error", problem, window, cx))
            .children(self.render_install(install, window, cx))
            .child(row(
                tr!(
                    zh_tw: "多語言辨識",
                    zh_cn: "多语言识别",
                    ja: "多言語認識",
                    en: "Multilingual recognition",
                ),
                all_switch,
            ))
            .children(decision_row)
    }

    /// 多語言辨識開著（`locked`）時不能指定語言，沒裝的照樣可以安裝；安裝中時其他沒裝的不能點。
    fn language_menu_item(
        &self,
        item: LanguageItem,
        languages: &[OcrLanguage],
        setting: &str,
        locked: bool,
        installing: Option<Lang>,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let lang = match item {
            LanguageItem::Missing(lang) => lang,
            LanguageItem::Auto | LanguageItem::Installed { .. } => {
                let (tag, name) = match item {
                    LanguageItem::Installed { tag, name } => (tag, name),
                    _ => (String::new(), auto_label(languages, st_i18n::current())),
                };
                return MenuItem {
                    label: name.into(),
                    selected: !locked && tag == setting,
                    mark: None,
                    on_pick: (!locked).then(|| -> menu::PickHandler {
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.close_menu(window, cx);
                            let tag = tag.clone();
                            this.set(cx, |st| st.ocr.windows_language = tag);
                        }))
                    }),
                };
            }
        };
        let mark = if installing == Some(lang) {
            spinner(("ocr-install-item", lang as usize), 14.0, PRIMARY)
        } else {
            let text = tr!(zh_tw: "未安裝", zh_cn: "未安装", ja: "未インストール", en: "Not installed");
            badge(text, BadgeKind::Quiet).into_any_element()
        };
        MenuItem {
            label: lang.native_name().into(),
            selected: false,
            mark: Some(mark),
            on_pick: installing.is_none().then(|| -> menu::PickHandler {
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.close_menu(window, cx);
                    this.state.update(cx, |s, cx| s.install_ocr_language(lang, cx));
                }))
            }),
        }
    }

    /// 安裝辨識語言的進度或失敗原因。
    fn render_install(&self, install: OcrInstall, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let install = (install != OcrInstall::Idle).then_some(install);
        reveal_some("ocr-install", install, window, cx, |install, _, cx| match install {
            OcrInstall::Failed { lang, message } => {
                // 訊息本身已是完整的一句（例如「文字辨識語言安裝失敗（…）」），前面標明是哪個語言。
                let name = lang.native_name();
                let text = tr!(
                    zh_tw: format!("{name}：{message}"),
                    zh_cn: format!("{name}：{message}"),
                    ja: format!("{name}：{message}"),
                    en: format!("{name}: {message}"),
                );
                let retry = Btn::new("ocr-install-retry").icon(Icon::RefreshCw).label(words::retry()).on_click(
                    cx.listener(move |this, _, _, cx| this.state.update(cx, |s, cx| s.install_ocr_language(lang, cx))),
                );
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_4))
                    .pb(px(10.))
                    .child(field_error(text).flex_1().min_w_0())
                    .child(retry)
                    .into_any_element()
            }
            OcrInstall::Installing(lang) => {
                let name = lang.native_name();
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(SPACE_2))
                    .pb(px(14.))
                    .child(spinner("ocr-install-spin", 14.0, PRIMARY))
                    .child(div().text_size(px(FS_SM)).text_color(TEXT).child(tr!(
                        zh_tw: format!("正在安裝{name}…"),
                        zh_cn: format!("正在安装{name}…"),
                        ja: format!("{name}をインストール中…"),
                        en: format!("Installing {name}…"),
                    )))
                    .into_any_element()
            }
            OcrInstall::Idle => div().into_any_element(),
        })
    }

    /// PaddleOCR：模型檔案的狀態與按鈕，下載中多一條進度，失敗時是原因。
    fn render_paddle_engine(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let paddle = self.state.read(cx).paddle.clone();
        let st = self.state.clone();
        let download = {
            let st = st.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| st.update(cx, |s, cx| s.download_paddle(cx))
        };
        let status = |text: SharedString| div().text_size(px(FS_SM)).text_color(TEXT_DIM).child(text);
        let control = div().flex().items_center().gap(px(SPACE_3));
        let control = match &paddle {
            PaddleState::NotInstalled | PaddleState::Failed(_) => {
                let label = match PADDLE_DOWNLOAD_BYTES {
                    // 這個建置沒有 PaddleOCR。
                    0 => download_label().to_string(),
                    n => format!("{} ({:.0} MB)", download_label(), n as f64 / 1_048_576.0),
                };
                control
                    .child(status(tr!(zh_tw: "未下載", zh_cn: "未下载", ja: "未ダウンロード", en: "Not downloaded").into()))
                    .child(Btn::new("paddle-download").icon(Icon::Download).label(label).on_click(download.clone()))
            }
            PaddleState::Downloading { done, total } => control
                .child(mono(status(if *total > 0 {
                    format!("{} / {}", mb(*done), mb(*total)).into()
                } else {
                    mb(*done).into()
                })))
                .child(
                    Btn::new("paddle-cancel")
                        .icon(Icon::X)
                        .label(words::cancel())
                        .on_click(move |_, _, cx| st.update(cx, |s, cx| s.cancel_paddle_download(cx))),
                ),
            PaddleState::Installed => control
                .child(icon(Icon::CircleCheck, ICON_SIZE, PRIMARY))
                .child(status(tr!(zh_tw: "已下載", zh_cn: "已下载", ja: "ダウンロード済み", en: "Downloaded").into()))
                .child(
                    Btn::new("paddle-remove")
                        .icon(Icon::Trash)
                        .label(delete_label())
                        .on_click(move |_, _, cx| st.update(cx, |s, cx| s.remove_paddle(cx))),
                ),
        };
        let fraction = match &paddle {
            PaddleState::Downloading { done, total } if *total > 0 => Some((*done as f64 / *total as f64) as f32),
            PaddleState::Downloading { .. } => Some(0.0),
            _ => None,
        };
        let progress = reveal_some("paddle-progress", fraction, window, cx, |fraction, window, cx| {
            let fraction = glide("paddle-fraction", fraction, anim::EXPAND, window, cx);
            div().pb(px(14.)).child(progress_bar(fraction)).into_any_element()
        });
        let failure = match paddle {
            PaddleState::Failed(message) => Some(message),
            _ => None,
        };
        let failure = reveal_error("paddle-error", failure, window, cx);
        div()
            .child(row(tr!(zh_tw: "模型檔案", zh_cn: "模型文件", ja: "モデルファイル", en: "Model files"), control))
            .children(progress)
            .children(failure)
    }
}

fn download_label() -> &'static str {
    tr!(zh_tw: "下載", zh_cn: "下载", ja: "ダウンロード", en: "Download")
}

#[cfg(test)]
mod tests {
    // 不用 `use super::*`：會把 gpui 的 `test` 巨集帶進來蓋掉標準的 `#[test]`。
    use super::{LanguageItem, all_languages_label, auto_label, language_items, mb};
    use st_i18n::Lang;
    use st_ocr::OcrLanguage;

    fn lang(tag: &str, name: &str) -> OcrLanguage {
        OcrLanguage { tag: tag.into(), name: name.into() }
    }

    #[test]
    fn auto_names_the_language_it_picks() {
        let langs = vec![lang("en-US", "English (United States)"), lang("ja", "日本語")];
        // 自動跟著介面語言；沒有介面語言的就用其他裝了的；一個都沒有只寫「自動」。
        assert_eq!(st_i18n::scoped(Lang::Ja, || auto_label(&langs, Lang::Ja)), "自動（日本語）");
        assert_eq!(st_i18n::scoped(Lang::En, || auto_label(&langs, Lang::En)), "Auto (English (United States))");
        assert!(st_i18n::scoped(Lang::ZhTw, || auto_label(&langs, Lang::ZhTw)).starts_with("自動（"));
        assert_eq!(st_i18n::scoped(Lang::ZhCn, || auto_label(&[], Lang::ZhCn)), "自动");
    }

    #[test]
    fn menu_always_lists_the_four_languages() {
        let installed = |tag: &str, name: &str| LanguageItem::Installed { tag: tag.into(), name: name.into() };
        // 裝了日文、兩種英文、韓文：四種語言照固定順序，沒裝的標未安裝；第二個英文和韓文排在後面。
        let langs = vec![
            lang("ko", "한국어"),
            lang("en-GB", "English (United Kingdom)"),
            lang("ja", "日本語"),
            lang("en-US", "English (United States)"),
        ];
        assert_eq!(
            language_items(&langs),
            vec![
                LanguageItem::Auto,
                LanguageItem::Missing(Lang::ZhTw),
                LanguageItem::Missing(Lang::ZhCn),
                installed("ja", "日本語"),
                installed("en-GB", "English (United Kingdom)"),
                installed("ko", "한국어"),
                installed("en-US", "English (United States)"),
            ]
        );
        // 一個都沒裝：自動＋四種未安裝。
        let mut none = vec![LanguageItem::Auto];
        none.extend(Lang::ALL.map(LanguageItem::Missing));
        assert_eq!(language_items(&[]), none);
    }

    #[test]
    fn multilingual_lists_every_installed_language() {
        let langs = vec![lang("ja", "日本語"), lang("en-US", "English (United States)")];
        assert_eq!(st_i18n::scoped(Lang::ZhTw, || all_languages_label(&langs)), "日本語、English (United States)");
        assert_eq!(st_i18n::scoped(Lang::En, || all_languages_label(&langs)), "日本語, English (United States)");
        assert_eq!(st_i18n::scoped(Lang::Ja, || all_languages_label(&[])), "未設定");
    }

    #[test]
    fn download_sizes_use_binary_megabytes() {
        assert_eq!(mb(0), "0.0 MB");
        assert_eq!(mb(21_495_808), "20.5 MB");
    }
}
