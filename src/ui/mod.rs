//! 全部 GPUI 介面：主題 tokens、元件、設定視窗、回應視窗、置頂字幕、覆蓋原文、動畫、圖示。
//!
//! 顏色、字級、間距等 tokens 都在 `theme.rs`。
//! 視窗的建立、顯示與定位在 `src/windows.rs`；這裡只畫內容，並用事件（[`ViewEvent`]、[`SubtitleEvent`]）通知它。
//!
//! 介面語言：所有字串用 `st_i18n::tr!` 寫齊四種語言，render 當下才翻；語言由主程式設定（`st_i18n::set_current`），
//! 換了之後各 view 下一次 render 就整個換掉（輸入框 placeholder 等存起來的字串由各 view 自己比對語言後更新）。

mod anim;
mod components;
mod live;
mod model_info;
mod model_picker;
mod overlay_bar;
mod overlay_layout;
mod overlay_view;
mod provider;
mod quick_settings;
mod response_view;
mod settings_view;
mod subtitle_view;
mod theme;
mod typewriter;
mod words;

use std::borrow::Cow;

use gpui::*;

#[allow(unused_imports)] // 主程式經由 SettingsView 使用；`examples/picker_preview.rs` 直接用。
pub use model_picker::{ModelPicker, ModelPickerEvent, PickerKind, PickerRequest};
pub use overlay_bar::{OVERLAY_BAR_HEIGHT, OVERLAY_BAR_PILL, OVERLAY_BAR_WIDTH, OverlayBar, OverlayBarEvent};
pub use overlay_view::OverlayView;
pub use quick_settings::{QUICK_MAX_H, QUICK_W, QuickEvent, QuickSettingsView};
pub use response_view::ResponseView;
pub use settings_view::SettingsView;
pub use subtitle_view::SubtitleView;

actions!(
    piculet,
    [
        /// Esc：關閉（隱藏）目前視窗；錄製快捷鍵或選單開著時先取消那個。
        CloseWindow,
        /// Ctrl+C：複製回應（回應視窗）。
        CopyResponse,
        /// Ctrl+R：用同一張截圖重新產生（回應視窗）。
        Regenerate,
        /// Ctrl+.：停止回應（回應視窗）。
        StopResponse,
    ]
);

/// 字幕視窗的透明外距（邏輯像素）：只留伸出面板的東西需要的空間（面板沒有陰影；邊框粗細可設定，預設沒有）。
/// [`SubtitleEvent::DesiredSize`] 已含這些外距，視窗管理定位時扣掉，面板本身才會離螢幕邊正確的距離。
/// 外距平常不在 [`SubtitleEvent::HitRegion`] 裡，點擊會穿透。
///
/// - 上：跨在上緣的小工具列（沒有邊框時伸出 17）與「上方 N 行」badge（伸出 11），留 1 的餘裕。
/// - 下：「下方 N 行」badge（伸出 11）與出現動畫的 8px 滑入，留 1 的餘裕。
/// - 左右：沒有東西伸出去，只留 2 給實體像素取整。
///
/// subtitle_view 有編譯期檢查，伸出去的東西改大時這裡要跟著改。
pub const SUBTITLE_INSET_TOP: f32 = 18.0;
pub const SUBTITLE_INSET_SIDE: f32 = 2.0;
pub const SUBTITLE_INSET_BOTTOM: f32 = 12.0;

pub(crate) const CONTEXT_SETTINGS: &str = "StSettings";
pub(crate) const CONTEXT_RESPONSE: &str = "StResponse";
pub(crate) const CONTEXT_SUBTITLE: &str = "StSubtitle";

/// 標題列上的標誌與字標：`svg()` 是單色遮罩，一個顏色一層。原始檔在 `assets/brand/`。
static BRAND_ASSETS: &[(&str, &[u8])] = &[
    ("brand/mark-frame.svg", include_bytes!("../../assets/brand/layers/mark-frame.svg")),
    ("brand/mark-bar.svg", include_bytes!("../../assets/brand/layers/mark-bar.svg")),
    ("brand/mark-cue.svg", include_bytes!("../../assets/brand/layers/mark-cue.svg")),
    ("brand/wordmark-letters.svg", include_bytes!("../../assets/brand/layers/wordmark-letters.svg")),
    ("brand/wordmark-dot.svg", include_bytes!("../../assets/brand/layers/wordmark-dot.svg")),
];

/// 內嵌在執行檔裡的資源：`assets/icons/*.svg`（Lucide）、供應商圖示、標誌與字標。
pub struct Assets;

macro_rules! icon_assets {
    ($($name:literal),* $(,)?) => {
        &[$(
            (concat!("icons/", $name, ".svg"), include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icons/", $name, ".svg")) as &[u8]),
        )*]
    };
}

static ASSETS: &[(&str, &[u8])] = icon_assets![
    "app-window",
    "captions",
    "check",
    "chevron-down",
    "chevron-right",
    "chevron-up",
    "circle-alert",
    "circle-check",
    "circle-pause",
    "circle-stop",
    "copy",
    "download",
    "external-link",
    "eye",
    "eye-off",
    "grip-horizontal",
    "history",
    "image",
    "keyboard",
    "languages",
    "loader-circle",
    "lock",
    "lock-open",
    "message-square-text",
    "minus",
    "monitor",
    "notebook-text",
    "plus",
    "refresh-cw",
    "rotate-ccw",
    "scan",
    "scan-text",
    "search",
    "settings",
    "square",
    "trash",
    "x",
    "arrow-left",
    "cpu",
    "crop",
    "sliders-horizontal",
    "star",
    "star-filled",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let path = path.trim_start_matches('/');
        Ok(ASSETS
            .iter()
            .chain(BRAND_ASSETS)
            .chain(provider::ASSETS)
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let path = path.trim_start_matches('/');
        Ok(ASSETS
            .iter()
            .chain(BRAND_ASSETS)
            .chain(provider::ASSETS)
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// gpui_component::init + 套用我們的主題 + 快捷鍵綁定。
/// gpui-component 內建文字（輸入框右鍵選單）的語系由主程式在啟動與換語言時設定（`gpui_component::set_locale`）。
pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    theme::apply(cx);
    cx.bind_keys([
        KeyBinding::new("escape", CloseWindow, Some(CONTEXT_SETTINGS)),
        KeyBinding::new("escape", CloseWindow, Some(CONTEXT_RESPONSE)),
        KeyBinding::new("escape", CloseWindow, Some(CONTEXT_SUBTITLE)),
        KeyBinding::new("ctrl-c", CopyResponse, Some(CONTEXT_RESPONSE)),
        KeyBinding::new("ctrl-r", Regenerate, Some(CONTEXT_RESPONSE)),
        KeyBinding::new("ctrl-.", StopResponse, Some(CONTEXT_RESPONSE)),
    ]);
}

/// 設定視窗與回應視窗的事件。
#[derive(Clone, Debug, PartialEq)]
pub enum ViewEvent {
    /// 內容裡的「關閉」或 Esc → 視窗管理隱藏視窗。
    CloseRequested,
    /// 「有沒有文字輸入框拿到焦點」變了（view 第一次 render 也送一次）→ 視窗管理開關這個視窗的輸入法
    /// （`set_ime_enabled`）。沒有輸入框焦點時關掉輸入法，注音才不會在沒地方打字時照樣組字。
    /// 錄製快捷鍵的區塊不算文字輸入框。目前只有 [`SettingsView`] 有輸入框；回應視窗沒有，不送。
    TextInputFocused(bool),
}

/// 置頂字幕的事件。
#[derive(Clone, Debug, PartialEq)]
pub enum SubtitleEvent {
    /// 字幕內容（含透明外距）需要的邏輯尺寸，變了才送。
    DesiredSize(Size<Pixels>),
    CloseRequested,
    /// 在面板上（按鈕以外）左鍵按下：視窗管理在按住期間輪詢游標移動字幕。
    DragStarted,
    /// 「以視窗開啟」：視窗管理隱藏字幕（不停止回應），改用回應視窗顯示同一筆。
    OpenInWindow,
    /// 在面板邊緣或角落左鍵按下：視窗管理在按住期間輪詢游標調整大小。第二個值是面板目前字級下的最小尺寸
    /// （邏輯像素、不含外距：寬 `MIN_SUBTITLE_PANEL_WIDTH`，高是一行字＋上下內距與邊框，且不小於
    /// `MIN_SUBTITLE_PANEL_HEIGHT`），視窗管理不會調到比它小。不會同時送 [`SubtitleEvent::DragStarted`]。
    ResizeStarted(ResizeEdge, Size<Pixels>),
    /// 工具列的「設定」：視窗管理開設定視窗並切到字幕的設定（[`SettingsView::show_subtitle_section`]）。
    OpenSettings,
    /// 需要畫出來、能點／能 hover 的範圍（視窗內的邏輯像素座標）與 `window.scale_factor()`，變了才送。
    /// 視窗管理把它設成視窗區域：範圍外不畫、點擊穿透到底下的視窗。
    ///
    /// - 平常：面板本體（含內側的邊緣與角落拖曳區）＋顯示中的「上方／下方 N 行」badge。
    /// - 滑鼠在字幕上（小工具列顯示中）：整個視窗（面板＋十幾像素的外距），
    ///   好讓跨在上緣的工具列與按鈕提示（tooltip，位置由 GPUI 決定、可能伸出面板）完整畫出；滑鼠離開就縮回。
    /// - 面板寬高動畫期間用動畫會經過的最大尺寸（變大時一開始就是新尺寸，變小時等縮完才縮），
    ///   出現動畫（由下方 8px 滑入）期間面板範圍往下多 8px，所以動畫中不會每格都送。
    HitRegion(Vec<Bounds<Pixels>>, f32),
}

#[cfg(test)]
mod tests {
    // 不要 `use super::*`：那會把 gpui 的 `test` 巨集帶進來蓋掉內建的 #[test]。
    use super::Assets;
    use super::components::{BRAND_LAYERS, Icon};
    use gpui::AssetSource;

    #[test]
    fn brand_layers_are_embedded() {
        for path in BRAND_LAYERS {
            let bytes = Assets.load(path).unwrap();
            assert!(bytes.is_some_and(|b| b.starts_with(b"<svg")), "缺少 {path}");
        }
    }

    #[test]
    fn every_icon_is_embedded() {
        for icon in Icon::ALL {
            let path = icon.path();
            let bytes = Assets.load(&path).unwrap();
            assert!(bytes.is_some_and(|b| b.starts_with(b"<svg")), "缺少圖示 {path}");
        }
    }
}
