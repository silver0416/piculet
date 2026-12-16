//! 視窗管理：建立、顯示、隱藏、定位設定視窗、回應視窗、置頂字幕、覆蓋原文與「快捷設定」小視窗。
//!
//! 視窗建立後就不關閉，只隱藏（GPUI 在最後一個視窗關閉時會結束程式；常駐 App 只能從系統匣結束）。
//!
//! 所有原生視窗操作（SetWindowPos、ShowWindow…）都經 [`native`] 排到 GPUI 前景執行器上，
//! 等目前的 App 更新結束才執行：這些呼叫會同步送 WM_SIZE／WM_MOVE／WM_DPICHANGED／WM_ACTIVATE
//! 給 GPUI 的視窗程序，若當下 App 還被借用，GPUI 的回呼會失敗，畫面尺寸與縮放就不同步
//! （GPUI 自己的 `Window::resize` 也是這樣排程的）。

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::*;
use gpui_component::Root;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use st_config::{DisplayMode, QuickSettingsPosition, SubtitleAnchor, SubtitlePosition, SubtitleSize};
use st_platform::{MonitorInfo, ScreenRect};

use crate::state::{AppEvent, AppState, Phase, QuickPage};
use crate::ui::{
    OVERLAY_BAR_HEIGHT, OVERLAY_BAR_PILL, OVERLAY_BAR_WIDTH, OverlayBar, OverlayBarEvent, OverlayView, QUICK_MAX_H,
    QUICK_W, QuickEvent, QuickSettingsView, ResponseView, SUBTITLE_INSET_BOTTOM, SUBTITLE_INSET_SIDE,
    SUBTITLE_INSET_TOP, SettingsView, SubtitleEvent, SubtitleView, ViewEvent,
};

/// 字幕面板（看得到的部分）離螢幕可用範圍邊緣的距離（邏輯像素）。
const SUBTITLE_MARGIN: f32 = 48.0;
/// 字幕還沒回報尺寸前用的預設尺寸。
const SUBTITLE_DEFAULT: (f32, f32) = (640.0, 132.0);
/// 跨 DPI 移動後，等 GPUI 處理完 WM_DPICHANGED 再套一次最終矩形。
const DPI_SETTLE: Duration = Duration::from_millis(40);
/// 拖動、調整字幕大小時輪詢游標的間隔（約 80fps）。
const DRAG_POLL: Duration = Duration::from_millis(12);
/// 游標移動超過這個距離（實體像素）才算拖動；單純點一下不改位置。
const DRAG_THRESHOLD: i32 = 4;
/// 覆蓋原文的工具列離擷取範圍（放在外側時）與螢幕邊緣（放在內側時）多遠（邏輯像素）。
const OVERLAY_BAR_GAP: f32 = 8.0;
/// 擷取與辨識多久還沒好，才先在螢幕角落顯示工具列。通常更快，等範圍確定再出現就不會換位置。
const OVERLAY_BAR_DELAY: Duration = Duration::from_millis(400);
/// 覆蓋原文的視窗先清空再隱藏，中間等幾格讓它畫完。
const OVERLAY_CLEAR: Duration = Duration::from_millis(50);
/// 「快捷設定」第一次打開時離可用範圍右、下緣的距離（邏輯像素）。
const QUICK_MARGIN: f32 = 16.0;
/// 「快捷設定」還沒量到內容高度前用的高。
const QUICK_DEFAULT_H: f32 = 320.0;

pub fn hwnd_of(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// 把自己的視窗排除在螢幕擷取之外。設環境變數 `PICULET_ALLOW_CAPTURE=1` 可關掉（截圖做文件或除錯用）。
fn exclude_from_capture(hwnd: isize) {
    if std::env::var_os("PICULET_ALLOW_CAPTURE").is_none() {
        st_platform::exclude_from_capture(hwnd);
    }
}

/// 每個視窗建立時都要做的原生設定（在 open_window 的回呼裡、視窗所屬執行緒呼叫）。
fn setup_native(hwnd: isize) {
    exclude_from_capture(hwnd);
    // 沒有文字輸入框拿到焦點時不接輸入法：GPUI 沒有輸入處理器時注音照樣組字、選字，打完的字被丟掉（使用者回報）。
    // 設定視窗的輸入框拿到焦點時由 ViewEvent::TextInputFocused 打開。
    st_platform::set_ime_enabled(hwnd, false);
    // 螢幕斷線時 GPUI 會把所有視窗叫出來，連已經關掉的字幕也會卡在畫面上（使用者回報）。
    st_platform::keep_hidden_on_display_change(hwnd);
}

/// 設定視窗與回應視窗內容送來的事件。
fn on_view_event(wm: &WeakEntity<WindowManager>, hwnd: isize, event: &ViewEvent, cx: &mut App) {
    if wm.upgrade().is_none() {
        return;
    }
    match *event {
        ViewEvent::CloseRequested => native(cx, move || st_platform::hide_window(hwnd)),
        // 換輸入法內容可能同步送 WM_IME_SETCONTEXT 給視窗，一樣排到這次更新結束後。
        ViewEvent::TextInputFocused(focused) => native(cx, move || st_platform::set_ime_enabled(hwnd, focused)),
    }
}

/// 回應視窗的原生標題。
fn response_title() -> String {
    st_i18n::tr!(
        zh_tw: "Piculet 回應",
        zh_cn: "Piculet 回复",
        ja: "Piculet 応答",
        en: "Piculet Response",
    )
    .to_string()
}

/// 在目前的 App 更新結束後才執行原生視窗操作（見模組說明）。同一個執行器依序執行，先排的先做。
fn native(cx: &App, f: impl FnOnce() + 'static) {
    cx.foreground_executor().spawn(async move { f() }).detach();
}

/// 移動並調整視窗，然後執行 `then`。跨 DPI 時 Windows 會依 WM_DPICHANGED 的建議矩形改尺寸，
/// 所以等一下再套一次最終矩形。
fn place(cx: &App, hwnd: isize, rect: ScreenRect, then: impl FnOnce() + 'static) {
    let executor = cx.background_executor().clone();
    cx.foreground_executor()
        .spawn(async move {
            st_platform::set_window_rect(hwnd, rect);
            executor.timer(DPI_SETTLE).await;
            st_platform::set_window_rect(hwnd, rect);
            then();
        })
        .detach();
}

/// 把內容區（不是外框）擺到 `client`，完全對齊後執行 `then`。外框多出的邊依螢幕的縮放不同，
/// 移到別的螢幕之後才量得到，所以擺完量一次、不對就再擺。`wanted` 變成 false（已經收起或換了位置）就不再動它。
fn place_client(
    cx: &App,
    hwnd: isize,
    client: ScreenRect,
    wanted: impl Fn() -> bool + 'static,
    then: impl FnOnce() + 'static,
) {
    let executor = cx.background_executor().clone();
    cx.foreground_executor()
        .spawn(async move {
            for _ in 0..4 {
                if !wanted() {
                    return;
                }
                st_platform::set_window_rect(hwnd, frame_insets(hwnd).outside(client));
                if st_platform::client_rect(hwnd) == Some(client) {
                    break;
                }
                executor.timer(DPI_SETTLE).await;
            }
            if wanted() {
                then();
            }
        })
        .detach();
}

/// 設成置頂並確認真的生效。
///
/// `SetWindowPos(HWND_TOPMOST)` 對「執行緒的第一個頂層視窗」會沒有作用，卻回報成功：系統在那個視窗底下掛了一個看不見的
/// IME 視窗，第一次只有 IME 視窗變成置頂。兩個一起取消置頂再設一次就正常。程式在背景啟動時，第一個視窗就是字幕或覆蓋層。
fn raise_topmost(hwnd: isize) {
    for attempt in 1..=3 {
        if st_platform::set_topmost(hwnd, true) {
            return;
        }
        log::warn!("視窗置頂沒有生效（第 {attempt} 次）");
        st_platform::set_topmost(hwnd, false);
    }
}

struct Managed<V: 'static> {
    handle: WindowHandle<V>,
    hwnd: isize,
}

/// 「覆蓋原文」的視窗。
#[derive(Default)]
struct OverlayWindows {
    /// 覆蓋層，範圍裡的每個螢幕一個。建立後留著重複使用。
    layers: Vec<Managed<OverlayView>>,
    bar: Option<Managed<OverlayBar>>,
    /// 正在顯示哪一次擷取；None＝沒有在顯示。
    session: Option<u64>,
    /// 視窗已經照這個範圍擺好。
    placed: Option<ScreenRect>,
    bar_visible: bool,
    /// 連續翻譯的即時蓋字：每一句換一筆，視窗留著；工具列只在這一句失敗時出現。
    live: bool,
    /// 每次重新擺放或收起就加一：還在擺的上一次看到不同就放棄，不會把已經收起的視窗又叫出來。
    epoch: Rc<Cell<u32>>,
    /// 即時蓋字的工具列每次出現或收起就加一，作用同 `epoch`（只管工具列，不影響覆蓋層的擺放）。
    bar_epoch: Rc<Cell<u32>>,
    /// 等一下要做的事：辨識太久時先顯示工具列，或清空後隱藏視窗。換了下一個動作就取消。
    pending: Option<Task<()>>,
}

impl OverlayWindows {
    /// 之前還沒擺完的都作廢；回傳「這次擺放還有效嗎」。
    fn renew(&self) -> impl Fn() -> bool + Clone + use<> {
        let epoch = self.epoch.clone();
        let current = epoch.get().wrapping_add(1);
        epoch.set(current);
        move || epoch.get() == current
    }

    /// 即時蓋字的工具列：之前還沒擺完的工具列作廢，覆蓋層照常；回傳「這次擺放還有效嗎」。
    fn renew_bar(&self) -> impl Fn() -> bool + Clone + use<> {
        let (epoch, bar_epoch) = (self.epoch.clone(), self.bar_epoch.clone());
        let (current, bar) = (epoch.get(), bar_epoch.get().wrapping_add(1));
        bar_epoch.set(bar);
        move || epoch.get() == current && bar_epoch.get() == bar
    }
}

pub struct WindowManager {
    state: Entity<AppState>,
    settings: Option<Managed<Root>>,
    response: Option<Managed<ResponseView>>,
    subtitle: Option<Managed<SubtitleView>>,
    subtitle_size: Size<Pixels>,
    subtitle_monitor: Option<MonitorInfo>,
    subtitle_visible: bool,
    hide_task: Option<Task<()>>,
    /// 正在拖動字幕或調整大小（輪詢游標的工作）。期間不依 DesiredSize／設定變更重新定位。
    subtitle_gesture: Option<Task<()>>,
    overlay: OverlayWindows,
    /// 設定視窗裡的 view（字幕的「設定」按鈕要切到字幕分類）。
    settings_view: Option<WeakEntity<SettingsView>>,
    /// 「快捷設定」小視窗：建立一次，之後只顯示、隱藏。
    quick: Option<Managed<QuickSettingsView>>,
    quick_visible: bool,
    /// 內容要的高（邏輯像素，[`QuickEvent::DesiredHeight`]）。
    quick_height: f32,
    /// 正在拖動「快捷設定」（輪詢游標的工作）。期間不依內容高度重新定位。
    quick_gesture: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl WindowManager {
    pub fn new(state: Entity<AppState>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let events = cx.subscribe(&state, |this: &mut Self, _, event: &AppEvent, cx| {
                this.on_app_event(event, cx)
            });
            let changes = cx.observe(&state, |this: &mut Self, _, cx| this.sync_overlay(cx));
            Self {
                state,
                settings: None,
                response: None,
                subtitle: None,
                subtitle_size: size(px(SUBTITLE_DEFAULT.0), px(SUBTITLE_DEFAULT.1)),
                subtitle_monitor: None,
                subtitle_visible: false,
                hide_task: None,
                subtitle_gesture: None,
                overlay: OverlayWindows::default(),
                settings_view: None,
                quick: None,
                quick_visible: false,
                quick_height: QUICK_DEFAULT_H,
                quick_gesture: None,
                _subscriptions: [events, changes],
            }
        })
    }

    fn on_app_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::SessionStarted { id, display_mode } => match display_mode {
                // 連續翻譯送出的一句：即時蓋字。
                DisplayMode::Overlay if self.is_continuous(*id, cx) => {
                    self.hide_subtitle(cx);
                    self.start_live_overlay(*id, cx);
                }
                DisplayMode::Overlay => {
                    self.hide_subtitle(cx);
                    self.start_overlay(*id, cx);
                }
                DisplayMode::Window => {
                    self.hide_overlay(cx);
                    self.hide_subtitle(cx);
                    // 連續翻譯的每一句都會到這裡：視窗已經開著就不要搶走遊戲的焦點。
                    if self.state.read(cx).watching().is_some() {
                        self.show_response_quietly(cx);
                    } else {
                        self.show_response(cx);
                    }
                }
                DisplayMode::Subtitle => {
                    self.hide_overlay(cx);
                    self.hide_task = None;
                    self.show_subtitle(cx);
                }
            },
            AppEvent::SessionFinished { id } => {
                self.finish_overlay(*id, cx);
                self.schedule_auto_hide(*id, cx);
            }
            // 底下的畫面變了，或從別處關掉：只收視窗。
            AppEvent::OverlayClosed { id } => {
                if self.overlay.session == Some(*id) {
                    self.hide_overlay(cx);
                }
            }
            AppEvent::WatchChanged => self.on_watch_changed(cx),
            AppEvent::OpenSettings => self.show_settings(cx),
            AppEvent::OpenQuickSettings { page } => self.show_quick_settings(*page, cx),
            AppEvent::OpenUpdate => self.show_update(cx),
            AppEvent::SettingsChanged => {
                // 調整大小時每一格都會寫設定，位置由調整大小的迴圈自己設。
                if self.subtitle_visible && self.subtitle_gesture.is_none() {
                    self.position_subtitle(cx, || {});
                }
            }
            // 錄製與框選開始或結束：Esc 要不要攔下來跟著變。
            AppEvent::HotkeyRecording { .. } | AppEvent::RegionSelecting { .. } => self.refresh_escape(cx),
            AppEvent::LanguageChanged => {
                // 內容由各 view 重畫時換語言；這裡只換原生標題（工作列、Alt+Tab 看得到）。
                if let Some(w) = self.response.as_ref() {
                    let handle = w.handle;
                    cx.spawn(async move |_, cx: &mut AsyncApp| {
                        handle.update(cx, |_, window, _| window.set_window_title(&response_title())).ok();
                    })
                    .detach();
                }
            }
        }
    }

    /// 字幕或覆蓋原文顯示中：全域 Esc 用來關閉。錄製快捷鍵與框選期間 Esc 要留給那邊取消，全域的會把按鍵攔走。
    fn refresh_escape(&self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let wanted = (self.subtitle_visible || self.overlay.session.is_some())
            && !state.recording_hotkey
            && !state.selecting_region;
        if let Some(sys) = state.system() {
            sys.set_escape_hotkey(wanted);
        }
    }

    // ───────────────────────── 設定視窗 ─────────────────────────

    pub fn show_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(w) = self.settings.as_ref() {
            let hwnd = w.hwnd;
            native(cx, move || st_platform::show_and_focus(hwnd));
            return;
        }
        let state = self.state.clone();
        let this = cx.weak_entity();
        let mut hwnd = 0isize;
        let mut settings_view = None;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(880.), px(600.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Piculet".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_min_size: Some(size(px(720.), px(520.))),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_resizable: true,
            app_id: Some("Piculet".into()),
            ..Default::default()
        };
        let handle = cx.open_window(options, |window, cx| {
            hwnd = hwnd_of(window).unwrap_or(0);
            let own = hwnd;
            // 設定視窗也不進截圖：按「立即擷取」時截到的是它後面的畫面，分享螢幕時也不會露出金鑰。
            setup_native(own);
            window.on_window_should_close(cx, move |_, cx| {
                native(cx, move || st_platform::hide_window(own));
                false
            });
            let view = cx.new(|cx| SettingsView::new(state, window, cx));
            settings_view = Some(view.downgrade());
            cx.subscribe(&view, move |_, event: &ViewEvent, cx| on_view_event(&this, own, event, cx))
                .detach();
            cx.new(|cx| Root::new(view, window, cx))
        });
        match handle {
            Ok(handle) => {
                self.settings = Some(Managed { handle, hwnd });
                self.settings_view = settings_view;
            }
            Err(e) => eprintln!("Piculet: 無法開啟設定視窗：{e}"),
        }
    }

    /// 打開設定視窗並切到「版本與更新」。
    pub fn show_update(&mut self, cx: &mut Context<Self>) {
        self.show_settings(cx);
        if let Some(view) = self.settings_view.as_ref() {
            view.update(cx, |v, cx| v.show_update_section(cx)).ok();
        }
    }

    // ───────────────────────── 回應視窗 ─────────────────────────

    pub fn show_response(&mut self, cx: &mut Context<Self>) {
        self.open_response(true, cx);
    }

    /// 顯示回應視窗但不給它焦點（連續翻譯：焦點留在遊戲）。
    fn show_response_quietly(&mut self, cx: &mut Context<Self>) {
        self.open_response(false, cx);
    }

    fn open_response(&mut self, focus: bool, cx: &mut Context<Self>) {
        if let Some(w) = self.response.as_ref() {
            let hwnd = w.hwnd;
            native(cx, move || {
                if focus {
                    st_platform::show_and_focus(hwnd)
                } else {
                    st_platform::show_no_activate(hwnd)
                }
            });
            return;
        }
        let state = self.state.clone();
        let this = cx.weak_entity();
        let mut hwnd = 0isize;
        let logical = size(px(520.), px(440.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, logical, cx))),
            titlebar: Some(TitlebarOptions {
                title: Some(response_title().into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_min_size: Some(size(px(380.), px(280.))),
            focus,
            show: true,
            kind: WindowKind::Normal,
            is_resizable: true,
            app_id: Some("Piculet".into()),
            // 背景不透明度可調：視窗本身透明，由 ResponseView 畫帶不透明度的底色。
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let handle = cx.open_window(options, |window, cx| {
            hwnd = hwnd_of(window).unwrap_or(0);
            let own = hwnd;
            setup_native(own);
            window.on_window_should_close(cx, move |_, cx| {
                native(cx, move || st_platform::hide_window(own));
                false
            });
            let view = cx.new(|cx| ResponseView::new(state, window, cx));
            cx.subscribe(&view, move |_, event: &ViewEvent, cx| on_view_event(&this, own, event, cx))
                .detach();
            // 不用 Root 包：Root 一定畫不透明的 theme.background，會蓋掉可調的背景不透明度。
            view
        });
        match handle {
            Ok(handle) => {
                // 第一次開在這次擷取的螢幕正中央；之後保留使用者拖到的位置。
                if let Some(m) = self.session_monitor(cx) {
                    place(cx, hwnd, centered_rect(&m, logical), move || {
                        st_platform::show_and_focus(hwnd)
                    });
                }
                self.response = Some(Managed { handle, hwnd });
            }
            Err(e) => eprintln!("Piculet: 無法開啟回應視窗：{e}"),
        }
    }

    // ───────────────────────── 置頂字幕 ─────────────────────────

    fn ensure_subtitle(&mut self, cx: &mut Context<Self>) -> Option<isize> {
        if let Some(w) = self.subtitle.as_ref() {
            return Some(w.hwnd);
        }
        let state = self.state.clone();
        let this = cx.weak_entity();
        let mut hwnd = 0isize;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: self.subtitle_size,
            })),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("Piculet".into()),
            ..Default::default()
        };
        let handle = cx.open_window(options, |window, cx| {
            hwnd = hwnd_of(window).unwrap_or(0);
            let own = hwnd;
            setup_native(own);
            native(cx, move || {
                // 點字幕上的複製、關閉按鈕時不要搶走使用者原本視窗的焦點。
                st_platform::set_no_activate(own, true);
                // Win11 會在透明 PopUp 外圍畫 1px 框與圓角。
                st_platform::set_borderless_popup(own);
            });
            // 原生關閉（Alt+F4、WM_CLOSE）和畫面上的關閉走同一條路：停止回應、釋放 Esc。
            let on_close = this.clone();
            window.on_window_should_close(cx, move |_, cx| {
                on_close.update(cx, |wm, cx| wm.dismiss_subtitle(cx)).ok();
                false
            });
            let view = cx.new(|cx| SubtitleView::new(state, window, cx));
            cx.subscribe(&view, move |_, event: &SubtitleEvent, cx| {
                let event = event.clone();
                this.update(cx, |wm, cx| match event {
                    SubtitleEvent::DesiredSize(s) => {
                        if s != wm.subtitle_size {
                            wm.subtitle_size = s;
                            // 拖動、調整大小中不要搶位置；放開時會重新定位。
                            if wm.subtitle_visible && wm.subtitle_gesture.is_none() {
                                wm.position_subtitle(cx, || {});
                            }
                        }
                    }
                    SubtitleEvent::CloseRequested => wm.dismiss_subtitle(cx),
                    SubtitleEvent::DragStarted => wm.begin_subtitle_drag(cx),
                    SubtitleEvent::ResizeStarted(edge, min) => wm.begin_subtitle_resize(edge, min, cx),
                    SubtitleEvent::OpenSettings => wm.open_subtitle_settings(cx),
                    SubtitleEvent::HitRegion(rects, scale) => {
                        wm.set_subtitle_region(rects, scale, cx)
                    }
                    SubtitleEvent::OpenInWindow => {
                        // 不停止回應：同一筆改到回應視窗繼續顯示。
                        wm.hide_subtitle(cx);
                        wm.show_response(cx);
                    }
                })
                .ok();
            })
            .detach();
            view
        });
        match handle {
            Ok(handle) => {
                self.subtitle = Some(Managed { handle, hwnd });
                Some(hwnd)
            }
            Err(e) => {
                eprintln!("Piculet: 無法開啟字幕視窗：{e}");
                None
            }
        }
    }

    fn show_subtitle(&mut self, cx: &mut Context<Self>) {
        let Some(hwnd) = self.ensure_subtitle(cx) else { return };
        self.subtitle_monitor = self.session_monitor(cx);
        self.position_subtitle(cx, move || {
            raise_topmost(hwnd);
            st_platform::show_no_activate(hwnd);
        });
        if !self.subtitle_visible {
            self.subtitle_visible = true;
            self.refresh_escape(cx);
        }
    }

    /// 連續翻譯開始或停止。用字幕顯示時，開始就先把字幕叫出來（第一句還沒出現也看得到正在監看），
    /// 停止後照一般的規則收起來。
    fn on_watch_changed(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let watching = state.watching().map(|w| w.display_mode);
        let started = watching.is_some();
        // 畫面上那一筆是不是連續翻譯送出的，還在不在跑。
        let line = state.current.as_ref().filter(|s| s.continuous).map(|s| (s.id, s.phase.is_busy()));
        // 開始監看時收起單次擷取的覆蓋；停止時收起即時蓋字（底下的原文不會再有人更新它）。
        // 暫停、恢復與換記憶專案也會走到這裡：監看中的即時蓋字不能收。
        if started != self.overlay.live {
            self.hide_overlay(cx);
        }
        match (watching, line) {
            (Some(DisplayMode::Subtitle), _) => {
                self.hide_task = None;
                self.show_subtitle(cx);
            }
            // 用回應視窗顯示：開始時就叫出來，但不搶走遊戲的焦點。
            (Some(DisplayMode::Window), _) => self.show_response_quietly(cx),
            // 覆蓋原文：第一句出現時才蓋上去。
            (Some(DisplayMode::Overlay), _) => {}
            // 停止了：最後一句還在翻就等它結束（結束時會排自動隱藏）。
            (None, Some((_, true))) => {}
            (None, Some((id, false))) => self.schedule_auto_hide(id, cx),
            // 一句都還沒出現就停止：字幕上只有等待畫面（或更早的舊回應），直接收起來。
            (None, None) => {
                let busy = self.state.read(cx).current.as_ref().is_some_and(|s| s.phase.is_busy());
                if !busy {
                    self.hide_subtitle(cx);
                }
            }
        }
    }

    /// 這次擷取的螢幕（觸發時決定）；沒有就用游標所在的螢幕。
    fn session_monitor(&self, cx: &App) -> Option<MonitorInfo> {
        let state = self.state.read(cx);
        state
            .current
            .as_ref()
            .and_then(|s| s.monitor)
            // 連續翻譯剛開始、還沒有第一句：字幕放在監看範圍所在的螢幕。
            .or_else(|| state.watching().and_then(|w| w.monitor))
            .or_else(st_platform::cursor_monitor)
    }

    fn position_subtitle(&mut self, cx: &mut Context<Self>, then: impl FnOnce() + 'static) {
        let Some(w) = self.subtitle.as_ref() else { return };
        let Some(monitor) = self.subtitle_monitor.or_else(st_platform::cursor_monitor) else { return };
        let subtitle = &self.state.read(cx).settings.subtitle;
        let (position, anchor) = (subtitle.position, subtitle.custom_anchor);
        let custom_size = subtitle.panel_size.is_some();
        let scale = monitor.scale_factor.max(0.5);
        let px_of = |logical: f32| (logical * scale).round() as i32;
        let work = monitor.work_area;
        // 視窗含透明的陰影外距；位置以看得到的面板為準：面板夾在可用範圍內，外距可以伸出去
        // （之前夾整個視窗，面板離下緣至少一個下外距，拖到下方放開就彈回去）。
        // 使用者自己調的大小可以用滿整個可用範圍（面板貼齊、外距伸出去）；自動大小最高三分之二。
        let (max_w, max_h) = if custom_size {
            (
                work.width as i32 + px_of(SUBTITLE_INSET_SIDE) * 2,
                work.height as i32 + px_of(SUBTITLE_INSET_TOP) + px_of(SUBTITLE_INSET_BOTTOM),
            )
        } else {
            ((work.width as i32).max(200), (work.height as i32 * 2 / 3).max(120))
        };
        let width = px_of(f32::from(self.subtitle_size.width)).clamp(120, max_w);
        let height = px_of(f32::from(self.subtitle_size.height)).clamp(48, max_h);
        let (x, y) = match anchor {
            // 使用者拖過：面板中心與錨定邊照存下來的比例放，往另一邊長；視窗不超出可用範圍。
            Some(a) => {
                let center = work.x + (a.x * work.width as f32).round() as i32;
                let edge = work.y + (a.y * work.height as f32).round() as i32;
                let y = match a.edge {
                    SubtitlePosition::Bottom => edge + px_of(SUBTITLE_INSET_BOTTOM) - height,
                    SubtitlePosition::Top => edge - px_of(SUBTITLE_INSET_TOP),
                };
                clamp_panel(work, (center - width / 2, y), (width, height), px_of)
            }
            None => {
                let x = work.x + (work.width as i32 - width) / 2;
                // 面板離可用範圍上／下緣 SUBTITLE_MARGIN。
                let y = match position {
                    SubtitlePosition::Bottom => {
                        work.y + work.height as i32 - px_of(SUBTITLE_MARGIN) - height
                            + px_of(SUBTITLE_INSET_BOTTOM)
                    }
                    SubtitlePosition::Top => {
                        work.y + px_of(SUBTITLE_MARGIN) - px_of(SUBTITLE_INSET_TOP)
                    }
                };
                clamp_panel(work, (x, y), (width, height), px_of)
            }
        };
        // 上面算的是內容區（= DesiredSize）；GPUI 的外框多一圈看不見的縮放邊框，要加回去。
        let client = ScreenRect { x, y, width: width as u32, height: height as u32 };
        place(cx, w.hwnd, frame_insets(w.hwnd).outside(client), then);
    }

    /// 只讓看得到的元素（面板、工具列、badge）收點擊：設成視窗區域，區域外的透明外距不畫、
    /// 點擊直接落到底下的視窗。`rects` 是視窗內的邏輯像素，`scale` 是視窗目前的縮放。
    fn set_subtitle_region(&mut self, rects: Vec<Bounds<Pixels>>, scale: f32, cx: &mut Context<Self>) {
        if let Some(hwnd) = self.subtitle.as_ref().map(|w| w.hwnd) {
            set_hit_region(hwnd, &rects, scale, cx);
        }
    }

    /// 開始拖動字幕：不用系統的移動迴圈（會啟用視窗、搶走使用者的焦點），
    /// 而是在左鍵按住期間輪詢游標、以不啟用的方式移動視窗；放開時記住位置。
    fn begin_subtitle_drag(&mut self, cx: &mut Context<Self>) {
        let Some(hwnd) = self.subtitle.as_ref().map(|w| w.hwnd) else { return };
        let (Some(start), Some(origin)) =
            (st_platform::cursor_position(), st_platform::window_rect(hwnd))
        else {
            return;
        };
        // 拖動中不自動隱藏；放開後再重新計時。
        self.hide_task = None;
        let executor = cx.background_executor().clone();
        self.subtitle_gesture = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut moved = false;
            loop {
                executor.timer(DRAG_POLL).await;
                let pressed = button_held(hwnd);
                if let Some((x, y)) = st_platform::cursor_position() {
                    let (dx, dy) = (x - start.0, y - start.1);
                    moved |= dx.abs() > DRAG_THRESHOLD || dy.abs() > DRAG_THRESHOLD;
                    if moved {
                        st_platform::move_window(hwnd, origin.x + dx, origin.y + dy);
                    }
                }
                if !pressed {
                    break;
                }
            }
            this.update(cx, |wm, cx| wm.end_subtitle_gesture(moved, cx)).ok();
        }));
    }

    /// 開始拖面板邊緣調整大小：被拖的邊跟著游標、對邊固定。每一格同時寫設定（view 依 `panel_size` 畫面板）
    /// 與設視窗矩形，兩者在下一格一起生效。放開時和拖動一樣記住位置。
    fn begin_subtitle_resize(&mut self, edge: ResizeEdge, min: Size<Pixels>, cx: &mut Context<Self>) {
        let Some(hwnd) = self.subtitle.as_ref().map(|w| w.hwnd) else { return };
        let (Some(start), Some(client)) = (st_platform::cursor_position(), st_platform::client_rect(hwnd))
        else {
            return;
        };
        let Some(monitor) = st_platform::monitor_from_rect(client).or(self.subtitle_monitor) else {
            return;
        };
        self.hide_task = None;
        let scale = monitor.scale_factor.max(0.5);
        let insets = PanelInsets::at(scale);
        let panel0 = insets.panel_of(client);
        let min_phys = (
            (f32::from(min.width).max(st_config::MIN_SUBTITLE_PANEL_WIDTH) * scale).ceil() as i32,
            (f32::from(min.height).max(st_config::MIN_SUBTITLE_PANEL_HEIGHT) * scale).ceil() as i32,
        );
        let work = monitor.work_area;
        let executor = cx.background_executor().clone();
        self.subtitle_gesture = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut moved = false;
            let mut last = panel0;
            loop {
                executor.timer(DRAG_POLL).await;
                let pressed = button_held(hwnd);
                if let Some((x, y)) = st_platform::cursor_position() {
                    let (dx, dy) = (x - start.0, y - start.1);
                    moved |= dx.abs() > DRAG_THRESHOLD || dy.abs() > DRAG_THRESHOLD;
                    if moved {
                        let (panel, logical) = resize_panel(panel0, edge, (dx, dy), min_phys, work, scale);
                        if panel != last {
                            last = panel;
                            let alive = this
                                .update(cx, |wm, cx| {
                                    wm.state.update(cx, |s, cx| {
                                        s.update_settings(cx, |st| st.subtitle.panel_size = Some(logical))
                                    })
                                })
                                .is_ok();
                            if !alive {
                                return;
                            }
                            // 上面的設定變更要等這一輪結束才重繪；視窗矩形在同一輪設好，下一格兩者一起生效。
                            let client = insets.client_of(panel);
                            st_platform::set_window_rect(hwnd, frame_insets(hwnd).outside(client));
                        }
                    }
                }
                if !pressed {
                    break;
                }
            }
            this.update(cx, |wm, cx| wm.end_subtitle_gesture(moved, cx)).ok();
        }));
    }

    /// 字幕工具列的「設定」：開設定視窗並切到字幕分類。字幕留著（改設定時看得到效果），也不再自動隱藏。
    fn open_subtitle_settings(&mut self, cx: &mut Context<Self>) {
        self.hide_task = None;
        self.show_settings(cx);
        if let Some(view) = self.settings_view.as_ref().and_then(|v| v.upgrade()) {
            view.update(cx, |v, cx| v.show_subtitle_section(cx));
        }
    }

    fn end_subtitle_gesture(&mut self, moved: bool, cx: &mut Context<Self>) {
        self.subtitle_gesture = None;
        let Some(hwnd) = self.subtitle.as_ref().map(|w| w.hwnd) else { return };
        if moved
            && let Some(rect) = st_platform::client_rect(hwnd)
            && let Some(monitor) = st_platform::monitor_from_rect(rect)
        {
            // 這一筆之後留在使用者拖到的螢幕；新的擷取用觸發時的螢幕、同樣的相對位置。
            self.subtitle_monitor = Some(monitor);
            let anchor = anchor_from_rect(rect, &monitor);
            // 寫進設定會觸發 SettingsChanged → 重新定位（夾回可用範圍、依新螢幕的縮放調整大小）。
            self.state.update(cx, |s, cx| {
                s.update_settings(cx, |st| st.subtitle.custom_anchor = Some(anchor))
            });
        } else if self.subtitle_visible {
            self.position_subtitle(cx, || {});
        }
        // 回應已經結束的話，重新開始自動隱藏的計時。
        let finished = self
            .state
            .read(cx)
            .current
            .as_ref()
            .filter(|s| !s.phase.is_busy())
            .map(|s| s.id);
        if let Some(id) = finished {
            self.schedule_auto_hide(id, cx);
        }
    }

    // ───────────────────────── 快捷設定 ─────────────────────────

    /// 「快捷設定」的快捷鍵：開著就收起來，收著就打開。
    pub fn toggle_quick_settings(&mut self, cx: &mut Context<Self>) {
        if self.quick_visible {
            self.hide_quick_settings(cx);
        } else {
            self.show_quick_settings(None, cx);
        }
    }

    /// 打開「快捷設定」並切到 `page`（None＝維持原本的分類）。不搶焦點：遊戲或原本的視窗仍在前景。
    pub fn show_quick_settings(&mut self, page: Option<QuickPage>, cx: &mut Context<Self>) {
        let Some(hwnd) = self.ensure_quick(cx) else { return };
        if let Some(w) = self.quick.as_ref() {
            w.handle.update(cx, |view, _, cx| view.show(page, cx)).ok();
        }
        self.quick_visible = true;
        self.position_quick(cx, move || {
            raise_topmost(hwnd);
            st_platform::show_no_activate(hwnd);
        });
    }

    /// 「快捷設定」正在顯示。
    #[allow(dead_code)] // 預覽用（`examples/ui_preview.rs`）。
    pub fn quick_settings_visible(&self) -> bool {
        self.quick_visible
    }

    pub fn hide_quick_settings(&mut self, cx: &mut Context<Self>) {
        self.quick_visible = false;
        self.quick_gesture = None;
        if let Some(hwnd) = self.quick.as_ref().map(|w| w.hwnd) {
            native(cx, move || st_platform::hide_window(hwnd));
        }
    }

    fn ensure_quick(&mut self, cx: &mut Context<Self>) -> Option<isize> {
        if let Some(w) = self.quick.as_ref() {
            return Some(w.hwnd);
        }
        let state = self.state.clone();
        let this = cx.weak_entity();
        let managed = open_popup(size(px(QUICK_W), px(self.quick_height)), cx, move |_, window, cx| {
            let view = cx.new(|cx| QuickSettingsView::new(state, window, cx));
            cx.subscribe(&view, move |_, event: &QuickEvent, cx| {
                let event = event.clone();
                this.update(cx, |wm, cx| match event {
                    QuickEvent::Close => wm.hide_quick_settings(cx),
                    QuickEvent::DragStarted => wm.begin_quick_drag(cx),
                    QuickEvent::DesiredHeight(h) => {
                        if h != wm.quick_height {
                            wm.quick_height = h;
                            if wm.quick_visible && wm.quick_gesture.is_none() {
                                wm.position_quick(cx, || {});
                            }
                        }
                    }
                })
                .ok();
            })
            .detach();
            view
        })?;
        let hwnd = managed.hwnd;
        self.quick = Some(managed);
        Some(hwnd)
    }

    /// 擺到存下來的位置（沒有就是滑鼠所在螢幕可用範圍的右下角），夾回可用範圍內。
    fn position_quick(&mut self, cx: &mut Context<Self>, then: impl FnOnce() + 'static) {
        let Some(hwnd) = self.quick.as_ref().map(|w| w.hwnd) else { return };
        let saved = self.state.read(cx).settings.quick_settings_position;
        let monitor = match saved {
            Some(p) => st_platform::monitor_from_rect(ScreenRect { x: p.x, y: p.y - i32::from(p.bottom), width: 1, height: 1 }),
            None => st_platform::cursor_monitor(),
        };
        // 取不到游標位置（例如安全桌面）時用主螢幕：一定要顯示得出來。
        let primary = || st_platform::monitor_from_rect(ScreenRect { x: 0, y: 0, width: 1, height: 1 });
        let Some(monitor) = monitor.or_else(st_platform::cursor_monitor).or_else(primary) else { return };
        let client = quick_rect(saved, monitor.work_area, monitor.scale_factor.max(0.5), self.quick_height);
        place(cx, hwnd, frame_insets(hwnd).outside(client), then);
    }

    /// 按住頂列拖動：和字幕一樣輪詢游標移動視窗，放開時記住位置。
    fn begin_quick_drag(&mut self, cx: &mut Context<Self>) {
        let Some(hwnd) = self.quick.as_ref().map(|w| w.hwnd) else { return };
        let (Some(start), Some(origin)) = (st_platform::cursor_position(), st_platform::window_rect(hwnd)) else {
            return;
        };
        let executor = cx.background_executor().clone();
        self.quick_gesture = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut moved = false;
            loop {
                executor.timer(DRAG_POLL).await;
                let pressed = button_held(hwnd);
                if let Some((x, y)) = st_platform::cursor_position() {
                    let (dx, dy) = (x - start.0, y - start.1);
                    moved |= dx.abs() > DRAG_THRESHOLD || dy.abs() > DRAG_THRESHOLD;
                    if moved {
                        st_platform::move_window(hwnd, origin.x + dx, origin.y + dy);
                    }
                }
                if !pressed {
                    break;
                }
            }
            this.update(cx, |wm, cx| wm.end_quick_drag(moved, cx)).ok();
        }));
    }

    fn end_quick_drag(&mut self, moved: bool, cx: &mut Context<Self>) {
        self.quick_gesture = None;
        let Some(hwnd) = self.quick.as_ref().map(|w| w.hwnd) else { return };
        if moved
            && let Some(rect) = st_platform::client_rect(hwnd)
            && let Some(monitor) = st_platform::monitor_from_rect(rect)
        {
            let position = quick_position(rect, monitor.work_area);
            self.state.update(cx, |s, cx| s.update_settings(cx, |st| st.quick_settings_position = Some(position)));
        }
        // 拖到螢幕外或換了縮放不同的螢幕：照存下來的位置重新擺（夾回可用範圍、換成那個螢幕的大小）。
        if self.quick_visible {
            self.position_quick(cx, || {});
        }
    }

    pub fn hide_subtitle(&mut self, cx: &mut Context<Self>) {
        self.hide_task = None;
        self.subtitle_gesture = None;
        // 就算記錄上已經隱藏也照樣隱藏原生視窗：視窗可能被系統或 GPUI 叫出來過，
        // 這時畫面上的「關閉」至少要關得掉。
        if let Some(w) = self.subtitle.as_ref() {
            let hwnd = w.hwnd;
            native(cx, move || st_platform::hide_window(hwnd));
        }
        if std::mem::replace(&mut self.subtitle_visible, false) {
            self.refresh_escape(cx);
        }
    }

    /// Esc、字幕上的關閉或原生關閉：還在回應就停止，然後隱藏。覆蓋原文顯示中時字幕一定是隱藏的，Esc 關的是它。
    pub fn dismiss_subtitle(&mut self, cx: &mut Context<Self>) {
        if self.overlay.session.is_some() {
            return self.dismiss_overlay(cx);
        }
        let busy_here = self
            .state
            .read(cx)
            .current
            .as_ref()
            .is_some_and(|s| s.phase.is_busy() && s.display_mode == DisplayMode::Subtitle);
        if busy_here {
            self.state.update(cx, |s, cx| s.cancel(cx));
        }
        // 字幕關掉後連續翻譯就沒有地方顯示：一起停止。
        let watching_here =
            self.state.read(cx).watching().is_some_and(|w| w.display_mode == DisplayMode::Subtitle);
        if watching_here {
            self.state.update(cx, |s, cx| s.stop_watch(cx));
        }
        self.hide_subtitle(cx);
    }

    fn schedule_auto_hide(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.subtitle_visible {
            return;
        }
        let state = self.state.read(cx);
        let is_subtitle = state
            .current
            .as_ref()
            .is_some_and(|s| s.id == id && s.display_mode == DisplayMode::Subtitle);
        let secs = state.settings.subtitle.auto_hide_secs;
        // 連續翻譯期間字幕一直留著，等下一句。
        let watching_here = state.watching().is_some_and(|w| w.display_mode == DisplayMode::Subtitle);
        if !is_subtitle || secs == 0 || watching_here {
            return;
        }
        let window = self.subtitle.as_ref().map(|w| w.handle);
        self.hide_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut wait = Duration::from_secs(secs as u64);
            loop {
                cx.background_executor().timer(wait).await;
                // 滑鼠停在字幕上時延後隱藏，讓使用者讀完或按複製。
                let hovered = window
                    .and_then(|w| w.update(cx, |_, window, _| window.is_window_hovered()).ok())
                    .unwrap_or(false);
                if hovered {
                    wait = Duration::from_millis(1500);
                    continue;
                }
                this.update(cx, |wm, cx| {
                    let still_current = wm.state.read(cx).current.as_ref().is_some_and(|s| s.id == id);
                    if still_current {
                        wm.hide_task = None;
                        wm.hide_subtitle(cx);
                    }
                })
                .ok();
                break;
            }
        }));
    }

    // ───────────────────────── 覆蓋原文 ─────────────────────────

    /// 新的一次擷取要用覆蓋原文顯示。範圍與原文的位置要等辨識完才知道（[`Self::sync_overlay`]）；
    /// 辨識太久時先在螢幕角落顯示工具列。
    fn start_overlay(&mut self, id: u64, cx: &mut Context<Self>) {
        self.clear_layers(cx);
        self.overlay.session = Some(id);
        self.overlay.placed = None;
        self.refresh_escape(cx);
        // 重試時工具列還在：留在原地，直接換成新的狀態。
        self.overlay.pending = (!self.overlay.bar_visible).then(|| {
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(OVERLAY_BAR_DELAY).await;
                this.update(cx, |wm, cx| {
                    let waiting = wm.overlay.session == Some(id) && wm.overlay.placed.is_none();
                    if waiting && let Some(m) = wm.session_monitor(cx) {
                        let wanted = wm.overlay.renew();
                        wm.show_overlay_bar(bar_corner(m.work_area, m.scale_factor), wanted, cx);
                    }
                })
                .ok();
            })
        });
        self.sync_overlay(cx);
    }

    /// 這一筆是連續翻譯自動送出的。
    fn is_continuous(&self, id: u64, cx: &App) -> bool {
        self.state.read(cx).current.as_ref().is_some_and(|s| s.id == id && s.continuous)
    }

    /// 連續翻譯的一句要用覆蓋原文顯示。視窗沿用上一句的，蓋什麼由覆蓋層自己跟
    /// （[`AppState::shown_overlay`]）：換了一句先什麼都不蓋，補完的新譯文回來前蓋著上一版。
    fn start_live_overlay(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.overlay.live {
            // 單次擷取的覆蓋還在：連工具列一起收掉。
            self.hide_overlay(cx);
            self.overlay.live = true;
        }
        self.overlay.session = Some(id);
        self.refresh_escape(cx);
        self.sync_overlay(cx);
    }

    /// 狀態變了：辨識完就把視窗擺好。內容（譯文、看原文、進度）由各 view 自己跟。
    fn sync_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.overlay.session else { return };
        let current = self.state.read(cx).current.as_ref();
        let Some(session) = current.filter(|s| s.id == id) else {
            // 即時蓋字換成下一句了：等它的 SessionStarted 接手，視窗不收（收了再擺會閃一下）。
            let next_line = self.overlay.live
                && current.is_some_and(|s| s.continuous && s.display_mode == DisplayMode::Overlay);
            // 換成歷史裡的另一筆了：畫面上的譯文不再是目前這筆。
            if !next_line {
                self.hide_overlay(cx);
            }
            return;
        };
        let Some(overlay) = session.overlay.as_ref().filter(|o| !o.blocks.is_empty()) else { return };
        let rect = overlay.rect;
        // 即時蓋字的工具列：這一句失敗才出現，之後有一句成功就收起來；還在翻的維持原樣。
        let live_bar = match &session.phase {
            _ if !self.overlay.live => None,
            Phase::Failed(_) => Some(true),
            Phase::Done => Some(false),
            _ => None,
        };
        if self.overlay.placed == Some(rect) {
            match live_bar {
                Some(true) if !self.overlay.bar_visible => self.show_live_bar(cx),
                Some(false) if self.overlay.bar_visible => self.hide_live_bar(cx),
                _ => {}
            }
            return;
        }
        let blocks: Vec<ScreenRect> = overlay
            .blocks
            .iter()
            .map(|b| ScreenRect {
                x: rect.x + b.x as i32,
                y: rect.y + b.y as i32,
                width: b.width.ceil() as u32,
                height: b.height.ceil() as u32,
            })
            .collect();
        self.overlay.placed = Some(rect);
        self.overlay.pending = None;
        let wanted = self.overlay.renew();
        let areas = areas_by_monitor(rect, st_platform::monitor_from_rect);
        let text_scale = areas.iter().map(|(_, m)| m.scale_factor).fold(1.0, f32::max);
        let count = areas.len();
        for (index, (area, _)) in areas.iter().copied().enumerate() {
            let Some((handle, hwnd)) = self.ensure_layer(index, cx) else { return };
            handle.update(cx, |view, _, cx| view.show(area, text_scale, cx)).ok();
            place_client(cx, hwnd, area, wanted.clone(), move || {
                raise_topmost(hwnd);
                st_platform::show_no_activate(hwnd);
            });
        }
        for layer in &self.overlay.layers[count.min(self.overlay.layers.len())..] {
            let hwnd = layer.hwnd;
            native(cx, move || st_platform::hide_window(hwnd));
        }
        // 工具列跟著範圍的右下角；要排在覆蓋層後面擺，才會疊在它上面。
        if self.overlay.live {
            // 不要工具列時也明確收起來：上面取消了 `pending`，收起覆蓋層時排好的「隱藏視窗」不會再執行。
            match live_bar {
                Some(true) => self.show_live_bar(cx),
                _ => self.hide_live_bar(cx),
            }
        } else if let Some(place) = overlay_bar_place(rect, &blocks) {
            self.show_overlay_bar(place, wanted, cx);
        }
    }

    /// 即時蓋字的這一句失敗了：在範圍旁邊顯示工具列與原因。
    fn show_live_bar(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.overlay.session else { return };
        let state = self.state.read(cx);
        let Some(overlay) = state.current.as_ref().filter(|s| s.id == id).and_then(|s| s.overlay.as_ref()) else {
            return;
        };
        let rect = overlay.rect;
        let blocks: Vec<ScreenRect> = overlay
            .blocks
            .iter()
            .map(|b| ScreenRect {
                x: rect.x + b.x as i32,
                y: rect.y + b.y as i32,
                width: b.width.ceil() as u32,
                height: b.height.ceil() as u32,
            })
            .collect();
        if let Some(place) = overlay_bar_place(rect, &blocks) {
            let wanted = self.overlay.renew_bar();
            self.show_overlay_bar(place, wanted, cx);
        }
    }

    /// 收起即時蓋字的工具列，覆蓋層照常。先清空再隱藏（同 [`Self::hide_overlay`]）。
    fn hide_live_bar(&mut self, cx: &mut Context<Self>) {
        self.overlay.bar_visible = false;
        let still = self.overlay.renew_bar();
        let Some(bar) = &self.overlay.bar else { return };
        let hwnd = bar.hwnd;
        bar.handle.update(cx, |view, _, cx| view.set_visible(false, cx)).ok();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            cx.background_executor().timer(OVERLAY_CLEAR).await;
            // 這段時間裡又出現了（或整個收起來了）就不動它。
            if still() {
                st_platform::hide_window(hwnd);
            }
        })
        .detach();
    }

    /// 這一次結束了。什麼都沒有蓋上去時：自己取消的就收起來，失敗或沒有文字的改用回應視窗說明原因。
    fn finish_overlay(&mut self, id: u64, cx: &mut Context<Self>) {
        // 即時蓋字的每一句都有可以蓋的文字；失敗只顯示工具列（`sync_overlay`），不收起也不改用回應視窗。
        if self.overlay.session != Some(id) || self.overlay.live {
            return;
        }
        let Some(session) = self.state.read(cx).current.as_ref().filter(|s| s.id == id) else { return };
        let found = session.overlay.as_ref().is_some_and(|o| !o.blocks.is_empty());
        let translated = session.overlay.as_ref().map_or(0, |o| o.translated());
        if session.phase == Phase::Cancelled {
            if translated == 0 {
                self.dismiss_overlay(cx);
            }
        } else if !found {
            self.hide_overlay(cx);
            self.show_response(cx);
        }
    }

    /// 工具列的關閉、Esc：收起覆蓋層與工具列；還在翻譯就停止，也不再盯著畫面。
    /// 即時蓋字時和關掉字幕一樣，連續翻譯一起停止：蓋上去的譯文沒有地方顯示了。
    pub fn dismiss_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.live {
            self.hide_overlay(cx);
            self.state.update(cx, |s, cx| s.stop_watch(cx));
            return;
        }
        if let Some(id) = self.overlay.session {
            self.hide_overlay(cx);
            self.state.update(cx, |s, cx| s.close_overlay(id, cx));
        }
    }

    fn clear_layers(&self, cx: &mut Context<Self>) {
        for layer in &self.overlay.layers {
            layer.handle.update(cx, |view, _, cx| view.clear(cx)).ok();
        }
    }

    /// 只收起視窗，不停止翻譯。先清空再隱藏：隱藏的視窗不會重畫，下次出現的第一格會是這次留下的譯文。
    fn hide_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay.live = false;
        if self.overlay.session.take().is_none() {
            return;
        }
        self.overlay.placed = None;
        self.overlay.bar_visible = false;
        let _ = self.overlay.renew();
        self.clear_layers(cx);
        let mut hwnds: Vec<isize> = self.overlay.layers.iter().map(|w| w.hwnd).collect();
        if let Some(bar) = &self.overlay.bar {
            bar.handle.update(cx, |view, _, cx| view.set_visible(false, cx)).ok();
            hwnds.push(bar.hwnd);
        }
        self.overlay.pending = Some(cx.spawn(async move |_, cx: &mut AsyncApp| {
            cx.background_executor().timer(OVERLAY_CLEAR).await;
            for hwnd in hwnds {
                st_platform::hide_window(hwnd);
            }
        }));
        self.refresh_escape(cx);
    }

    /// 第 `index` 個螢幕的覆蓋層：透明、滑鼠完全穿透。
    fn ensure_layer(&mut self, index: usize, cx: &mut Context<Self>) -> Option<(WindowHandle<OverlayView>, isize)> {
        if let Some(w) = self.overlay.layers.get(index) {
            return Some((w.handle, w.hwnd));
        }
        let state = self.state.clone();
        let window = open_popup(size(px(64.), px(64.)), cx, |_, _, cx| cx.new(|cx| OverlayView::new(state, cx)))?;
        let (handle, hwnd) = (window.handle, window.hwnd);
        native(cx, move || st_platform::set_click_through(hwnd, true));
        self.overlay.layers.push(window);
        Some((handle, hwnd))
    }

    /// 把工具列放到 `rect`（內容區）並顯示。
    fn show_overlay_bar(
        &mut self,
        rect: ScreenRect,
        wanted: impl Fn() -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.bar.is_none() {
            let state = self.state.clone();
            let this = cx.weak_entity();
            let logical = size(px(OVERLAY_BAR_WIDTH), px(OVERLAY_BAR_HEIGHT));
            self.overlay.bar = open_popup(logical, cx, |hwnd, _, cx| {
                let view = cx.new(|cx| OverlayBar::new(state, cx));
                cx.subscribe(&view, move |_, event: &OverlayBarEvent, cx| {
                    let event = event.clone();
                    this.update(cx, |wm, cx| match event {
                        OverlayBarEvent::Close => wm.dismiss_overlay(cx),
                        // 即時蓋字（只在失敗時有工具列）：只收起工具列，連續翻譯照常，下一句照樣蓋上去。
                        OverlayBarEvent::OpenInWindow if wm.overlay.live => {
                            wm.hide_live_bar(cx);
                            wm.show_response(cx);
                        }
                        // 翻譯結束後才有這顆：關掉覆蓋層，同一筆改到回應視窗看。
                        OverlayBarEvent::OpenInWindow => {
                            wm.dismiss_overlay(cx);
                            wm.show_response(cx);
                            if let Some(w) = &wm.response {
                                w.handle.update(cx, |view, _, cx| view.show_from_top(cx)).ok();
                            }
                        }
                        OverlayBarEvent::HitRegion(rects, scale) => set_hit_region(hwnd, &rects, scale, cx),
                    })
                    .ok();
                })
                .detach();
                view
            });
        }
        let Some(bar) = &self.overlay.bar else { return };
        let hwnd = bar.hwnd;
        bar.handle.update(cx, |view, _, cx| view.set_visible(true, cx)).ok();
        self.overlay.bar_visible = true;
        place_client(cx, hwnd, rect, wanted, move || {
            raise_topmost(hwnd);
            st_platform::show_no_activate(hwnd);
        });
    }
}

/// 工具列跟著範圍的右下角（擺在範圍所在、最靠右下的那個螢幕）。
fn overlay_bar_place(rect: ScreenRect, blocks: &[ScreenRect]) -> Option<ScreenRect> {
    let areas = areas_by_monitor(rect, st_platform::monitor_from_rect);
    let (_, monitor) = areas.iter().max_by_key(|(a, _)| (a.y + a.height as i32, a.x + a.width as i32))?;
    Some(bar_place(rect, blocks, monitor.work_area, monitor.scale_factor))
}

/// 開一個隱藏的置頂小視窗：透明、沒有外框、點了不搶焦點。
fn open_popup<V: Render + 'static>(
    logical: Size<Pixels>,
    cx: &mut App,
    build: impl FnOnce(isize, &mut Window, &mut App) -> Entity<V>,
) -> Option<Managed<V>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: logical })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("Piculet".into()),
        ..Default::default()
    };
    let mut hwnd = 0;
    let handle = cx.open_window(options, |window, cx| {
        hwnd = hwnd_of(window).unwrap_or(0);
        let own = hwnd;
        setup_native(own);
        native(cx, move || {
            st_platform::set_no_activate(own, true);
            st_platform::set_borderless_popup(own);
        });
        window.on_window_should_close(cx, |_, _| false);
        build(own, window, cx)
    });
    match handle {
        Ok(handle) => Some(Managed { handle, hwnd }),
        Err(e) => {
            log::warn!("無法開啟小視窗：{e}");
            None
        }
    }
}

/// 「快捷設定」的內容區（實體像素）。存過位置就照存的放：`bottom` 的下緣對齊存下的 `y`（內容變多時往上長），
/// 否則上緣對齊；沒存過就放在可用範圍的右下角，離邊緣 [`QUICK_MARGIN`]。最後一律夾回可用範圍內。
fn quick_rect(saved: Option<QuickSettingsPosition>, work: ScreenRect, scale: f32, height: f32) -> ScreenRect {
    let px_of = |logical: f32| (logical * scale).round() as i32;
    let width = px_of(QUICK_W).min(work.width as i32).max(1);
    let height = px_of(height.min(QUICK_MAX_H)).min(work.height as i32).max(1);
    let (x, y) = match saved {
        Some(p) if p.bottom => (p.x, p.y - height),
        Some(p) => (p.x, p.y),
        None => (
            work.x + work.width as i32 - width - px_of(QUICK_MARGIN),
            work.y + work.height as i32 - height - px_of(QUICK_MARGIN),
        ),
    };
    let x = x.clamp(work.x, work.x + work.width as i32 - width);
    let y = y.clamp(work.y, work.y + work.height as i32 - height);
    ScreenRect { x, y, width: width as u32, height: height as u32 }
}

/// 拖完的位置：視窗中心在可用範圍的下半部就記下緣（內容變多時往上長），否則記上緣。先夾回可用範圍內。
fn quick_position(rect: ScreenRect, work: ScreenRect) -> QuickSettingsPosition {
    let (w, h) = (rect.width.min(work.width) as i32, rect.height.min(work.height) as i32);
    let x = rect.x.clamp(work.x, work.x + work.width as i32 - w);
    let y = rect.y.clamp(work.y, work.y + work.height as i32 - h);
    let bottom = y + h / 2 > work.y + work.height as i32 / 2;
    QuickSettingsPosition { x, y: if bottom { y + h } else { y }, bottom }
}

/// 只讓 `rects`（視窗內的邏輯像素）畫得出來、收得到點擊；其他地方點擊直接落到底下的視窗。
fn set_hit_region(hwnd: isize, rects: &[Bounds<Pixels>], scale: f32, cx: &App) {
    let physical = region_rects(rects, scale);
    native(cx, move || {
        // SetWindowRgn 以外框左上角為原點；內容區在外框裡有位移（看不見的縮放邊框）。
        let f = frame_insets(hwnd);
        let shifted: Vec<ScreenRect> =
            physical.iter().map(|r| ScreenRect { x: r.x + f.left, y: r.y + f.top, ..*r }).collect();
        st_platform::set_window_region(hwnd, &shifted);
    });
}

fn right(r: &ScreenRect) -> i32 {
    r.x + r.width as i32
}

fn bottom(r: &ScreenRect) -> i32 {
    r.y + r.height as i32
}

fn intersection(a: &ScreenRect, b: &ScreenRect) -> Option<ScreenRect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = (right(a).min(right(b)) - x, bottom(a).min(bottom(b)) - y);
    (w > 0 && h > 0).then_some(ScreenRect { x, y, width: w as u32, height: h as u32 })
}

/// 把範圍切成每個螢幕各一塊：各螢幕的縮放可能不同，一個視窗只有一種縮放。
/// `monitor_of` 給一個範圍，回傳和它重疊最多的螢幕。
fn areas_by_monitor(
    rect: ScreenRect,
    monitor_of: impl Fn(ScreenRect) -> Option<MonitorInfo>,
) -> Vec<(ScreenRect, MonitorInfo)> {
    let mut out: Vec<(ScreenRect, MonitorInfo)> = Vec::new();
    let mut rest = vec![rect];
    while let Some(part) = rest.pop() {
        let Some(monitor) = monitor_of(part) else { continue };
        // 這一塊不在任何螢幕上（螢幕沒有對齊時的空隙）。
        let Some(cut) = intersection(&part, &monitor.bounds) else { continue };
        if !out.iter().any(|(_, m)| m.bounds == monitor.bounds)
            && let Some(area) = intersection(&rect, &monitor.bounds)
        {
            out.push((area, monitor));
        }
        // 扣掉這個螢幕，剩下的上下左右四條再各自找螢幕。
        let (l, t, r, b) = (part.x, part.y, right(&part), bottom(&part));
        let (cl, ct, cr, cb) = (cut.x, cut.y, right(&cut), bottom(&cut));
        for (x0, y0, x1, y1) in [(l, t, r, ct), (l, cb, r, b), (l, ct, cl, cb), (cr, ct, r, cb)] {
            if x1 > x0 && y1 > y0 {
                rest.push(ScreenRect { x: x0, y: y0, width: (x1 - x0) as u32, height: (y1 - y0) as u32 });
            }
        }
    }
    out
}

/// 工具列視窗（膠囊在它的右下角）的內容區：膠囊的右下角放在 (`x`, `y`)。
fn bar_rect(x: i32, y: i32, scale: f32) -> ScreenRect {
    let (w, h) = ((OVERLAY_BAR_WIDTH * scale).round() as i32, (OVERLAY_BAR_HEIGHT * scale).round() as i32);
    ScreenRect { x: x - w, y: y - h, width: w as u32, height: h as u32 }
}

/// 還不知道範圍：螢幕可用範圍的右下角。
fn bar_corner(work: ScreenRect, scale: f32) -> ScreenRect {
    let scale = scale.max(0.5);
    let gap = (OVERLAY_BAR_GAP * 2.0 * scale).round() as i32;
    bar_rect(right(&work) - gap, bottom(&work) - gap, scale)
}

/// 工具列放哪裡：範圍的下面、靠右對齊；下面放不下就放在範圍裡的角落（右下優先，那裡有文字就換右上、左下、左上）。
/// `blocks` 是各塊原文在螢幕上的位置。
fn bar_place(range: ScreenRect, blocks: &[ScreenRect], work: ScreenRect, scale: f32) -> ScreenRect {
    let scale = scale.max(0.5);
    let px_of = |v: f32| (v * scale).round() as i32;
    let (gap, pill_h) = (px_of(OVERLAY_BAR_GAP), px_of(OVERLAY_BAR_PILL));
    // 判斷會不會蓋到文字用的寬：翻譯完成時膠囊大約這麼寬。
    let pill_w = px_of(OVERLAY_BAR_WIDTH / 2.0);
    let below = bottom(&range) + gap + pill_h;
    if below <= bottom(&work) {
        let x = right(&range).min(right(&work)).max(work.x + pill_w);
        return bar_rect(x, below, scale);
    }
    let inside = intersection(&range, &work).unwrap_or(work);
    let margin = gap * 2;
    let (r, b) = (right(&inside) - margin, bottom(&inside) - margin);
    let (l, t) = ((inside.x + margin + pill_w).min(r), (inside.y + margin + pill_h).min(b));
    let covered = |&(x, y): &(i32, i32)| {
        let pill = ScreenRect { x: x - pill_w, y: y - pill_h, width: pill_w as u32, height: pill_h as u32 };
        let area = |r: ScreenRect| u64::from(r.width) * u64::from(r.height);
        blocks.iter().filter_map(|b| intersection(&pill, b)).map(area).sum::<u64>()
    };
    let (x, y) = [(r, b), (r, t), (l, b), (l, t)].into_iter().min_by_key(covered).unwrap_or((r, b));
    bar_rect(x, y, scale)
}

/// 在螢幕可用範圍正中央放一個邏輯尺寸的視窗（回傳實體像素）。
fn centered_rect(m: &MonitorInfo, logical: Size<Pixels>) -> ScreenRect {
    let scale = m.scale_factor.max(0.5);
    let w = ((f32::from(logical.width) * scale).round() as u32).min(m.work_area.width);
    let h = ((f32::from(logical.height) * scale).round() as u32).min(m.work_area.height);
    ScreenRect {
        x: m.work_area.x + (m.work_area.width as i32 - w as i32) / 2,
        y: m.work_area.y + (m.work_area.height as i32 - h as i32) / 2,
        width: w,
        height: h,
    }
}

/// 左鍵還按著嗎。GPUI 按下時 SetCapture、放開時 ReleaseCapture；字幕不是前景視窗時
/// GetAsyncKeyState 會回 0，所以以擷取為主。
fn button_held(hwnd: isize) -> bool {
    st_platform::has_mouse_capture(hwnd) || st_platform::is_primary_button_down()
}

/// 看得到的面板（實體像素，螢幕座標）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PanelRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// 字幕視窗內容區與面板之間的透明外距（實體像素）。
#[derive(Clone, Copy, Debug)]
struct PanelInsets {
    side: i32,
    top: i32,
    bottom: i32,
}

impl PanelInsets {
    fn at(scale: f32) -> Self {
        let px_of = |v: f32| (v * scale).round() as i32;
        Self {
            side: px_of(SUBTITLE_INSET_SIDE),
            top: px_of(SUBTITLE_INSET_TOP),
            bottom: px_of(SUBTITLE_INSET_BOTTOM),
        }
    }

    fn panel_of(self, client: ScreenRect) -> PanelRect {
        PanelRect {
            left: client.x + self.side,
            top: client.y + self.top,
            right: client.x + client.width as i32 - self.side,
            bottom: client.y + client.height as i32 - self.bottom,
        }
    }

    fn client_of(self, p: PanelRect) -> ScreenRect {
        ScreenRect {
            x: p.left - self.side,
            y: p.top - self.top,
            width: (p.right - p.left + self.side * 2).max(1) as u32,
            height: (p.bottom - p.top + self.top + self.bottom).max(1) as u32,
        }
    }
}

/// 拖面板邊緣 `(dx, dy)`（實體像素）後的新面板：被拖的邊跟著動、對邊固定，不小於 `min`、不超出可用範圍
/// （開始時就超出的那一邊不再往外推）。大小取整到整數邏輯像素（view 照邏輯尺寸畫，兩邊才會一致），
/// 一併回傳要存進設定的邏輯尺寸。
fn resize_panel(
    start: PanelRect,
    edge: ResizeEdge,
    (dx, dy): (i32, i32),
    (min_w, min_h): (i32, i32),
    work: ScreenRect,
    scale: f32,
) -> (PanelRect, SubtitleSize) {
    use ResizeEdge::*;
    let left = matches!(edge, Left | TopLeft | BottomLeft);
    let right = matches!(edge, Right | TopRight | BottomRight);
    let top = matches!(edge, Top | TopLeft | TopRight);
    let bottom = matches!(edge, Bottom | BottomLeft | BottomRight);
    let (wl, wt) = (work.x, work.y);
    let (wr, wb) = (work.x + work.width as i32, work.y + work.height as i32);
    let mut r = start;
    if left {
        r.left = (start.left + dx).min(start.right - min_w).max(wl.min(start.left));
    }
    if right {
        r.right = (start.right + dx).max(start.left + min_w).min(wr.max(start.right));
    }
    if top {
        r.top = (start.top + dy).min(start.bottom - min_h).max(wt.min(start.top));
    }
    if bottom {
        r.bottom = (start.bottom + dy).max(start.top + min_h).min(wb.max(start.bottom));
    }
    let scale = if scale.is_finite() { scale.max(0.5) } else { 1.0 };
    let w = ((r.right - r.left) as f32 / scale).round();
    let h = ((r.bottom - r.top) as f32 / scale).round();
    let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
    if left {
        r.left = r.right - pw;
    } else {
        r.right = r.left + pw;
    }
    if top {
        r.top = r.bottom - ph;
    } else {
        r.bottom = r.top + ph;
    }
    (r, SubtitleSize { width: w, height: h })
}

/// GPUI 無標題列視窗的外框比內容區多出的邊（實體像素）：左右下是看不見的縮放邊框。
#[derive(Clone, Copy, Default)]
struct FrameInsets {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl FrameInsets {
    /// 內容區剛好是 `client` 的外框。
    fn outside(self, client: ScreenRect) -> ScreenRect {
        ScreenRect {
            x: client.x - self.left,
            y: client.y - self.top,
            width: (client.width as i32 + self.left + self.right).max(1) as u32,
            height: (client.height as i32 + self.top + self.bottom).max(1) as u32,
        }
    }
}

/// 量目前外框與內容區的差。只呼叫 GetWindowRect／GetClientRect，不送訊息，在 App 借用中呼叫也安全。
fn frame_insets(hwnd: isize) -> FrameInsets {
    let (Some(w), Some(c)) = (st_platform::window_rect(hwnd), st_platform::client_rect(hwnd)) else {
        return FrameInsets::default();
    };
    FrameInsets {
        left: (c.x - w.x).max(0),
        top: (c.y - w.y).max(0),
        right: ((w.x + w.width as i32) - (c.x + c.width as i32)).max(0),
        bottom: ((w.y + w.height as i32) - (c.y + c.height as i32)).max(0),
    }
}

/// 邏輯像素的邊界 → 視窗內的實體像素矩形（往外取整，不切到邊緣的像素；空的丟掉）。
fn region_rects(rects: &[Bounds<Pixels>], scale: f32) -> Vec<ScreenRect> {
    let scale = if scale.is_finite() { scale.max(0.5) } else { 1.0 };
    rects
        .iter()
        // 先在邏輯尺寸丟掉空的：往外取整會把寬 0 的矩形變成 1px。
        .filter(|b| f32::from(b.size.width) > 0.0 && f32::from(b.size.height) > 0.0)
        .filter_map(|b| {
            let x0 = (f32::from(b.origin.x) * scale).floor() as i32;
            let y0 = (f32::from(b.origin.y) * scale).floor() as i32;
            let x1 = (f32::from(b.origin.x + b.size.width) * scale).ceil() as i32;
            let y1 = (f32::from(b.origin.y + b.size.height) * scale).ceil() as i32;
            (x1 > x0 && y1 > y0).then(|| ScreenRect {
                x: x0,
                y: y0,
                width: (x1 - x0) as u32,
                height: (y1 - y0) as u32,
            })
        })
        .collect()
}

/// 把字幕視窗的位置調到「看得到的面板」完全在可用範圍內；透明外距可以伸出可用範圍。
/// 面板比可用範圍還大時貼齊左／上緣。
fn clamp_panel(
    work: ScreenRect,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
    px_of: impl Fn(f32) -> i32,
) -> (i32, i32) {
    let (side, top, bottom) =
        (px_of(SUBTITLE_INSET_SIDE), px_of(SUBTITLE_INSET_TOP), px_of(SUBTITLE_INSET_BOTTOM));
    let min_x = work.x - side;
    let max_x = work.x + work.width as i32 - width + side;
    let min_y = work.y - top;
    let max_y = work.y + work.height as i32 - height + bottom;
    (x.min(max_x).max(min_x), y.min(max_y).max(min_y))
}

/// 從字幕視窗目前的位置算出要記住的錨點（扣掉透明陰影外距，以看得到的面板為準）。
/// 面板在螢幕下半部就錨定下緣（內容變多時往上長），上半部就錨定上緣（往下長）。
fn anchor_from_rect(rect: ScreenRect, m: &MonitorInfo) -> SubtitleAnchor {
    let scale = m.scale_factor.max(0.5);
    let work = m.work_area;
    let (wx, wy) = (work.x as f32, work.y as f32);
    let (ww, wh) = (work.width.max(1) as f32, work.height.max(1) as f32);
    let center_x = rect.x as f32 + rect.width as f32 / 2.0;
    let panel_top = rect.y as f32 + SUBTITLE_INSET_TOP * scale;
    let panel_bottom = rect.y as f32 + rect.height as f32 - SUBTITLE_INSET_BOTTOM * scale;
    let (edge, edge_y) = if (panel_top + panel_bottom) / 2.0 >= wy + wh / 2.0 {
        (SubtitlePosition::Bottom, panel_bottom)
    } else {
        (SubtitlePosition::Top, panel_top)
    };
    SubtitleAnchor {
        x: ((center_x - wx) / ww).clamp(0.0, 1.0),
        y: ((edge_y - wy) / wh).clamp(0.0, 1.0),
        edge,
    }
}

#[cfg(test)]
mod tests {
    // 不用 `use super::*`：會把 gpui 的 `test` 巨集帶進來蓋掉 #[test]。
    use super::{
        FrameInsets, PanelInsets, PanelRect, SUBTITLE_INSET_BOTTOM, SUBTITLE_INSET_SIDE, SUBTITLE_INSET_TOP,
        QUICK_MARGIN, QUICK_W, anchor_from_rect, areas_by_monitor, bar_place, bottom, clamp_panel, intersection,
        quick_position, quick_rect, region_rects, resize_panel, right,
    };
    use gpui::{Bounds, ResizeEdge, point, px, size};
    use st_config::{QuickSettingsPosition, SubtitlePosition};
    use st_platform::{MonitorInfo, ScreenRect};

    fn monitor() -> MonitorInfo {
        let work = ScreenRect { x: 0, y: 0, width: 2000, height: 1000 };
        MonitorInfo { bounds: work, work_area: work, scale_factor: 1.0 }
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    /// 假的螢幕配置：回傳重疊最多的螢幕，都沒有重疊時回傳第一個（系統會給最近的）。
    fn find(monitors: &[MonitorInfo], r: ScreenRect) -> Option<MonitorInfo> {
        let area = |m: &&MonitorInfo| intersection(&m.bounds, &r).map_or(0, |i| i.width * i.height);
        monitors.iter().rev().max_by_key(area).copied()
    }

    #[test]
    fn overlay_splits_into_one_area_per_monitor() {
        let at = |bounds: ScreenRect, scale_factor| MonitorInfo { bounds, work_area: bounds, scale_factor };
        let monitors = [
            at(rect(0, 0, 2560, 1440), 1.25),
            at(rect(-1920, 200, 1920, 1080), 1.0),
            at(rect(2560, 0, 3840, 2160), 2.0),
        ];
        let split = |r| areas_by_monitor(r, |part| find(&monitors, part));
        // 只在一個螢幕裡。
        let one = split(rect(100, 100, 800, 600));
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].0, one[0].1.scale_factor), (rect(100, 100, 800, 600), 1.25));
        // 橫跨三個：各拿到自己的那一部分，左邊螢幕上方的空隙不算。
        let mut all = split(rect(-400, 0, 4000, 1400));
        all.sort_by_key(|(a, _)| a.x);
        let areas: Vec<ScreenRect> = all.iter().map(|(a, _)| *a).collect();
        assert_eq!(areas, [rect(-400, 200, 400, 1080), rect(0, 0, 2560, 1400), rect(2560, 0, 1040, 1400)]);
        // 完全在螢幕外。
        assert!(split(rect(9000, 9000, 10, 10)).is_empty());
    }

    #[test]
    fn overlay_bar_sits_below_or_inside_the_range() {
        let work = rect(0, 0, 2000, 1000);
        // 下面有空間：在範圍外面，靠右對齊。
        let bar = bar_place(rect(500, 100, 800, 400), &[], work, 1.0);
        assert_eq!((right(&bar), bottom(&bar)), (1300, 500 + 8 + 36));
        // 範圍很窄又靠左：整條還是在螢幕裡（膠囊靠右下，寬度最多是視窗寬的一半左右）。
        assert!(right(&bar_place(rect(0, 100, 60, 400), &[], work, 1.0)) >= 280);
        // 整個螢幕：移到裡面的右下角；那裡有文字就換右上角。
        let bar = bar_place(work, &[], work, 1.0);
        assert_eq!((right(&bar), bottom(&bar)), (1984, 984));
        let bar = bar_place(work, &[rect(200, 800, 1700, 180)], work, 1.0);
        assert_eq!((right(&bar), bottom(&bar)), (1984, 16 + 36));
        // 範圍蓋到工作列：不超出可用範圍。
        let bar = bar_place(rect(0, 0, 2000, 1080), &[], work, 1.25);
        assert!(bottom(&bar) <= 1000);
    }

    #[test]
    fn client_area_matches_after_adding_the_frame() {
        let f = FrameInsets { left: 9, top: 1, right: 9, bottom: 9 };
        assert_eq!(f.outside(rect(100, 100, 800, 600)), rect(91, 99, 818, 610));
    }

    #[test]
    fn anchor_uses_visible_panel_edges() {
        let m = monitor();
        // 下半部：面板下緣 = 600 + 300 - 外距下。
        let rect = ScreenRect { x: 600, y: 600, width: 800, height: 300 };
        let a = anchor_from_rect(rect, &m);
        assert_eq!(a.edge, SubtitlePosition::Bottom);
        assert!((a.x - 0.5).abs() < 1e-6);
        assert!((a.y - (900.0 - SUBTITLE_INSET_BOTTOM) / 1000.0).abs() < 1e-6);

        // 上半部：錨定面板上緣 = 50 + 外距上。
        let top = anchor_from_rect(ScreenRect { x: 0, y: 50, width: 800, height: 300 }, &m);
        assert_eq!(top.edge, SubtitlePosition::Top);
        assert!((top.y - (50.0 + SUBTITLE_INSET_TOP) / 1000.0).abs() < 1e-6);
        assert!((top.x - 0.2).abs() < 1e-6);
    }

    #[test]
    fn panel_can_reach_work_area_edges() {
        let work = ScreenRect { x: 0, y: 0, width: 2000, height: 1000 };
        let px = |v: f32| v.round() as i32;
        let (w, h) = (800, 300);
        // 拖到最下面：面板下緣剛好貼齊可用範圍下緣，透明外距伸出去。
        let (_, y) = clamp_panel(work, (600, 5000), (w, h), px);
        assert_eq!(y + h - px(SUBTITLE_INSET_BOTTOM), 1000);
        // 拖到最上面／最左／最右：面板貼齊邊緣。
        let (x, y) = clamp_panel(work, (-5000, -5000), (w, h), px);
        assert_eq!(y + px(SUBTITLE_INSET_TOP), 0);
        assert_eq!(x + px(SUBTITLE_INSET_SIDE), 0);
        let (x, _) = clamp_panel(work, (5000, 0), (w, h), px);
        assert_eq!(x + w - px(SUBTITLE_INSET_SIDE), 2000);
        // 範圍內不動。
        assert_eq!(clamp_panel(work, (600, 400), (w, h), px), (600, 400));
    }

    #[test]
    fn region_rects_round_outward_and_drop_empty() {
        let rects = [
            Bounds { origin: point(px(10.3), px(20.0)), size: size(px(100.0), px(40.2)) },
            Bounds { origin: point(px(5.0), px(5.0)), size: size(px(0.0), px(10.0)) },
        ];
        let out = region_rects(&rects, 1.25);
        assert_eq!(out.len(), 1);
        let r = out[0];
        assert_eq!((r.x, r.y), (12, 25));
        // 右緣 110.3 * 1.25 = 137.875 → 138；下緣 60.2 * 1.25 = 75.25 → 76。
        assert_eq!((r.x + r.width as i32, r.y + r.height as i32), (138, 76));
    }

    #[test]
    fn resize_moves_dragged_edge_and_keeps_opposite() {
        let work = ScreenRect { x: 0, y: 0, width: 2000, height: 1000 };
        let start = PanelRect { left: 500, top: 600, right: 1300, bottom: 800 };
        // 拖右緣往右 100：左緣不動，高度不變。
        let (r, s) = resize_panel(start, ResizeEdge::Right, (100, 37), (280, 60), work, 1.0);
        assert_eq!(r, PanelRect { right: 1400, ..start });
        assert_eq!((s.width, s.height), (900.0, 200.0));
        // 拖左上角往右下：右緣與下緣不動，被最小尺寸擋住。
        let (r, _) = resize_panel(start, ResizeEdge::TopLeft, (5000, 5000), (280, 60), work, 1.0);
        assert_eq!(r, PanelRect { left: 1300 - 280, top: 800 - 60, ..start });
        // 拖下緣往下超出可用範圍：停在可用範圍下緣。
        let (r, _) = resize_panel(start, ResizeEdge::Bottom, (0, 5000), (280, 60), work, 1.0);
        assert_eq!((r.top, r.bottom), (600, 1000));
        // 拖左緣往左超出：停在可用範圍左緣。
        let (r, _) = resize_panel(start, ResizeEdge::Left, (-5000, 0), (280, 60), work, 1.0);
        assert_eq!((r.left, r.right), (0, 1300));
    }

    #[test]
    fn resize_snaps_to_whole_logical_pixels() {
        let work = ScreenRect { x: -2560, y: 0, width: 2560, height: 1380 };
        let start = PanelRect { left: -2000, top: 1000, right: -1000, bottom: 1200 };
        let (r, s) = resize_panel(start, ResizeEdge::Left, (-7, 0), (350, 75), work, 1.25);
        // 1007 / 1.25 = 805.6 → 806 邏輯像素 → 1007.5 → 1008 實體像素；右緣不動。
        assert_eq!(s.width, 806.0);
        assert_eq!(r.right, -1000);
        assert_eq!(r.right - r.left, 1008);
        assert_eq!(s.height, 160.0);
        let insets = PanelInsets::at(1.25);
        assert_eq!(insets.panel_of(insets.client_of(r)), r);
    }

    #[test]
    fn quick_settings_opens_bottom_right_then_where_it_was_left() {
        let work = ScreenRect { x: -1920, y: 0, width: 1920, height: 1040 };
        // 第一次：右下角，離邊 16（150% 縮放 = 24 實體像素）。
        let r = quick_rect(None, work, 1.5, 300.0);
        assert_eq!((r.width, r.height), ((QUICK_W * 1.5) as u32, 450));
        assert_eq!(r.x + r.width as i32, work.x + work.width as i32 - (QUICK_MARGIN * 1.5) as i32);
        assert_eq!(r.y + r.height as i32, 1040 - 24);
        // 高度上限 480。
        assert_eq!(quick_rect(None, work, 1.0, 900.0).height, 480);

        // 拖到下半部：記下緣，內容變多時往上長。
        let dragged = ScreenRect { x: -900, y: 600, width: 360, height: 300 };
        let p = quick_position(dragged, work);
        assert_eq!(p, QuickSettingsPosition { x: -900, y: 900, bottom: true });
        let taller = quick_rect(Some(p), work, 1.0, 400.0);
        assert_eq!((taller.y, taller.y + taller.height as i32), (500, 900));
        // 上半部：記上緣。
        let p = quick_position(ScreenRect { y: 40, ..dragged }, work);
        assert_eq!(p, QuickSettingsPosition { x: -900, y: 40, bottom: false });
        assert_eq!(quick_rect(Some(p), work, 1.0, 400.0).y, 40);
    }

    #[test]
    fn quick_settings_is_pulled_back_on_screen() {
        let work = ScreenRect { x: 0, y: 0, width: 1600, height: 900 };
        // 存的位置在已經拔掉的螢幕上（或拖出去一半）：夾回可用範圍。
        let off = QuickSettingsPosition { x: 2500, y: -300, bottom: false };
        let r = quick_rect(Some(off), work, 1.0, 300.0);
        assert_eq!((r.x, r.y), (1600 - 360, 0));
        let off = QuickSettingsPosition { x: -500, y: 2000, bottom: true };
        let r = quick_rect(Some(off), work, 1.0, 300.0);
        assert_eq!((r.x, r.y + r.height as i32), (0, 900));
        // 拖到一半在螢幕外就放開：記下的是夾回來之後的位置。
        let p = quick_position(ScreenRect { x: 1500, y: 800, width: 360, height: 300 }, work);
        assert_eq!(p, QuickSettingsPosition { x: 1600 - 360, y: 900, bottom: true });
        // 比可用範圍還高的螢幕（很小的螢幕）：不超出。
        let tiny = ScreenRect { x: 0, y: 0, width: 800, height: 400 };
        let r = quick_rect(None, tiny, 1.0, 480.0);
        assert_eq!((r.y, r.height), (0, 400));
    }
}
