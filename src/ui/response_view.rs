//! 回應視窗：標題列（提示詞 badge、模型）＋縮圖與資訊＋串流文字＋底部列（狀態膠囊、秒數、動作）。
//!
//! 動畫：等待第一個字時骨架三列錯開脈動、膠囊裡的忙碌圖示旋轉；串流時打字機平滑顯露、最新的字由暗變亮、
//! 尾端游標方塊；狀態膠囊換字時寬度與顏色 240ms 過渡，完成時以 `--ease-spring` 輕彈（.96 → 1，220ms）。
//!
//! 背景：視窗本身透明（主程式沒有用 Root 包），底色由這個視圖的根元素畫，帶設定的背景不透明度。
//! 標題列、資訊列、底部列都不另外畫底色；分隔線、按鈕、膠囊、選單、錯誤框等內容一律不透明。
//!
//! 翻譯服務（[`Translator`]）的回應：標題列只有服務名稱（它用不到提示詞），不列首字延遲、token 與費用，
//! 底部列也沒有「選擇提示詞」。
//!
//! 連續翻譯在這裡進行時（[`Live`]）：底部列左邊固定是「連續翻譯中」或「已暫停」與句數，右邊是停止；資訊列沒有縮圖，
//! 暫停時那裡改寫原因。換句時上一句留著直到新的一句有字（[`Held`]），展開的辨識文字與歷史紀錄也不會被收掉。
//!
//! 換介面語言：字串在 render 當下翻；狀態膠囊的寬度每格照目前的字量，換了語言就直接跳到新寬度（不彈）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::scroll::ScrollableElement;
use st_config::{DisplayMode, MIN_BACKGROUND_OPACITY, OcrEngine, Translator};
use st_i18n::tr;
use st_openrouter::Usage;

use super::anim::{self, ColorTween, Tween};
use super::components::*;
use super::live::{self, Held, Live};
use super::theme::*;
use super::typewriter::{Frame, Typewriter};
use super::{model_info, words};
use super::{CONTEXT_RESPONSE, CloseWindow, CopyResponse, Regenerate, StopResponse, ViewEvent};
use crate::state::{AppState, OcrChoice, Phase, QuickPage, Session};

/// 視窗至少這麼寬，標題列的標誌旁邊才放字標。
const WORDMARK_MIN_W: f32 = 460.0;
/// 「已複製」顯示多久。
const COPIED_FOR: Duration = Duration::from_millis(1500);

/// 這一格要畫的 session 資料（從 AppState 複製出來，避免借用衝突）。
struct Snap {
    id: u64,
    preset_id: String,
    /// 標題列的徽章：提示詞；用翻譯服務時是服務名稱。
    badge: String,
    /// 模型 id 與畫面上的名稱；用翻譯服務時是 None。
    model: Option<(String, String)>,
    phase: Phase,
    text: String,
    screenshot: Option<Arc<Image>>,
    screenshot_size: Option<(u32, u32)>,
    elapsed: Duration,
    first_token: Option<Duration>,
    usage: Option<Usage>,
    /// 只送文字的那次：辨識出的文字與摘要。
    ocr: Option<OcrSnap>,
    /// 連續翻譯正在這裡進行。
    live: Option<Live>,
    /// 這一筆是覆蓋原文（由工具列的「以視窗開啟」來的）。
    overlay: bool,
}

struct OcrSnap {
    text: String,
    line_count: usize,
    engine: OcrEngine,
    /// Windows 引擎用的語言（已安裝語言的名稱；找不到就是 tag）。
    language: Option<String>,
    elapsed: Duration,
    /// 同時用多種語言辨識時的每個版本（名稱同上）；只跑一種時是空的。
    candidates: Vec<CandidateSnap>,
    chosen: usize,
    /// 怎麼挑的；決策模型還在挑（Choosing）或只跑一種時是 None。
    choice: Option<OcrChoice>,
}

struct CandidateSnap {
    name: String,
    text: String,
}

/// 狀態膠囊：寬度、底色、字色各自補間；完成時記下時間播彈動。
struct StatusPill {
    /// （session, 狀態種類）：用種類不用文字，換語言時才不會當成換了狀態而彈一下。
    key: Option<(u64, std::mem::Discriminant<Phase>)>,
    width: Tween,
    bg: ColorTween,
    fg: ColorTween,
    bounce_at: Option<Instant>,
}

impl StatusPill {
    fn new() -> Self {
        Self {
            key: None,
            width: Tween::new(0.0),
            bg: ColorTween::new(CONTROL_HOVER),
            fg: ColorTween::new(TEXT),
            bounce_at: None,
        }
    }
}

pub struct ResponseView {
    state: Entity<AppState>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// 自動捲到最新；使用者往上捲就暫停，捲回底部再恢復。
    follow: bool,
    last_offset: f32,
    writer: Typewriter,
    pill: StatusPill,
    showing_history: bool,
    menu_open_at: Option<Instant>,
    menu_closed_at: Option<Instant>,
    copied: Flash,
    /// 展開了辨識出的文字（每一筆新的都收起來）。
    ocr_open: bool,
    /// 展開後看的是第幾個版本；None＝選中（送出）的那個。
    ocr_view: Option<usize>,
    /// 剛展開辨識文字或從覆蓋原文打開：停在最上面，等新的版面量好（可捲動範圍變了）才交還給一般的跟隨邏輯。
    /// 不然展開的那一格可捲動範圍還是舊的 0，會被當成「在底部」又開始跟著捲到最新。
    pin_top: bool,
    /// 那一刻的可捲動範圍。
    pin_max: f32,
    ocr_copied: Flash,
    /// 連續翻譯換句時留著的上一句。
    held: Held,
    last_session: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ViewEvent> for ResponseView {}

impl Focusable for ResponseView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ResponseView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let observe = cx.observe(&state, |this: &mut Self, state, cx| {
            let state = state.read(cx);
            let id = state.current.as_ref().map(|s| s.id);
            let live = Live::of(state, DisplayMode::Window);
            // 沒有第一句也要清：可能是直接換成監看另一個範圍。
            if live.as_ref().is_none_or(|l| l.lines == 0) {
                this.held.clear();
            }
            let live = live.is_some();
            if id != this.last_session {
                // 新的一筆：回到最新。
                this.last_session = id;
                this.follow = true;
                this.ocr_view = None;
                this.pin_top = false;
                // 也關掉歷史與選單；連續翻譯每隔幾秒就一句，正在看的東西不要一直被收掉。
                if !live {
                    this.showing_history = false;
                    this.menu_open_at = None;
                    this.ocr_open = false;
                }
            }
            cx.notify();
        });
        let last_session = state.read(cx).current.as_ref().map(|s| s.id);
        Self {
            state,
            focus,
            scroll: ScrollHandle::new(),
            follow: true,
            last_offset: 0.0,
            writer: Typewriter::new(),
            pill: StatusPill::new(),
            showing_history: false,
            menu_open_at: None,
            menu_closed_at: None,
            copied: Flash::default(),
            ocr_open: false,
            ocr_view: None,
            pin_top: false,
            pin_max: 0.0,
            ocr_copied: Flash::default(),
            held: Held::default(),
            last_session,
            _subscriptions: vec![observe],
        }
    }

    /// 預覽／自查用：直接打開或關上歷史清單。正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_history(&mut self, on: bool, cx: &mut Context<Self>) {
        self.showing_history = on;
        cx.notify();
    }

    /// 預覽／自查用：展開或收起辨識出的文字。正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_ocr_open(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_ocr_open(on, cx);
    }

    fn snapshot(&self, cx: &App) -> Option<Snap> {
        let state = self.state.read(cx);
        let live = Live::of(state, DisplayMode::Window);
        // 連續翻譯還沒有第一句：目前這筆是開始之前的，不顯示。
        let s = state.current.as_ref().filter(|_| live.as_ref().is_none_or(|l| l.lines > 0))?;
        let translator = Translator::from_model(&s.model);
        let name_of = |tag: &String| {
            state
                .ocr_languages
                .iter()
                .find(|l| &l.tag == tag)
                .map(|l| l.name.clone())
                .unwrap_or_else(|| tag.clone())
        };
        let ocr = s.ocr.as_ref().map(|o| OcrSnap {
            text: o.text.clone(),
            line_count: o.line_count,
            engine: o.engine,
            language: o.language.as_ref().map(name_of),
            elapsed: o.elapsed,
            candidates: o
                .candidates
                .iter()
                .map(|c| CandidateSnap {
                    name: c.language.as_ref().map(name_of).unwrap_or_else(|| "?".into()),
                    text: c.text.clone(),
                })
                .collect(),
            chosen: o.chosen,
            choice: o.choice.clone(),
        });
        Some(Snap {
            id: s.id,
            preset_id: s.preset_id.clone(),
            badge: session_badge(s),
            model: translator.is_none().then(|| (s.model.clone(), model_info::title(state, &s.model))),
            phase: s.phase.clone(),
            text: s.text.clone(),
            screenshot: s.screenshot.clone(),
            screenshot_size: s.screenshot_size,
            elapsed: s.elapsed(),
            first_token: s.time_to_first_token().filter(|_| translator.is_none()),
            usage: s.usage.clone().filter(|_| translator.is_none()),
            ocr,
            live,
            overlay: s.overlay.is_some(),
        })
    }

    // ───────────────────────── 動作 ─────────────────────────

    fn on_close(&mut self, _: &CloseWindow, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open_at.is_some() {
            self.close_menu(cx);
            return;
        }
        if self.showing_history {
            self.showing_history = false;
            cx.notify();
            return;
        }
        cx.emit(ViewEvent::CloseRequested);
    }

    /// 複製畫面上的回應。連續翻譯換句時畫面上還是上一句，複製的就是它。
    fn copy(&mut self, cx: &mut Context<Self>) {
        let copied = match self.held.shown() {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                true
            }
            None => self.state.update(cx, |s, cx| s.copy_current(cx)),
        };
        if copied {
            self.copied.trigger();
            cx.notify();
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(COPIED_FOR).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
    }

    /// 展開時捲到最上面看辨識文字（並暫停跟著最新的字捲動），收起時不動。
    fn set_ocr_open(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ocr_open = on;
        self.pin_top = false;
        if on {
            self.show_from_top(cx);
        }
        cx.notify();
    }

    /// 從頭看起，不跟著捲到最新：打開時內容已經是完整的（從覆蓋原文過來），或剛展開辨識文字。
    pub fn show_from_top(&mut self, cx: &mut Context<Self>) {
        self.pin_top = true;
        self.pin_max = f32::from(self.scroll.max_offset().height);
        self.follow = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.last_offset = 0.0;
        cx.notify();
    }

    /// 複製展開區正在看的版本：送出的那個用 `copy_screen_text`，其他版本直接放進剪貼簿。
    fn copy_ocr(&mut self, other: Option<String>, cx: &mut Context<Self>) {
        let copied = match other {
            Some(text) if !text.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            Some(_) => false,
            None => self.state.update(cx, |s, cx| s.copy_screen_text(cx)),
        };
        if copied {
            self.ocr_copied.trigger();
            cx.notify();
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(COPIED_FOR).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
    }

    fn on_copy(&mut self, _: &CopyResponse, _: &mut Window, cx: &mut Context<Self>) {
        self.copy(cx);
    }

    fn regenerate(&mut self, preset: Option<String>, cx: &mut Context<Self>) {
        self.menu_open_at = None;
        self.showing_history = false;
        self.state.update(cx, |s, cx| s.retry(preset.as_deref(), cx));
    }

    fn on_regenerate(&mut self, _: &Regenerate, _: &mut Window, cx: &mut Context<Self>) {
        let capturing = self
            .state
            .read(cx)
            .current
            .as_ref()
            .is_some_and(|s| before_send(&s.phase));
        if !capturing {
            self.regenerate(None, cx);
        }
    }

    fn on_stop(&mut self, _: &StopResponse, _: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| match Live::of(s, DisplayMode::Window) {
            Some(_) => s.stop_watch(cx),
            None => s.cancel(cx),
        });
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        // 點開關鈕本身時，選單外的 mouse down 會先把它關掉；剛關掉就不要再打開。
        if self.menu_closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(200)) {
            return;
        }
        self.menu_open_at = match self.menu_open_at {
            Some(_) => None,
            None => Some(Instant::now()),
        };
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu_open_at.take().is_some() {
            self.menu_closed_at = Some(Instant::now());
            cx.notify();
        }
    }

    // ───────────────────────── 畫面 ─────────────────────────

    fn render_title(&self, snap: Option<&Snap>, window: &Window, cx: &mut Context<Self>) -> Div {
        let left = match snap {
            Some(s) => div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(SPACE_2))
                // 視窗窄時把位置讓給提示詞與模型名稱。
                .child(brand(window.viewport_size().width >= px(WORDMARK_MIN_W)).mr(px(SPACE_1)))
                .child(badge(s.badge.clone(), BadgeKind::Default))
                .children(s.model.clone().map(|(id, title)| {
                    one_line(title.clone())
                        .id("model")
                        .min_w_0()
                        .text_size(px(FS_SM))
                        .text_color(TEXT_DIM)
                        .when(title != id, |d| d.tooltip(tooltip(id)))
                })),
            None => brand(true),
        };
        let history_count = self.state.read(cx).history.len();
        let right = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                Btn::new("history")
                    .bare()
                    .icon(Icon::History)
                    .pressed(self.showing_history)
                    .disabled(history_count == 0 && !self.showing_history)
                    .tooltip(history_label())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.showing_history = !this.showing_history;
                        this.menu_open_at = None;
                        cx.notify();
                    })),
            )
            .child(
                Btn::new("open-settings")
                    .bare()
                    .icon(Icon::Settings)
                    .tooltip(words::settings())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.update(cx, |s, cx| s.open_settings(cx));
                    })),
            )
            .child(div().w(px(1.)).h(px(16.)).mx(px(SPACE_1)).bg(BORDER))
            .child(window_buttons());
        title_bar(left, right)
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let hotkey = state.settings.hotkey.clone();
        let problem = state.system_error.clone().or(state.hotkey_error.clone());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(SPACE_3))
            .p(px(SPACE_5))
            .child(icon(Icon::Scan, 28.0, TEXT_DIM))
            .child(div().text_size(px(FS_LG)).font_weight(WEIGHT_MEDIUM).text_color(TEXT).child(tr!(
                zh_tw: "尚無回應",
                zh_cn: "尚无回复",
                ja: "応答はありません",
                en: "No responses",
            )))
            .when(!hotkey.trim().is_empty(), |d| d.child(kbd(hotkey)))
            .when_some(problem, |d, p| {
                let title = tr!(
                    zh_tw: "快捷鍵無法使用",
                    zh_cn: "快捷键无法使用",
                    ja: "ショートカットを使用できません",
                    en: "Shortcut unavailable",
                );
                d.child(div().max_w(px(420.)).child(alert_error(title, p)))
            })
            .into_any_element()
    }

    /// 連續翻譯還沒有第一句（或第一句之前就暫停了）。
    fn render_live_waiting(&self, live: &Live) -> AnyElement {
        let paused = live.paused.is_some();
        let text = live.paused.clone().unwrap_or_else(|| live::waiting_label().into());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(SPACE_3))
            .p(px(SPACE_5))
            .child(icon(if paused { Icon::CirclePause } else { Icon::ScanText }, 28.0, TEXT_DIM))
            .child(
                div()
                    .max_w(px(420.))
                    .text_center()
                    .text_size(px(FS_LG))
                    .font_weight(WEIGHT_MEDIUM)
                    .text_color(TEXT)
                    .child(text),
            )
            .into_any_element()
    }

    fn render_meta(&self, s: &Snap, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let paused = s.live.as_ref().and_then(|l| l.paused.clone());
        // 連續翻譯的句子只有辨識文字，從來沒有截圖：不留縮圖的位置。
        let thumb = match (&s.screenshot, s.screenshot_size) {
            (None, _) if s.ocr.is_some() => None,
            (Some(image), size) => {
                let (w, h) = size.unwrap_or((16, 9));
                let ratio = (w.max(1) as f32 / h.max(1) as f32).clamp(0.5, 3.0);
                div()
                    .flex_none()
                    .h(px(40.))
                    .w(px(40. * ratio))
                    .rounded(px(RADIUS_SM))
                    .overflow_hidden()
                    .border_1()
                    .border_color(BORDER)
                    .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
                    .into_any_element()
                    .into()
            }
            (None, _) if s.phase == Phase::Capturing => div()
                .flex_none()
                .w(px(71.))
                .child(skeleton_line(("thumb", s.id), px(71.), 0.0))
                .into_any_element()
                .into(),
            (None, _) => div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .h(px(40.))
                .w(px(71.))
                .rounded(px(RADIUS_SM))
                .bg(CONTROL)
                .child(icon(Icon::Image, ICON_SIZE, TEXT_DIM))
                .into_any_element()
                .into(),
        };
        let size_line = match (s.ocr.as_ref(), s.screenshot_size) {
            (Some(o), _) if o.candidates.len() > 1 => format!("{} · {}", compared_line(o), ocr_count_line(o)),
            (Some(o), _) => ocr_count_line(o),
            (None, _) if before_send(&s.phase) => format!("{}…", s.phase.label()),
            (None, Some((w, h))) => tr!(
                zh_tw: format!("螢幕截圖 {w} × {h}"),
                zh_cn: format!("屏幕截图 {w} × {h}"),
                ja: format!("スクリーンショット {w} × {h}"),
                en: format!("Screenshot {w} × {h}"),
            ),
            (None, None) => {
                tr!(zh_tw: "無螢幕截圖", zh_cn: "无屏幕截图", ja: "スクリーンショットなし", en: "No screenshot").to_string()
            }
        };
        let mut stats: Vec<String> = Vec::new();
        if let Some(t) = s.first_token {
            let secs = t.as_secs_f32();
            stats.push(tr!(
                zh_tw: format!("首字延遲 {secs:.1}s"),
                zh_cn: format!("首字延迟 {secs:.1}s"),
                ja: format!("最初の文字まで {secs:.1}s"),
                en: format!("First token {secs:.1}s"),
            ));
        }
        if let Some(u) = s.usage.as_ref() {
            let n = u.prompt_tokens + u.completion_tokens;
            stats.push(tr!(
                zh_tw: format!("{n} tokens"),
                zh_cn: format!("{n} tokens"),
                ja: format!("{n} トークン"),
                en: format!("{n} tokens"),
            ));
            if let Some(cost) = u.cost {
                stats.push(format!("${cost:.4}"));
            }
        }
        // 只送文字的那次：右邊一顆「辨識出的文字」展開鈕（窄的時候只留圖示）。
        let toggle = s.ocr.as_ref().map(|o| {
            let o_multi = o.candidates.len() > 1;
            let label = ocr_title();
            let open = self.ocr_open;
            let btn_w = 10.0 + 14.0 + 6.0 + text_width(window, label, FS_SM, sans_font(WEIGHT_MEDIUM)) + 14.0;
            // 比較多種語言時資訊列的字比較長，要更寬才帶字（不然「採用」那一行會被截掉）。
            let base = if o_multi { 460.0 } else { 320.0 };
            let show_label = f32::from(window.viewport_size().width) >= base + btn_w;
            Btn::new("ocr-toggle")
                .small()
                .icon(Icon::ScanText)
                .pressed(open)
                .map(|b| if show_label { b.label(label) } else { b.tooltip(label) })
                .on_click(cx.listener(|this, _, _, cx| this.set_ocr_open(!this.ocr_open, cx)))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(SPACE_3))
            .px(px(SPACE_4))
            .pt(px(SPACE_3))
            .children(thumb)
            .child(if let Some(reason) = paused {
                div()
                    .id("meta-paused")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    // 和平常的兩行一樣高，暫停與恢復時下面的文字不會移動。
                    .min_h(px(38.))
                    .items_center()
                    .gap(px(SPACE_2))
                    .text_size(px(FS_SM))
                    .text_color(TEXT)
                    .child(icon(Icon::CirclePause, 14.0, TEXT_DIM))
                    .child(div().flex_1().min_w_0().child(reason))
            } else {
                let multi = s.ocr.as_ref().is_some_and(|o| o.candidates.len() > 1);
                let mut lines = vec![size_line];
                let mut full_lines = lines.clone();
                if let Some(o) = s.ocr.as_ref() {
                    if multi {
                        lines.push(ocr_choice_line(o, false));
                        full_lines.push(ocr_choice_line(o, true));
                    } else {
                        lines.push(ocr_engine_line(o));
                    }
                }
                if !stats.is_empty() {
                    lines.push(stats.join(" · "));
                }
                // 比較結果那一行可能很長（語言名稱、模型 id）：滑過時用提示框顯示完整的幾行（含完整的模型 id）。
                full_lines.extend(lines.iter().skip(full_lines.len()).cloned());
                let full: SharedString = full_lines.join("\n").into();
                mono(div())
                    .id("meta-lines")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .text_size(px(FS_XS))
                    .text_color(TEXT_DIM)
                    .when(multi, |d| {
                        d.tooltip(tooltip(full))
                    })
                    .children(lines.into_iter().map(|l| div().truncate().child(l)))
            })
            .children(toggle)
    }

    fn render_text(&mut self, s: &Snap, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 連續翻譯換句：新的一句還沒有字就繼續畫上一句。
        let held = if s.live.is_some() { self.held.resolve(s.id, &s.phase, &s.text) } else { None };
        let (phase, text, dim) = match &held {
            Some((line, dim)) => (&line.phase, &line.text, *dim),
            None => (&s.phase, &s.text, 0.0),
        };
        let busy = phase.is_busy() && held.is_none();
        let frame = if held.is_some() { Frame::full(text) } else { self.writer.tick(s.id, text, busy) };
        if frame.animating || (held.is_some() && dim < 1.0) {
            window.request_animation_frame();
        }

        let mut col = div().flex().flex_col().gap(px(SPACE_3)).w_full();

        // 展開的辨識文字：放在回答上面、一起捲動，底下一條分隔線。
        // 同時用多種語言辨識時上面一排版本可以切換（送出的那個標「採用」）。
        if let Some(o) = s.ocr.as_ref().filter(|_| self.ocr_open) {
            let copied = self.ocr_copied.active(COPIED_FOR);
            if copied {
                window.request_animation_frame();
            }
            let multi = o.candidates.len() > 1;
            let view = self.ocr_view.filter(|i| *i < o.candidates.len()).unwrap_or(o.chosen);
            let decided = o.choice.is_some();
            let viewing_chosen = !multi || view == o.chosen;
            let shown = if multi { o.candidates[view].text.clone() } else { o.text.clone() };
            let other = (!viewing_chosen).then(|| shown.clone());
            let used_label = tr!(zh_tw: "採用", zh_cn: "采用", ja: "採用", en: "Used");
            let tabs = multi.then(|| {
                div().flex().flex_wrap().gap(px(SPACE_1)).children(o.candidates.iter().enumerate().map(|(i, c)| {
                    let active = i == view;
                    let used = decided && i == o.chosen;
                    div()
                        .id(("ocr-version", i))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(28.))
                        .px(px(12.))
                        .rounded_full()
                        .text_size(px(FS_SM))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .map(|d| {
                            if active {
                                d.bg(INVERT_BG).text_color(ON_INVERT).font_weight(WEIGHT_SEMIBOLD)
                            } else {
                                d.bg(CONTROL).text_color(TEXT).hover(|s| s.bg(CONTROL_HOVER))
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ocr_view = Some(i);
                            cx.notify();
                        }))
                        .child(c.name.clone())
                        .when(used, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .text_size(px(FS_XS))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(if active { ON_INVERT } else { PRIMARY })
                                    .child(icon(Icon::Check, 12.0, if active { ON_INVERT } else { PRIMARY }))
                                    .child(used_label),
                            )
                        })
                }))
            });
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_2))
                    .pt(px(SPACE_1))
                    .pb(px(SPACE_3))
                    .border_b_1()
                    .border_color(BORDER)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(div().flex_1().min_w_0().text_size(px(FS_SM)).text_color(TEXT_DIM).child(ocr_title()))
                            .child(
                                Btn::new("copy-ocr")
                                    .small()
                                    .icon(if copied { Icon::Check } else { Icon::Copy })
                                    .label(if copied { copied_label() } else { words::copy() })
                                    .on_click(cx.listener(move |this, _, _, cx| this.copy_ocr(other.clone(), cx))),
                            ),
                    )
                    .children(tabs)
                    .child(
                        div()
                            .w_full()
                            .text_size(px(FS_SM))
                            .line_height(relative(LH_NORMAL))
                            .text_color(if viewing_chosen { TEXT } else { TEXT_DIM })
                            .child(shown),
                    ),
            );
        }

        if text.is_empty() && busy {
            // 等第一個字：三列骨架錯開脈動（延遲 120ms 才淡入）。
            let rows = div()
                .flex()
                .flex_col()
                .gap(px(SPACE_3))
                .pt(px(6.))
                .child(skeleton_line(("sk", 0usize), relative(0.92), 0.0))
                .child(skeleton_line(("sk", 1usize), relative(0.78), 0.14))
                .child(skeleton_line(("sk", 2usize), relative(0.56), 0.28));
            col = col.child(veil(("veil", s.id), rows));
        } else if !text.is_empty() {
            let streaming = busy || frame.behind(text);
            let cursor = streaming.then(|| mix(PRIMARY, PANEL, 0.7));
            let color = anim::lerp_color(TEXT, TEXT_DIM, dim);
            let body = frame.styled(text, TEXT_DIM, color, cursor);
            col = col.child(
                div()
                    .w_full()
                    .text_size(px(FS_LG))
                    .line_height(relative(LH_NORMAL))
                    .text_color(color)
                    .child(body),
            );
        }

        match phase {
            Phase::Failed(msg) => {
                col = col.child(alert_error(words::not_finished(), msg.clone()));
                if words::mentions_api_key(msg) {
                    let open = Btn::new("error-open-settings")
                        .icon(Icon::Settings)
                        .label(tr!(zh_tw: "開啟設定", zh_cn: "打开设置", ja: "設定を開く", en: "Open settings"))
                        .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.open_settings(cx))));
                    col = col.child(div().flex().child(open));
                }
            }
            Phase::Done | Phase::Cancelled if text.is_empty() => {
                col = col.child(div().text_color(TEXT_DIM).child(words::no_content()));
            }
            _ => {}
        }
        col.into_any_element()
    }

    /// 自動捲到最新：上一格停在底部就跟著；使用者往上捲就暫停。
    /// 視窗變大時可捲動的範圍變小，GPUI 會把位置夾回新的底部：位置變小了但仍在底部，不算往上捲。
    fn update_follow(&mut self) {
        let max = f32::from(self.scroll.max_offset().height);
        let offset = -f32::from(self.scroll.offset().y);
        if self.pin_top {
            if max > self.pin_max + 0.5 || offset > 0.5 {
                // 展開後的版面已經量好（或使用者已經捲動）：照一般規則。
                self.pin_top = false;
            } else {
                self.follow = false;
                self.scroll.set_offset(point(px(0.), px(0.)));
                self.last_offset = 0.0;
                return;
            }
        }
        if self.follow {
            if offset + 2.0 < self.last_offset && offset + 2.0 < max {
                self.follow = false;
            }
        } else if offset >= max - 2.0 {
            self.follow = true;
        }
        if self.follow {
            self.scroll.set_offset(point(px(0.), px(-max)));
            self.last_offset = max;
        } else {
            self.last_offset = offset;
        }
    }

    fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let busy = state.current.as_ref().is_some_and(|s| s.phase.is_busy());
        let rows: Vec<AnyElement> = state
            .history
            .iter()
            .map(|h| {
                let id = h.id;
                let first_line = h
                    .text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .to_string();
                let snippet = if first_line.is_empty() {
                    match &h.phase {
                        Phase::Failed(m) => m.clone(),
                        p => p.label().to_string(),
                    }
                } else {
                    first_line
                };
                let failed = matches!(h.phase, Phase::Failed(_));
                div()
                    .id(("history-row", id))
                    .flex()
                    .items_center()
                    .gap(px(SPACE_3))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(RADIUS_ITEM))
                    .border_1()
                    .border_color(transparent_black())
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(CONTROL))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.showing_history = false;
                                this.state.update(cx, |s, cx| s.show_history(id, cx));
                            }))
                    })
                    .when(busy, |d| d.opacity(0.6))
                    .child(badge(session_badge(h), BadgeKind::Default))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(FS_SM))
                            .text_color(if failed { DANGER } else { TEXT })
                            .child(snippet),
                    )
                    .child(
                        mono(div())
                            .flex_none()
                            .text_size(px(FS_XS))
                            .text_color(TEXT_DIM)
                            .child(format!("{:.1}s", h.elapsed().as_secs_f32())),
                    )
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        div()
            .id("history")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(SPACE_3))
            .gap(px(2.))
            .overflow_y_scrollbar()
            .child(
                div()
                    .px(px(6.))
                    .pb(px(SPACE_2))
                    .text_size(px(FS_LG))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(TEXT_STRONG)
                    .child(history_label()),
            )
            .when(empty, |d| {
                d.child(div().px(px(6.)).text_size(px(FS_SM)).text_color(TEXT_DIM).child(tr!(
                    zh_tw: "尚無紀錄",
                    zh_cn: "尚无记录",
                    ja: "履歴はありません",
                    en: "No history",
                )))
            })
            .children(rows)
            .into_any_element()
    }

    fn render_pill(&mut self, s: &Snap, window: &mut Window) -> AnyElement {
        let label = s.phase.label();
        let (bg, fg) = match &s.phase {
            Phase::Done => (mix(PRIMARY, PANEL, 0.16), PRIMARY),
            Phase::Failed(_) => (DANGER, ON_DANGER),
            Phase::Cancelled => (CONTROL, TEXT_DIM),
            _ => (CONTROL_HOVER, TEXT),
        };
        let target_w = pill_width(window, label);
        let key = (s.id, std::mem::discriminant(&s.phase));
        let pill = &mut self.pill;
        match pill.key {
            None => {
                pill.width.jump(target_w);
                pill.bg = ColorTween::new(bg);
                pill.fg = ColorTween::new(fg);
            }
            Some(prev) if prev != key => {
                pill.width.set(target_w, anim::PILL_SWITCH, anim::EASE_OUT);
                pill.bg.set(bg, anim::PILL_SWITCH);
                pill.fg.set(fg, anim::PILL_SWITCH);
                // 同一筆從進行中變成完成才彈；切到舊紀錄不彈。
                pill.bounce_at = (prev.0 == s.id && s.phase == Phase::Done).then(Instant::now);
            }
            Some(_) => {
                if (pill.width.target() - target_w).abs() > 0.5 {
                    pill.width.jump(target_w);
                }
            }
        }
        pill.key = Some(key);

        let scale = match pill.bounce_at {
            Some(at) => {
                let t = anim::progress(at, Duration::ZERO, anim::PILL_BOUNCE);
                anim::lerp(0.96, 1.0, anim::ease_spring(t))
            }
            None => 1.0,
        };
        let bouncing = pill.bounce_at.is_some_and(|at| at.elapsed() < anim::dur(anim::PILL_BOUNCE));
        if pill.width.is_animating() || pill.bg.is_animating() || bouncing {
            window.request_animation_frame();
        }

        let w = pill.width.value();
        let bg = pill.bg.value();
        let fg = pill.fg.value();
        let icon_size = 14.0 * scale;
        let indicator = match &s.phase {
            p if p.is_busy() => spinner(("pill-spin", s.id), icon_size, fg),
            Phase::Done => icon(Icon::CircleCheck, icon_size, fg).into_any_element(),
            Phase::Failed(_) => icon(Icon::CircleAlert, icon_size, fg).into_any_element(),
            _ => icon(Icon::CircleStop, icon_size, fg).into_any_element(),
        };
        // GPUI 的 div 沒有 transform：外框固定原尺寸，裡面的膠囊連字一起按比例畫，鄰居不會被推動。
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(w))
            .h(px(24.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0 * scale))
                    .w(px(w * scale))
                    .h(px(24.0 * scale))
                    .pl(px(10.0 * scale))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(FS_SM * scale))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .whitespace_nowrap()
                    .child(indicator)
                    .child(label),
            )
            .into_any_element()
    }

    /// 連續翻譯時的底部列：進行中的標示與句數，右邊是複製與停止。每一句都一樣，不會跟著句子變動。
    /// 沒有重新產生：下一句很快就會換掉它。
    fn render_live_footer(&mut self, live: &Live, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // 停止之後換回一般的狀態膠囊時直接就位。
        self.pill.key = None;
        let copied = self.copied.active(COPIED_FOR);
        if copied {
            window.request_animation_frame();
        }
        let n = live.lines;
        let count = (n > 0).then(|| {
            tr!(
                zh_tw: format!("{n} 句"),
                zh_cn: format!("{n} 句"),
                ja: format!("{n} 文"),
                en: if n == 1 { "1 line".to_string() } else { format!("{n} lines") },
            )
        });
        let label = live::state_label(live.paused.is_some());
        // 視窗比這窄就只留圖示。標示：左右內距 10、圖示 12、間距 6；元素之間的間距 8。
        let copy_w = button_width(window, words::copy()).max(button_width(window, copied_label()));
        let full_w = SPACE_3 * 2.0
            + (10.0 * 2.0 + 12.0 + 6.0 + text_width(window, label, FS_SM, sans_font(WEIGHT_SEMIBOLD)))
            + count.as_ref().map_or(0.0, |c| SPACE_2 + text_width(window, c, FS_SM, mono_font(WEIGHT_NORMAL)))
            + live.memory.as_ref().map_or(0.0, |_| SPACE_2 + BTN_H)
            + copy_w
            + button_width(window, words::stop())
            + SPACE_2 * 3.0;
        let narrow = f32::from(window.viewport_size().width) < full_w;
        let count = count.map(|c| mono(div()).text_size(px(FS_SM)).text_color(TEXT_DIM).whitespace_nowrap().child(c));
        let copy = Btn::new("copy")
            .icon(if copied { Icon::Check } else { Icon::Copy })
            .disabled(self.showing_history || live.lines == 0 || self.held.shown().is_none())
            .map(|b| if narrow { b.tooltip(words::copy()) } else { b.label(if copied { copied_label() } else { words::copy() }) })
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        let stop = Btn::new("stop-watch")
            .icon(Icon::Square)
            .map(|b| if narrow { b } else { b.label(words::stop()) })
            .tooltip(live::stop_label())
            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.stop_watch(cx))));
        // 連續翻譯用得到翻譯記憶時：按了打開「快捷設定」的「記憶」，換記憶專案。
        let memory = live.memory.clone().map(|tip| {
            let state = self.state.clone();
            Btn::new("open-memory")
                .round()
                .icon(Icon::NotebookText)
                .tooltip(tip)
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.open_quick_settings(Some(QuickPage::Memory), cx)))
        });
        footer_bar()
            .child(live_badge(label, live.paused.is_some()).h(px(24.)).px(px(10.)).text_size(px(FS_SM)))
            .children(count)
            .child(div().flex_1())
            .children(memory)
            .child(copy)
            .child(stop)
    }

    fn render_footer(&mut self, s: &Snap, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let copy_label = words::copy();
        let copied_label = copied_label();
        let regen_label = tr!(zh_tw: "重新產生", zh_cn: "重新生成", ja: "再生成", en: "Regenerate");
        let stop_label = words::stop();
        // 翻譯服務與覆蓋原文用不到提示詞：沒有「選擇提示詞」。
        let choose_prompt = s.model.is_some() && !s.overlay;
        let busy_now = s.phase.is_busy();
        let full_w = footer_full_width(
            window,
            s.phase.label(),
            &[copied_label, copy_label],
            regen_label,
            choose_prompt,
            busy_now.then_some(stop_label),
        );
        let narrow = f32::from(window.viewport_size().width) < full_w;
        let busy = s.phase.is_busy();
        // 擷取與辨識還沒完成：還沒有可以重送的東西。
        let capturing = before_send(&s.phase);
        let copied = self.copied.active(COPIED_FOR);
        if copied {
            window.request_animation_frame();
        }
        let pill = self.render_pill(s, window);
        let presets: Vec<(String, String)> = self
            .state
            .read(cx)
            .settings
            .presets
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();

        let copy_btn = Btn::new("copy")
            .icon(if copied { Icon::Check } else { Icon::Copy })
            .disabled(s.text.is_empty())
            .map(|b| if narrow { b.tooltip(copy_label) } else { b.label(if copied { copied_label } else { copy_label }) })
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));

        let regen_btn = Btn::new("regenerate")
            .icon(Icon::RefreshCw)
            .disabled(capturing)
            .map(|b| if narrow { b.tooltip(regen_label) } else { b.label(regen_label) })
            .on_click(cx.listener(|this, _, _, cx| this.regenerate(None, cx)));

        let menu_open = self.menu_open_at.is_some();
        let chevron = choose_prompt.then(|| {
            div()
                .relative()
                .child(
                    Btn::new("regenerate-menu")
                        .round()
                        .icon(Icon::ChevronDown)
                        .pressed(menu_open)
                        .disabled(capturing)
                        .when(!menu_open, |b| {
                            b.tooltip(tr!(
                                zh_tw: "選擇提示詞",
                                zh_cn: "选择提示词",
                                ja: "プロンプトを選択",
                                en: "Choose prompt",
                            ))
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx))),
                )
                .when_some(self.menu_open_at, |d, at| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .child(deferred(
                                anchored()
                                    .anchor(Corner::BottomRight)
                                    .snap_to_window_with_margin(px(8.))
                                    .child(self.render_menu(at, &s.preset_id, presets, window, cx)),
                            )),
                    )
                })
        });

        let stop_btn = busy.then(|| {
            Btn::new("stop")
                .icon(Icon::Square)
                .map(|b| if narrow { b.tooltip(stop_label) } else { b.label(stop_label) })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.update(cx, |s, cx| s.cancel(cx));
                }))
        });

        footer_bar()
            .child(pill)
            .child(
                mono(div())
                    .min_w(px(48.))
                    .text_size(px(FS_SM))
                    .text_color(TEXT_DIM)
                    .child(format!("{:.1}s", s.elapsed.as_secs_f32())),
            )
            .child(div().flex_1())
            .child(copy_btn)
            .child(div().flex().items_center().gap(px(2.)).child(regen_btn).children(chevron))
            .children(stop_btn)
    }

    fn render_menu(
        &self,
        opened: Instant,
        current: &str,
        presets: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // 開啟：淡入 140ms＋由下方 4px 移到定位 180ms；項目延遲 40ms + i×15ms。
        let fade = anim::ease_out(anim::progress(opened, Duration::ZERO, anim::POP_FADE));
        let rise = anim::ease_out(anim::progress(opened, Duration::ZERO, anim::POP_MOVE));
        let total = Duration::from_millis(40 + 15 * presets.len() as u64 + 140);
        if opened.elapsed() < anim::dur(total) {
            window.request_animation_frame();
        }
        let items = presets.into_iter().enumerate().map(|(i, (id, name))| {
            let selected = id == current;
            let item_t = anim::ease_out(anim::progress(
                opened,
                Duration::from_millis(40 + 15 * i as u64),
                anim::POP_FADE,
            ));
            div()
                .id(("menu-item", i))
                .flex()
                .items_center()
                .gap(px(SPACE_2))
                .h(px(32.))
                .px(px(SPACE_3))
                .rounded_full()
                .text_size(px(FS_SM))
                .text_color(TEXT)
                .opacity(item_t)
                .cursor_pointer()
                .hover(|s| s.bg(CONTROL))
                .on_click(cx.listener(move |this, _, _, cx| this.regenerate(Some(id.clone()), cx)))
                .child(div().flex_1().child(name))
                .when(selected, |d| d.child(icon(Icon::Check, 14.0, PRIMARY)))
        });
        div()
            .id("regenerate-pop")
            .occlude()
            .mb(px(6. + 4. * (1.0 - rise)))
            .min_w(px(200.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(RADIUS_POP))
            .border_1()
            .border_color(BORDER)
            .bg(PANEL)
            .shadow(shadow_pop())
            .opacity(fade)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_menu(cx)))
            .children(items)
    }
}

/// 底部列的外框。
fn footer_bar() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(SPACE_2))
        .h(px(52.))
        .px(px(SPACE_3))
        .border_t_1()
        .border_color(BORDER)
}

/// 這一次的徽章：提示詞。翻譯服務與覆蓋原文用不到提示詞，是服務名稱（自動改用另一家時是實際翻譯的那一家）
/// 或「覆蓋原文」。
fn session_badge(s: &Session) -> String {
    match Translator::from_model(&s.model) {
        Some(translator) => translator.name().into(),
        None if s.overlay.is_some() => words::overlay_mode().into(),
        None => s.preset_name.clone(),
    }
}


/// 擷取、本機辨識或決策模型挑版本還沒完成（還沒有東西可以重送）。
fn before_send(phase: &Phase) -> bool {
    matches!(phase, Phase::Capturing | Phase::Recognizing | Phase::Choosing)
}

fn history_label() -> &'static str {
    tr!(zh_tw: "歷史紀錄", zh_cn: "历史记录", ja: "履歴", en: "History")
}

fn copied_label() -> &'static str {
    tr!(zh_tw: "已複製", zh_cn: "已复制", ja: "コピーしました", en: "Copied")
}

/// 展開鈕與展開區的標題。
fn ocr_title() -> &'static str {
    tr!(zh_tw: "辨識文字", zh_cn: "识别文字", ja: "認識テキスト", en: "Recognized text")
}

/// 資訊列第一行（只送文字的那次）：「辨識 12 行 · 48 ms」。連續翻譯沒有辨識耗時（是 0），只寫行數。
fn ocr_count_line(o: &OcrSnap) -> String {
    let n = o.line_count;
    let took = if o.elapsed.is_zero() { String::new() } else { format!(" · {}", short_duration(o.elapsed)) };
    tr!(
        zh_tw: format!("辨識 {n} 行{took}"),
        zh_cn: format!("识别 {n} 行{took}"),
        ja: format!("{n} 行を認識{took}"),
        en: format!("Recognized {n} {}{took}", if n == 1 { "line" } else { "lines" }),
    )
}

/// 「3 種語言」（多語言辨識時資訊列第一行的開頭）。
fn compared_line(o: &OcrSnap) -> String {
    let n = o.candidates.len();
    tr!(
        zh_tw: format!("{n} 種語言"),
        zh_cn: format!("{n} 种语言"),
        ja: format!("{n} 言語"),
        en: format!("{n} languages"),
    )
}

/// 資訊列第二行（多語言辨識時）：「採用 日本語（93%） · jev-1.14 · 640 ms」／「採用 日本語 · 本機規則」／
/// 決策模型沒有回應的原因／「各語言結果相同」；還在挑時「決策模型選擇中…」。
/// 資訊列很窄：模型用 `short_model_id`；`full_id` 時寫完整的 id（滑過的提示框用）。
fn ocr_choice_line(o: &OcrSnap, full_id: bool) -> String {
    let used = |detail: String| {
        let x = o.candidates.get(o.chosen).map(|c| c.name.as_str()).unwrap_or("?");
        tr!(
            zh_tw: format!("採用 {x}{detail}"),
            zh_cn: format!("采用 {x}{detail}"),
            ja: format!("採用：{x}{detail}"),
            en: format!("Used {x}{detail}"),
        )
    };
    match &o.choice {
        None => tr!(
            zh_tw: "決策模型選擇中…",
            zh_cn: "决策模型选择中…",
            ja: "判定モデルが選択中…",
            en: "Decision model choosing…",
        )
        .to_string(),
        Some(OcrChoice::Model { model, elapsed, probability }) => {
            let model = if full_id { model.as_str() } else { short_model_id(model) };
            let took = short_duration(*elapsed);
            // 選中版本的機率（回應沒給就不寫括號）。
            let probability = probability.map(percent).map_or_else(String::new, |p| {
                tr!(
                    zh_tw: format!("（{p}）"),
                    zh_cn: format!("（{p}）"),
                    ja: format!("（{p}）"),
                    en: format!(" ({p})"),
                )
            });
            used(format!("{probability} · {model} · {took}"))
        }
        Some(OcrChoice::Fallback(reason)) => reason.clone(),
        Some(OcrChoice::Local) => {
            used(format!(" · {}", words::local_rule()))
        }
        Some(OcrChoice::Identical) => tr!(
            zh_tw: "各語言結果相同",
            zh_cn: "各语言结果相同",
            ja: "全言語で同じ結果",
            en: "Same result in every language",
        )
        .to_string(),
    }
}

/// 資訊列上的短模型 id：去掉作者，也去掉結尾的日期版本（`typesafe/jev-1.14-20261014` → `jev-1.14`）。
fn short_model_id(model: &str) -> &str {
    let name = model.rsplit('/').next().unwrap_or(model);
    match name.rsplit_once('-') {
        Some((head, date)) if !head.is_empty() && date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => name,
    }
}

/// 機率（0–1）→「93%」。
fn percent(p: f32) -> String {
    format!("{:.0}%", (p * 100.0).clamp(0.0, 100.0))
}

/// 「48 ms」或「1.2 s」。
fn short_duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 { format!("{ms} ms") } else { format!("{:.1} s", d.as_secs_f32()) }
}

/// 資訊列第二行：引擎（語言），例如「Windows 內建（日本語）」「PaddleOCR」。
/// 和行數分兩行放：Windows 的語言名稱可能很長（「English (United States)」），擠在一行會被截掉。
fn ocr_engine_line(o: &OcrSnap) -> String {
    match (o.engine, o.language.as_deref()) {
        (OcrEngine::Windows, Some(lang)) => tr!(
            zh_tw: format!("Windows 內建（{lang}）"),
            zh_cn: format!("Windows 内置（{lang}）"),
            ja: format!("Windows 標準（{lang}）"),
            en: format!("Windows built-in ({lang})"),
        ),
        (OcrEngine::Windows, None) => words::windows_ocr().to_string(),
        (OcrEngine::Paddle, _) => "PaddleOCR".to_string(),
    }
}

/// 狀態膠囊的寬度：左內距 10＋圖示 14＋間距 6＋字＋右內距 12。
fn pill_width(window: &Window, label: &str) -> f32 {
    (10.0 + 14.0 + 6.0 + text_width(window, label, FS_SM, sans_font(WEIGHT_SEMIBOLD)) + 12.0).ceil()
}

/// 帶圖示與字的按鈕多寬：左內距 12＋圖示 15＋間距 6＋字＋右內距 14。
fn button_width(window: &Window, label: &str) -> f32 {
    12.0 + ICON_SIZE + 6.0 + text_width(window, label, FS_SM, sans_font(WEIGHT_MEDIUM)) + 14.0
}

/// 底部列目前的按鈕都帶字時需要的寬度；視窗比這窄就只留圖示（英文、日文的字比中文長）。
/// 「複製」用「複製／已複製」較長的那個量，按了複製不會讓整排忽然收起字；停止鈕只在進行中算。
/// `menu`：重新產生旁邊有沒有選提示詞的選單鈕。
fn footer_full_width(
    window: &Window,
    pill: &str,
    copy_labels: &[&str],
    regen: &str,
    menu: bool,
    stop: Option<&str>,
) -> f32 {
    let btn = |label: &str| button_width(window, label);
    let copy = copy_labels.iter().map(|l| btn(l)).fold(0.0, f32::max);
    // 左右內距 12×2、秒數 48、選單鈕 32＋和重新產生之間 2；元素之間的間距 8（膠囊、秒數、空白、複製、重新產生）。
    let mut w = SPACE_3 * 2.0 + pill_width(window, pill) + 48.0 + copy + btn(regen) + SPACE_2 * 4.0;
    if menu {
        w += 2.0 + 32.0;
    }
    if let Some(stop) = stop {
        w += SPACE_2 + btn(stop);
    }
    w.ceil()
}

impl Render for ResponseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let live = Live::of(self.state.read(cx), DisplayMode::Window);
        let snap = self.snapshot(cx);
        let title = self.render_title(snap.as_ref(), window, cx);

        let body = match (&snap, self.showing_history) {
            (_, true) => self.render_history(cx),
            (None, false) => match &live {
                Some(live) => self.render_live_waiting(live),
                None => self.render_empty(cx),
            },
            (Some(s), false) => {
                let text = self.render_text(s, window, cx);
                self.update_follow();
                // 截圖資訊列是固定在上面的小標頭：文字往上捲時從它下緣的分隔線底下消失，
                // 不會緊貼「首字…」那一行（沒捲動時不畫線，短回答保持乾淨）。
                // 不畫線時用透明，不用面板色：背景半透明時面板色的線會看得到。
                let scrolled = -f32::from(self.scroll.offset().y) > 0.5;
                let meta = self
                    .render_meta(s, window, cx)
                    .pb(px(SPACE_2))
                    .border_b_1()
                    .border_color(if scrolled { to_hsla(BORDER) } else { transparent_black() });
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(meta)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("response-scroll")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .px(px(SPACE_4))
                                    .pt(px(SPACE_2))
                                    .pb(px(SPACE_4))
                                    .child(text),
                            )
                            .vertical_scrollbar(&self.scroll),
                    )
                    .into_any_element()
            }
        };
        let footer = match (&live, &snap) {
            // 看歷史紀錄時也要能停止。
            (Some(live), _) => Some(self.render_live_footer(live, window, cx).into_any_element()),
            (None, Some(s)) if !self.showing_history => Some(self.render_footer(s, window, cx).into_any_element()),
            _ => None,
        };

        let opacity = self
            .state
            .read(cx)
            .settings
            .response_window
            .background_opacity
            .clamp(MIN_BACKGROUND_OPACITY, 1.0);

        sans(div())
            .id("response-view")
            .key_context(CONTEXT_RESPONSE)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_regenerate))
            .on_action(cx.listener(Self::on_stop))
            .size_full()
            .flex()
            .flex_col()
            .bg(panel_bg(opacity))
            .text_color(TEXT)
            .text_size(px(FS_MD))
            .child(title)
            .child(body)
            .children(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{percent, short_model_id};

    #[test]
    fn decision_line_parts() {
        assert_eq!(short_model_id("typesafe/jev-1.14-20261014"), "jev-1.14");
        assert_eq!(short_model_id("typesafe/jev-1.14"), "jev-1.14");
        assert_eq!(short_model_id("x/model-2026"), "model-2026");
        assert_eq!(short_model_id("plain"), "plain");
        assert_eq!(percent(0.934), "93%");
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(1.2), "100%");
    }
}
