//! 「快捷設定」小視窗：用滑鼠調整最常改的設定，不必打開整個設定視窗。
//!
//! - 視窗由 `src/windows.rs` 建立一次後只顯示、隱藏：寬 [`QUICK_W`]，高度依內容（[`QuickEvent::DesiredHeight`]），
//!   最高 [`QUICK_MAX_H`]，超過就捲動。不搶焦點、點了也不會變成作用中的視窗（和字幕一樣），所以沒有文字輸入。
//! - 頂列：左邊是分類（只有圖示，滑過有名稱；選中的底色在分類之間滑動，和設定視窗的導覽一樣），右邊是
//!   「開啟完整設定」（到對應的那一頁）與「關閉」。頂列空白處按住可以拖動（[`QuickEvent::DragStarted`]）。
//! - 頂列下面一行小標題寫出目前分類的名稱。內容一列一個設定；分段選擇放不下時改成直接列出的單選清單，
//!   選中的那一項前面打勾（模型、提示詞、記憶專案一律是清單：下拉選單在這麼小的視窗裡放不下）。
//! - 「翻譯」「顯示」改的是誰：連續翻譯進行中是那個自訂快捷鍵自己的設定（多一個「跟隨預設」），否則是一般設定。
//! - 「記憶」：目前的應用程式用哪個記憶專案（[`AppState::switch_memory_project`]）。新增專案與編輯內容要打字，
//!   打開完整設定視窗的記憶頁。

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::scroll::ScrollableElement;
use st_config::{
    DisplayMode, MAX_SUBTITLE_OUTLINE_WIDTH, MIN_BACKGROUND_OPACITY, MIN_SUBTITLE_BACKGROUND_OPACITY,
    ReasoningEffort, SendMode, Settings, Shortcut, SubtitlePosition, Translator, same_name,
};
use st_i18n::tr;
use st_memory::ProfileInfo;

use super::anim;
use super::components::*;
use super::live;
use super::model_info;
use super::settings_view::labels::*;
use super::settings_view::{
    SettingsRequest, hover_bg, memory_unused, open_settings_at, opacity_stepper, settled_value, unsupported_efforts,
};
use super::theme::*;
use super::words;
use crate::state::{AppEvent, AppState, QuickPage};

/// 視窗的寬與最高（邏輯像素）。
pub const QUICK_W: f32 = 360.0;
pub const QUICK_MAX_H: f32 = 480.0;
/// 頂列的高、分類按鈕之間的距離。
const BAR_H: f32 = 44.0;
const TAB_GAP: f32 = 4.0;
/// 分類名稱那一行的高。
const HEADING_H: f32 = 24.0;
/// 內容左右的內距與內容的寬（扣掉 1px 的外框）。
const PAD: f32 = SPACE_4;
const CONTENT_W: f32 = QUICK_W - 2.0 * PAD - 2.0;
/// 單選清單一項的高與項目間距。
const OPTION_H: f32 = 32.0;
const OPTION_GAP: f32 = 2.0;
/// 記憶專案清單超過這麼多項就捲動。
const PROJECT_ROWS: usize = 6;
/// 打開文字外框時用的寬度。
const OUTLINE_ON: f32 = 2.0;

/// 告訴視窗管理的事。
#[derive(Clone, Debug, PartialEq)]
pub enum QuickEvent {
    /// 收起來（「關閉」，或打開了完整設定視窗）。
    Close,
    /// 在頂列空白處按下左鍵：開始拖動。
    DragStarted,
    /// 內容需要的高（邏輯像素，已夾在 [`QUICK_MAX_H`] 以內）。
    DesiredHeight(f32),
}

pub struct QuickSettingsView {
    state: Entity<AppState>,
    page: QuickPage,
    /// 「目前的應用程式」（[`AppState::current_app`]）：顯示、換到「記憶」或連續翻譯開始、停止時重新看。
    app: String,
    /// 所有記憶專案（要讀磁碟，只在上面那幾個時候與換專案後更新）。
    projects: Vec<ProfileInfo>,
    scroll: ScrollHandle,
    project_scroll: ScrollHandle,
    /// 內容量到的高。
    measured: Rc<Cell<f32>>,
    reported: Option<f32>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<QuickEvent> for QuickSettingsView {}

impl QuickSettingsView {
    pub fn new(state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        let events = cx.subscribe(&state, |this: &mut Self, _, event: &AppEvent, cx| match event {
            AppEvent::WatchChanged => this.refresh(cx),
            AppEvent::SettingsChanged if this.page == QuickPage::Memory => this.reload_projects(cx),
            _ => {}
        });
        let mut this = Self {
            state,
            page: QuickPage::default(),
            app: String::new(),
            projects: Vec::new(),
            scroll: ScrollHandle::new(),
            project_scroll: ScrollHandle::new(),
            measured: Rc::new(Cell::new(0.0)),
            reported: None,
            _subscriptions: [observe, events],
        };
        this.refresh(cx);
        this
    }

    /// 要顯示了：換到 `page`（None＝維持原本的分類），重新看目前的應用程式與記憶專案。
    pub fn show(&mut self, page: Option<QuickPage>, cx: &mut Context<Self>) {
        if let Some(page) = page {
            self.set_page(page, cx);
        }
        self.refresh(cx);
    }

    /// 預覽用：切到某個分類（translate、display、subtitle、memory）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_page(&mut self, name: &str, cx: &mut Context<Self>) {
        let page = match name {
            "display" => QuickPage::Display,
            "subtitle" => QuickPage::Subtitle,
            "memory" => QuickPage::Memory,
            _ => QuickPage::Translate,
        };
        self.show(Some(page), cx);
    }

    /// 預覽用：捲到最下面（看超過高度上限的內容）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(point(px(0.), px(-10_000.)));
        cx.notify();
    }

    fn set_page(&mut self, page: QuickPage, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.project_scroll.set_offset(point(px(0.), px(0.)));
            if page == QuickPage::Memory {
                self.refresh(cx);
            }
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.app = self.state.read(cx).current_app();
        self.reload_projects(cx);
        cx.notify();
    }

    fn reload_projects(&mut self, cx: &mut Context<Self>) {
        self.projects = self.state.read(cx).memory_profiles();
        cx.notify();
    }

    /// 打開完整設定視窗並收起這個視窗。
    fn open_full(&self, request: SettingsRequest, cx: &mut Context<Self>) {
        open_settings_at(&self.state, request, cx);
        cx.emit(QuickEvent::Close);
    }

    /// 量到新的內容高度：和上次告訴視窗管理的不同就再說一次。
    fn report_height(&mut self, cx: &mut Context<Self>) {
        let wanted = (BAR_H + HEADING_H + self.measured.get() + 2.0).ceil().min(QUICK_MAX_H);
        if self.reported != Some(wanted) {
            self.reported = Some(wanted);
            cx.emit(QuickEvent::DesiredHeight(wanted));
        }
    }
}

// ───────────────────────── 用詞 ─────────────────────────

fn page_label(page: QuickPage) -> &'static str {
    match page {
        QuickPage::Translate => tr!(zh_tw: "翻譯", zh_cn: "翻译", ja: "翻訳", en: "Translation"),
        QuickPage::Display => tr!(zh_tw: "顯示", zh_cn: "显示", ja: "表示", en: "Display"),
        QuickPage::Subtitle => tr!(zh_tw: "字幕", zh_cn: "字幕", ja: "字幕", en: "Subtitles"),
        QuickPage::Memory => tr!(zh_tw: "記憶", zh_cn: "记忆", ja: "メモリ", en: "Memory"),
    }
}

fn page_icon(page: QuickPage) -> Icon {
    match page {
        QuickPage::Translate => Icon::Languages,
        QuickPage::Display => Icon::Monitor,
        QuickPage::Subtitle => Icon::Captions,
        QuickPage::Memory => Icon::NotebookText,
    }
}

fn follow_default() -> &'static str {
    tr!(zh_tw: "跟隨預設", zh_cn: "跟随默认", ja: "既定に従う", en: "Follow default")
}

/// 「跟隨預設（現在的預設值）」。
fn follow_default_now(now: &str) -> String {
    tr!(
        zh_tw: format!("跟隨預設（{now}）"),
        zh_cn: format!("跟随默认（{now}）"),
        ja: format!("既定に従う（{now}）"),
        en: format!("Follow default ({now})"),
    )
}

fn prompt_title() -> &'static str {
    tr!(zh_tw: "提示詞", zh_cn: "提示词", ja: "プロンプト", en: "Prompt")
}

/// 「翻譯」「顯示」改的是誰。
fn target_label(target: Option<&Shortcut>) -> String {
    match target {
        Some(shortcut) => {
            let name = shortcut.display_name();
            tr!(
                zh_tw: format!("快捷鍵：{name}"),
                zh_cn: format!("快捷键：{name}"),
                ja: format!("ショートカット：{name}"),
                en: format!("Shortcut: {name}"),
            )
        }
        None => tr!(zh_tw: "預設", zh_cn: "默认", ja: "既定", en: "Default").into(),
    }
}

fn lines_label(n: u64) -> String {
    tr!(
        zh_tw: format!("已翻譯 {n} 句"),
        zh_cn: format!("已翻译 {n} 句"),
        ja: format!("{n} 文を翻訳済み"),
        en: if n == 1 { "1 line translated".into() } else { format!("{n} lines translated") },
    )
}

/// 記憶專案的術語與角色數量。
fn counts_label(info: &ProfileInfo) -> String {
    let (terms, characters) = (info.terms, info.characters);
    tr!(
        zh_tw: format!("術語 {terms} · 角色 {characters}"),
        zh_cn: format!("术语 {terms} · 角色 {characters}"),
        ja: format!("用語 {terms} · 人物 {characters}"),
        en: format!("Terms {terms} · Characters {characters}"),
    )
}

/// 列右邊的一段字（目前的值）。
fn value_text(text: impl Into<SharedString>) -> Div {
    div().max_w(px(200.)).child(one_line(text.into()).text_size(px(FS_SM)).text_color(TEXT_DIM))
}

// ───────────────────────── 單選清單 ─────────────────────────

type PickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// 單選清單的一項。
struct Choice {
    label: SharedString,
    selected: bool,
    /// 名稱下面的小字（目前的記憶專案的數量）。
    detail: Option<SharedString>,
    /// 前面的圖示換成這個（「新增專案…」）；None＝選中時打勾。
    lead: Option<Icon>,
    /// 右邊的按鈕（目前的記憶專案的「編輯內容」）。
    trailing: Option<AnyElement>,
    /// None：不能選。
    on_pick: Option<PickHandler>,
}

impl Choice {
    fn new(label: impl Into<SharedString>, selected: bool, on_pick: Option<PickHandler>) -> Self {
        Self { label: label.into(), selected, detail: None, lead: None, trailing: None, on_pick }
    }
}

/// 清單的一項：滑過出底色，選中的前面打勾，不能選的變暗（和設定視窗的下拉選單同一種樣子）。
fn choice_row(id: impl Into<ElementId>, choice: Choice, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = id.into();
    let touch = window.with_id(id.clone(), |window| touch("touch", window, cx)).radius(RADIUS_ITEM);
    let selected = choice.selected;
    let el = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(SPACE_2))
        .min_h(px(OPTION_H))
        .px(px(SPACE_3))
        .when(choice.detail.is_some(), |d| d.py(px(6.)))
        .rounded(px(RADIUS_ITEM))
        .text_size(px(FS_SM))
        .text_color(if selected { TEXT_STRONG } else { TEXT })
        .when(selected, |d| d.font_weight(WEIGHT_SEMIBOLD));
    let el = match choice.on_pick {
        Some(pick) => {
            let bg = hover_bg(touch.hover);
            touch.button(el.bg(bg).active(|s| s.bg(CONTROL_HOVER)), move |_, window, cx| pick(window, cx))
        }
        None => el.opacity(0.5),
    };
    let lead = match choice.lead {
        Some(i) => Some(icon(i, 14.0, TEXT_DIM)),
        None => selected.then(|| icon(Icon::Check, 14.0, PRIMARY)),
    };
    el.child(div().flex().flex_none().justify_center().w(px(14.)).children(lead))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(one_line(choice.label))
                .children(choice.detail.map(|d| {
                    one_line(d).text_size(px(FS_XS)).font_weight(WEIGHT_NORMAL).text_color(TEXT_DIM)
                })),
        )
        .children(choice.trailing)
        .into_any_element()
}

/// 標題一行，下面直接列出選項。`max_rows`：超過就捲動。
fn choice_section(title: &'static str, rows: Vec<AnyElement>, scroll: Option<(&ScrollHandle, usize)>) -> Div {
    let list = div().flex().flex_col().gap(px(OPTION_GAP)).children(rows);
    let list = match scroll {
        Some((handle, max_rows)) => div()
            .relative()
            .child(
                div()
                    .id(title)
                    .max_h(px(max_rows as f32 * (OPTION_H + OPTION_GAP) + 16.0))
                    .track_scroll(handle)
                    .overflow_y_scroll()
                    .child(list),
            )
            .vertical_scrollbar(handle),
        None => list,
    };
    div()
        .flex()
        .flex_col()
        .pb(px(SPACE_2))
        .border_t_1()
        .border_color(BORDER)
        .child(div().flex().items_center().h(px(40.)).child(row_label(title)))
        .child(list)
}

/// 一組選項：分段選擇，放不下時是單選清單（[`seg_or_list`]）。
struct Options {
    id: &'static str,
    title: &'static str,
    labels: Vec<SharedString>,
    selected: Option<usize>,
    /// 不能選的項目。
    disabled: Vec<usize>,
}

/// 分段選擇；這一列放不下就改成單選清單。
fn seg_or_list(
    options: Options,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Options { id, title, labels, selected, disabled } = options;
    let seg = Seg::new(id, labels.clone()).selected_opt(selected).disabled(disabled.clone());
    let label_w = text_width(window, title, FS_MD, sans_font(WEIGHT_MEDIUM)).max(64.0);
    if seg.fit_width(window) <= CONTENT_W - SPACE_4 - label_w {
        return row(title, seg.on_change(pick)).into_any_element();
    }
    let pick = Rc::new(pick);
    let rows = labels
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            let pick = pick.clone();
            let on_pick = (!disabled.contains(&i)).then(|| Rc::new(move |w: &mut Window, cx: &mut App| pick(i, w, cx)) as PickHandler);
            choice_row((id, i), Choice::new(label, selected == Some(i), on_pick), window, cx)
        })
        .collect();
    choice_section(title, rows, None).into_any_element()
}

// ───────────────────────── 畫面 ─────────────────────────

impl QuickSettingsView {
    fn render_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let active = QuickPage::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        // 選中的底色在分類之間滑動（和設定視窗的導覽一樣）。
        let left = glide("quick-pill", active as f32 * (BTN_H + TAB_GAP), anim::SEG_SLIDE, window, cx);
        let mut tabs = Vec::with_capacity(QuickPage::ALL.len());
        for page in QuickPage::ALL {
            let selected = page == self.page;
            let touch = touch(("quick-tab-touch", page as usize), window, cx);
            let on = fade(("quick-tab-on", page as usize), selected, window, cx);
            let color = anim::lerp_color(anim::lerp_color(TEXT_DIM, TEXT, touch.hover), TEXT_STRONG, on);
            let tab = div()
                .id(("quick-tab", page as usize))
                .flex()
                .items_center()
                .justify_center()
                .size(px(BTN_H))
                .rounded_full()
                .bg(hover_bg(touch.hover * (1.0 - on)))
                .tooltip(tooltip(page_label(page)));
            tabs.push(
                touch.button(tab, cx.listener(move |this, _, _, cx| this.set_page(page, cx))).child(icon(
                    page_icon(page),
                    16.0,
                    color,
                )),
            );
        }
        let pill = div().absolute().top_0().left(px(left)).size(px(BTN_H)).rounded_full().bg(CONTROL_HOVER);
        let page = self.page;
        let full = Btn::new("quick-open-full")
            .bare()
            .icon(Icon::ExternalLink)
            .tooltip(tr!(
                zh_tw: "開啟完整設定",
                zh_cn: "打开完整设置",
                ja: "すべての設定を開く",
                en: "Open full settings",
            ))
            .on_click(cx.listener(move |this, _, _, cx| this.open_full(SettingsRequest::Page(page), cx)));
        let close = Btn::new("quick-close")
            .bare()
            .icon(Icon::X)
            .tooltip(words::close())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(QuickEvent::Close)));
        // 按鈕按下不要變成拖動。
        let stop = |d: Div| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(BAR_H))
            .px(px(6.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count == 1 {
                        cx.emit(QuickEvent::DragStarted);
                    }
                }),
            )
            .child(stop(div().relative().flex().gap(px(TAB_GAP)).child(pill).children(tabs)))
            .child(div().flex_1().h_full())
            .child(stop(div().flex().items_center().gap(px(TAB_GAP)).child(full).child(close)))
    }

    /// 連續翻譯進行中時改的是哪個自訂快捷鍵。
    fn target(&self, cx: &App) -> Option<Shortcut> {
        let state = self.state.read(cx);
        state.watching().and_then(|w| state.settings.shortcut(&w.shortcut_id)).cloned()
    }

    // ───────────────────────── 翻譯 ─────────────────────────

    fn render_translate(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let settings = state.settings.clone();
        let watch = state.watching().cloned();
        let target = self.target(cx);

        // 連續翻譯的狀態。
        let status = match &watch {
            None => row(live::title(), value_text(tr!(
                zh_tw: "未啟動",
                zh_cn: "未启动",
                ja: "実行していません",
                en: "Not running",
            ))),
            Some(w) => {
                let paused = w.paused.is_some();
                let st = self.state.clone();
                let stop = Btn::new("quick-stop")
                    .small()
                    .icon(Icon::Square)
                    .label(words::stop())
                    .tooltip(live::stop_label())
                    .on_click(move |_, _, cx| st.update(cx, |s, cx| s.stop_watch(cx)));
                let name = target.as_ref().map(|c| c.display_name().to_string()).unwrap_or_default();
                let detail = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pb(px(10.))
                    .text_size(px(FS_SM))
                    .text_color(TEXT_DIM)
                    .child(one_line(format!("{name} · {}", lines_label(w.lines))))
                    // 這一輪用的字幕位置：只顯示，監看途中改了要下一次開始才生效。
                    .child(one_line(live::subtitle_place_status(w.find_subtitles)))
                    .children(w.paused.clone().map(|reason| div().child(reason)));
                div()
                    .flex()
                    .flex_col()
                    .child(row(
                        live::title(),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(live_badge(live::state_label(paused), paused))
                            .child(stop),
                    ))
                    .child(detail)
            }
        };
        let applies = row(
            tr!(zh_tw: "套用到", zh_cn: "应用到", ja: "適用先", en: "Applies to"),
            value_text(target_label(target.as_ref())),
        );

        let model = self.render_model_choice(&settings, target.as_ref(), window, cx);
        let prompt = self.render_prompt_choice(&settings, target.as_ref(), window, cx);

        // 推理強度（一般設定）：這次用的是翻譯服務就用不上。
        let model_id = target.as_ref().map_or(settings.model.as_str(), |c| shortcut_model(&settings, c)).to_string();
        let effort_title = tr!(zh_tw: "推理強度", zh_cn: "推理强度", ja: "推論レベル", en: "Reasoning effort");
        let effort = match Translator::from_model(&model_id) {
            Some(translator) => row(effort_title, settled_value(translator.name(), not_applicable())).into_any_element(),
            None => {
                let unsupported = unsupported_efforts(model_info::find(self.state.read(cx), &model_id));
                let selected = ReasoningEffort::ALL.iter().position(|e| *e == settings.reasoning_effort);
                let st = self.state.clone();
                let options = Options {
                    id: "quick-effort",
                    title: effort_title,
                    labels: ReasoningEffort::ALL.map(|e| SharedString::from(e.label())).to_vec(),
                    selected,
                    disabled: unsupported,
                };
                seg_or_list(
                    options,
                    move |ix, _, cx| {
                        let effort = ReasoningEffort::ALL[ix];
                        st.update(cx, |s, cx| s.update_settings(cx, |st| st.reasoning_effort = effort));
                    },
                    window,
                    cx,
                )
            }
        };
        div().flex().flex_col().child(status).child(applies).child(model).child(prompt).child(effort)
    }

    /// 模型：常用模型與目前的模型；改的是快捷鍵時多一個「跟隨預設」。
    fn render_model_choice(
        &self,
        settings: &Settings,
        target: Option<&Shortcut>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = match target {
            Some(c) => c.model.clone(),
            None => Some(settings.model.clone()),
        };
        let mut ids: Vec<String> = Vec::new();
        for id in current.iter().chain(&settings.favorite_models) {
            if !id.trim().is_empty() && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let mut options: Vec<(Option<String>, String)> = Vec::new();
        if let Some(c) = target {
            let follows = Shortcut { model: None, ..c.clone() };
            let now = model_title(self.state.read(cx), shortcut_model(settings, &follows));
            options.push((None, follow_default_now(&now)));
        }
        let state = self.state.read(cx);
        options.extend(ids.into_iter().map(|id| {
            let title = model_title(state, &id);
            (Some(id), title)
        }));
        let target_id = target.map(|c| c.id.clone());
        let rows = options
            .into_iter()
            .enumerate()
            .map(|(i, (value, title))| {
                let selected = value == current;
                let st = self.state.clone();
                let target_id = target_id.clone();
                let pick: PickHandler = Rc::new(move |_, cx| {
                    let (value, target_id) = (value.clone(), target_id.clone());
                    st.update(cx, |s, cx| {
                        s.update_settings(cx, |st| match &target_id {
                            Some(id) => {
                                if let Some(c) = st.shortcut_mut(id) {
                                    c.model = value;
                                }
                            }
                            None => {
                                if let Some(model) = value {
                                    st.model = model;
                                }
                            }
                        })
                    });
                });
                choice_row(("quick-model", i), Choice::new(title, selected, Some(pick)), window, cx)
            })
            .collect();
        choice_section(tr!(zh_tw: "模型", zh_cn: "模型", ja: "モデル", en: "Model"), rows, None).into_any_element()
    }

    /// 提示詞：現有的提示詞；改的是快捷鍵時多一個「跟隨預設」。用不到提示詞時寫出原因。
    fn render_prompt_choice(
        &self,
        settings: &Settings,
        target: Option<&Shortcut>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unused = match target {
            Some(c) => prompt_unused(settings, c),
            None => general_unused(settings, |c| c.preset.is_none()),
        };
        if let Some(reason) = unused {
            return row(prompt_title(), settled_value(reason, not_applicable())).into_any_element();
        }
        let exists = |id: &String| settings.presets.iter().any(|p| p.id == *id);
        let current = match target {
            Some(c) => c.preset.clone().filter(exists),
            None => Some(settings.active_preset.clone()),
        };
        let mut options: Vec<(Option<String>, String)> = Vec::new();
        if target.is_some() {
            options.push((None, follow_default_now(&preset_label(settings.active_preset()))));
        }
        options.extend(settings.presets.iter().map(|p| (Some(p.id.clone()), preset_label(p))));
        let target_id = target.map(|c| c.id.clone());
        let rows = options
            .into_iter()
            .enumerate()
            .map(|(i, (value, title))| {
                let selected = value == current;
                let st = self.state.clone();
                let target_id = target_id.clone();
                let pick: PickHandler = Rc::new(move |_, cx| {
                    let (value, target_id) = (value.clone(), target_id.clone());
                    st.update(cx, |s, cx| {
                        s.update_settings(cx, |st| match &target_id {
                            Some(id) => {
                                if let Some(c) = st.shortcut_mut(id) {
                                    c.preset = value;
                                }
                            }
                            None => {
                                if let Some(id) = value {
                                    st.active_preset = id;
                                }
                            }
                        })
                    });
                });
                choice_row(("quick-prompt", i), Choice::new(title, selected, Some(pick)), window, cx)
            })
            .collect();
        choice_section(prompt_title(), rows, None).into_any_element()
    }

    // ───────────────────────── 顯示 ─────────────────────────

    fn render_display(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = self.state.read(cx).settings.clone();
        let target = self.target(cx);
        let target_id = target.as_ref().map(|c| c.id.clone());

        // 顯示方式：連續翻譯進行中也能改，下一句起照新的顯示（覆蓋原文就是即時蓋字）。
        let modes = [DisplayMode::Window, DisplayMode::Subtitle, DisplayMode::Overlay];
        let (values, selected): (Vec<Option<DisplayMode>>, Option<Option<DisplayMode>>) = match &target {
            None => (modes.map(Some).to_vec(), Some(Some(settings.display_mode))),
            Some(c) => (std::iter::once(None).chain(modes.map(Some)).collect(), Some(c.display)),
        };
        let labels = values
            .iter()
            .map(|m| SharedString::from(m.map_or(follow_default(), display_mode_label)))
            .collect();
        let selected = selected.and_then(|sel| values.iter().position(|m| *m == sel));
        let (st, id) = (self.state.clone(), target_id.clone());
        let options =
            Options { id: "quick-display", title: display_mode_title(), labels, selected, disabled: Vec::new() };
        let display = seg_or_list(
            options,
            move |ix, _, cx| {
                let (mode, id) = (values[ix], id.clone());
                st.update(cx, |s, cx| {
                    s.update_settings(cx, |st| match &id {
                        Some(id) => {
                            if let Some(c) = st.shortcut_mut(id) {
                                c.display = mode;
                            }
                        }
                        None => {
                            if let Some(mode) = mode {
                                st.display_mode = mode;
                            }
                        }
                    })
                });
            },
            window,
            cx,
        );

        // 傳送內容：只能送文字時寫出原因。
        let only_text = match &target {
            Some(c) => text_only(&settings, c),
            None => send_unused(&settings),
        };
        let send = match only_text {
            Some(reason) => row(send_title(), settled_value(reason, send_mode_label(SendMode::Text))).into_any_element(),
            None => {
                let sends = [SendMode::Image, SendMode::Text];
                let (values, current): (Vec<Option<SendMode>>, Option<SendMode>) = match &target {
                    None => (sends.map(Some).to_vec(), Some(settings.ocr.send)),
                    Some(c) => (std::iter::once(None).chain(sends.map(Some)).collect(), c.send),
                };
                let labels =
                    values.iter().map(|m| SharedString::from(m.map_or(follow_default(), send_mode_label))).collect();
                let selected = values.iter().position(|m| *m == current);
                let (st, id) = (self.state.clone(), target_id.clone());
                let options =
                    Options { id: "quick-send", title: send_title(), labels, selected, disabled: Vec::new() };
                seg_or_list(
                    options,
                    move |ix, _, cx| {
                        let (send, id) = (values[ix], id.clone());
                        st.update(cx, |s, cx| {
                            s.update_settings(cx, |st| match &id {
                                Some(id) => {
                                    if let Some(c) = st.shortcut_mut(id) {
                                        c.send = send;
                                    }
                                }
                                None => {
                                    if let Some(send) = send {
                                        st.ocr.send = send;
                                    }
                                }
                            })
                        });
                    },
                    window,
                    cx,
                )
            }
        };

        let opacity = opacity_stepper(
            "quick-response-opacity",
            &self.state,
            settings.response_window.background_opacity,
            MIN_BACKGROUND_OPACITY,
            |st| &mut st.response_window.background_opacity,
        );
        div()
            .flex()
            .flex_col()
            .child(row(
                tr!(zh_tw: "套用到", zh_cn: "应用到", ja: "適用先", en: "Applies to"),
                value_text(target_label(target.as_ref())),
            ))
            .child(display)
            .child(send)
            .child(row(
                tr!(
                    zh_tw: "回應視窗不透明度",
                    zh_cn: "回复窗口不透明度",
                    ja: "応答ウィンドウの不透明度",
                    en: "Response window opacity",
                ),
                opacity,
            ))
    }

    // ───────────────────────── 字幕 ─────────────────────────

    fn render_subtitle(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sub = self.state.read(cx).settings.subtitle.clone();
        let custom = sub.custom_anchor.is_some();
        // 拖到自訂位置時上／下都不算選中，點哪個都會改回預設位置。
        let st = self.state.clone();
        let options = Options {
            id: "quick-subtitle-pos",
            title: tr!(zh_tw: "位置", zh_cn: "位置", ja: "位置", en: "Position"),
            labels: vec![
                tr!(zh_tw: "上方", zh_cn: "上方", ja: "上", en: "Top").into(),
                tr!(zh_tw: "下方", zh_cn: "下方", ja: "下", en: "Bottom").into(),
            ],
            selected: (!custom).then_some(usize::from(sub.position == SubtitlePosition::Bottom)),
            disabled: Vec::new(),
        };
        let position = seg_or_list(
            options,
            move |ix, _, cx| {
                st.update(cx, |s, cx| {
                    s.update_settings(cx, |st| {
                        st.subtitle.position = if ix == 0 { SubtitlePosition::Top } else { SubtitlePosition::Bottom };
                        st.subtitle.custom_anchor = None;
                    })
                });
            },
            window,
            cx,
        );
        let font_size = if sub.font_size.is_finite() { sub.font_size.round().clamp(14.0, 36.0) } else { 20.0 };
        let st = self.state.clone();
        let size = Stepper::new("quick-font-size", format!("{font_size:.0}px"), font_size > 14.0, font_size < 36.0)
            .on_step(move |dir, _, cx| {
                st.update(cx, |s, cx| {
                    s.update_settings(cx, |st| {
                        let v = st.subtitle.font_size.round() + dir as f32 * 2.0;
                        st.subtitle.font_size = v.clamp(14.0, 36.0);
                    })
                });
            });
        let opacity = opacity_stepper(
            "quick-subtitle-opacity",
            &self.state,
            sub.background_opacity,
            MIN_SUBTITLE_BACKGROUND_OPACITY,
            |st| &mut st.subtitle.background_opacity,
        );
        let outline = sub.outline_width.is_finite() && sub.outline_width > 0.0;
        let st = self.state.clone();
        let outline = Switch::new("quick-outline", outline).on_toggle(move |on, _, cx| {
            let width = if *on { OUTLINE_ON.min(MAX_SUBTITLE_OUTLINE_WIDTH) } else { 0.0 };
            st.update(cx, |s, cx| s.update_settings(cx, |st| st.subtitle.outline_width = width));
        });
        div()
            .flex()
            .flex_col()
            .child(position)
            .child(row(tr!(zh_tw: "字型大小", zh_cn: "字号", ja: "文字サイズ", en: "Font size"), size))
            .child(row(
                tr!(zh_tw: "面板不透明度", zh_cn: "面板不透明度", ja: "パネルの不透明度", en: "Panel opacity"),
                opacity,
            ))
            .child(row(
                tr!(zh_tw: "文字外框", zh_cn: "文字描边", ja: "文字の縁取り", en: "Text outline"),
                outline,
            ))
    }

    // ───────────────────────── 記憶 ─────────────────────────

    fn render_memory(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let settings = state.settings.clone();
        // 用不到翻譯記憶的原因（翻譯服務的名稱）：連續翻譯進行中看那個快捷鍵，否則看所有連續翻譯的快捷鍵。
        let unused = match state.watching() {
            Some(w) => settings
                .shortcut(&w.shortcut_id)
                .and_then(|c| Translator::from_model(shortcut_model(&settings, c)))
                .map(Translator::name),
            None => memory_unused(&settings),
        };
        let st = self.state.clone();
        let auto = match unused {
            Some(reason) => settled_value(reason, not_applicable()).into_any_element(),
            None => Switch::new("quick-auto-memory", settings.auto_memory)
                .on_toggle(move |on, _, cx| {
                    let on = *on;
                    st.update(cx, |s, cx| s.update_settings(cx, |st| st.auto_memory = on));
                })
                .into_any_element(),
        };
        let page = div().flex().flex_col().child(row(words::auto_memory(), auto));
        if unused.is_some() {
            return page;
        }
        let app = self.app.clone();
        let current = row(
            tr!(zh_tw: "目前的應用程式", zh_cn: "当前的应用程序", ja: "現在のアプリ", en: "Current app"),
            value_text(if app.is_empty() { words::no_app().to_string() } else { app.clone() }),
        );
        page.child(current).child(self.render_projects(&settings, window, cx))
    }

    /// 記憶專案的單選清單：所有專案（最近更新的在前；這個應用程式自己的專案還沒有內容也列出來），
    /// 最後是「不使用記憶」與「新增專案…」。
    fn render_projects(&self, settings: &Settings, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let app = self.app.clone();
        let enabled = settings.auto_memory;
        let chosen = settings.chosen_project(&app).map(str::to_string);
        let mut projects = self.projects.clone();
        // 還沒有存過的：這個應用程式自己的（以執行檔名為鍵），與對照到、但已經不存在的。
        for key in [Some(app.trim()), chosen.as_deref()].into_iter().flatten() {
            if !key.is_empty() && !projects.iter().any(|p| same_name(&p.app, key)) {
                projects.push(ProfileInfo { app: key.to_string(), ..Default::default() });
            }
        }
        // 換了之後狀態層送出 SettingsChanged，這裡收到就重新讀清單（[`QuickSettingsView::new`]）。
        let switch = |project: Option<String>| -> Option<PickHandler> {
            let (st, app) = (self.state.clone(), app.clone());
            enabled.then(|| {
                Rc::new(move |_: &mut Window, cx: &mut App| {
                    st.update(cx, |s, cx| s.switch_memory_project(&app, project.as_deref(), cx));
                }) as PickHandler
            })
        };
        let mut rows = Vec::with_capacity(projects.len() + 2);
        for (i, info) in projects.iter().enumerate() {
            let selected = chosen.as_deref().is_some_and(|c| same_name(c, &info.app));
            let saved = self.projects.iter().any(|p| same_name(&p.app, &info.app));
            let mut choice = Choice::new(info.app.clone(), selected, switch(Some(info.app.clone())));
            if selected {
                choice.detail = Some(counts_label(info).into());
                choice.trailing = saved.then(|| {
                    let key = info.app.clone();
                    Btn::new("quick-edit-project")
                        .small()
                        .label(tr!(zh_tw: "編輯內容", zh_cn: "编辑内容", ja: "内容を編集", en: "Edit content"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_full(SettingsRequest::Memory(key.clone()), cx)
                        }))
                        .into_any_element()
                });
            }
            rows.push(choice_row(("quick-project", i), choice, window, cx));
        }
        rows.push(choice_row("quick-no-memory", Choice::new(words::no_memory(), chosen.is_none(), switch(None)), window, cx));
        let view = cx.entity().downgrade();
        // 建立成功後目前的應用程式改用新專案：使用者就是為了它才新增的。
        let new_project: PickHandler = Rc::new(move |_, cx| {
            let request = SettingsRequest::NewProject { app: app.clone() };
            view.update(cx, |v, cx| v.open_full(request, cx)).ok();
        });
        let new = Choice {
            lead: Some(Icon::Plus),
            ..Choice::new(format!("{}…", words::new_project()), false, enabled.then_some(new_project))
        };
        rows.push(choice_row("quick-new-project", new, window, cx));
        let scroll = (rows.len() > PROJECT_ROWS).then_some((&self.project_scroll, PROJECT_ROWS));
        choice_section(words::memory_projects(), rows, scroll)
    }
}

impl Render for QuickSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            QuickPage::Translate => self.render_translate(window, cx),
            QuickPage::Display => self.render_display(window, cx),
            QuickPage::Subtitle => self.render_subtitle(window, cx),
            QuickPage::Memory => self.render_memory(window, cx),
        };
        // 量內容的高：變了就在這一格畫完後告訴視窗管理。
        let measured = self.measured.clone();
        let view = cx.entity().downgrade();
        let sensor = canvas(
            move |bounds, _, cx| {
                let h = f32::from(bounds.size.height);
                if (measured.get() - h).abs() > 0.5 {
                    measured.set(h);
                    let view = view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |v, cx| v.report_height(cx)).ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let heading = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(HEADING_H))
            .px(px(PAD))
            .text_size(px(FS_SM))
            .text_color(TEXT_DIM)
            .child(page_label(self.page));
        sans(div())
            .id("quick-root")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_POP))
            .border_1()
            .border_color(BORDER_STRONG)
            .bg(PANEL)
            .text_color(TEXT)
            .child(self.render_bar(window, cx))
            .child(heading)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(("quick-page", self.page as usize))
                            .size_full()
                            .track_scroll(&self.scroll)
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .px(px(PAD))
                                    .pb(px(SPACE_3))
                                    .child(body)
                                    .child(sensor),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

// 編譯期檢查：頂列放得下四個分類與右邊兩個按鈕；內容的寬放得下最窄的標題與兩個選項的分段選擇。
const _: () = {
    assert!(BAR_H >= BTN_H);
    assert!(4.0 * BTN_H + 3.0 * TAB_GAP + 2.0 * BTN_H + TAB_GAP + 12.0 < QUICK_W);
    assert!(CONTENT_W - SPACE_4 - 64.0 >= 2.0 * 60.0 + 6.0);
};
