//! 設定視窗好幾頁共用的字串與它們的組合方式。只用在一頁的字串寫在那一頁。

use st_config::{CaptureRect, DisplayMode, Preset, SendMode, Settings, Shortcut, Translator};
use st_i18n::tr;

use crate::state::{AppState, ModelsState, sends_text};
use crate::ui::{live, model_info, words};

/// 「預設（目前的值）」：沒有指定，跟著一般設定。
pub fn default_label(now: &str) -> String {
    tr!(
        zh_tw: format!("預設（{now}）"),
        zh_cn: format!("默认（{now}）"),
        ja: format!("既定（{now}）"),
        en: format!("Default ({now})"),
    )
}

pub fn hotkey_title() -> &'static str {
    tr!(zh_tw: "快捷鍵", zh_cn: "快捷键", ja: "ショートカット", en: "Shortcut")
}

pub fn capture_area_title() -> &'static str {
    tr!(zh_tw: "擷取範圍", zh_cn: "截取范围", ja: "キャプチャ範囲", en: "Capture area")
}

pub fn screen_area_label() -> &'static str {
    tr!(zh_tw: "游標所在螢幕", zh_cn: "光标所在屏幕", ja: "カーソルのある画面", en: "Screen with cursor")
}

pub fn fixed_area_label() -> &'static str {
    tr!(zh_tw: "固定範圍", zh_cn: "固定区域", ja: "固定範囲", en: "Fixed region")
}

/// 「傳送內容」。
pub fn send_title() -> &'static str {
    tr!(zh_tw: "傳送內容", zh_cn: "发送内容", ja: "送信内容", en: "Content")
}

pub fn send_mode_label(mode: SendMode) -> &'static str {
    match mode {
        SendMode::Image => tr!(zh_tw: "螢幕截圖", zh_cn: "屏幕截图", ja: "スクリーンショット", en: "Screenshot"),
        SendMode::Text => tr!(
            zh_tw: "文字辨識（OCR）",
            zh_cn: "文字识别（OCR）",
            ja: "文字認識（OCR）",
            en: "Text recognition (OCR)",
        ),
    }
}

/// 「文字辨識」（擷取頁的群組、自訂快捷鍵前往那裡的按鈕）。
pub fn text_recognition_title() -> &'static str {
    tr!(zh_tw: "文字辨識", zh_cn: "文字识别", ja: "文字認識", en: "Text recognition")
}

pub fn display_mode_title() -> &'static str {
    tr!(zh_tw: "顯示方式", zh_cn: "显示方式", ja: "表示方法", en: "Display mode")
}

pub fn display_mode_label(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Window => tr!(zh_tw: "回應視窗", zh_cn: "回复窗口", ja: "応答ウィンドウ", en: "Response window"),
        DisplayMode::Subtitle => tr!(zh_tw: "置頂字幕", zh_cn: "置顶字幕", ja: "字幕", en: "Subtitles"),
        DisplayMode::Overlay => words::overlay_mode(),
    }
}

/// 背景不透明度（回應視窗、字幕各一列）。
pub fn background_opacity_label() -> &'static str {
    tr!(zh_tw: "背景不透明度", zh_cn: "背景不透明度", ja: "背景の不透明度", en: "Background opacity")
}

pub fn name_label() -> &'static str {
    tr!(zh_tw: "名稱", zh_cn: "名称", ja: "名前", en: "Name")
}

pub fn add_label() -> &'static str {
    tr!(zh_tw: "新增", zh_cn: "新增", ja: "追加", en: "Add")
}

pub fn delete_label() -> &'static str {
    tr!(zh_tw: "刪除", zh_cn: "删除", ja: "削除", en: "Delete")
}

/// 「停用」（功能沒有開）。
pub fn off_label() -> &'static str {
    tr!(zh_tw: "停用", zh_cn: "停用", ja: "オフ", en: "Off")
}

pub fn on_label() -> &'static str {
    tr!(zh_tw: "啟用", zh_cn: "启用", ja: "オン", en: "On")
}

pub fn default_model_label() -> &'static str {
    tr!(zh_tw: "預設模型", zh_cn: "默认模型", ja: "既定のモデル", en: "Default model")
}

/// 「未設定 API 金鑰」（金鑰欄的錯誤、決策模型用不了的原因）。
pub fn missing_key_label() -> &'static str {
    tr!(
        zh_tw: "未設定 API 金鑰",
        zh_cn: "未设置 API 密钥",
        ja: "API キーが設定されていません",
        en: "API key isn't set",
    )
}

pub fn decision_model_label() -> &'static str {
    tr!(zh_tw: "決策模型", zh_cn: "决策模型", ja: "判定モデル", en: "Decision model")
}

/// 提示詞的名稱；空的顯示「（未命名）」。
pub fn preset_label(preset: &Preset) -> String {
    let name = preset.name.trim();
    if name.is_empty() {
        tr!(zh_tw: "（未命名）", zh_cn: "（未命名）", ja: "（名称未設定）", en: "(Untitled)").into()
    } else {
        name.into()
    }
}

/// 固定範圍目前的值（實體像素）；沒有就是「未設定」。
pub fn region_text(region: Option<&CaptureRect>) -> String {
    match region {
        Some(CaptureRect { x, y, width, height }) => format!("{width} × {height} ({x}, {y})"),
        None => words::not_set().into(),
    }
}

/// 一般（聊天）模型的名稱；沒有選就是「未設定」。
pub fn model_title(state: &AppState, id: &str) -> String {
    if id.trim().is_empty() { words::not_set().into() } else { model_info::title(state, id) }
}

/// 決策模型的名稱；空的是「停用」，清單還沒載入時顯示 id。
pub fn decision_title(state: &AppState, id: &str) -> String {
    if id.trim().is_empty() {
        return off_label().into();
    }
    match &state.decision_models {
        ModelsState::Loaded(list) => list
            .iter()
            .find(|m| m.id == id)
            .map_or_else(|| id.to_string(), |m| model_info::short_name(&m.name).to_string()),
        _ => id.to_string(),
    }
}

/// 「不適用」（選了翻譯服務之後用不到的設定）。
pub fn not_applicable() -> &'static str {
    tr!(zh_tw: "不適用", zh_cn: "不适用", ja: "対象外", en: "Not applicable")
}

// ───────────────────────── 翻譯服務、覆蓋原文與連續翻譯決定的設定 ─────────────────────────

/// 這個快捷鍵實際用的模型或翻譯服務：沒有指定就跟著一般設定。
pub fn shortcut_model<'a>(s: &'a Settings, shortcut: &'a Shortcut) -> &'a str {
    shortcut.model.as_deref().unwrap_or(&s.model)
}

/// 這個快捷鍵實際的顯示方式：沒有指定就跟著一般設定。
pub fn shortcut_display(s: &Settings, shortcut: &Shortcut) -> DisplayMode {
    shortcut.display.unwrap_or(s.display_mode)
}

/// 固定只做翻譯的原因：翻譯服務的名稱，或「覆蓋原文」。這種的用不到提示詞，也只送辨識文字。
fn translates_only(model: &str, display: DisplayMode) -> Option<&'static str> {
    let translator = Translator::from_model(model).map(Translator::name);
    translator.or_else(|| (display == DisplayMode::Overlay).then(|| display_mode_label(display)))
}

/// 這個快捷鍵用不到提示詞的原因（翻譯服務的名稱，或「覆蓋原文」）。
pub fn prompt_unused(s: &Settings, shortcut: &Shortcut) -> Option<&'static str> {
    translates_only(shortcut_model(s, shortcut), shortcut_display(s, shortcut))
}

/// 這個快捷鍵只能送辨識文字的原因：翻譯服務的名稱、「覆蓋原文」，或「連續翻譯」（它靠本機辨識得知畫面上的文字換了）。
/// 兩種都可以選時是 None。
pub fn text_only(s: &Settings, shortcut: &Shortcut) -> Option<&'static str> {
    prompt_unused(s, shortcut).or_else(|| shortcut.watches().then(live::title))
}

/// 這個快捷鍵實際送出的內容。
pub fn shortcut_sends(s: &Settings, shortcut: &Shortcut) -> SendMode {
    match text_only(s, shortcut) {
        Some(_) => SendMode::Text,
        None => shortcut.send.unwrap_or(s.ocr.send),
    }
}

/// 一般設定的某一項目前用不上時，回傳造成這樣的原因（翻譯服務的名稱，或「覆蓋原文」）：一般設定固定只做翻譯，
/// 而且沒有用得到這一項的自訂快捷鍵跟著它（`follows`）。
pub fn general_unused(s: &Settings, follows: impl Fn(&Shortcut) -> bool) -> Option<&'static str> {
    let reason = translates_only(&s.model, s.display_mode)?;
    let followed = s.shortcuts.iter().any(|c| prompt_unused(s, c).is_none() && follows(c));
    (!followed).then_some(reason)
}

/// 一般設定的「傳送內容」用不上（原因的說明見 [`general_unused`]）。
pub fn send_unused(s: &Settings) -> Option<&'static str> {
    general_unused(s, |c| c.send.is_none() && !c.watches())
}

/// 一般設定或任何一個自訂快捷鍵用翻譯服務。
pub fn uses_translator(s: &Settings) -> bool {
    let is_translator = |model: &str| Translator::from_model(model).is_some();
    is_translator(&s.model) || s.shortcuts.iter().any(|c| c.model.as_deref().is_some_and(is_translator))
}

/// 一般設定會把截圖送給模型（預設模型是翻譯服務時，指換成模型之後）。
pub fn general_sends_image(s: &Settings) -> bool {
    s.ocr.send == SendMode::Image && s.display_mode != DisplayMode::Overlay
}

/// 一般設定或任何一個自訂快捷鍵會送截圖。
pub fn sends_image(s: &Settings) -> bool {
    (Translator::from_model(&s.model).is_none() && general_sends_image(s))
        || s.shortcuts.iter().any(|c| shortcut_sends(s, c) == SendMode::Image)
}

/// 有地方會用到本機辨識。
pub fn recognizes_text(s: &Settings) -> bool {
    sends_text(s) || s.display_mode == DisplayMode::Overlay || s.shortcuts.iter().any(|c| text_only(s, c).is_some())
}

/// 這個模型已知不支援影像（清單載入過才知道；清單裡沒有的不算）。
pub fn lacks_vision(state: &AppState, model: &str) -> bool {
    model_info::find(state, model).is_some_and(|m| !m.vision)
}

pub fn lacks_vision_message() -> &'static str {
    tr!(
        zh_tw: "此模型不支援影像輸入",
        zh_cn: "此模型不支持图像输入",
        ja: "このモデルは画像入力に対応していません",
        en: "This model doesn't support image input",
    )
}

#[cfg(test)]
mod tests {
    use super::{
        general_unused, prompt_unused, recognizes_text, send_unused, sends_image, shortcut_display, shortcut_sends,
        text_only, uses_translator,
    };
    use st_config::{DisplayMode, SendMode, Settings, Shortcut, ShortcutCapture, Translator};
    use st_i18n::Lang;

    fn translated() -> Settings {
        Settings { model: Translator::Google.id().into(), ..Settings::default() }
    }

    fn with_model() -> Shortcut {
        Shortcut { model: Some("openai/gpt-5.6".into()), ..Shortcut::default() }
    }

    #[test]
    fn translators_and_continuous_translation_only_send_text() {
        st_i18n::scoped(Lang::ZhTw, || {
            let s = translated();
            // 跟著預設模型：自己指定了送截圖也沒用。
            let image = Shortcut { send: Some(SendMode::Image), ..Shortcut::default() };
            assert_eq!(text_only(&s, &image), Some("Google 翻譯"));
            assert_eq!(shortcut_sends(&s, &image), SendMode::Text);
            // 自己指定了模型：照自己的設定。
            let model = Shortcut { send: Some(SendMode::Image), ..with_model() };
            assert_eq!((text_only(&s, &model), shortcut_sends(&s, &model)), (None, SendMode::Image));
            // 連續翻譯：用模型也一律送文字。
            let watch = Shortcut { continuous: true, capture: ShortcutCapture::Fixed, ..with_model() };
            assert_eq!(text_only(&s, &watch), Some("連續翻譯"));
            assert_eq!(shortcut_sends(&Settings::default(), &watch), SendMode::Text);
        });
    }

    #[test]
    fn general_send_setting_is_unused_unless_a_model_follows_it() {
        let mut s = translated();
        assert!(send_unused(&s).is_some() && !sends_image(&s) && uses_translator(&s));
        // 自己指定模型、又跟著一般設定的傳送內容：還用得到。
        s.shortcuts.push(with_model());
        assert!(send_unused(&s).is_none() && sends_image(&s));
        s.shortcuts[0].send = Some(SendMode::Text);
        assert!(send_unused(&s).is_some() && !sends_image(&s));

        let s = Settings::default();
        assert!(send_unused(&s).is_none() && sends_image(&s) && !uses_translator(&s));
    }

    #[test]
    fn continuous_translation_needs_local_recognition() {
        let mut s = Settings::default();
        assert!(!recognizes_text(&s));
        s.shortcuts.push(Shortcut { continuous: true, capture: ShortcutCapture::Fixed, ..Shortcut::default() });
        assert!(recognizes_text(&s));
        s.shortcuts[0].capture = ShortcutCapture::Select;
        assert!(!recognizes_text(&s), "只有固定範圍才會監看");
    }

    #[test]
    fn overlay_only_translates_recognized_text() {
        st_i18n::scoped(Lang::ZhTw, || {
            let mut s = Settings { display_mode: DisplayMode::Overlay, ..Settings::default() };
            assert_eq!(send_unused(&s), Some("覆蓋原文"));
            assert_eq!(general_unused(&s, |c| c.preset.is_none()), Some("覆蓋原文"));
            assert!(recognizes_text(&s) && !sends_image(&s));
            // 沒有指定顯示方式的快捷鍵跟著覆蓋原文；指定了字幕的照舊用得到一般設定。
            s.shortcuts.push(Shortcut::default());
            assert_eq!(prompt_unused(&s, &s.shortcuts[0]), Some("覆蓋原文"));
            assert!(send_unused(&s).is_some());
            s.shortcuts[0].display = Some(DisplayMode::Subtitle);
            assert_eq!(prompt_unused(&s, &s.shortcuts[0]), None);
            assert!(send_unused(&s).is_none() && sends_image(&s));
            // 翻譯服務配覆蓋原文：兩個都是原因，寫服務名稱。
            s.model = Translator::Google.id().into();
            assert_eq!(send_unused(&s), Some("Google 翻譯"));

            // 只有一個快捷鍵用覆蓋原文：一般設定不受影響，但是要本機辨識。
            let mut s = Settings::default();
            s.shortcuts.push(Shortcut { display: Some(DisplayMode::Overlay), ..Shortcut::default() });
            assert!(send_unused(&s).is_none() && recognizes_text(&s));
            assert_eq!(shortcut_sends(&s, &s.shortcuts[0]), SendMode::Text);
        });
    }

    #[test]
    fn continuous_translation_can_use_overlay() {
        st_i18n::scoped(Lang::ZhTw, || {
            let mut s = Settings { display_mode: DisplayMode::Overlay, ..Settings::default() };
            let mut c = Shortcut { continuous: true, capture: ShortcutCapture::Fixed, ..Shortcut::default() };
            // 連續翻譯也能即時蓋字：跟著一般設定的覆蓋原文，提示詞一樣用不上。
            assert_eq!(shortcut_display(&s, &c), DisplayMode::Overlay);
            assert_eq!(prompt_unused(&s, &c), Some("覆蓋原文"));
            assert_eq!(text_only(&s, &c), Some("覆蓋原文"));
            c.display = Some(DisplayMode::Window);
            assert_eq!(shortcut_display(&s, &c), DisplayMode::Window);
            assert_eq!(prompt_unused(&s, &c), None);
            assert_eq!(text_only(&s, &c), Some("連續翻譯"));
            s.display_mode = DisplayMode::Subtitle;
            c.display = Some(DisplayMode::Overlay);
            assert_eq!(shortcut_display(&s, &c), DisplayMode::Overlay);
        });
    }
}
