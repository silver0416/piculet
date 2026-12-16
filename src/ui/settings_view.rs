//! 設定視窗：標題列（App 標誌、「立即擷取」、視窗按鈕）＋左側導覽＋右側一頁設定。
//!
//! 這裡是外框與共用的狀態，每一頁在 `settings_view/` 下各自一個檔案；共用字串在 `labels.rs`，下拉選單在 `menu.rs`。
//! 「選擇模型」是另一個 view（[`ModelPicker`]），打開時蓋住標題列以下的整個視窗。
//!
//! 版面：一頁由幾個群組疊成，群組之間用留白，群組裡一列一個設定（[`row`]），控制項靠右對齊成一欄。
//! 介面上沒有說明文字：只有標題、目前的值、狀態與錯誤。
//!
//! 介面語言：字串都在 render 當下翻。換了語言時（`st_i18n::current()` 和上一格不同）重設輸入框的 placeholder，
//! 並清掉上一次操作留下的訊息（狀態裡的錯誤由 `AppState` 用新語言重新產生）。

mod capture;
mod display;
mod general;
mod hotkey;
pub(super) mod labels;
mod memory;
mod menu;
mod model;
mod prompts;
mod shortcuts;
mod subtitle;
mod update;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use st_config::{DisplayMode, SendMode, Settings, Shortcut, parse_hex_color};
use st_i18n::{Lang, tr};

use super::anim;
use super::components::*;
use super::live;
use super::model_picker::{ModelPicker, ModelPickerEvent, PickerKind, PickerRequest};
use super::theme::*;
use super::words;
use super::{CONTEXT_SETTINGS, CloseWindow, ViewEvent};
use crate::state::{AppState, ModelsState, QuickPage, needs_api_key, translators_support};

use hotkey::HotkeyTarget;
use labels::*;
use menu::{Menu, MenuId, MenuItem};
pub(super) use memory::memory_unused;
pub(super) use model::unsupported_efforts;

/// 導覽欄的寬、一項的高與間距。
const NAV_W: f32 = 176.0;
const NAV_ITEM_H: f32 = 36.0;
const NAV_GAP: f32 = 2.0;
/// 頁首（頁名與主要動作）的高。
const PAGE_HEADER_H: f32 = 60.0;
/// 內容最寬多少；視窗再寬就置中。
const CONTENT_W: f32 = 760.0;
/// 換頁時內容由下往上移動的距離。
const ENTER_OFFSET: f32 = 8.0;

/// 要設定視窗打開哪裡（快捷設定視窗的按鈕）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsRequest {
    /// 快捷設定這個分類對應的頁。
    Page(QuickPage),
    /// 某個記憶專案的內容。
    Memory(String),
    /// 「翻譯記憶」頁，打開新增記憶專案的欄位（快捷設定的「新增專案…」）。建立成功後 `app`（快捷設定裡
    /// 「目前的應用程式」；空字串＝認不出來的應用程式）改用新專案。
    NewProject { app: String },
}

/// 還沒被設定視窗拿走的 [`SettingsRequest`]。
#[derive(Default)]
struct PendingRequest(Option<SettingsRequest>);

impl Global for PendingRequest {}

/// 打開設定視窗並切到 `request` 指的地方。
pub fn open_settings_at(state: &Entity<AppState>, request: SettingsRequest, cx: &mut App) {
    cx.set_global(PendingRequest(Some(request)));
    state.update(cx, |s, cx| s.open_settings(cx));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Page {
    General,
    Model,
    Prompts,
    Memory,
    Capture,
    Hotkey,
    Display,
    Subtitle,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::General,
        Page::Model,
        Page::Prompts,
        Page::Memory,
        Page::Capture,
        Page::Hotkey,
        Page::Display,
        Page::Subtitle,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::General => tr!(zh_tw: "一般", zh_cn: "常规", ja: "一般", en: "General"),
            Page::Model => tr!(zh_tw: "模型", zh_cn: "模型", ja: "モデル", en: "Models"),
            // 導覽欄放不下「Translation memory」。
            Page::Memory => tr!(zh_tw: "翻譯記憶", zh_cn: "翻译记忆", ja: "翻訳メモリ", en: "Memory"),
            Page::Prompts => tr!(zh_tw: "提示詞", zh_cn: "提示词", ja: "プロンプト", en: "Prompts"),
            Page::Capture => tr!(zh_tw: "擷取", zh_cn: "截取", ja: "キャプチャ", en: "Capture"),
            Page::Hotkey => tr!(zh_tw: "快捷鍵", zh_cn: "快捷键", ja: "ショートカット", en: "Shortcuts"),
            Page::Display => tr!(zh_tw: "顯示", zh_cn: "显示", ja: "表示", en: "Display"),
            Page::Subtitle => tr!(zh_tw: "字幕", zh_cn: "字幕", ja: "字幕", en: "Subtitles"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::General => Icon::SlidersHorizontal,
            Page::Model => Icon::Cpu,
            Page::Memory => Icon::NotebookText,
            Page::Prompts => Icon::MessageSquareText,
            Page::Capture => Icon::Crop,
            Page::Hotkey => Icon::Keyboard,
            Page::Display => Icon::Monitor,
            Page::Subtitle => Icon::Captions,
        }
    }
}

/// 一頁的內容。
struct PageView {
    /// 換掉頁名（進到下一層時：返回與那一層的名稱）。
    title: Option<AnyElement>,
    /// 頁的主要動作（頁名右邊）。
    action: Option<AnyElement>,
    /// 頁名下面固定的一塊（不跟著捲）。
    fixed: Option<AnyElement>,
    body: AnyElement,
}

impl PageView {
    fn new(body: impl IntoElement) -> Self {
        Self { title: None, action: None, fixed: None, body: body.into_any_element() }
    }
}

/// 「選擇模型」選好之後寫到哪裡。
#[derive(Clone, Debug, PartialEq, Eq)]
enum PickTarget {
    /// 預設模型。
    Default,
    /// 自訂快捷鍵（id）指定的模型。
    Shortcut(String),
    /// 多語言辨識的決策模型。
    Decision,
}

type ColorField = fn(&mut Settings) -> &mut String;

pub struct SettingsView {
    state: Entity<AppState>,
    focus: FocusHandle,
    page: Page,
    /// 換到這一頁的時間（進場動畫）；剛打開視窗時沒有。
    entered: Option<Instant>,
    /// 頁面內容的捲動位置。
    scroll: ScrollHandle,
    /// 開著的「選擇模型」。
    picker: Option<(Entity<ModelPicker>, Subscription)>,
    menu: Option<Menu>,
    menu_scroll: ScrollHandle,
    /// 滑鼠按在選單的按鈕上時，它的選單正開著（見 [`Self::dropdown`]）。
    menu_pressed: bool,

    name_input: Entity<InputState>,
    prompt_input: Entity<InputState>,
    lang_input: Entity<InputState>,
    key_input: Entity<InputState>,
    font_search: Entity<InputState>,
    text_color_input: Entity<InputState>,
    outline_color_input: Entity<InputState>,
    border_color_input: Entity<InputState>,
    shortcut_name_input: Entity<InputState>,

    key_visible: bool,
    /// 編輯區目前對應的提示詞 id（＝目前使用的提示詞）。
    editing_preset: Option<String>,
    /// 剛新增的提示詞：清單裡從 0 長出來。
    new_preset: Option<String>,
    /// 正在收掉的提示詞，收完才真的刪除。
    removing_preset: Option<String>,
    /// 正在從常用移除的模型，淡出完才真的移除。
    removing_favorite: Option<String>,

    /// 錄製中的快捷鍵的焦點，只掛在正在錄製的那一個上。
    record_focus: FocusHandle,
    /// 正在錄製哪一個、何時開始。只在 `state.recording_hotkey` 時有意義。
    recording: (HotkeyTarget, Instant),
    /// 錄製中外框脈動的重畫。
    record_pulse: Option<Task<()>>,
    /// 上一次設定失敗的原因；那一個重新錄製時清掉。
    hotkey_msgs: HashMap<HotkeyTarget, String>,
    autostart_msg: Option<String>,
    shortcuts: shortcuts::ShortcutsUi,
    memory: memory::MemoryUi,

    /// 系統字型清單（第一次打開字型選單時才讀）。
    fonts: Option<Rc<Vec<SharedString>>>,
    font_scroll: UniformListScrollHandle,

    /// 上次送出的 [`ViewEvent::TextInputFocused`]。
    text_focus: Option<bool>,
    /// 上一格的介面語言。
    lang: Lang,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ViewEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let record_focus = cx.focus_handle();
        window.focus(&focus);

        let (lang, key) = {
            let s = &state.read(cx).settings;
            (s.target_language.clone(), s.api_key.clone())
        };
        // 會跟著語言換的 placeholder 由 apply_placeholders 設（建立完、換語言時）。
        let name_input = cx.new(|cx| InputState::new(window, cx));
        let prompt_input = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let shortcut_name_input = cx.new(|cx| InputState::new(window, cx));
        let lang_input = cx.new(|cx| InputState::new(window, cx).default_value(lang));
        let key_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).default_value(key));
        let font_search = cx.new(|cx| InputState::new(window, cx));
        let text_color_input = cx.new(|cx| InputState::new(window, cx));
        let outline_color_input = cx.new(|cx| InputState::new(window, cx));
        let border_color_input = cx.new(|cx| InputState::new(window, cx));
        let memory = memory::MemoryUi::new(window, cx);

        // 輸入框改了就存。
        type Store = fn(&mut SettingsView, String, &mut Context<SettingsView>);
        let [memory_source, memory_target, memory_note] = &memory.fields;
        let text_inputs: [(&Entity<InputState>, Store); 15] = [
            (&name_input, |this, v, cx| this.edit_preset(cx, |p| p.name = v)),
            (&prompt_input, |this, v, cx| this.edit_preset(cx, |p| p.prompt = v)),
            (&shortcut_name_input, |this, v, cx| this.rename_shortcut(v, cx)),
            (&lang_input, |this, v, cx| this.set(cx, |st| st.target_language = v)),
            (&key_input, |this, v, cx| this.set(cx, |st| st.api_key = v.trim().to_string())),
            (&font_search, |this, _, cx| {
                this.font_scroll = UniformListScrollHandle::new();
                cx.notify();
            }),
            (&text_color_input, |this, v, cx| this.edit_color(v, |st| &mut st.subtitle.text_color, cx)),
            (&outline_color_input, |this, v, cx| this.edit_color(v, |st| &mut st.subtitle.outline_color, cx)),
            (&border_color_input, |this, v, cx| this.edit_color(v, |st| &mut st.subtitle.border_color, cx)),
            (&memory.summary, |this, v, cx| this.edit_summary(v, cx)),
            (&memory.search, |this, _, cx| this.search_memory(cx)),
            (&memory.new_name, |this, _, cx| this.edit_new_name(cx)),
            // 編輯一筆記憶：按儲存才存，這裡只更新欄位下面的提示。
            (memory_source, |_, _, cx| cx.notify()),
            (memory_target, |_, _, cx| cx.notify()),
            (memory_note, |_, _, cx| cx.notify()),
        ];
        let mut subs: Vec<Subscription> = text_inputs
            .into_iter()
            .map(|(input, store)| {
                cx.subscribe_in(input, window, move |this: &mut Self, input, ev: &InputEvent, _, cx| {
                    if let InputEvent::Change = ev {
                        let value = input.read(cx).value().to_string();
                        store(this, value, cx);
                    }
                })
            })
            .collect();
        for input in &memory.fields {
            subs.push(cx.subscribe_in(input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_edit(window, cx);
                }
            }));
        }
        subs.push(cx.subscribe_in(&memory.new_name, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.create_project(window, cx);
            }
        }));
        subs.push(cx.subscribe_in(&memory.summary, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if let InputEvent::Blur = ev {
                this.blur_summary(window, cx);
            }
        }));
        subs.push(cx.observe_in(&state, window, |this: &mut Self, _, window, cx| {
            this.sync_inputs(window, cx);
            this.sync_memory(window, cx);
            cx.notify();
        }));
        // 快捷設定要打開哪裡。這個視窗第一次打開時，要求比它早到：建立完再看一次。
        subs.push(cx.observe_global_in::<PendingRequest>(window, Self::take_request));
        subs.push(cx.on_release(Self::finish_memory));
        // 錄製中的快捷鍵失去焦點就結束錄製。
        subs.push(cx.on_blur(&record_focus, window, |this: &mut Self, _, cx| {
            this.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
        }));

        // 要用模型但還沒有金鑰：直接帶到「模型」。
        let page = if missing_key(&state.read(cx).settings) { Page::Model } else { Page::General };
        let mut this = Self {
            state,
            focus,
            page,
            entered: None,
            scroll: ScrollHandle::new(),
            picker: None,
            menu: None,
            menu_scroll: ScrollHandle::new(),
            menu_pressed: false,
            name_input,
            prompt_input,
            lang_input,
            key_input,
            font_search,
            text_color_input,
            outline_color_input,
            border_color_input,
            shortcut_name_input,
            key_visible: false,
            editing_preset: None,
            new_preset: None,
            removing_preset: None,
            removing_favorite: None,
            record_focus,
            recording: (HotkeyTarget::Main, Instant::now()),
            record_pulse: None,
            hotkey_msgs: HashMap::new(),
            autostart_msg: None,
            shortcuts: Default::default(),
            memory,
            fonts: None,
            font_scroll: UniformListScrollHandle::new(),
            text_focus: None,
            lang: st_i18n::current(),
            _subscriptions: subs,
        };
        this.apply_placeholders(window, cx);
        this.sync_inputs(window, cx);
        // 連續翻譯要用本機辨識：先查好辨識語言，「擷取」頁才不會被誤標成有問題。
        if this.state.read(cx).settings.shortcuts.iter().any(Shortcut::watches) {
            this.state.update(cx, |s, cx| s.refresh_ocr_languages(cx));
        }
        this.take_request(window, cx);
        this
    }

    fn take_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.try_global::<PendingRequest>().is_none_or(|r| r.0.is_none()) {
            return;
        }
        let Some(request) = cx.global_mut::<PendingRequest>().0.take() else { return };
        match request {
            SettingsRequest::Page(page) => {
                self.picker = None;
                let page = match page {
                    QuickPage::Translate => Page::Model,
                    QuickPage::Display => Page::Display,
                    QuickPage::Subtitle => Page::Subtitle,
                    QuickPage::Memory => Page::Memory,
                };
                if page == Page::Memory && self.memory_detail_open() {
                    self.enter_memory(cx);
                }
                self.set_page(page, cx);
            }
            SettingsRequest::Memory(project) => self.show_memory(&project, window, cx),
            SettingsRequest::NewProject { app } => self.start_new_project(Some(app), window, cx),
        }
    }

    /// 切到字幕外觀設定所在的頁（字幕工具列的「設定」）。
    pub fn show_subtitle_section(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        self.set_page(Page::Subtitle, cx);
    }

    /// 切到「版本與更新」所在的頁（系統匣的更新項目、通知、更新後的重新啟動）。
    pub fn show_update_section(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        self.set_page(Page::General, cx);
        // 已經在這一頁、捲到別處時也要看得到。
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// 預覽／自查用：切到某一頁（general、model、prompts、memory、capture、hotkey、display、subtitle）。正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_page(&mut self, name: &str, cx: &mut Context<Self>) {
        let page = match name {
            "model" => Page::Model,
            "prompts" => Page::Prompts,
            "memory" => Page::Memory,
            "capture" => Page::Capture,
            "hotkey" => Page::Hotkey,
            "display" => Page::Display,
            "subtitle" => Page::Subtitle,
            _ => Page::General,
        };
        self.set_page(page, cx);
        self.entered = None;
    }

    /// 預覽／自查用：從三個入口之一打開「選擇模型」（default、shortcut、decision；shortcut 是第一個自訂快捷鍵）。
    /// 正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_picker(&mut self, entry: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = match entry {
            "default" => PickTarget::Default,
            "decision" => PickTarget::Decision,
            _ => match self.state.read(cx).settings.shortcuts.first() {
                Some(s) => PickTarget::Shortcut(s.id.clone()),
                None => return,
            },
        };
        self.open_picker(target, window, cx);
    }

    /// 換頁：收掉選單、捲回頂端、載入這一頁要用的資料。
    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.menu = None;
        self.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
        if self.page != page {
            self.leave_memory(cx);
            self.page = page;
            self.entered = Some(Instant::now());
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.shortcuts.settle();
        }
        match page {
            Page::Model => self.load_models(cx),
            Page::Capture => {
                // 使用者可能剛裝好辨識語言。
                self.state.update(cx, |s, cx| s.refresh_ocr_languages(cx));
                self.load_decision_models(cx);
            }
            Page::Memory => self.enter_memory(cx),
            _ => {}
        }
        cx.notify();
    }

    /// 模型清單還沒載入就載入，名稱才顯示得出來。失敗時照樣顯示 id。
    fn load_models(&self, cx: &mut Context<Self>) {
        if self.state.read(cx).models == ModelsState::NotLoaded {
            self.state.update(cx, |s, cx| s.load_models(cx));
        }
    }

    // ───────────────────────── 選擇模型 ─────────────────────────

    fn open_picker(&mut self, target: PickTarget, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let settings = &state.settings;
        let request = match &target {
            PickTarget::Default => PickerRequest {
                kind: PickerKind::Chat { vision_only: general_sends_image(settings) },
                current: Some(settings.model.clone()).filter(|m| !m.trim().is_empty()),
                none_option: None,
            },
            PickTarget::Shortcut(id) => {
                let Some(shortcut) = settings.shortcut(id) else { return };
                PickerRequest {
                    // 連續翻譯與覆蓋原文一律送文字；現在用翻譯服務的，換成模型之後會照自己的設定送。
                    kind: PickerKind::Chat {
                        vision_only: !shortcut.watches()
                            && shortcut_display(settings, shortcut) != DisplayMode::Overlay
                            && shortcut.send.unwrap_or(settings.ocr.send) == SendMode::Image,
                    },
                    current: shortcut.model.clone(),
                    none_option: Some((default_model_label().into(), model_title(state, &settings.model).into())),
                }
            }
            PickTarget::Decision => PickerRequest {
                kind: PickerKind::Decision,
                current: Some(settings.ocr.decision_model.clone()).filter(|m| !m.trim().is_empty()),
                none_option: Some((off_label().into(), SharedString::default())),
            },
        };
        self.menu = None;
        self.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
        let state = self.state.clone();
        let picker = cx.new(|cx| ModelPicker::new(state, request, window, cx));
        let events = cx.subscribe_in(&picker, window, move |this, _, event: &ModelPickerEvent, window, cx| {
            if let ModelPickerEvent::Picked(model) = event {
                this.picked(&target, model.clone(), cx);
            }
            this.close_picker(window, cx);
        });
        self.picker = Some((picker, events));
        cx.notify();
    }

    fn picked(&mut self, target: &PickTarget, model: Option<String>, cx: &mut Context<Self>) {
        match target {
            PickTarget::Default => {
                if let Some(model) = model {
                    self.set(cx, |st| st.model = model);
                }
            }
            PickTarget::Shortcut(id) => {
                self.state.update(cx, |s, cx| s.update_shortcut(id, cx, |c| c.model = model));
            }
            PickTarget::Decision => self.set(cx, |st| st.ocr.decision_model = model.unwrap_or_default()),
        }
    }

    /// 回到設定頁：頁面淡入，捲動位置維持原樣。
    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        self.entered = Some(Instant::now());
        window.focus(&self.focus);
        cx.notify();
    }

    // ───────────────────────── 輸入框 ─────────────────────────

    /// 輸入框的 placeholder（目前語言）。
    fn placeholder(&self, input: &Entity<InputState>) -> SharedString {
        if *input == self.name_input {
            name_label().into()
        } else if *input == self.prompt_input {
            prompts::content_label().into()
        } else if *input == self.shortcut_name_input {
            Shortcut::default().display_name().to_string().into()
        } else if *input == self.lang_input {
            st_config::default_target_language(st_i18n::current()).into()
        } else if self.memory.fields.contains(input) || *input == self.memory.summary {
            SharedString::default()
        } else if *input == self.memory.new_name {
            tr!(zh_tw: "專案名稱", zh_cn: "项目名称", ja: "プロジェクト名", en: "Project name").into()
        } else if *input == self.font_search || *input == self.memory.search {
            tr!(zh_tw: "搜尋", zh_cn: "搜索", ja: "検索", en: "Search").into()
        } else if *input == self.key_input {
            "sk-or-v1-…".into()
        } else {
            "#RRGGBB".into()
        }
    }

    /// 建立時與換語言時重設 placeholder。
    fn apply_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [
            &self.name_input,
            &self.prompt_input,
            &self.shortcut_name_input,
            &self.lang_input,
            &self.font_search,
            &self.key_input,
            &self.text_color_input,
            &self.outline_color_input,
            &self.border_color_input,
        ]
        .into_iter()
        .chain(self.memory.inputs())
        {
            let text = self.placeholder(input);
            input.update(cx, |i, cx| i.set_placeholder(text, window, cx));
        }
    }

    /// 輸入框的內容和設定不同就改成設定值。正在編輯的不動，除非 `force`（換成編輯另一個項目）。
    fn sync_input(
        &self,
        input: &Entity<InputState>,
        value: String,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (current, focused) = {
            let i = input.read(cx);
            (i.value(), i.focus_handle(cx).is_focused(window))
        };
        if current.as_ref() == value || (focused && !force) {
            return;
        }
        if focused {
            input.update(cx, |i, cx| i.set_value(value, window, cx));
            return;
        }
        // 沒有焦點時不用 `set_value`：它會讓游標開始閃爍，直到下次失去焦點為止每秒都在重畫整個視窗。
        // 換成新的狀態就不會，復原紀錄也不會留著上一個項目的內容。
        let placeholder = self.placeholder(input);
        let multi_line = *input == self.prompt_input || *input == self.memory.summary;
        let masked = *input == self.key_input && !self.key_visible;
        input.update(cx, |i, cx| {
            let fresh = InputState::new(window, cx).multi_line(multi_line).placeholder(placeholder);
            // `masked` 只能用在單行。
            let fresh = if masked { fresh.masked(true) } else { fresh };
            *i = fresh.default_value(value);
            cx.notify();
        });
    }

    /// 介面語言和上一格不同：重設 placeholder，清掉上一次操作留下的舊語言訊息。
    fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = st_i18n::current();
        if self.lang != lang {
            self.lang = lang;
            self.hotkey_msgs.clear();
            self.autostart_msg = None;
            self.apply_placeholders(window, cx);
        }
    }

    /// 設定被別處改了（還原內建、換提示詞、讀檔）時，把沒在編輯的輸入框同步成設定值。
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.state.read(cx).settings;
        let sub = &settings.subtitle;
        let values = [
            (self.text_color_input.clone(), sub.text_color.clone()),
            (self.outline_color_input.clone(), sub.outline_color.clone()),
            (self.border_color_input.clone(), sub.border_color.clone()),
            (self.lang_input.clone(), settings.target_language.clone()),
            (self.key_input.clone(), settings.api_key.clone()),
        ];
        let preset = settings
            .presets
            .iter()
            .find(|p| p.id == settings.active_preset)
            .or(settings.presets.first())
            .map(|p| (p.id.clone(), p.name.clone(), p.prompt.clone()));
        for (input, value) in values {
            self.sync_input(&input, value, false, window, cx);
        }
        let switched = self.editing_preset.as_deref() != preset.as_ref().map(|(id, ..)| id.as_str());
        if let Some((id, name, prompt)) = preset {
            self.editing_preset = Some(id);
            self.sync_input(&self.name_input, name, switched, window, cx);
            self.sync_input(&self.prompt_input, prompt, switched, window, cx);
        } else {
            self.editing_preset = None;
        }
        self.sync_shortcut(false, window, cx);
        if !self.state.read(cx).selecting_region {
            self.shortcuts.picking = None;
        }
    }

    /// 顏色：打到合法的 "#RRGGBB"／"#RRGGBBAA" 才存，打到一半不動設定（不然會被正規化成預設色、蓋掉輸入框）。
    fn edit_color(&mut self, text: String, field: ColorField, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        if parse_hex_color(&text).is_some() {
            self.set(cx, |st| *field(st) = text);
        }
    }

    fn on_close(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        // 選單、選擇模型、錄製中的快捷鍵、翻譯記憶的明細都先收掉，再來才是關視窗。
        if self.any_menu_open() {
            self.close_menu(window, cx);
        } else if self.picker.is_some() {
            self.close_picker(window, cx);
        } else if self.state.read(cx).recording_hotkey {
            self.state.update(cx, |s, cx| s.end_hotkey_recording(cx));
            window.focus(&self.focus);
        } else if !self.dismiss_memory(window, cx) {
            cx.emit(ViewEvent::CloseRequested);
        }
    }

    fn set(&self, cx: &mut App, f: impl FnOnce(&mut Settings)) {
        self.state.update(cx, |s, cx| s.update_settings(cx, f));
    }

    /// 有沒有文字輸入框拿到焦點。錄製快捷鍵不算（那裡不該組字）。
    fn typing(&self, window: &Window, cx: &App) -> bool {
        self.picker.is_some()
            || [
                &self.name_input,
                &self.prompt_input,
                &self.lang_input,
                &self.key_input,
                &self.font_search,
                &self.text_color_input,
                &self.outline_color_input,
                &self.border_color_input,
                &self.shortcut_name_input,
            ]
            .into_iter()
            .chain(self.memory.inputs())
            .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    // ───────────────────────── 外框 ─────────────────────────

    fn render_title(&self, cx: &mut Context<Self>) -> Div {
        let hotkey = self.state.read(cx).settings.hotkey.trim().to_string();
        let mut capture = Btn::new("capture-now")
            .primary()
            .icon(Icon::Scan)
            .label(words::capture_now())
            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.trigger(cx))));
        if !hotkey.is_empty() {
            capture = capture.tooltip(hotkey);
        }
        let right = div()
            .flex()
            .items_center()
            .gap(px(SPACE_2))
            .child(capture)
            .child(div().w(px(1.)).h(px(16.)).mx(px(SPACE_1)).bg(BORDER))
            .child(window_buttons());
        title_bar(brand(true), right)
    }

    /// 導覽上的點：「一般」是有新版，其他頁是有要處理的問題。
    fn page_flag(page: Page, state: &AppState) -> bool {
        let settings = &state.settings;
        match page {
            Page::General => state.update.info.is_some(),
            Page::Model => {
                missing_key(settings)
                    || settings.model.trim().is_empty()
                    || (general_sends_image(settings) && lacks_vision(state, &settings.model))
            }
            Page::Prompts => prompts::target_language_problem(settings).is_some(),
            Page::Capture => recognizes_text(settings) && capture::engine_problem(state).is_some(),
            Page::Hotkey => {
                state.hotkey_error.is_some()
                    || state.region_hotkey_error.is_some()
                    || state.quick_hotkey_error.is_some()
                    || !state.shortcut_errors.is_empty()
                    || state.system_error.is_some()
            }
            _ => false,
        }
    }

    fn render_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let active = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        // 選中的底色在項目之間滑動。
        let top = glide("nav-pill", active as f32 * (NAV_ITEM_H + NAV_GAP), anim::SEG_SLIDE, window, cx);
        let flags = Page::ALL.map(|p| Self::page_flag(p, self.state.read(cx)));
        let mut items = Vec::with_capacity(Page::ALL.len());
        for (page, flagged) in Page::ALL.into_iter().zip(flags) {
            let selected = page == self.page;
            let touch = touch(("nav-touch", page as usize), window, cx);
            let on = fade(("nav-on", page as usize), selected, window, cx);
            let flag = fade(("nav-flag", page as usize), flagged, window, cx);
            let flag_color = if page == Page::General { PRIMARY } else { DANGER };
            let color = anim::lerp_color(anim::lerp_color(TEXT_DIM, TEXT, touch.hover), TEXT_STRONG, on);
            let bg = hover_bg(touch.hover * (1.0 - on));
            let item = div()
                .id(("nav", page as usize))
                .flex()
                .items_center()
                .gap(px(10.))
                .w_full()
                .h(px(NAV_ITEM_H))
                .px(px(14.))
                .rounded_full()
                .bg(bg)
                .text_size(px(FS_MD))
                .font_weight(if selected { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
                .text_color(color);
            items.push(
                touch
                    .button(item, cx.listener(move |this, _, _, cx| this.set_page(page, cx)))
                    .child(icon(page.icon(), 16.0, color))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().child(page.label()))
                    .when(flag > 0.0, |d| d.child(div().size(px(7.)).rounded_full().bg(flag_color).opacity(flag))),
            );
        }
        let pill = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(top))
            .h(px(NAV_ITEM_H))
            .rounded_full()
            .bg(CONTROL_HOVER);
        div()
            .flex_none()
            .w(px(NAV_W))
            .h_full()
            .p(px(SPACE_2))
            .border_r_1()
            .border_color(BORDER)
            .child(div().relative().flex().flex_col().gap(px(NAV_GAP)).child(pill).children(items))
    }

    fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let view = match self.page {
            Page::General => self.render_general(window, cx),
            Page::Model => self.render_model(window, cx),
            Page::Prompts => self.render_prompts(window, cx),
            Page::Memory => self.render_memory(window, cx),
            Page::Capture => self.render_capture(window, cx),
            Page::Hotkey => self.render_hotkey(window, cx),
            Page::Display => self.render_display(cx),
            Page::Subtitle => self.render_subtitle(window, cx),
        };
        // 換頁時淡入並由下往上；剛打開視窗時直接就位。
        let enter = self.entered.map_or(1.0, |at| anim::progress(at, Duration::ZERO, anim::ENTER));
        if enter < 1.0 {
            window.request_animation_frame();
        } else {
            self.entered = None;
        }
        let enter = anim::ease_out(enter);
        // 捲動後頁首才有分隔線。
        let line = fade("page-line", self.scroll.offset().y < px(-1.), window, cx);
        let width = || div().w_full().max_w(px(CONTENT_W)).mx_auto().px(px(SPACE_5));
        let title = view.title.unwrap_or_else(|| {
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(FS_XL))
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(TEXT_STRONG)
                .child(self.page.label())
                .into_any_element()
        });
        let header = width()
            .flex()
            .items_center()
            .gap(px(SPACE_4))
            .h(px(PAGE_HEADER_H))
            .child(title)
            .children(view.action);

        div().relative().flex_1().min_w_0().h_full().overflow_hidden().child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(ENTER_OFFSET * (1.0 - enter)))
                .bottom(px(-ENTER_OFFSET * (1.0 - enter)))
                .opacity(enter)
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .border_b_1()
                        .border_color(Rgba { a: line, ..BORDER })
                        .child(header)
                        .children(view.fixed.map(|fixed| width().pb(px(SPACE_4)).child(fixed))),
                )
                .child(
                    // 捲動位置自己拿著（不用 overflow_y_scrollbar）：展開自訂快捷鍵時要能捲過去。
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id(("page", self.page as usize))
                                .size_full()
                                .track_scroll(&self.scroll)
                                .overflow_y_scroll()
                                .child(width().pb(px(SPACE_6)).child(view.body)),
                        )
                        .vertical_scrollbar(&self.scroll),
                ),
        )
    }
}

/// 一組設定：標題（[`group_title`]）與接在後面的列。`first`：頁面的第一組，上面不留白。
fn group(title: Div, first: bool) -> Div {
    div().flex().flex_col().when(!first, |d| d.pt(px(SPACE_6))).child(title)
}

/// 由別的選擇決定、不能在這裡改的設定：是什麼決定的（例如「Google 翻譯」）放在徽章裡，後面是實際的值或「不適用」。
pub(super) fn settled_value(by: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(SPACE_3))
        .child(badge(by, BadgeKind::Quiet))
        .child(div().whitespace_nowrap().text_size(px(FS_SM)).text_color(TEXT_DIM).child(value.into()))
}

/// 有地方要用模型，但還沒有金鑰。
fn missing_key(settings: &Settings) -> bool {
    settings.api_key.trim().is_empty() && needs_api_key(settings)
}

/// 背景不透明度：`min`～100%，每步 10%。字幕可以到 0%（全透明），回應視窗最低 20%。
pub(super) fn opacity_stepper(
    id: &'static str,
    state: &Entity<AppState>,
    value: f32,
    min: f32,
    field: fn(&mut Settings) -> &mut f32,
) -> Stepper {
    let value = if value.is_finite() { value } else { 1.0 };
    let pct = (value.clamp(min, 1.0) * 100.0).round() as i32;
    let min_pct = (min * 100.0).round() as i32;
    let state = state.clone();
    Stepper::new(id, format!("{pct}%"), pct > min_pct, pct < 100).on_step(move |dir, _, cx| {
        state.update(cx, |s, cx| {
            s.update_settings(cx, |st| {
                let v = field(st);
                let cur = if v.is_finite() { *v } else { 1.0 };
                *v = (((cur * 10.0).round() + dir as f32) / 10.0).clamp(min, 1.0);
            })
        });
    })
}

/// 平常沒有底色的元件滑過時的底色。
pub(super) fn hover_bg(hover: f32) -> Rgba {
    Rgba { a: hover.clamp(0.0, 1.0), ..CONTROL }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_language(window, cx);
        self.tick_menu();
        // 變了（含第一次 render）就通知視窗管理開關輸入法。焦點一換 GPUI 就重畫整個視窗，所以在這裡比對就夠。
        let typing = self.typing(window, cx);
        if self.text_focus != Some(typing) {
            self.text_focus = Some(typing);
            cx.emit(ViewEvent::TextInputFocused(typing));
        }

        let title = self.render_title(cx);
        let content = match &self.picker {
            Some((picker, _)) => div().flex_1().min_h_0().child(picker.clone()),
            None => {
                let nav = self.render_nav(window, cx);
                let page = self.render_page(window, cx);
                div().flex().flex_1().min_h_0().child(nav).child(page)
            }
        };
        sans(div())
            .id("settings-view")
            .key_context(CONTEXT_SETTINGS)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_close))
            .size_full()
            .flex()
            .flex_col()
            .bg(PANEL)
            .text_color(TEXT)
            .text_size(px(FS_MD))
            .child(title)
            .child(content)
    }
}
