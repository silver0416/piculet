//! 共用元件：按鈕、開關、選單、列、標題列等。
//!
//! 一律膠囊（`rounded_full`）、不透明純色、無外框（hover／focus 才出框）。
//! GPUI 的 div 沒有 CSS transform，所以「按下縮 0.96」改成把底色層往內縮一點（見 [`Btn`]）；
//! 會動的元件用元素狀態（`use_keyed_state`）記住起點自己補間，呼叫的人不用管狀態：
//! 滑過與焦點是 [`touch`]，展開收合是 [`Reveal`]，數值與顏色是 [`glide`]、[`glide_color`]。

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::input::{Input, InputState};

use super::anim::{self, ColorTween, Tween};
use super::theme::*;
use super::provider;

// ───────────────────────── 圖示 ─────────────────────────

/// Lucide 圖示（ISC 授權），檔案在 `assets/icons/`，24×24、線寬 2、跟隨文字顏色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    AppWindow,
    Captions,
    Check,
    ChevronDown,
    ChevronRight,
    ChevronUp,
    CircleAlert,
    CircleCheck,
    CirclePause,
    CircleStop,
    Copy,
    Download,
    ExternalLink,
    Eye,
    EyeOff,
    GripHorizontal,
    History,
    Image,
    Keyboard,
    Languages,
    LoaderCircle,
    Lock,
    LockOpen,
    MessageSquareText,
    Minus,
    Monitor,
    NotebookText,
    Plus,
    RefreshCw,
    RotateCcw,
    Scan,
    ScanText,
    Search,
    Settings,
    Square,
    Trash,
    X,
    ArrowLeft,
    Cpu,
    Crop,
    SlidersHorizontal,
    Star,
    StarFilled,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: &'static [Icon] = &[
        Icon::AppWindow,
        Icon::Captions,
        Icon::Check,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::CircleAlert,
        Icon::CircleCheck,
        Icon::CirclePause,
        Icon::CircleStop,
        Icon::Copy,
        Icon::Download,
        Icon::ExternalLink,
        Icon::Eye,
        Icon::EyeOff,
        Icon::GripHorizontal,
        Icon::History,
        Icon::Image,
        Icon::Keyboard,
        Icon::Languages,
        Icon::LoaderCircle,
        Icon::Lock,
        Icon::LockOpen,
        Icon::MessageSquareText,
        Icon::Minus,
        Icon::Monitor,
        Icon::NotebookText,
        Icon::Plus,
        Icon::RefreshCw,
        Icon::RotateCcw,
        Icon::Scan,
        Icon::ScanText,
        Icon::Search,
        Icon::Settings,
        Icon::Square,
        Icon::Trash,
        Icon::X,
        Icon::ArrowLeft,
        Icon::Cpu,
        Icon::Crop,
        Icon::SlidersHorizontal,
        Icon::Star,
        Icon::StarFilled,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Icon::AppWindow => "app-window",
            Icon::Captions => "captions",
            Icon::Check => "check",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronUp => "chevron-up",
            Icon::CircleAlert => "circle-alert",
            Icon::CircleCheck => "circle-check",
            Icon::CirclePause => "circle-pause",
            Icon::CircleStop => "circle-stop",
            Icon::Copy => "copy",
            Icon::Download => "download",
            Icon::ExternalLink => "external-link",
            Icon::Eye => "eye",
            Icon::EyeOff => "eye-off",
            Icon::GripHorizontal => "grip-horizontal",
            Icon::History => "history",
            Icon::Image => "image",
            Icon::Keyboard => "keyboard",
            Icon::Languages => "languages",
            Icon::LoaderCircle => "loader-circle",
            Icon::Lock => "lock",
            Icon::LockOpen => "lock-open",
            Icon::MessageSquareText => "message-square-text",
            Icon::Minus => "minus",
            Icon::Monitor => "monitor",
            Icon::NotebookText => "notebook-text",
            Icon::Plus => "plus",
            Icon::RefreshCw => "refresh-cw",
            Icon::RotateCcw => "rotate-ccw",
            Icon::Scan => "scan",
            Icon::ScanText => "scan-text",
            Icon::Search => "search",
            Icon::Settings => "settings",
            Icon::Square => "square",
            Icon::Trash => "trash",
            Icon::X => "x",
            Icon::ArrowLeft => "arrow-left",
            Icon::Cpu => "cpu",
            Icon::Crop => "crop",
            Icon::SlidersHorizontal => "sliders-horizontal",
            Icon::Star => "star",
            Icon::StarFilled => "star-filled",
        }
    }

    pub fn path(self) -> SharedString {
        format!("icons/{}.svg", self.name()).into()
    }
}

/// 文字外框（GPUI 沒有文字描邊）：`copy`（和本文同樣的字）以外框色往 8（細）或 16（粗）個方向各偏移 `width`，疊在 `body` 底下。
/// 疊的那幾份絕對定位、和本文同寬，換行才會一致；`width` 是 0 就只有本文。
pub fn outlined(copy: SharedString, body: impl IntoElement, width: f32, color: Rgba) -> Div {
    let n = if width <= 0.0 {
        0
    } else if width > 2.0 {
        16
    } else {
        8
    };
    let layers = (0..n).map(|i| {
        let a = i as f32 * std::f32::consts::TAU / n as f32;
        div()
            .absolute()
            .left(px(a.cos() * width))
            .top(px(a.sin() * width))
            .w_full()
            .text_color(color)
            .child(copy.clone())
    });
    div().relative().children(layers).child(div().relative().child(body))
}

/// 量一段單行文字的寬度（邏輯像素）。`font` 要和畫出來的一樣（含字重與備援），量出來才準。
pub fn text_width(window: &Window, text: &str, size: f32, font: Font) -> f32 {
    let run = TextRun {
        len: text.len(),
        font,
        color: to_hsla(TEXT),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(SharedString::from(text.to_string()), px(size), &[run], None);
    f32::from(line.width)
}

/// 圖示（預設 15px，和 Icon.svelte 一致）。
pub fn icon(i: Icon, size: f32, color: Rgba) -> Svg {
    svg().path(i.path()).size(px(size)).flex_none().text_color(color)
}

/// 旋轉中的忙碌圖示（0.9s linear 無限；減少動態效果時不轉）。
pub fn spinner(id: impl Into<ElementId>, size: f32, color: Rgba) -> AnyElement {
    let el = icon(Icon::LoaderCircle, size, color);
    if reduced_motion() {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(anim::SPIN).repeat(), |svg, delta| {
        svg.with_transformation(Transformation::rotate(percentage(delta)))
    })
    .into_any_element()
}

// ───────────────────────── 記住狀態的動畫 ─────────────────────────
//
// 狀態放在 GPUI 的元素狀態（`use_keyed_state`）：第一次畫就是目前的值、不播動畫，有一格沒畫就丟掉。
// `key` 在同一個 view（或外層的 id）裡不能重複。沒有在動時不會要求重畫。

/// 數值平順地跟到 `target`，回傳這一格的值。
pub fn glide(key: impl Into<ElementId>, target: f32, duration: Duration, window: &mut Window, cx: &mut App) -> f32 {
    let state = window.use_keyed_state(key, cx, |_, _| Tween::new(target));
    let (value, animating) = state.update(cx, |t, _| {
        t.set(target, duration, anim::EASE_OUT);
        (t.value(), t.is_animating())
    });
    if animating {
        window.request_animation_frame();
    }
    value
}

/// 開關的漸變量：關 0 → 開 1。
pub fn fade(key: impl Into<ElementId>, on: bool, window: &mut Window, cx: &mut App) -> f32 {
    glide(key, if on { 1.0 } else { 0.0 }, anim::HOVER, window, cx)
}

/// 顏色平順地跟到 `target`。
pub fn glide_color(key: impl Into<ElementId>, target: Rgba, window: &mut Window, cx: &mut App) -> Rgba {
    let state = window.use_keyed_state(key, cx, |_, _| ColorTween::new(target));
    let (value, animating) = state.update(cx, |t, _| {
        t.set(target, anim::HOVER);
        (t.value(), t.is_animating())
    });
    if animating {
        window.request_animation_frame();
    }
    value
}

struct Seen<T> {
    value: T,
    at: Option<Instant>,
}

/// `value` 上次改變之後經過的比例（0–1，線性）；沒變過是 1。
pub fn since_change<T: PartialEq + 'static>(
    key: impl Into<ElementId>,
    value: T,
    duration: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let mut value = Some(value);
    let state = window.use_keyed_state(key, cx, |_, _| Seen { value: value.take(), at: None });
    let t = state.update(cx, |s, _| {
        if value.is_some() && s.value != value {
            s.value = value;
            s.at = Some(Instant::now());
        }
        s.at.map_or(1.0, |at| anim::progress(at, Duration::ZERO, duration))
    });
    if t < 1.0 {
        window.request_animation_frame();
    }
    t
}

// ───────────────────────── 滑過與鍵盤焦點 ─────────────────────────

struct TouchState {
    hovered: bool,
    hover: Tween,
    focus: FocusHandle,
    /// 焦點是滑鼠點來的：不畫焦點框，也不讓空白鍵、Enter 再觸發一次。
    by_mouse: bool,
}

impl TouchState {
    fn set_hovered(&mut self, on: bool) -> bool {
        let changed = self.hovered != on;
        self.hovered = on;
        self.hover.set(if on { 1.0 } else { 0.0 }, anim::HOVER, anim::EASE_OUT);
        changed
    }
}

/// 可以點的元件的滑過漸變與鍵盤焦點。先用 [`touch`] 取得，依 `hover` 算顏色，最後用 [`Touch::button`] 包起來。
pub struct Touch {
    state: Entity<TouchState>,
    /// 滑過的漸變量（0–1）。
    pub hover: f32,
    focus: Option<FocusHandle>,
    ring: bool,
    radius: Option<f32>,
}

/// 這個視窗能用 Tab 換焦點（設定視窗用 `Root` 包，回應與字幕視窗沒有）。
fn has_tab_navigation(window: &Window) -> bool {
    window.root::<gpui_component::Root>().flatten().is_some()
}

pub fn touch(key: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Touch {
    let state = window.use_keyed_state(key, cx, |_, cx| TouchState {
        hovered: false,
        hover: Tween::new(0.0),
        focus: cx.focus_handle().tab_stop(true),
        by_mouse: false,
    });
    let tab = has_tab_navigation(window);
    let (hover, animating, focus, ring) = state.update(cx, |s, _| {
        let focused = s.focus.is_focused(window);
        if !focused {
            s.by_mouse = false;
        }
        (s.hover.value(), s.hover.is_animating(), s.focus.clone(), focused && !s.by_mouse)
    });
    if animating {
        window.request_animation_frame();
    }
    Touch { state, hover, focus: tab.then_some(focus), ring: tab && ring, radius: None }
}

impl Touch {
    /// 焦點框的圓角（預設是膠囊）。
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    /// 只要滑過，不能用鍵盤選到。
    pub fn hover_only(mut self) -> Self {
        self.focus = None;
        self.ring = false;
        self
    }

    /// 可以點的元素：游標、點擊、滑過、焦點框。
    pub fn button(
        self,
        el: Stateful<Div>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let state = self.state.clone();
        self.wrap(el.cursor_pointer().on_click(move |ev, window, cx| {
            if !(ev.is_keyboard() && state.read(cx).by_mouse) {
                on_click(ev, window, cx);
            }
        }))
    }

    pub fn wrap(self, el: Stateful<Div>) -> Stateful<Div> {
        let Touch { state, focus, ring, radius, .. } = self;
        let el = match focus {
            Some(focus) => {
                let state = state.clone();
                el.track_focus(&focus)
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| state.update(cx, |s, _| s.by_mouse = true))
            }
            None => el,
        };
        // 畫的當下才判斷滑過：捲動、版面移動、滑鼠離開視窗時都會跟著更新（on_hover 只在滑鼠移動時才知道）。
        let sensor = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, cx| {
                let over = window.is_window_hovered() && hitbox.is_hovered(window);
                if state.update(cx, |s, _| s.set_hovered(over)) {
                    window.request_animation_frame();
                }
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let over = hitbox.is_hovered(window);
                        state.update(cx, |s, cx| {
                            if s.set_hovered(over) {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        el.relative().child(sensor).when(ring, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .bottom(px(-3.))
                    .left(px(-3.))
                    .right(px(-3.))
                    .border_2()
                    .border_color(FOCUS)
                    .map(|d| match radius {
                        Some(r) => d.rounded(px(r + 3.0)),
                        None => d.rounded_full(),
                    }),
            )
        })
    }
}

// ───────────────────────── 展開與收合 ─────────────────────────

thread_local! {
    /// 這個執行緒到目前為止有幾個 [`Reveal`] 在動：外層用前後的差判斷裡面有沒有在動。
    static MOVING: Cell<u32> = const { Cell::new(0) };
}

struct RevealState {
    open: bool,
    from_h: f32,
    from_o: f32,
    start: Option<Instant>,
    /// 第一次打開、還沒量到內容多高：先以 0 高畫一格，量到才開始動。
    waiting: bool,
    /// 內容的自然高度與當時的寬度。
    natural: Option<f32>,
    width: f32,
}

impl RevealState {
    fn new(open: bool) -> Self {
        Self { open, from_h: 0.0, from_o: 0.0, start: None, waiting: false, natural: None, width: 0.0 }
    }

    /// 這一刻的高度與不透明度。
    fn current(&self) -> (f32, f32) {
        let (to_h, to_o) = if self.open { (self.natural.unwrap_or(0.0), 1.0) } else { (0.0, 0.0) };
        let Some(start) = self.start else {
            return if self.waiting { (0.0, 0.0) } else { (to_h, to_o) };
        };
        let t = anim::ease_out(anim::progress(start, Duration::ZERO, self.duration()));
        (anim::lerp(self.from_h, to_h, t), anim::lerp(self.from_o, to_o, t))
    }

    fn duration(&self) -> Duration {
        if self.open { anim::EXPAND } else { anim::COLLAPSE }
    }

    fn set_open(&mut self, open: bool) {
        if self.open != open {
            (self.from_h, self.from_o) = self.current();
            self.open = open;
            self.waiting = open && self.natural.is_none() && !reduced_motion();
            self.start = (!self.waiting).then(Instant::now);
        }
        if self.start.is_some_and(|at| anim::progress(at, Duration::ZERO, self.duration()) >= 1.0) {
            self.start = None;
        }
    }

    fn moving(&self) -> bool {
        self.waiting || self.start.is_some()
    }

    /// 量到內容的大小。`follow`：內容自己的高度變了也要平順（而且不是裡面的動畫造成的）。回傳要不要再畫一格。
    fn measured(&mut self, size: Size<Pixels>, follow: bool) -> bool {
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let old = self.natural.replace(h);
        let same_width = (std::mem::replace(&mut self.width, w) - w).abs() < 0.5;
        if self.waiting {
            self.waiting = false;
            self.start = Some(Instant::now());
            return true;
        }
        let Some(old) = old else { return false };
        if (old - h).abs() < 0.5 {
            return false;
        }
        if follow && same_width && self.open && self.start.is_none() {
            (self.from_h, self.from_o) = (old, 1.0);
            self.start = Some(Instant::now());
        }
        true
    }
}

/// 展開收合：量內容的自然高度，高度與不透明度一起動，超出的部分裁掉，收完就不再畫內容；
/// 途中反向從目前的高度接著走。第一次畫就是開著的不播動畫（[`Reveal::appear`] 除外）。
///
/// 打開而且沒在動時是一般的版面（高度由內容決定），裡面的 [`Reveal`] 動的時候外面自然跟著長。
/// 內容整塊換掉、高度會跳的用 [`Reveal::smooth`]。
///
/// 外層不要用 `gap`（收完時間距會突然消失）：間距放在內容裡。
pub struct Reveal {
    key: ElementId,
    open: bool,
    appear: bool,
    smooth: bool,
}

/// [`Reveal::measure`] 的結果：元素（收完是 None）、這一格的高度、展開後的高度。
pub struct Revealed {
    pub element: Option<Div>,
    pub height: f32,
    pub target: f32,
}

impl Reveal {
    pub fn new(key: impl Into<ElementId>, open: bool) -> Self {
        Self { key: key.into(), open, appear: false, smooth: false }
    }

    /// 剛加入的項目：第一次畫也從 0 長出來。
    pub fn appear(mut self, appear: bool) -> Self {
        self.appear = appear;
        self
    }

    /// 開著時內容的高度改變也平順。
    pub fn smooth(mut self) -> Self {
        self.smooth = true;
        self
    }

    pub fn show<V: 'static>(
        self,
        window: &mut Window,
        cx: &mut Context<V>,
        content: impl FnOnce(&mut Window, &mut Context<V>) -> AnyElement,
    ) -> Option<Div> {
        self.measure(window, cx, content).element
    }

    pub fn measure<V: 'static>(
        self,
        window: &mut Window,
        cx: &mut Context<V>,
        content: impl FnOnce(&mut Window, &mut Context<V>) -> AnyElement,
    ) -> Revealed {
        let Reveal { key, open, appear, smooth } = self;
        let state = window.use_keyed_state(key, cx, |_, _| RevealState::new(open && !appear));
        let (height, opacity, moving, natural) = state.update(cx, |s, _| {
            s.set_open(open);
            let (h, o) = s.current();
            (h, o, s.moving(), s.natural)
        });
        if moving {
            window.request_animation_frame();
        } else if !open {
            return Revealed { element: None, height: 0.0, target: 0.0 };
        }

        let before = MOVING.get();
        let inner = content(window, cx);
        let inner_moving = MOVING.get() != before;
        if moving {
            MOVING.set(MOVING.get() + 1);
        }
        let follow = smooth && !inner_moving;
        let measure = canvas(
            move |bounds, window, cx| {
                if state.update(cx, |s, _| s.measured(bounds.size, follow)) {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let body = div().relative().w_full().child(inner).child(measure);
        let element = div().w_full().child(body).map(|d| {
            if moving {
                d.h(px(height)).overflow_hidden().opacity(opacity.clamp(0.0, 1.0))
            } else if follow && let Some(h) = natural {
                d.h(px(h))
            } else {
                d
            }
        });
        Revealed { element: Some(element), height, target: if open { natural.unwrap_or(height) } else { 0.0 } }
    }
}

/// 有值就展開顯示；變成 None 時帶著最後一次的值收合。
pub fn reveal_some<T: Clone + 'static, V: 'static>(
    key: impl Into<ElementId>,
    value: Option<T>,
    window: &mut Window,
    cx: &mut Context<V>,
    content: impl FnOnce(T, &mut Window, &mut Context<V>) -> AnyElement,
) -> Option<Div> {
    let key = key.into();
    let open = value.is_some();
    let last = window.use_keyed_state(key.clone(), cx, |_, _| None::<T>);
    let shown = last.update(cx, |last, _| {
        if open {
            *last = value;
        }
        last.clone()
    });
    Reveal::new(key, open).smooth().show(window, cx, |window, cx| match shown {
        Some(value) => content(value, window, cx),
        None => div().into_any_element(),
    })
}

/// 列下面的錯誤訊息：出現與消失都展開收合。
pub fn reveal_error<V: 'static>(
    key: impl Into<ElementId>,
    message: Option<impl Into<SharedString>>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Option<Div> {
    let message: Option<SharedString> = message.map(Into::into);
    reveal_some(key, message, window, cx, |text, _, _| div().pb(px(10.)).child(field_error(text)).into_any_element())
}

// ───────────────────────── 按鈕 ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnKind {
    /// `.btn`：凸起的灰底。
    Default,
    /// `.btn--primary`：一個視圖最多一顆。
    Primary,
    /// `.btn--danger`：只給不可逆動作。
    Danger,
    /// `.btn--round`：32×32 圓鈕，純圖示。
    Round,
    /// 標題列的視窗鈕：透明底、hover 出底。
    Bare,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type IndexHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type ToggleHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type StepHandler = Rc<dyn Fn(i32, &mut Window, &mut App)>;
type PressHandler = Rc<dyn Fn(&mut App)>;

/// 膠囊按鈕（`.btn` 與其變體）。
#[derive(IntoElement)]
pub struct Btn {
    id: ElementId,
    kind: BtnKind,
    label: Option<SharedString>,
    icon: Option<Icon>,
    busy: bool,
    pressed: bool,
    disabled: bool,
    small: bool,
    tooltip: Option<SharedString>,
    control_area: Option<WindowControlArea>,
    on_click: Option<ClickHandler>,
}

impl Btn {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            kind: BtnKind::Default,
            label: None,
            icon: None,
            busy: false,
            pressed: false,
            disabled: false,
            small: false,
            tooltip: None,
            control_area: None,
            on_click: None,
        }
    }

    pub fn kind(mut self, kind: BtnKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn primary(self) -> Self {
        self.kind(BtnKind::Primary)
    }
    pub fn danger(self) -> Self {
        self.kind(BtnKind::Danger)
    }
    pub fn round(self) -> Self {
        self.kind(BtnKind::Round)
    }
    pub fn bare(self) -> Self {
        self.kind(BtnKind::Bare)
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// 按鈕內的忙碌小圖示。
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    /// 切換型按鈕的選中（反白）。
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// 28px 高（工具列、字幕上的小按鈕）。
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    pub fn control_area(mut self, area: WindowControlArea) -> Self {
        self.control_area = Some(area);
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// 提示框。用元素而不是純文字：gpui-component 的提示框只設字族，沒有中日文備援；包一層 `sans` 才會依介面語言
/// 選字型（日文用 Yu Gothic UI，不會用中文字形）。
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| {
        let text = text.clone();
        gpui_component::tooltip::Tooltip::element(move |_, _| sans(div()).child(text.clone())).build(window, cx)
    }
}

impl RenderOnce for Btn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (bg, bg_hover, fg, fg_hover, weight) = if self.pressed {
            (Some(INVERT_BG), brightness(INVERT_BG, 1.08), ON_INVERT, ON_INVERT, WEIGHT_SEMIBOLD)
        } else {
            match self.kind {
                BtnKind::Primary => (Some(PRIMARY), brightness(PRIMARY, 1.1), ON_PRIMARY, ON_PRIMARY, WEIGHT_SEMIBOLD),
                BtnKind::Danger => (Some(DANGER), brightness(DANGER, 1.1), ON_DANGER, ON_DANGER, WEIGHT_SEMIBOLD),
                BtnKind::Round => (Some(CONTROL_HOVER), BORDER_STRONG, TEXT, TEXT_STRONG, WEIGHT_MEDIUM),
                BtnKind::Bare => (None, CONTROL_HOVER, TEXT_DIM, TEXT_STRONG, WEIGHT_MEDIUM),
                BtnKind::Default => (Some(CONTROL_HOVER), BORDER_STRONG, TEXT_STRONG, TEXT_STRONG, WEIGHT_MEDIUM),
            }
        };
        let h = if self.small { 28.0 } else { BTN_H };
        let icon_only = self.label.is_none();
        let circle = icon_only && matches!(self.kind, BtnKind::Round | BtnKind::Bare);
        let disabled = self.disabled;
        let touch = window.with_id(self.id.clone(), |window| touch("touch", window, cx));
        let fg = if disabled { TEXT_DIM } else { anim::lerp_color(fg, fg_hover, touch.hover) };

        let mut el = div()
            .id(self.id)
            .group("st-btn")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(h))
            .rounded_full()
            .text_size(px(FS_SM))
            .font_weight(weight)
            .text_color(fg)
            .whitespace_nowrap();
        // 停用時多一圈框線，內距少 1：啟用、停用之間寬度不變，旁邊的東西才不會跳。
        let edge = if disabled { 1.0 } else { 0.0 };
        el = if circle {
            el.w(px(h))
        } else if icon_only {
            el.min_w(px(32.)).px(px(12. - edge))
        } else if self.icon.is_some() || self.busy {
            el.pl(px(12. - edge)).pr(px(14. - edge))
        } else {
            el.px(px(14. - edge))
        };

        if disabled {
            el = el
                .border_1()
                .border_dashed()
                .border_color(BORDER_STRONG)
                .opacity(0.6)
                .cursor_not_allowed();
        } else {
            // 底色層：絕對定位，按住時往內縮（代替 scale(.96)，不影響版面）。
            let inset_x = if circle { 1.0 } else { 2.0 };
            let bg = anim::lerp_rgba(bg.unwrap_or(Rgba { a: 0.0, ..bg_hover }), bg_hover, touch.hover);
            let layer = div()
                .id("bg")
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .rounded_full()
                .bg(bg)
                .group_active("st-btn", move |s| {
                    s.top(px(1.)).bottom(px(1.)).left(px(inset_x)).right(px(inset_x))
                });
            el = el.child(layer);
            let handler = self.on_click.clone();
            el = if self.control_area.is_some() {
                touch.hover_only().wrap(el.cursor_pointer())
            } else {
                touch.button(el, move |e, w, cx| {
                    if let Some(f) = handler.as_ref() {
                        f(e, w, cx);
                    }
                })
            };
        }

        if let Some(area) = self.control_area {
            el = el.window_control_area(area).occlude();
        }
        if let Some(text) = self.tooltip {
            el = el.tooltip(tooltip(text));
        }

        let icon_size = if self.small { 14.0 } else { ICON_SIZE };
        el.when(self.busy, |d| d.child(spinner("busy", icon_size, fg)))
            .when_some(self.icon.filter(|_| !self.busy), |d, i| d.child(icon(i, icon_size, fg)))
            .when_some(self.label, |d, l| d.child(div().relative().child(l)))
    }
}

// ───────────────────────── 分段控制 ─────────────────────────

struct SegAnim {
    target: usize,
    prev: usize,
    changed: Option<Instant>,
    from_l: f32,
    from_r: f32,
    /// 目前沒有選中項（膠囊不畫）。
    hidden: bool,
    /// 由「沒有選中」變成有選中的時間：膠囊原地淡入，不從舊位置滑過來。
    shown_at: Option<Instant>,
}

impl SegAnim {
    fn edges(&self, n: f32) -> (f32, f32) {
        let l1 = self.target as f32 / n;
        let r1 = (n - 1.0 - self.target as f32) / n;
        let Some(at) = self.changed else { return (l1, r1) };
        // 往右：右緣（前緣）0.7×、左緣 1.15×；往左相反。前緣先到，途中略拉長。
        let (ml, mr) = if self.target > self.prev { (1.15, 0.7) } else { (0.7, 1.15) };
        let tl = anim::progress(at, Duration::ZERO, anim::SEG_SLIDE.mul_f32(ml));
        let tr = anim::progress(at, Duration::ZERO, anim::SEG_SLIDE.mul_f32(mr));
        (
            anim::lerp(self.from_l, l1, anim::ease_out(tl)),
            anim::lerp(self.from_r, r1, anim::ease_out(tr)),
        )
    }

    fn animating(&self) -> bool {
        self.changed
            .is_some_and(|at| at.elapsed() < anim::dur(anim::SEG_SLIDE.mul_f32(1.2)))
            || self.shown_at.is_some_and(|at| at.elapsed() < anim::dur(anim::POP_FADE))
    }
}

/// 分段選擇器裡，名稱與後面小字標記的間距。
const SEG_TAG_GAP: f32 = 6.0;

/// 分段控制（`.seg`，第一層）：凹槽裡等寬膠囊，選中項是滑動的反白膠囊。
/// 也可以沒有選中項（例如字幕拖到自訂位置時的上／下），這時每一項都能點。
/// [`Seg::tag`] 可以在某一項的名稱後面加小字標記。
/// [`Seg::width`] 是最小寬度：最長的一項放不下時（英文、日文比中文長）整個加寬到放得下，字不會被裁掉。
#[derive(IntoElement)]
pub struct Seg {
    id: SharedString,
    items: Vec<SharedString>,
    selected: Option<usize>,
    /// 停用的項目（沒有列到的都能選）。
    disabled: Vec<usize>,
    /// 項目後面的小字標記（例如「推薦」）。
    tags: Vec<(usize, SharedString)>,
    mono: bool,
    width: Pixels,
    on_change: Option<IndexHandler>,
}

impl Seg {
    pub fn new(id: impl Into<SharedString>, items: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            selected: Some(0),
            disabled: Vec::new(),
            tags: Vec::new(),
            mono: false,
            width: px(0.),
            on_change: None,
        }
    }
    /// 在第 `ix` 項的名稱後面加一個小字標記。字色跟著那一項，選中與否都看得清楚。
    pub fn tag(mut self, ix: usize, text: impl Into<SharedString>) -> Self {
        self.tags.push((ix, text.into()));
        self
    }
    pub fn selected(mut self, ix: usize) -> Self {
        self.selected = Some(ix);
        self
    }
    /// `None`：沒有選中項。
    pub fn selected_opt(mut self, ix: Option<usize>) -> Self {
        self.selected = ix;
        self
    }
    pub fn disabled(mut self, items: Vec<usize>) -> Self {
        self.disabled = items;
        self
    }
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = px(w);
        self
    }
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// 每一項等寬時，最長那一項放得下的總寬：（最長的字＋左右內距 10）× 項數＋凹槽內距 3。
    /// `width` 比這窄時用這個寬。
    pub fn fit_width(&self, window: &Window) -> f32 {
        let (size, font) = if self.mono {
            (FS_XS, mono_font(WEIGHT_SEMIBOLD))
        } else {
            (FS_SM, sans_font(WEIGHT_SEMIBOLD))
        };
        let tag_width = |i: usize| {
            self.tags.iter().find(|(ix, _)| *ix == i).map_or(0.0, |(_, tag)| {
                SEG_TAG_GAP + text_width(window, tag, FS_XS, sans_font(WEIGHT_SEMIBOLD))
            })
        };
        let widest = self
            .items
            .iter()
            .enumerate()
            .map(|(i, t)| text_width(window, t, size, font.clone()) + tag_width(i))
            .fold(0.0, f32::max);
        // 每項多留 2px 給取整，免得剛好放不下而被裁。
        ((widest + 20.0 + 2.0) * self.items.len().max(1) as f32 + 6.0).ceil()
    }
}

impl RenderOnce for Seg {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let n = self.items.len().max(1);
        let sel = self.selected.map(|s| s.min(n - 1));
        let nf = n as f32;
        let fit = px(self.fit_width(window));
        let state = window.use_keyed_state(
            ElementId::Name(format!("{}-seg", self.id).into()),
            cx,
            |_, _| {
                let s = sel.unwrap_or(0);
                SegAnim {
                    target: s,
                    prev: s,
                    changed: None,
                    from_l: s as f32 / nf,
                    from_r: (nf - 1.0 - s as f32) / nf,
                    hidden: sel.is_none(),
                    shown_at: None,
                }
            },
        );
        let (l, r, prev, changed, shown_at, animating) = state.update(cx, |a, _| {
            match sel {
                None => a.hidden = true,
                Some(sel) if a.hidden => {
                    // 由沒有選中變成有：原地出現（淡入），不滑。
                    let now = Instant::now();
                    a.hidden = false;
                    a.target = sel;
                    a.prev = usize::MAX;
                    a.from_l = sel as f32 / nf;
                    a.from_r = (nf - 1.0 - sel as f32) / nf;
                    a.changed = Some(now);
                    a.shown_at = Some(now);
                }
                Some(sel) if a.target != sel => {
                    let (fl, fr) = a.edges(nf);
                    a.from_l = fl;
                    a.from_r = fr;
                    a.prev = a.target;
                    a.target = sel;
                    a.changed = Some(Instant::now());
                    a.shown_at = None;
                }
                Some(_) => {}
            }
            let (l, r) = a.edges(nf);
            (l, r, a.prev, a.changed, a.shown_at, a.animating())
        });
        if animating {
            window.request_animation_frame();
        }

        let capsule_opacity = shown_at
            .map(|at| anim::ease(anim::progress(at, Duration::ZERO, anim::POP_FADE)))
            .unwrap_or(1.0);
        // 選中的那一項被停用（例如換成不支援的模型）：膠囊變暗，不像可以用。
        let sel_off = fade(
            ElementId::Name(format!("{}-off", self.id).into()),
            sel.is_some_and(|s| self.disabled.contains(&s)),
            window,
            cx,
        );
        let capsule = sel.is_some().then(|| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(l))
                .right(relative(r))
                .rounded_full()
                .bg(anim::lerp_color(INVERT_BG, BORDER_STRONG, sel_off))
                .opacity(capsule_opacity)
        });

        let mut cells = Vec::with_capacity(n);
        for (i, label) in self.items.into_iter().enumerate() {
            let disabled = self.disabled.contains(&i);
            let touch = window.with_id(ElementId::Name(self.id.clone()), |window| touch(("cell", i), window, cx));
            let on = anim::lerp_color(ON_INVERT, TEXT_DIM, sel_off);
            let off = if disabled {
                BORDER_STRONG
            } else {
                anim::lerp_color(TEXT_DIM, TEXT_STRONG, touch.hover)
            };
            // 選中字色 160ms、延遲 60ms 等膠囊到位；剛離開的那項 160ms 變回暗色。
            let color = match changed {
                _ if sel.is_none() => off,
                Some(at) if Some(i) == sel => anim::lerp_color(
                    TEXT_DIM,
                    on,
                    anim::ease(anim::progress(at, Duration::from_millis(60), Duration::from_millis(160))),
                ),
                Some(at) if i == prev => anim::lerp_color(
                    on,
                    off,
                    anim::ease(anim::progress(at, Duration::ZERO, Duration::from_millis(160))),
                ),
                None if Some(i) == sel => on,
                _ => off,
            };
            let on_change = self.on_change.clone();
            let tag = self.tags.iter().find(|(ix, _)| *ix == i).map(|(_, tag)| tag.clone());
            let cell = div()
                .id(i)
                .flex()
                .flex_1()
                .min_w_0()
                .h(px(SEG_ITEM_H))
                .px(px(10.))
                .gap(px(SEG_TAG_GAP))
                .items_center()
                .justify_center()
                .rounded_full()
                .text_size(px(if self.mono { FS_XS } else { FS_SM }))
                .font_weight(WEIGHT_SEMIBOLD)
                .whitespace_nowrap()
                .text_color(color)
                .when(self.mono, mono)
                .child(label)
                // 標記比名稱小一級、淡一點：看得出是附註，不搶名稱。
                .children(tag.map(|tag| div().flex_none().text_size(px(FS_XS)).opacity(0.72).child(tag)));
            cells.push(if disabled {
                cell.cursor_not_allowed()
            } else {
                touch.button(
                    cell.when(Some(i) != sel, |d| d.active(|s| s.bg(CONTROL_HOVER))),
                    move |_, window, cx| {
                        if Some(i) != sel
                            && let Some(f) = on_change.as_ref()
                        {
                            f(i, window, cx);
                        }
                    },
                )
            });
        }

        div()
            .id(ElementId::Name(self.id.clone()))
            .flex_none()
            .p(px(3.))
            .rounded_full()
            .bg(CONTROL)
            .w(self.width.max(fit))
            .child(div().relative().flex().w_full().children(capsule).children(cells))
    }
}

// ───────────────────────── 開關 ─────────────────────────

struct SwitchAnim {
    on: bool,
    changed: Option<Instant>,
}

/// 開關（勾選一律畫成開關）：34×20，圓點 220ms 回彈、底色 180ms；按住時圓點拉寬 4px。
#[derive(IntoElement)]
pub struct Switch {
    id: SharedString,
    on: bool,
    disabled: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            disabled: false,
            on_toggle: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_toggle(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on;
        let state = window.use_keyed_state(
            ElementId::Name(format!("{}-switch", self.id).into()),
            cx,
            |_, _| SwitchAnim { on, changed: None },
        );
        let changed = state.update(cx, |a, _| {
            if a.on != on {
                a.on = on;
                a.changed = Some(Instant::now());
            }
            a.changed
        });
        let (knob_t, track_t) = match changed {
            Some(at) => (
                anim::ease_spring(anim::progress(at, Duration::ZERO, anim::SWITCH_KNOB)),
                anim::ease(anim::progress(at, Duration::ZERO, anim::SWITCH_TRACK)),
            ),
            None => (1.0, 1.0),
        };
        if changed.is_some_and(|at| at.elapsed() < anim::dur(anim::SWITCH_KNOB)) {
            window.request_animation_frame();
        }
        let touch = touch(ElementId::Name(format!("{}-touch", self.id).into()), window, cx);
        let (x0, x1) = if on { (3.0, 17.0) } else { (17.0, 3.0) };
        let x = anim::lerp(x0, x1, knob_t);
        let c_off = anim::lerp_color(CONTROL_HOVER, BORDER_STRONG, touch.hover);
        let c_on = anim::lerp_color(PRIMARY, brightness(PRIMARY, 1.1), touch.hover);
        let (k_off, k_on) = (TEXT_DIM, ON_PRIMARY);
        let (track, knob) = if on {
            (anim::lerp_color(c_off, c_on, track_t), anim::lerp_color(k_off, k_on, track_t))
        } else {
            (anim::lerp_color(c_on, c_off, track_t), anim::lerp_color(k_on, k_off, track_t))
        };

        let disabled = self.disabled;
        let toggle = self.on_toggle;
        let el = div()
            .id(ElementId::Name(self.id.clone()))
            .group("st-switch")
            .relative()
            .flex_none()
            .w(px(34.))
            .h(px(20.))
            .rounded_full();
        let el = if disabled {
            el.border_1().border_dashed().border_color(BORDER_STRONG).opacity(0.55).cursor_not_allowed()
        } else {
            touch.button(el.bg(track), move |_, window, cx| {
                if let Some(f) = toggle.as_ref() {
                    f(&!on, window, cx);
                }
            })
        };
        el.child(
            div()
                .id("knob")
                .absolute()
                .top(px(if disabled { 2. } else { 3. }))
                .left(px(if disabled { x - 1.0 } else { x }))
                .size(px(14.))
                .rounded_full()
                .bg(if disabled { BORDER_STRONG } else { knob })
                .when(!disabled, |d| {
                    d.group_active("st-switch", move |s| {
                        if on { s.w(px(18.)).left(px(13.)) } else { s.w(px(18.)) }
                    })
                }),
        )
    }
}

// ───────────────────────── 下拉按鈕 ─────────────────────────

/// 選單或「選擇模型」的按鈕：目前的值＋箭頭。開著時箭頭轉半圈。
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    value: SharedString,
    leading: Option<AnyElement>,
    open: bool,
    /// 開的是另一個畫面（箭頭朝右），不是下拉選單。
    screen: bool,
    /// 目前的值不是在這裡直接選的（變暗）。
    dim: bool,
    on_press: Option<PressHandler>,
    on_click: Option<ClickHandler>,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            leading: None,
            open: false,
            screen: false,
            dim: false,
            on_press: None,
            on_click: None,
        }
    }
    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    pub fn screen(mut self) -> Self {
        self.screen = true;
        self
    }
    pub fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }
    /// 滑鼠按下（比點擊早）：選單用來判斷「這一下剛把選單關掉」。
    pub fn on_press(mut self, f: impl Fn(&mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (touch, open) = window.with_id(self.id.clone(), |window| {
            let touch = touch("touch", window, cx);
            (touch, glide("open", if self.open { 1.0 } else { 0.0 }, anim::EXPAND, window, cx))
        });
        let (bg, fg) = if self.dim { (CONTROL, TEXT_DIM) } else { (CONTROL_HOVER, TEXT_STRONG) };
        let bg = anim::lerp_color(bg, BORDER_STRONG, touch.hover.max(open));
        let handler = self.on_click;
        let arrow = if self.screen {
            icon(Icon::ChevronRight, 14.0, TEXT_DIM)
        } else {
            icon(Icon::ChevronDown, 14.0, TEXT_DIM)
                .with_transformation(Transformation::rotate(percentage((open * 0.5).clamp(0.0, 1.0))))
        };
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(SPACE_2))
            .w(px(CONTROL_W))
            .h(px(BTN_H))
            .pl(px(14.))
            .pr(px(12.))
            .rounded_full()
            .bg(bg)
            .active(|s| s.bg(CONTROL))
            .text_size(px(FS_SM))
            .text_color(fg)
            .when_some(self.on_press, |d, f| d.on_mouse_down(MouseButton::Left, move |_, _, cx| f(cx)));
        touch
            .button(el, move |e, w, cx| {
                if let Some(f) = handler.as_ref() {
                    f(e, w, cx);
                }
            })
            .children(self.leading)
            .child(one_line(self.value).flex_1().min_w_0())
            .child(arrow)
    }
}

/// 展開箭頭：朝下，展開時轉半圈。
pub fn chevron(key: impl Into<ElementId>, open: bool, size: f32, window: &mut Window, cx: &mut App) -> Svg {
    let turn = glide(key, if open { 0.5 } else { 0.0 }, anim::EXPAND, window, cx);
    icon(Icon::ChevronDown, size, TEXT_DIM).with_transformation(Transformation::rotate(percentage(turn.clamp(0.0, 1.0))))
}

/// 一行放不下就以「…」結尾。不用 `truncate`：GPUI 不換行的文字量過一次就不會再照實際的寬截斷。
pub fn one_line(text: impl Into<SharedString>) -> Div {
    div().line_clamp(1).text_ellipsis().child(text.into())
}

// ───────────────────────── 供應商圖示 ─────────────────────────

/// 模型的供應商標誌（單色）；沒有標誌時是供應商名稱的第一個字，沒有供應商時是晶片圖示。
pub fn provider_glyph(model_id: &str, size: f32) -> AnyElement {
    let Some(slug) = provider::slug(model_id) else {
        return icon(Icon::Cpu, size, TEXT_DIM).into_any_element();
    };
    match provider::logo(slug) {
        Some(path) => svg().path(path).size(px(size)).flex_none().text_color(TEXT).into_any_element(),
        None => div()
            .flex_none()
            .text_size(px(size.min(FS_LG)))
            .font_weight(WEIGHT_SEMIBOLD)
            .text_color(TEXT_DIM)
            .child(provider::name(slug).chars().take(1).collect::<String>().to_uppercase())
            .into_any_element(),
    }
}

/// [`provider_glyph`] 放在圓角方塊裡。
pub fn provider_mark(model_id: &str, size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(8.))
        .bg(CONTROL)
        .child(provider_glyph(model_id, (size * 0.56).round()))
}

// ───────────────────────── 徽章、群組、列、錯誤 ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Default,
    /// 低調。
    Quiet,
}

/// `.badge`：膠囊、高 20、11px/600。
pub fn badge(text: impl Into<SharedString>, kind: BadgeKind) -> Div {
    let (bg, fg) = match kind {
        BadgeKind::Default => (CONTROL_HOVER, TEXT),
        BadgeKind::Quiet => (CONTROL, TEXT_DIM),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(SPACE_1))
        .h(px(20.))
        .px(px(8.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(FS_XS))
        .font_weight(WEIGHT_SEMIBOLD)
        .whitespace_nowrap()
        .child(text.into())
}

/// 進行中（主色的點）或暫停的標示，長得和 [`badge`] 一樣。
pub fn live_badge(text: impl Into<SharedString>, paused: bool) -> Div {
    let (bg, fg) = if paused { (CONTROL, TEXT_DIM) } else { (mix(PRIMARY, PANEL, 0.16), PRIMARY) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(20.))
        .px(px(8.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(FS_XS))
        .font_weight(WEIGHT_SEMIBOLD)
        .whitespace_nowrap()
        .child(live_mark(12.0, paused))
        .child(text.into())
}

/// 進行中的點（主色）或暫停的圖示，佔 `size` 見方。不會動：連續翻譯會開著很久，一直重畫會吃顯示卡。
pub fn live_mark(size: f32, paused: bool) -> AnyElement {
    if paused {
        return icon(Icon::CirclePause, size, TEXT_DIM).into_any_element();
    }
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .child(div().size(px((size * 0.5).round())).rounded_full().bg(PRIMARY))
        .into_any_element()
}

/// 群組標題列：左邊標題，後面可以接這一組的動作（靠右）。
pub fn group_title(text: impl Into<SharedString>) -> Div {
    div().flex().items_center().gap(px(SPACE_2)).min_h(px(BTN_H)).mb(px(SPACE_2)).child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(FS_LG))
            .font_weight(WEIGHT_SEMIBOLD)
            .text_color(TEXT_STRONG)
            .child(text.into()),
    )
}

/// 列標題。
pub fn row_label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(FS_MD)).font_weight(WEIGHT_MEDIUM).text_color(TEXT).child(text.into())
}

/// 一列設定：左邊標題，右邊控制項。上緣一條線和前一列（或群組標題）分開。
pub fn row(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(SPACE_4))
        .min_h(px(ROW_H))
        .py(px(6.))
        .border_t_1()
        .border_color(BORDER)
        .child(row_label(label).flex_1().min_w(px(64.)))
        .child(div().flex().flex_none().items_center().gap(px(SPACE_2)).child(control))
}

/// `.field-error`：12px、`--c-danger`。錯誤一定要有文字。
pub fn field_error(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(FS_SM))
        .line_height(relative(LH_TIGHT))
        .text_color(DANGER)
        .child(text.into())
}

/// `.alert--error`：圓角 16、危險色混入面板的不透明底。
pub fn alert_error(title: impl Into<SharedString>, body: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .gap(px(SPACE_2))
        .px(px(14.))
        .py(px(SPACE_3))
        .rounded(px(RADIUS_ITEM))
        .border_1()
        .border_color(danger_soft_border())
        .bg(danger_soft_bg())
        .text_size(px(FS_SM))
        .line_height(relative(LH_NORMAL))
        .text_color(TEXT)
        .child(div().pt(px(2.)).child(icon(Icon::CircleAlert, ICON_SIZE, DANGER)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(WEIGHT_BOLD).text_color(TEXT_STRONG).child(title.into()))
                .child(body.into()),
        )
}

/// 進度條：高 6 的膠囊軌道（`--c-control`）＋主色填滿 `fraction`（0–1）。不用漸層。
pub fn progress_bar(fraction: f32) -> Div {
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(CONTROL)
        .child(div().h_full().w(relative(f)).rounded_full().bg(PRIMARY))
}

// ───────────────────────── 骨架 ─────────────────────────

/// `.skeleton--line`：`--c-control` 純色、高 10、圓角 4，亮度 1 ↔ 1.45 脈動 1.3s。
/// `offset` 是脈動相位的錯開量（0–1），讓幾列不同步。
pub fn skeleton_line(id: impl Into<ElementId>, width: impl Into<Length>, offset: f32) -> AnyElement {
    let el = div()
        .h(px(10.))
        .w(width.into())
        .rounded(px(RADIUS_SM))
        .bg(CONTROL);
    if reduced_motion() {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(anim::SKELETON_PULSE).repeat(), move |d, t| {
        d.bg(brightness(CONTROL, anim::pulse_brightness(t + offset)))
    })
    .into_any_element()
}

/// 延遲淡入的容器（`.skeleton-veil`：120ms 後才在 160ms 內淡入，很快完成的載入不會閃骨架）。
pub fn veil(id: impl Into<ElementId>, child: impl IntoElement) -> AnyElement {
    let el = div().w_full().child(child);
    if reduced_motion() {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(Duration::from_millis(280)), |d, t| {
        let ms = t * 280.0;
        d.opacity(((ms - 120.0) / 160.0).clamp(0.0, 1.0))
    })
    .into_any_element()
}

// ───────────────────────── 長清單 ─────────────────────────

type RowRenderer = Box<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// 每列一樣高的長清單，放在別的捲動區裡（前後還可以接別的內容）：總高照列數算，但只排看得到的那幾列。
/// 清單自己要捲動的用 `uniform_list`。
pub struct LongList {
    id: ElementId,
    count: usize,
    row_h: f32,
    render: RowRenderer,
}

impl LongList {
    pub fn new(
        id: impl Into<ElementId>,
        count: usize,
        row_h: f32,
        render: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self { id: id.into(), count, row_h, render: Box::new(render) }
    }
}

/// 上緣在 `top`、每列高 `row_h` 的 `count` 列，落在 `view`（上緣、下緣）裡的是哪幾列。
fn rows_in_view(top: f32, row_h: f32, count: usize, view: (f32, f32)) -> std::ops::Range<usize> {
    let row = |y: f32| ((y - top) / row_h).max(0.0);
    let end = (row(view.1).ceil() as usize).min(count);
    (row(view.0).floor() as usize).min(end)..end
}

impl IntoElement for LongList {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for LongList {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style { flex_shrink: 0.0, ..Style::default() };
        style.size.width = relative(1.0).into();
        style.size.height = px(self.row_h * self.count as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let view = window.content_mask().bounds;
        let view = (f32::from(view.top()), f32::from(view.bottom()));
        let space = size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::Definite(px(self.row_h)));
        rows_in_view(f32::from(bounds.top()), self.row_h, self.count, view)
            .map(|index| {
                let mut row = (self.render)(index, window, cx);
                row.layout_as_root(space, window, cx);
                row.prepaint_at(bounds.origin + point(px(0.), px(index as f32 * self.row_h)), window, cx);
                row
            })
            .collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(window, cx);
        }
    }
}

// ───────────────────────── 輸入框 ─────────────────────────

/// 輸入框的外框：滑過出強框、焦點出主色框，都是漸變。疊在輸入框上，不擋滑鼠。
#[derive(IntoElement)]
struct FieldFrame {
    radius: Option<f32>,
    focused: bool,
}

impl RenderOnce for FieldFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let touch = touch("frame-touch", window, cx).hover_only();
        let focus = fade("frame-focus", self.focused, window, cx);
        let color = anim::lerp_rgba(Rgba { a: touch.hover, ..BORDER_STRONG }, PRIMARY, focus);
        let frame = div().id("frame").border_1().border_color(color).map(|d| match self.radius {
            Some(r) => d.rounded(px(r)),
            None => d.rounded_full(),
        });
        touch.wrap(frame).absolute().top_0().left_0().size_full()
    }
}

/// `.input`：膠囊、`--c-control` 底、高 34、12px；滑過出強框、焦點出主色框。
pub fn text_field(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(px(SPACE_2))
        .h(px(INPUT_H))
        .px(px(15.))
        .rounded_full()
        .bg(CONTROL)
        .text_size(px(FS_SM))
        .child(FieldFrame { radius: None, focused })
        .child(
            Input::new(state)
                .appearance(false)
                .text_size(px(FS_SM))
                .px_0()
                .py_0(),
        )
}

/// 多行輸入（`textarea.input`）：圓角 18、一般字型、行高 normal。
pub fn text_area(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    height: f32,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    div()
        .id(id)
        .relative()
        .flex()
        .h(px(height))
        .px(px(15.))
        .py(px(11.))
        .rounded(px(RADIUS_POP))
        .bg(CONTROL)
        .text_size(px(FS_SM))
        .line_height(relative(LH_NORMAL))
        .child(FieldFrame { radius: Some(RADIUS_POP), focused })
        .child(
            Input::new(state)
                .appearance(false)
                .h_full()
                .text_size(px(FS_SM))
                .px_0()
                .py_0(),
        )
}

// ───────────────────────── 數值步進（NumberField 的精簡版） ─────────────────────────

/// `.btn-group` 凹槽：[−] 值 [+]。值用等寬字、固定欄寬避免抖動。
#[derive(IntoElement)]
pub struct Stepper {
    id: SharedString,
    value: SharedString,
    can_dec: bool,
    can_inc: bool,
    on_step: Option<StepHandler>,
}

impl Stepper {
    /// `can_dec`／`can_inc`：還能不能再減、再加；兩個都不能就是停用。
    pub fn new(id: impl Into<SharedString>, value: impl Into<SharedString>, can_dec: bool, can_inc: bool) -> Self {
        Self { id: id.into(), value: value.into(), can_dec, can_inc, on_step: None }
    }
    pub fn on_step(mut self, f: impl Fn(i32, &mut Window, &mut App) + 'static) -> Self {
        self.on_step = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut button = |dir: i32, enabled: bool| {
            let id = ElementId::Name(format!("{}-{dir}", self.id).into());
            let touch = window.with_id(id.clone(), |window| touch("touch", window, cx));
            let el = div()
                .id(id)
                .group("st-step")
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded_full();
            let el = if enabled {
                let on_step = self.on_step.clone();
                let bg = Rgba { a: touch.hover, ..CONTROL_HOVER };
                let layer = div()
                    .id("bg")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .rounded_full()
                    .bg(bg)
                    .group_active("st-step", |s| {
                        s.bg(BORDER_STRONG).top(px(1.)).bottom(px(1.)).left(px(1.)).right(px(1.))
                    });
                touch.button(el.child(layer), move |_, w, cx| {
                    if let Some(f) = on_step.as_ref() {
                        f(dir, w, cx);
                    }
                })
            } else {
                el.opacity(0.45).cursor_not_allowed()
            };
            el.child(icon(if dir < 0 { Icon::Minus } else { Icon::Plus }, 14.0, TEXT))
        };
        let dec = button(-1, self.can_dec);
        let inc = button(1, self.can_inc);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .bg(CONTROL)
            .when(!self.can_dec && !self.can_inc, |d| d.opacity(0.6))
            .child(dec)
            .child(
                mono(div())
                    .min_w(px(72.))
                    .text_center()
                    .text_size(px(FS_SM))
                    .text_color(TEXT_STRONG)
                    .child(self.value),
            )
            .child(inc)
    }
}

// ───────────────────────── 標題列 ─────────────────────────

fn native_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// 無原生標題列的視窗自己畫的標題列：左邊是拖曳區（`left`，不可互動），右邊是按鈕與最小化、關閉。
pub fn title_bar(left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(48.))
        .pr(px(SPACE_2))
        .gap(px(SPACE_2))
        .border_b_1()
        .border_color(BORDER)
        .child(
            div()
                .id("drag")
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(px(10.))
                .pl(px(SPACE_4))
                .window_control_area(WindowControlArea::Drag)
                // 視圖根元素可聚焦，GPUI 會在按下時 prevent_default，Windows 的 HTCAPTION 預設拖曳因此失效；
                // 這裡自己啟動原生的移動迴圈。
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 1
                        && let Some(hwnd) = native_hwnd(window)
                    {
                        st_platform::begin_window_drag(hwnd);
                    }
                })
                .child(left),
        )
        .child(div().flex().flex_none().items_center().gap(px(SPACE_1)).child(right))
}

/// 標誌與字標的圖層。
pub const BRAND_LAYERS: [&str; 5] = [
    "brand/mark-frame.svg",
    "brand/mark-bar.svg",
    "brand/mark-cue.svg",
    "brand/wordmark-letters.svg",
    "brand/wordmark-dot.svg",
];

/// 標題列左上角的標誌（沒有執行檔圖示的底色方塊）與字標「Piculet」。放不下時只有標誌。
/// 字標畫在 1px 的格線上（大寫高 12、筆畫 2），照這個大小用才清楚，不要縮放。
pub fn brand(wordmark: bool) -> Div {
    let [frame, bar, cue, letters, dot] = BRAND_LAYERS;
    let stack = |w: f32, h: f32, layers: &[(&'static str, Rgba)]| {
        div().relative().flex_none().w(px(w)).h(px(h)).children(
            layers
                .iter()
                .map(|(path, color)| svg().path(*path).absolute().top_0().left_0().size_full().text_color(*color)),
        )
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(9.))
        .child(stack(20.0, 20.0, &[(frame, PRIMARY), (bar, TEXT), (cue, ACCENT)]))
        .when(wordmark, |d| d.child(stack(56.0, 16.0, &[(letters, TEXT), (dot, ACCENT)])))
}

/// 最小化與關閉（系統處理點擊；主程式會把關閉改成隱藏視窗）。
pub fn window_buttons() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(
            Btn::new("win-min")
                .bare()
                .icon(Icon::Minus)
                .control_area(WindowControlArea::Min),
        )
        .child(
            Btn::new("win-close")
                .bare()
                .icon(Icon::X)
                .control_area(WindowControlArea::Close),
        )
}

/// 快捷鍵標記（等寬字、低調膠囊）。
pub fn kbd(text: impl Into<SharedString>) -> Div {
    mono(div())
        .flex()
        .flex_none()
        .items_center()
        .h(px(22.))
        .px(px(8.))
        .rounded_full()
        .bg(CONTROL)
        .text_size(px(FS_XS))
        .text_color(TEXT)
        .whitespace_nowrap()
        .child(text.into())
}

/// 已複製之類的短暫回饋：記住時間，過了就消失。
#[derive(Clone, Copy, Debug, Default)]
pub struct Flash(Option<Instant>);

impl Flash {
    pub fn trigger(&mut self) {
        self.0 = Some(Instant::now());
    }
    pub fn active(&self, d: Duration) -> bool {
        self.0.is_some_and(|t| t.elapsed() < d)
    }
}

#[cfg(test)]
mod tests {
    // 不用 `use super::*`：會把 gpui 的 `test` 巨集帶進來蓋掉標準的 `#[test]`。
    use super::{RevealState, rows_in_view};
    use gpui::{px, size};
    use std::time::{Duration, Instant};

    #[test]
    fn long_list_lays_out_only_what_is_visible() {
        // 捲到中間：上緣在可見範圍上方 1000，一列 44。
        assert_eq!(rows_in_view(-900.0, 44.0, 300, (100.0, 500.0)), 22..32);
        assert_eq!(rows_in_view(100.0, 44.0, 300, (100.0, 500.0)), 0..10);
        assert_eq!(rows_in_view(100.0, 44.0, 3, (100.0, 500.0)), 0..3, "比可見範圍短");
        assert!(rows_in_view(600.0, 44.0, 300, (100.0, 500.0)).is_empty(), "還沒捲到");
        assert!(rows_in_view(-5000.0, 44.0, 10, (100.0, 500.0)).is_empty(), "已經捲過");
    }

    /// 已經動了 `ms` 毫秒。
    fn ago(ms: u64) -> Option<Instant> {
        Instant::now().checked_sub(Duration::from_millis(ms))
    }

    #[test]
    fn reveal_waits_for_the_first_measurement() {
        let mut s = RevealState::new(false);
        assert!(!s.moving());
        s.set_open(true);
        // 還不知道多高：先以 0 高畫一格。
        assert!(s.waiting && s.moving());
        assert_eq!(s.current(), (0.0, 0.0));
        assert!(s.measured(size(px(300.), px(120.)), false));
        assert!(!s.waiting && s.moving());
        s.start = ago(1000);
        s.set_open(true);
        assert!(!s.moving());
        assert_eq!(s.current(), (120.0, 1.0));
    }

    #[test]
    fn reveal_reverses_from_where_it_is() {
        let mut s = RevealState::new(true);
        s.measured(size(px(300.), px(100.)), false);
        s.set_open(false);
        s.start = ago(60);
        let (mid, _) = s.current();
        assert!(mid > 0.0 && mid < 100.0, "{mid}");
        s.set_open(true);
        assert!((s.from_h - mid).abs() < 5.0, "從 {} 接著走，不是從頭", s.from_h);
        s.start = ago(1000);
        s.set_open(true);
        assert_eq!(s.current(), (100.0, 1.0));
    }

    #[test]
    fn reveal_first_shown_open_does_not_animate() {
        let mut s = RevealState::new(true);
        s.set_open(true);
        assert!(!s.moving());
        assert!(!s.measured(size(px(300.), px(80.)), true));
        assert!(!s.moving());
    }

    #[test]
    fn reveal_follows_content_height_but_not_wrapping() {
        let mut s = RevealState::new(true);
        s.measured(size(px(300.), px(80.)), true);
        // 內容變高：平順跟上。
        s.measured(size(px(300.), px(160.)), true);
        assert!(s.moving() && (s.from_h - 80.0).abs() < 0.1);
        // 視窗變寬造成的換行：直接到位。
        let mut s = RevealState::new(true);
        s.measured(size(px(300.), px(80.)), true);
        s.measured(size(px(500.), px(60.)), true);
        assert!(!s.moving());
        assert_eq!(s.current(), (60.0, 1.0));
    }
}
