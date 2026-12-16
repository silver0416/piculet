//! 置頂字幕：透明背景的 PopUp 視窗裡一個 `--c-panel` 大圓角面板（24px），沒有陰影
//! （視窗管理用 [`SubtitleEvent::HitRegion`] 設視窗區域，區域外不畫，陰影一定會被切掉）。
//!
//! - 面板底色用設定的背景不透明度（預設 100%，可以到 0%＝全透明）；邊框粗細與顏色可設定（預設沒有邊框）。
//!   全透明時，滑鼠在面板上、或在面板上按下到放開（拖動、調整大小）期間疊一圈 2px 黃框，
//!   看得出面板在哪、可以抓哪裡；框是絕對定位疊上去的，文字不會位移。
//! - 左邊小狀態指示（轉圈／完成／失敗／停止），文字靠左。設定關掉「完成時顯示勾勾」時完成不畫勾勾，
//!   但位置保留（完成那一刻文字不重排）。字型、字級、粗細、文字顏色、文字外框來自設定；
//!   狀態指示、錯誤訊息、badge 維持原本的 token 顏色。
//! - 文字外框：GPUI 沒有文字描邊，用同一段文字以外框色往 8（細）或 16（粗）個方向偏移疊在本文底下。
//! - 大小：設定裡沒有 `panel_size` 時依內容自動（寬度上限 max_width、最多 6 行）；有的話固定那個大小（直接跳到、
//!   不過渡，拖邊緣時才跟得上游標），內容較長就捲動。面板內側的邊緣與角落可以拖曳調整大小
//!   （[`SubtitleEvent::ResizeStarted`]，實際調整由視窗管理做）。
//! - 更長的內容可用滾輪捲動：串流時跟著最新一行，使用者往上捲就停在那裡，捲回底部才恢復跟隨。
//!   上面或下面還有內容時，面板上緣／下緣出現「上方 N 行」「下方 N 行」小 badge（後者點了回到最新），
//!   滑過時另有細捲軸。
//! - 出現時 220ms ease-out 由下方 8px 滑入＋淡入；寬高改變時面板 220ms 平滑過渡。
//! - 視窗尺寸由 [`SubtitleEvent::DesiredSize`] 告訴視窗管理：變大立刻送（先讓出空間，面板再長大）；
//!   變小等面板縮完才送。尺寸含透明外距（[`SUBTITLE_INSET_TOP`] 等三個常數），外距只留伸出面板的
//!   工具列與 badge 需要的空間。
//! - 面板在視窗裡用絕對座標擺（水平置中、貼錨定的那一邊），同一組座標也拿來算 [`SubtitleEvent::HitRegion`]。
//! - 滑過時右上角出現跨在上緣的小工具列（在視窗中查看、複製、設定、關閉），不蓋住文字；上緣中央出現拖曳握把。
//! - 在面板上（按鈕、badge、邊緣拖曳區以外）左鍵按下送 [`SubtitleEvent::DragStarted`]，拖動由視窗管理輪詢游標完成
//!   （UI 不呼叫 Win32）。按鈕、badge、邊緣拖曳區按下時 stop_propagation，不會觸發拖動。
//! - 連續翻譯進行中（[`Live`]）：左邊的狀態指示固定是主色的點，暫停是暫停圖示並寫出原因；還沒有第一句時寫
//!   「等待畫面文字」；工具列的「以視窗開啟」換成停止。換句時不重播進場、不畫骨架：上一句留著直到新的一句有字
//!   （[`Held`]），寬度整輪只長不縮，行數等這一句收完才縮，所以文字的左緣不會每句移動；換成比較長的一句時
//!   面板馬上變大（不過渡），字不會先擠在舊的大小裡重新換行。
//! - 換介面語言：字串在 render 當下翻；這一筆已經長到的寬度（只長不縮）是照舊語言的字量的，換了就從頭量。

use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::scroll::ScrollableElement;
use st_i18n::{Lang, tr};
use st_config::{
    DisplayMode, MAX_SUBTITLE_BORDER_WIDTH, MAX_SUBTITLE_OUTLINE_WIDTH, MAX_SUBTITLE_PANEL_HEIGHT,
    MAX_SUBTITLE_PANEL_WIDTH, MIN_SUBTITLE_BACKGROUND_OPACITY, MIN_SUBTITLE_PANEL_HEIGHT,
    MIN_SUBTITLE_PANEL_WIDTH, SubtitlePosition,
};

use super::anim::{self, Tween};
use super::components::*;
use super::live::{self, Held, Live};
use super::theme::*;
use super::typewriter::{self, Frame, Typewriter};
use super::words;
use super::{
    CONTEXT_SUBTITLE, CloseWindow, SUBTITLE_INSET_BOTTOM, SUBTITLE_INSET_SIDE, SUBTITLE_INSET_TOP, SubtitleEvent,
};
use crate::state::{AppState, Phase, QuickPage};

/// 面板內距。
const PAD_X: f32 = 24.0;
const PAD_Y: f32 = 16.0;
/// 狀態指示與文字的間距。
const GAP: f32 = 12.0;
/// 自動大小時最多顯示幾行。
const MAX_LINES: usize = 6;
/// 面板寬度以這個級距長大，避免每多一個字就改一次視窗大小。
const WIDTH_STEP: f32 = 40.0;
/// 等第一個字時內容區的寬度。
const WAIT_W: f32 = 260.0;
/// 捲軸放在右內距裡（捲軸寬 16），不蓋住字。
const SCROLL_GUTTER: f32 = 16.0;
/// 小工具列高度：28 的按鈕＋上下 2 的內距＋框線。
const TOOLS_H: f32 = 34.0;
/// 小工具列寬度：4 顆 28 的圓鈕＋3 個 2 的間距＋左右 2 的內距＋框線。按鈕數量改了要跟著改
/// （連續翻譯時第一顆從「以視窗開啟」換成停止，還是 4 顆）。
const TOOLS_W: f32 = 4.0 * 28.0 + 3.0 * 2.0 + 2.0 * 2.0 + 2.0;
/// 用到翻譯記憶時多一顆按鈕。
const TOOL_STEP: f32 = 28.0 + 2.0;
/// 「上面／下方 N 行」badge 的高度，與它跨出面板內緣的距離。
const BADGE_H: f32 = 20.0;
const BADGE_OUT: f32 = 11.0;
/// badge 除了文字以外的寬度：左右內距 8＋圖示 12＋間距 4＋左右框線。
const BADGE_CHROME: f32 = SPACE_2 * 2.0 + 12.0 + SPACE_1 + 2.0;
/// 出現動畫：由下方幾 px 滑入。
const ENTER_RISE: f32 = 8.0;
/// 面板內側的調整大小拖曳區：邊的厚度、角落的邊長。
const RESIZE_EDGE: f32 = 6.0;
const RESIZE_CORNER: f32 = 14.0;
/// 全透明時滑過／按住的黃框粗細。
const FRAME_W: f32 = 2.0;

// 伸出面板的東西（工具列、badge、出現時的滑入）都要完整落在視窗的透明外距裡，否則會被視窗邊緣切掉。
// 絕對定位以邊框內緣為準，邊框越粗伸出去越少；這裡用最壞的情況（沒有邊框）檢查。
const _: () = {
    let tools_out = TOOLS_H / 2.0;
    assert!(tools_out <= SUBTITLE_INSET_TOP && BADGE_OUT <= SUBTITLE_INSET_TOP);
    assert!(BADGE_OUT <= SUBTITLE_INSET_BOTTOM && ENTER_RISE <= SUBTITLE_INSET_BOTTOM);
};
const COPIED_FOR: Duration = Duration::from_millis(1500);

pub struct SubtitleView {
    state: Entity<AppState>,
    focus: FocusHandle,
    writer: Typewriter,
    panel_w: Tween,
    panel_h: Tween,
    session: Option<u64>,
    /// 這一筆面板長到多寬（同一筆只長不縮，免得寬度跟著字數抖動）。
    grown_w: f32,
    emitted: Option<Size<Pixels>>,
    /// 上一格的（session, 狀態種類）：同一筆由進行中變完成時彈一下。用種類不用文字，換語言才不會誤彈。
    phase_key: Option<(u64, std::mem::Discriminant<Phase>)>,
    /// 上一格的介面語言。
    lang: Lang,
    bounce_at: Option<Instant>,
    copied: Flash,
    scroll: ScrollHandle,
    /// 自動捲到最新；使用者往上捲就暫停，捲回底部再恢復。
    follow: bool,
    last_offset: f32,
    /// 滑鼠在面板上／在工具列上（工具列有一半在面板外，所以分開記）。
    hover_panel: bool,
    hover_tools: bool,
    /// 在面板上（或邊緣拖曳區）左鍵按下、還沒放開：拖動與調整大小期間游標可能跑出面板，黃框仍要留著。
    pressing: bool,
    /// 這一筆開始出現的時間（出現動畫用）。
    enter_at: Option<Instant>,
    /// 上次送出的 HitRegion。
    region: Option<(Vec<Bounds<Pixels>>, f32)>,
    /// 上一格連續翻譯正在這裡進行。
    live: bool,
    /// 連續翻譯換句時留著的上一句。
    held: Held,
    /// 連續翻譯時這一句顯示過最多幾行：還在回應時面板不縮，免得先縮成一行又長回來。
    live_lines: usize,
    /// 上一格畫的是連續翻譯的狀態文字（等待、暫停），不是句子。
    shows_message: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SubtitleEvent> for SubtitleView {}

impl SubtitleView {
    pub fn new(state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            focus: cx.focus_handle(),
            writer: Typewriter::new(),
            panel_w: Tween::new(MIN_SUBTITLE_PANEL_WIDTH),
            panel_h: Tween::new(64.0),
            session: None,
            grown_w: 0.0,
            emitted: None,
            phase_key: None,
            lang: st_i18n::current(),
            bounce_at: None,
            copied: Flash::default(),
            scroll: ScrollHandle::new(),
            follow: true,
            last_offset: 0.0,
            hover_panel: false,
            hover_tools: false,
            pressing: false,
            enter_at: None,
            region: None,
            live: false,
            held: Held::default(),
            live_lines: 0,
            shows_message: false,
            _subscriptions: vec![observe],
        }
    }

    fn on_close(&mut self, _: &CloseWindow, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SubtitleEvent::CloseRequested);
    }

    /// 停止連續翻譯。還沒有第一句時沒有東西可以留著看，字幕一起關掉。
    fn stop_watch(&mut self, nothing_yet: bool, cx: &mut Context<Self>) {
        if nothing_yet {
            cx.emit(SubtitleEvent::CloseRequested);
        }
        self.state.update(cx, |s, cx| s.stop_watch(cx));
    }

    /// 複製畫面上的文字。連續翻譯換句時畫面上還是上一句，複製的就是它。
    fn copy(&mut self, cx: &mut Context<Self>) {
        let copied = match self.held.shown().filter(|_| self.live) {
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

    /// 回報視窗需要的大小：變大立刻送；變小等面板縮完再送。這一格有送就回傳送出的大小。
    fn report_size(&mut self, target: (f32, f32), cx: &mut Context<Self>) -> Option<Size<Pixels>> {
        let (mt, mx, mb) = (SUBTITLE_INSET_TOP, SUBTITLE_INSET_SIDE, SUBTITLE_INSET_BOTTOM);
        let w = target.0.max(self.panel_w.value()).ceil() + mx * 2.0;
        let h = target.1.max(self.panel_h.value()).ceil() + mt + mb;
        let want = size(px(w), px(h));
        let grow = match self.emitted {
            None => true,
            Some(e) => want.width > e.width || want.height > e.height,
        };
        let shrink_done = self.emitted.is_some_and(|e| e != want)
            && !self.panel_w.is_animating()
            && !self.panel_h.is_animating();
        if grow || shrink_done {
            let want = match self.emitted {
                // 只有一邊變大時，另一邊維持（縮的那邊等動畫完再說）。
                Some(e) if grow && !shrink_done => size(want.width.max(e.width), want.height.max(e.height)),
                _ => want,
            };
            if self.emitted != Some(want) {
                self.emitted = Some(want);
                cx.emit(SubtitleEvent::DesiredSize(want));
                return Some(want);
            }
        }
        None
    }

    /// 需要畫出來、能點的範圍變了才送（座標取整到整數邏輯像素、往外取）。
    fn report_region(&mut self, rects: Vec<Bounds<Pixels>>, scale: f32, cx: &mut Context<Self>) {
        let rects: Vec<Bounds<Pixels>> = rects
            .into_iter()
            .map(|b| {
                let (l, t) = (f32::from(b.left()).floor(), f32::from(b.top()).floor());
                let (r, bt) = (f32::from(b.right()).ceil(), f32::from(b.bottom()).ceil());
                Bounds::from_corners(point(px(l), px(t)), point(px(r), px(bt)))
            })
            .collect();
        if self.region.as_ref().is_some_and(|(r, s)| *r == rects && *s == scale) {
            return;
        }
        self.region = Some((rects.clone(), scale));
        cx.emit(SubtitleEvent::HitRegion(rects, scale));
    }

    /// 跟隨最新：上一格停在底部就繼續貼底；使用者往上捲就暫停，捲回底部再恢復。
    /// 面板長高（或變寬）時可捲動的範圍變小，GPUI 會把位置夾回新的底部：位置變小了但仍在底部，不算往上捲。
    fn update_follow(&mut self) {
        let max = f32::from(self.scroll.max_offset().height);
        let offset = -f32::from(self.scroll.offset().y);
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

    fn release(&mut self, cx: &mut Context<Self>) {
        if self.pressing {
            self.pressing = false;
            cx.notify();
        }
    }

    fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        let max = f32::from(self.scroll.max_offset().height);
        self.scroll.set_offset(point(px(0.), px(-max)));
        self.last_offset = max;
        self.follow = true;
        cx.notify();
    }
}

/// 面板上緣／下緣的提示 badge（跨在邊框上，不蓋住文字）。寬度先量好給定，HitRegion 才算得準。
fn edge_badge(text: String, icon_kind: Icon, width: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(px(width))
        .whitespace_nowrap()
        .gap(px(SPACE_1))
        .h(px(BADGE_H))
        .px(px(SPACE_2))
        .rounded_full()
        .bg(CONTROL)
        .border_1()
        .border_color(BORDER_STRONG)
        .text_size(px(FS_XS))
        .line_height(px(BADGE_H))
        .text_color(TEXT)
        .child(icon(icon_kind, 12.0, TEXT_DIM))
        .child(text)
}

/// 「上方 N 行」。
fn more_lines_above(n: usize) -> String {
    tr!(
        zh_tw: format!("上方 {n} 行"),
        zh_cn: format!("上方 {n} 行"),
        ja: format!("上に {n} 行"),
        en: if n == 1 { "1 line above".to_string() } else { format!("{n} lines above") },
    )
}

/// 「下方 N 行」。
fn more_lines_below(n: usize) -> String {
    tr!(
        zh_tw: format!("下方 {n} 行"),
        zh_cn: format!("下方 {n} 行"),
        ja: format!("下に {n} 行"),
        en: if n == 1 { "1 line below".to_string() } else { format!("{n} lines below") },
    )
}

/// 「上方 N 行」放不下時的短版「N 行」。
fn lines_short(n: usize) -> String {
    tr!(
        zh_tw: format!("{n} 行"),
        zh_cn: format!("{n} 行"),
        ja: format!("{n} 行"),
        en: if n == 1 { "1 line".to_string() } else { format!("{n} lines") },
    )
}

/// badge 的寬度：量文字寬再加上內距、圖示與框線。
fn badge_width(window: &Window, text: &str) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: sans_font(WEIGHT_NORMAL),
        color: to_hsla(TEXT),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(SharedString::from(text.to_string()), px(FS_XS), &[run], None);
    (f32::from(line.width) + BADGE_CHROME).ceil()
}

/// 一個調整大小拖曳區（面板內側，絕對定位以邊框內緣為準，所以往外推 `border` 蓋到面板外緣）。
fn resize_handle(edge: ResizeEdge, border: f32) -> Div {
    let (e, c, b) = (px(RESIZE_EDGE), px(RESIZE_CORNER), px(-border));
    let inset = px(RESIZE_CORNER - border);
    let d = div().absolute();
    match edge {
        ResizeEdge::Top => d.top(b).left(inset).right(inset).h(e).cursor(CursorStyle::ResizeUpDown),
        ResizeEdge::Bottom => d.bottom(b).left(inset).right(inset).h(e).cursor(CursorStyle::ResizeUpDown),
        ResizeEdge::Left => d.left(b).top(inset).bottom(inset).w(e).cursor(CursorStyle::ResizeLeftRight),
        ResizeEdge::Right => d.right(b).top(inset).bottom(inset).w(e).cursor(CursorStyle::ResizeLeftRight),
        // GPUI 0.2.2 在 Windows 沒有斜向的縮放游標（會顯示成箭頭），角落一樣可以拖。
        ResizeEdge::TopLeft => d.top(b).left(b).size(c).cursor(CursorStyle::ResizeUpLeftDownRight),
        ResizeEdge::TopRight => d.top(b).right(b).size(c).cursor(CursorStyle::ResizeUpRightDownLeft),
        ResizeEdge::BottomLeft => d.bottom(b).left(b).size(c).cursor(CursorStyle::ResizeUpRightDownLeft),
        ResizeEdge::BottomRight => d.bottom(b).right(b).size(c).cursor(CursorStyle::ResizeUpLeftDownRight),
    }
}

const RESIZE_EDGES: [ResizeEdge; 8] = [
    ResizeEdge::Top,
    ResizeEdge::Bottom,
    ResizeEdge::Left,
    ResizeEdge::Right,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomLeft,
    ResizeEdge::BottomRight,
];

/// 量文字在指定寬度下會排成幾行、最寬的一行多寬。`font` 要和畫出來的一樣，換行才算得對。
fn measure(window: &Window, text: &str, font: Font, font_size: f32, wrap: f32) -> (usize, f32) {
    let run = TextRun {
        len: text.len(),
        font,
        color: to_hsla(TEXT),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let Ok(lines) = window.text_system().shape_text(
        SharedString::from(text.to_string()),
        px(font_size),
        &[run],
        Some(px(wrap)),
        None,
    ) else {
        return (1, wrap);
    };
    let mut count = 0;
    let mut width: f32 = 0.0;
    for line in lines.iter() {
        count += line.wrap_boundaries().len() + 1;
        width = width.max(f32::from(line.width()));
    }
    (count.max(1), width)
}

impl Render for SubtitleView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = sans(div())
            .id("subtitle-root")
            .key_context(CONTEXT_SUBTITLE)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_close))
            .size_full()
            .relative();

        let state = self.state.read(cx);
        let settings = state.settings.subtitle.clone();
        let live = Live::of(state, DisplayMode::Subtitle);
        let current = state
            .current
            .as_ref()
            .filter(|s| s.display_mode == DisplayMode::Subtitle)
            // 連續翻譯還沒有第一句：目前這筆是開始之前的，不顯示。
            .filter(|_| live.as_ref().is_none_or(|l| l.lines > 0))
            .map(|s| (s.id, s.phase.clone(), s.text.clone()));
        let was_live = std::mem::replace(&mut self.live, live.is_some());
        // 沒有第一句也要清：可能是直接換成監看另一個範圍。
        if live.as_ref().is_none_or(|l| l.lines == 0) {
            self.held.clear();
            self.live_lines = 0;
        }
        // 這一格要畫哪一筆；連續翻譯沒有句子可以畫時改寫一句狀態（等待、暫停的原因）。
        let mut message: Option<String> = None;
        // 畫的是留著的上一句：變暗的程度。
        let mut held: Option<f32> = None;
        let (id, phase, text) = match (&live, current) {
            (Some(live), _) if live.paused.is_some() => {
                message = live.paused.clone();
                (self.session.unwrap_or_default(), Phase::Waiting, String::new())
            }
            (Some(_), Some((id, phase, text))) => match self.held.resolve(id, &phase, &text) {
                Some((line, dim)) => {
                    held = Some(dim);
                    (line.session, line.phase, line.text)
                }
                None => {
                    if text.is_empty() && phase.is_busy() {
                        message = Some(phase.label().into());
                    }
                    (id, phase, text)
                }
            },
            (Some(_), None) => {
                message = Some(live::waiting_label().into());
                (self.session.unwrap_or_default(), Phase::Waiting, String::new())
            }
            (None, Some(session)) => session,
            (None, None) => {
                // 面板沒畫就收不到放開，按住的狀態一併清掉（不然下次出現會帶著黃框）。
                self.pressing = false;
                return root;
            }
        };
        let shows_message = message.is_some();
        // 上一句留著等新的一句時已經不會再有字進來。
        let busy = phase.is_busy() && held.is_none();

        let fs = settings.font_size.clamp(14.0, 36.0);
        let opacity = if settings.background_opacity.is_finite() {
            settings.background_opacity.clamp(MIN_SUBTITLE_BACKGROUND_OPACITY, 1.0)
        } else {
            1.0
        };
        let transparent = opacity <= 0.0;
        let lh = (fs * 1.5).round();
        let ind = (fs * 0.9).round().clamp(14.0, 28.0);
        let finite = |v: f32, max: f32| if v.is_finite() { v.clamp(0.0, max) } else { 0.0 };
        let bw = finite(settings.border_width, MAX_SUBTITLE_BORDER_WIDTH);
        let ow = finite(settings.outline_width, MAX_SUBTITLE_OUTLINE_WIDTH);
        let family = settings.font_family.clone();
        let weight = FontWeight(f32::from(settings.font_weight.clamp(100, 900)));
        let text_color = hex_color(&settings.text_color, TEXT);
        let outline_color = hex_color(&settings.outline_color, hex(0x000000));
        let border_color = hex_color(&settings.border_color, BORDER);
        // 文字欄以外佔的寬高：內距、狀態指示、間距、邊框。
        let chrome_w = PAD_X * 2.0 + ind + GAP + bw * 2.0;
        let chrome_h = PAD_Y * 2.0 + bw * 2.0;
        // 最小尺寸：一行字放得下；拖曳調整大小時視窗管理也不會調到比它小。
        let min_size = (MIN_SUBTITLE_PANEL_WIDTH, (lh + chrome_h).max(MIN_SUBTITLE_PANEL_HEIGHT));
        // 固定大小：不小於最小尺寸，也不大於目前螢幕（扣掉透明外距），免得換到小螢幕被切掉。
        let fixed = settings.panel_size.map(|s| {
            let screen = window.display(cx).map(|d| d.bounds().size);
            let max_w = screen.map_or(MAX_SUBTITLE_PANEL_WIDTH, |s| f32::from(s.width) - SUBTITLE_INSET_SIDE * 2.0);
            let max_h = screen.map_or(MAX_SUBTITLE_PANEL_HEIGHT, |s| {
                f32::from(s.height) - SUBTITLE_INSET_TOP - SUBTITLE_INSET_BOTTOM
            });
            let w = if s.width.is_finite() { s.width } else { min_size.0 };
            let h = if s.height.is_finite() { s.height } else { min_size.1 };
            (w.min(max_w).max(min_size.0).round(), h.min(max_h).max(min_size.1).round())
        });
        let max_panel_w = settings.max_width.clamp(320.0, 2400.0);
        let text_max_w = fixed.map_or(max_panel_w, |(w, _)| w) - chrome_w;

        // 要量的內容：本文＋（失敗時）錯誤訊息；還沒有字時是等待列。
        let note: Option<(String, Rgba)> = match &phase {
            _ if message.is_some() => message.map(|text| (text, TEXT_DIM)),
            Phase::Failed(msg) => Some((
                tr!(
                    zh_tw: format!("未完成：{msg}"),
                    zh_cn: format!("未完成：{msg}"),
                    ja: format!("未完了：{msg}"),
                    en: format!("Incomplete: {msg}"),
                ),
                DANGER,
            )),
            Phase::Cancelled if text.is_empty() => Some((phase.label().into(), TEXT_DIM)),
            Phase::Done if text.is_empty() => Some((words::no_content().into(), TEXT_DIM)),
            _ => None,
        };
        let waiting = text.is_empty() && busy && note.is_none();
        let (lines, content_w) = if waiting || fixed.is_some() {
            // 固定大小時不用量：面板大小不看內容。等待列是狀態文字＋骨架：字大或字長
            // （例如英文的「Recognizing text」）時照字量加寬，骨架至少留 96。
            let label_w = if waiting {
                text_width(window, phase.label(), fs, family_font(&family, weight)) + GAP + 96.0
            } else {
                0.0
            };
            (1, WAIT_W.max(label_w.ceil()))
        } else {
            let mut all = text.clone();
            // 串流中本文後面接著游標（一個 figure space）：一起量，行剛好排滿時游標折到下一行也算得到
            // （日文常常剛好排滿），不然實際比量到的多一行，面板放不下又得捲。
            if busy && !all.is_empty() {
                all.push_str(typewriter::CURSOR);
            }
            if let Some((n, _)) = note.as_ref() {
                if !all.is_empty() {
                    all.push('\n');
                }
                all.push_str(n);
            }
            measure(window, &all, family_font(&family, weight), fs, text_max_w)
        };

        // 換了語言：已經長到的寬度是照舊語言的字量的（同一筆只長不縮），從頭量。
        let lang = st_i18n::current();
        if self.lang != lang {
            self.lang = lang;
            self.grown_w = 0.0;
        }
        // 連續翻譯時行數先不縮：這一句收完（或換成狀態文字）才照實際的行數。
        let lines = if live.is_some() && busy && !text.is_empty() { lines.max(self.live_lines) } else { lines };
        self.live_lines = lines;

        let new_session = self.session != Some(id);
        if new_session {
            self.session = Some(id);
            self.bounce_at = None;
            self.follow = true;
            self.last_offset = 0.0;
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        // 面板從頭出現：新的一筆，或連續翻譯剛開始。連續翻譯的下一句只換字，面板（與正在拖動它的手）不動。
        let appear = if live.is_some() { !was_live } else { new_session };
        if appear {
            self.grown_w = 0.0;
            self.enter_at = Some(Instant::now());
            self.pressing = false;
        }
        let (target_w, target_h) = match fixed {
            Some(size) => {
                // 改回自動大小時從內容重新長。
                self.grown_w = 0.0;
                size
            }
            None => {
                let raw_w = content_w + chrome_w;
                let stepped = (raw_w / WIDTH_STEP).ceil() * WIDTH_STEP;
                let target_w = stepped
                    .clamp(MIN_SUBTITLE_PANEL_WIDTH, max_panel_w)
                    .max(self.grown_w.min(max_panel_w));
                self.grown_w = target_w;
                let visible_lines = lines.clamp(1, MAX_LINES);
                (target_w, visible_lines as f32 * lh + chrome_h)
            }
        };
        // 新的一筆、或固定大小（拖邊緣調整時要跟上游標）：直接跳到，不過渡。
        if appear || fixed.is_some() {
            self.panel_w.jump(target_w);
            self.panel_h.jump(target_h);
        } else {
            // 連續翻譯整句換掉（換了一句，或狀態文字換回句子）而且比較長：面板馬上變大。
            // 慢慢變大的話，字會先擠在舊的大小裡。逐字串流時才和平常一樣慢慢變大。
            let swapped = live.is_some() && (new_session || shows_message != self.shows_message);
            for (size, target) in [(&mut self.panel_w, target_w), (&mut self.panel_h, target_h)] {
                if swapped && target > size.target() {
                    size.jump(target);
                } else {
                    size.set(target, anim::ENTER, anim::EASE_OUT);
                }
            }
        }

        self.shows_message = shows_message;

        // 完成時狀態指示輕彈（同一筆由進行中變完成才彈）。
        let key = (id, std::mem::discriminant(&phase));
        if let Some(prev) = self.phase_key
            && prev != key
            && prev.0 == id
            && phase == Phase::Done
            && live.is_none()
        {
            self.bounce_at = Some(Instant::now());
        }
        self.phase_key = Some(key);

        // 留著的上一句、狀態文字不經過打字機：它只記得一筆，要留給新的一句。
        let frame = if held.is_some() || (live.is_some() && text.is_empty()) {
            Frame::full(&text)
        } else {
            self.writer.tick(id, &text, busy)
        };
        let dim = held.unwrap_or(0.0);
        // 等久了上一句才變暗：變暗的期間要重畫。
        if held.is_some() && dim < 1.0 {
            window.request_animation_frame();
        }
        let bouncing = self.bounce_at.is_some_and(|t| t.elapsed() < anim::dur(anim::PILL_BOUNCE));
        let copied = self.copied.active(COPIED_FOR);
        // 出現：220ms ease-out 由下方 8px 滑入＋淡入（每一筆新的都播一次；減少動態效果時直接到位）。
        let enter_t = self
            .enter_at
            .map(|at| anim::ease_out(anim::progress(at, Duration::ZERO, anim::ENTER)).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        let entering = enter_t < 1.0;
        if frame.animating
            || self.panel_w.is_animating()
            || self.panel_h.is_animating()
            || bouncing
            || copied
            || entering
        {
            window.request_animation_frame();
        }
        let resized = self.report_size((target_w, target_h), cx);

        // 面板在視窗裡的位置：水平置中，貼錨定的那一邊（拖過就用自訂錨點的邊，和視窗管理定位一致）。
        // 視窗比面板大（面板縮小動畫中）時面板留在錨定邊，另一邊空出來。
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let (mut panel_w, mut panel_h) = (self.panel_w.value(), self.panel_h.value());
        if live.is_some() {
            // 面板剛變大的那一格視窗還沒跟上：先畫到視窗邊，從句子開頭看起；不然置中會把開頭推到視窗外面。
            panel_w = panel_w.min((vw - SUBTITLE_INSET_SIDE * 2.0).max(1.0));
            panel_h = panel_h.min((vh - SUBTITLE_INSET_TOP - SUBTITLE_INSET_BOTTOM).max(1.0));
        }
        let inner_h = (panel_h - chrome_h).max(lh);
        let edge = settings.custom_anchor.map(|a| a.edge).unwrap_or(settings.position);
        // 高 `win_h` 的視窗裡，高 `h` 的面板上緣在哪。
        let top_in = move |win_h: f32, h: f32| match edge {
            SubtitlePosition::Bottom => win_h - SUBTITLE_INSET_BOTTOM - h,
            SubtitlePosition::Top => SUBTITLE_INSET_TOP,
        };
        let panel_x = (vw - panel_w) / 2.0;
        let panel_y = top_in(vh, panel_h);

        // 狀態指示。
        let indicator: AnyElement = match &phase {
            // 連續翻譯：一直是同一個標示，不會每一句都從轉圈變成勾勾。失敗照樣標出來。
            Phase::Failed(_) => icon(Icon::CircleAlert, ind, DANGER).into_any_element(),
            _ if live.is_some() => live_mark(ind, live.as_ref().is_some_and(|l| l.paused.is_some())),
            p if p.is_busy() => spinner(("sub-spin", id), ind, PRIMARY),
            // 不顯示完成勾勾：留一塊一樣大的空位，文字不會在完成那一刻往左移。
            Phase::Done if !settings.show_done_icon => div().size(px(ind)).into_any_element(),
            Phase::Done => {
                let scale = self
                    .bounce_at
                    .map(|t| {
                        anim::lerp(
                            0.96,
                            1.0,
                            anim::ease_spring(anim::progress(t, Duration::ZERO, anim::PILL_BOUNCE)),
                        )
                    })
                    .unwrap_or(1.0);
                icon(Icon::CircleCheck, ind, PRIMARY)
                    .with_transformation(Transformation::scale(size(scale, scale)))
                    .into_any_element()
            }
            _ => icon(Icon::CircleStop, ind, TEXT_DIM).into_any_element(),
        };

        // 內容：等待列、或本文（打字機）＋註記。放在可捲動的文字區裡，預設貼著最新一行。
        let content: AnyElement = if waiting {
            div()
                .flex()
                .items_center()
                .gap(px(GAP))
                .h(px(lh))
                .child(div().flex_none().text_color(TEXT_DIM).child(phase.label()))
                .child(
                    div()
                        .flex_1()
                        .child(skeleton_line(("sub-sk", id), relative(1.0), 0.0)),
                )
                .into_any_element()
        } else {
            let streaming = busy || frame.behind(&text);
            let cursor = streaming.then(|| mix(PRIMARY, PANEL, 0.7));
            let body = (!text.is_empty()).then(|| {
                let dimmed = dim_text(text_color);
                let color = anim::lerp_color(text_color, dimmed, dim);
                outlined(
                    frame.plain(&text, cursor.is_some()),
                    div()
                        .text_color(color)
                        .child(frame.styled(&text, dimmed, color, cursor)),
                    ow,
                    outline_color,
                )
            });
            let note = note.map(|(n, c)| {
                let n = SharedString::from(n);
                outlined(n.clone(), div().text_color(c).child(n), ow, outline_color)
            });
            div().flex().flex_col().children(body).children(note).into_any_element()
        };
        // 使用者選的字型與粗細只套在文字欄（狀態指示、badge、工具列維持介面字型）。
        // 連續翻譯時照目標的寬度排，換行和量的時候一樣（面板可能差一格才變大）。
        let content = with_family(div(), &family)
            .font_weight(weight)
            .when(live.is_some(), |d| d.w(px(target_w - chrome_w)))
            .child(content);

        // 捲動狀態：用上一格的版面算出上面／下面各還有幾行。
        self.update_follow();
        let max_off = f32::from(self.scroll.max_offset().height).max(0.0);
        let off = (-f32::from(self.scroll.offset().y)).clamp(0.0, max_off);
        let above = (off / lh).round() as usize;
        let below = ((max_off - off) / lh).round() as usize;

        // 小工具列跨在上緣（一半在面板外），滑過面板或工具列本身時顯示。
        // 滑鼠直接離開視窗區域時 GPUI 不會送「離開」給元素，所以再看視窗本身是否被滑過。
        // 不顯示時整個不畫（不是 invisible）：隱藏的按鈕仍會 prepaint，滑鼠直接跳出視窗時提示（tooltip）會留在畫面上；
        // 不畫的話按鈕的元素狀態跟著清掉，提示消失，工具列的 hover 也從頭算，所以這裡一併把 hover_tools 歸零。
        let show_tools = window.is_window_hovered() && (self.hover_panel || self.hover_tools);
        if !show_tools {
            self.hover_tools = false;
        }
        // 全透明時的黃框：滑過（工具列顯示中）或按住期間。使用者設的邊框這時改成透明（粗細不變、不重排），
        // 只看得到一圈黃框。
        let framed = transparent && (show_tools || self.pressing);
        let frame = framed.then(|| {
            div()
                .absolute()
                .top(px(-bw))
                .left(px(-bw))
                .right(px(-bw))
                .bottom(px(-bw))
                .rounded(px(RADIUS_DIALOG))
                .border(px(FRAME_W))
                .border_color(FRAME_YELLOW)
        });
        // 連續翻譯用得到翻譯記憶時：按了打開「快捷設定」的「記憶」，換記憶專案。
        let memory = live.as_ref().and_then(|l| l.memory.clone());
        let tools_w = TOOLS_W + if memory.is_some() { TOOL_STEP } else { 0.0 };
        let tools = show_tools.then(|| {
            div()
                .id("sub-tools")
                .absolute()
                .top(px(-TOOLS_H / 2.0))
                .right(px(SPACE_4))
                .flex()
                .gap(px(2.))
                .p(px(2.))
                .rounded_full()
                .bg(PANEL)
                .border_1()
                .border_color(BORDER_STRONG)
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.hover_tools = *hovered;
                    cx.notify();
                }))
                // 按鈕按下不要變成拖動。
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(match &live {
                    Some(live) => {
                        let nothing_yet = live.lines == 0;
                        Btn::new("sub-stop")
                            .round()
                            .small()
                            .icon(Icon::Square)
                            .tooltip(live::stop_label())
                            .on_click(cx.listener(move |this, _, _, cx| this.stop_watch(nothing_yet, cx)))
                    }
                    None => Btn::new("sub-open")
                        .round()
                        .small()
                        .icon(Icon::AppWindow)
                        .tooltip(words::open_in_window())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SubtitleEvent::OpenInWindow))),
                })
                .child(
                    Btn::new("sub-copy")
                        .round()
                        .small()
                        .icon(if copied { Icon::Check } else { Icon::Copy })
                        .disabled(text.is_empty())
                        .tooltip(words::copy())
                        .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                )
                .children(memory.clone().map(|tip| {
                    let state = self.state.clone();
                    Btn::new("sub-memory")
                        .round()
                        .small()
                        .icon(Icon::NotebookText)
                        .tooltip(tip)
                        .on_click(move |_, _, cx| {
                            state.update(cx, |s, cx| s.open_quick_settings(Some(QuickPage::Memory), cx))
                        })
                }))
                .child(
                    Btn::new("sub-settings")
                        .round()
                        .small()
                        .icon(Icon::Settings)
                        .tooltip(tr!(
                            zh_tw: "字幕設定",
                            zh_cn: "字幕设置",
                            ja: "字幕の設定",
                            en: "Subtitle settings",
                        ))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SubtitleEvent::OpenSettings))),
                )
                .child(
                    Btn::new("sub-close")
                        .round()
                        .small()
                        .icon(Icon::X)
                        .tooltip(words::close())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SubtitleEvent::CloseRequested))),
                )
        });

        // 拖曳握把：滑過時和工具列一起出現，提示整個面板可以拖。
        // （GPUI 在 Windows 沒有「移動」游標：OpenHand 會顯示成一般箭頭，所以靠這個握把提示。）
        let grip = show_tools.then(|| {
            div()
                .absolute()
                .top(px(1.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(icon(Icon::GripHorizontal, 14.0, TEXT_DIM))
        });

        // 文字欄左緣（badge 對齊這裡）。出現動畫與寬高動畫中先不顯示 badge：
        // 滑入時會伸出下外距；寬高動畫中文字照當下較小的面板換行，會短暫多出「還有 1 行」。
        let text_left = PAD_X + ind + GAP;
        let settled = !entering && !self.panel_w.is_animating() && !self.panel_h.is_animating();
        // 面板窄時，工具列（靠右上）會蓋到左上的「上方 N 行」：工具列顯示期間先縮成「N 行」，
        // 還是放不下就先不顯示（滑過時本來就有捲軸）。兩者都以邊框內緣定位，留 SPACE_2 的間隔。
        let tools_left = panel_w - bw * 2.0 - SPACE_4 - tools_w;
        let fits = |text: &str| !show_tools || text_left + badge_width(window, text) + SPACE_2 <= tools_left;
        let above_text = (above > 0 && settled)
            .then(|| [more_lines_above(above), lines_short(above)])
            .and_then(|labels| labels.into_iter().find(|t| fits(t)));
        let below_text = (below > 0 && settled).then(|| more_lines_below(below));
        let above_w = above_text.as_deref().map(|t| badge_width(window, t));
        let below_w = below_text.as_deref().map(|t| badge_width(window, t));
        let above_badge = above_text.zip(above_w).map(|(t, w)| {
            div()
                .absolute()
                .top(px(-BADGE_OUT))
                .left(px(text_left))
                .child(edge_badge(t, Icon::ChevronUp, w))
        });
        let below_badge = below_text.zip(below_w).map(|(t, w)| {
            div()
                .id("sub-below")
                .absolute()
                .bottom(px(-BADGE_OUT))
                .left(px(text_left))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| this.jump_to_latest(cx)))
                .child(edge_badge(t, Icon::ChevronDown, w))
        });

        let panel = div()
            .id("subtitle-panel")
            .absolute()
            .left(px(panel_x))
            .top(px(panel_y + ENTER_RISE * (1.0 - enter_t)))
            .when(entering, |d| d.opacity(enter_t))
            .flex()
            .flex_none()
            .items_start()
            .gap(px(GAP))
            .w(px(panel_w))
            .h(px(panel_h))
            .px(px(PAD_X))
            .py(px(PAD_Y))
            .rounded(px(RADIUS_DIALOG))
            .bg(panel_bg(opacity))
            .when(bw > 0.0, |d| {
                d.border(px(bw))
                    .border_color(if framed { Rgba { a: 0.0, ..border_color } } else { border_color })
            })
            .text_size(px(fs))
            .line_height(px(lh))
            .cursor(CursorStyle::OpenHand)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hover_panel = *hovered;
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count == 1 {
                        this.pressing = true;
                        cx.emit(SubtitleEvent::DragStarted);
                        cx.notify();
                    }
                }),
            )
            // 放開：GPUI 按下時 SetCapture，游標在面板外（甚至視窗外）放開也會送到這裡。
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(lh))
                    .child(indicator),
            )
            .child(
                // 左邊往外多留文字外框的寬度（捲動區會裁掉超出的部分），文字本身的位置不變。
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(inner_h))
                    .ml(px(-ow))
                    .mr(px(-SCROLL_GUTTER))
                    .child(
                        div()
                            .id("sub-scroll")
                            .size_full()
                            .pl(px(ow))
                            .pr(px(SCROLL_GUTTER))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(content),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .children(RESIZE_EDGES.into_iter().map(|edge| {
                resize_handle(edge, bw)
                    .id(("sub-resize", edge as usize))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.pressing = true;
                            cx.emit(SubtitleEvent::ResizeStarted(edge, size(px(min_size.0), px(min_size.1))));
                            cx.notify();
                        }),
                    )
            }))
            .children(frame)
            .children(grip)
            .children(above_badge)
            .children(below_badge)
            .children(tools);

        // 視窗區域：平常只有面板與 badge，外距點擊穿透；滑鼠在字幕上時整個視窗（工具列與按鈕提示才畫得完整）。
        // 面板寬高用動畫會經過的最大尺寸、出現動畫期間往下多留滑入的距離，動畫中就不用每格都送。
        // 這一格剛送出新的 DesiredSize 時，區域照「新的視窗大小」算：視窗管理依序先改視窗大小、再設區域，
        // 改完當下區域就對；照舊大小算的話，改大小後會有一格把面板切掉一截（下緣錨定時視窗是往上長的）。
        // 視窗管理沒有照做（拖動中、被夾在可用範圍內）也沒關係，下一格會照實際大小重送。
        let reference = resized.unwrap_or(viewport);
        let (rw, rh) = (f32::from(reference.width), f32::from(reference.height));
        let region = if show_tools {
            vec![Bounds::new(point(px(0.), px(0.)), reference)]
        } else {
            let (ext_w, ext_h) = (self.panel_w.extent(), self.panel_h.extent());
            let rise = if entering { ENTER_RISE } else { 0.0 };
            let mut rects = vec![Bounds::new(
                point(px((rw - ext_w) / 2.0), px(top_in(rh, ext_h))),
                size(px(ext_w), px(ext_h + rise)),
            )];
            // badge 以面板邊框內緣定位；四周各多留 1px 容許取整。
            let badge_x = (rw - panel_w) / 2.0 + bw + text_left - 1.0;
            let ref_y = top_in(rh, panel_h);
            if let Some(w) = above_w {
                let y = ref_y + bw - BADGE_OUT - 1.0;
                rects.push(Bounds::new(point(px(badge_x), px(y)), size(px(w + 2.0), px(BADGE_H + 2.0))));
            }
            if let Some(w) = below_w {
                let y = ref_y + panel_h - bw + BADGE_OUT - BADGE_H - 1.0;
                rects.push(Bounds::new(point(px(badge_x), px(y)), size(px(w + 2.0), px(BADGE_H + 2.0))));
            }
            rects
        };
        self.report_region(region, window.scale_factor(), cx);

        root.child(panel)
    }
}
