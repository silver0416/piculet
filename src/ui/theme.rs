//! 設計 tokens：顏色、字級、間距、圓角（深色）。
//!
//! 只有這一套主題。元件裡不寫十六進位色，一律用這裡的常數；需要「淡一階的同色」用 [`mix`]
//! （等同 CSS 的 `color-mix(in srgb, A N%, B)`，結果仍是不透明純色）。

use std::sync::OnceLock;

use gpui::{App, BoxShadow, FontWeight, Hsla, Rgba, SharedString, Styled, point, px, transparent_black};
use gpui_component::Theme;
use st_i18n::Lang;

// ───────────────────────── 顏色 ─────────────────────────

/// `#rrggbb` → 不透明的 [`Rgba`]（const，給 token 用）。
pub const fn hex(h: u32) -> Rgba {
    Rgba {
        r: ((h >> 16) & 0xff) as f32 / 255.0,
        g: ((h >> 8) & 0xff) as f32 / 255.0,
        b: (h & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

/// `--c-bg`：視窗最底層。
pub const BG: Rgba = hex(0x0b0d11);
/// `--c-panel`：面板、對話框、浮出選單的底。
pub const PANEL: Rgba = hex(0x14181e);
/// `--c-control`：輸入框、凹槽、列 hover、骨架。
pub const CONTROL: Rgba = hex(0x1e242d);
/// `--c-control-hover`：一般按鈕底、徽章底、選中列底、軌道底。
pub const CONTROL_HOVER: Rgba = hex(0x272f3a);
/// `--c-border`：面板與分隔線。
pub const BORDER: Rgba = hex(0x2b323d);
/// `--c-border-strong`：hover 外框、停用虛線框。
pub const BORDER_STRONG: Rgba = hex(0x3d4756);
/// `--c-text`：內文。
pub const TEXT: Rgba = hex(0xe9edf4);
/// `--c-text-dim`：次要與提示。
pub const TEXT_DIM: Rgba = hex(0x9ba6b6);
/// `--c-text-strong`：標題與按鈕字。
pub const TEXT_STRONG: Rgba = hex(0xffffff);
/// `--c-accent`：強調（琥珀）。
pub const ACCENT: Rgba = hex(0xf0b429);
/// `--c-danger`：錯誤。
pub const DANGER: Rgba = hex(0xef5f78);
/// `--c-primary`：主要動作、選中的開關。
pub const PRIMARY: Rgba = hex(0x4fb8f5);
/// `--c-on-primary`：主色上的字。
pub const ON_PRIMARY: Rgba = hex(0x0b0d11);
/// `--c-on-danger`：危險色上的字。
pub const ON_DANGER: Rgba = hex(0x0b0d11);
/// `--c-invert-bg`：反白選中（分段控制、按下的切換鈕）。
pub const INVERT_BG: Rgba = hex(0xe9edf4);
/// `--c-on-invert`：反白上的字。
pub const ON_INVERT: Rgba = hex(0x0b0d11);
/// `--c-focus`：鍵盤焦點外框。
pub const FOCUS: Rgba = hex(0x8fd2ff);
/// 全透明字幕在滑過或按住時暫時畫的外框（`#FFD43B`）。
pub const FRAME_YELLOW: Rgba = hex(0xffd43b);

/// 陰影顏色：深色主題一律純黑、不透明（app.css 的 `#000000`）。
const SHADOW_BLACK: Rgba = hex(0x000000);

/// `color-mix(in srgb, a N%, b)`：`amount` 是 a 的比例（0–1）。
pub fn mix(a: Rgba, b: Rgba, amount: f32) -> Rgba {
    let t = amount.clamp(0.0, 1.0);
    Rgba {
        r: a.r * t + b.r * (1.0 - t),
        g: a.g * t + b.g * (1.0 - t),
        b: a.b * t + b.b * (1.0 - t),
        a: 1.0,
    }
}

/// 面板底色帶使用者設定的背景不透明度（字幕與回應視窗）。只有「底色」用這個；
/// 文字、圖示、按鈕、badge、框線等內容一律維持完全不透明，確保可讀。
pub fn panel_bg(opacity: f32) -> Rgba {
    Rgba {
        a: opacity.clamp(0.0, 1.0),
        ..PANEL
    }
}

/// `filter: brightness(f)`：RGB 乘上倍率（骨架脈動、主色鈕 hover 用）。
pub fn brightness(c: Rgba, f: f32) -> Rgba {
    Rgba {
        r: (c.r * f).min(1.0),
        g: (c.g * f).min(1.0),
        b: (c.b * f).min(1.0),
        a: c.a,
    }
}

/// `.alert--error` 的底：危險色 14% 混入面板。
pub fn danger_soft_bg() -> Rgba {
    mix(DANGER, PANEL, 0.14)
}

/// `.alert--error` 的框：危險色 45% 混入面板。
pub fn danger_soft_border() -> Rgba {
    mix(DANGER, PANEL, 0.45)
}

/// 文字選取的底色（主色混入控制項底，不透明）。
pub fn selection() -> Rgba {
    mix(PRIMARY, CONTROL, 0.38)
}

// ───────────────────────── 間距、字級、圓角 ─────────────────────────

/// `--space-1…6`
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_5: f32 = 24.0;
pub const SPACE_6: f32 = 32.0;

/// `--fs-xs…xl`
pub const FS_XS: f32 = 11.0;
pub const FS_SM: f32 = 12.0;
pub const FS_MD: f32 = 13.0;
pub const FS_LG: f32 = 15.0;
pub const FS_XL: f32 = 19.0;

/// `--lh-tight`／`--lh-normal`（倍率）。
pub const LH_TIGHT: f32 = 1.35;
pub const LH_NORMAL: f32 = 1.6;

/// `--radius-*`
pub const RADIUS_SM: f32 = 4.0;
#[allow(dead_code)]
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_ITEM: f32 = 16.0;
pub const RADIUS_POP: f32 = 18.0;
pub const RADIUS_DIALOG: f32 = 24.0;

/// 控制項內部尺寸（和 app.css 同類元件一致）。
pub const BTN_H: f32 = 32.0;
pub const INPUT_H: f32 = 34.0;
pub const SEG_ITEM_H: f32 = 28.0;
pub const ICON_SIZE: f32 = 15.0;
/// 一列設定的最小高度。
pub const ROW_H: f32 = 48.0;
/// 列右邊的下拉按鈕與輸入框一律這麼寬，對齊成一欄。
pub const CONTROL_W: f32 = 280.0;

pub const WEIGHT_NORMAL: FontWeight = FontWeight::NORMAL;
pub const WEIGHT_MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const WEIGHT_SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
pub const WEIGHT_BOLD: FontWeight = FontWeight::BOLD;

// ───────────────────────── 字型 ─────────────────────────

/// `--font-sans`（classic）：Segoe UI，中日文退到 [`cjk_fallbacks`]（依介面語言）。
pub const FONT_SANS: &str = "Segoe UI";
/// `--font-mono`：數字、時間、模型 id。
pub const FONT_MONO: &str = "Cascadia Mono";

/// 中日文的備援字型，依目前介面語言：同一個字在正體、簡體、日文的寫法不同，
/// 先用該語言的字型才不會出現別的語言的字形。英文用正體那一套。
fn cjk_fallbacks() -> [&'static str; 4] {
    match st_i18n::current() {
        Lang::ZhCn => ["Microsoft YaHei UI", "Microsoft YaHei", "Microsoft JhengHei UI", "Yu Gothic UI"],
        Lang::Ja => ["Yu Gothic UI", "Meiryo UI", "Meiryo", "Microsoft JhengHei UI"],
        Lang::ZhTw | Lang::En => ["Microsoft JhengHei UI", "Microsoft JhengHei", "Microsoft YaHei UI", "Yu Gothic UI"],
    }
}

fn sans_fallbacks() -> gpui::FontFallbacks {
    gpui::FontFallbacks::from_fonts(cjk_fallbacks().into_iter().map(String::from).collect())
}

fn mono_fallbacks() -> gpui::FontFallbacks {
    let fonts = std::iter::once("Consolas").chain(cjk_fallbacks()).map(String::from).collect();
    gpui::FontFallbacks::from_fonts(fonts)
}

/// 內文字型（含中文備援）。只改字族，不動字重。
pub fn sans<E: Styled>(mut e: E) -> E {
    let t = e.text_style().get_or_insert_with(Default::default);
    t.font_family = Some(FONT_SANS.into());
    t.font_fallbacks = Some(sans_fallbacks());
    e
}

/// 等寬字型（`.mono`）：數字、秒數、尺寸、模型 id、快捷鍵。
pub fn mono<E: Styled>(mut e: E) -> E {
    let t = e.text_style().get_or_insert_with(Default::default);
    t.font_family = Some(FONT_MONO.into());
    t.font_fallbacks = Some(mono_fallbacks());
    e
}

/// 文字排版用的 [`gpui::Font`]（量字寬時用）。
pub fn sans_font(weight: FontWeight) -> gpui::Font {
    family_font("", weight)
}

/// 和 [`mono`] 同一個字型的 [`gpui::Font`]（量字寬時用）。
pub fn mono_font(weight: FontWeight) -> gpui::Font {
    gpui::Font {
        family: FONT_MONO.into(),
        features: Default::default(),
        fallbacks: Some(mono_fallbacks()),
        weight,
        style: Default::default(),
    }
}

/// 使用者選的字族（字幕）：空字串＝`FONT_SANS`。
pub fn family_or_sans(family: &str) -> SharedString {
    let family = family.trim();
    if family.is_empty() { FONT_SANS.into() } else { SharedString::from(family.to_string()) }
}

/// 套用使用者選的字族（空字串＝`FONT_SANS`），一樣保留中日文備援：選了沒有中文字的字型，中文退到 [`cjk_fallbacks`]。
pub fn with_family<E: Styled>(mut e: E, family: &str) -> E {
    let t = e.text_style().get_or_insert_with(Default::default);
    t.font_family = Some(family_or_sans(family));
    t.font_fallbacks = Some(sans_fallbacks());
    e
}

/// 和 [`with_family`] 同一個字型的 [`gpui::Font`]（量行數與寬度用，換行才會和畫出來的一致）。
pub fn family_font(family: &str, weight: FontWeight) -> gpui::Font {
    gpui::Font {
        family: family_or_sans(family),
        features: Default::default(),
        fallbacks: Some(sans_fallbacks()),
        weight,
        style: Default::default(),
    }
}

/// 設定裡的 "#RRGGBB"／"#RRGGBBAA" → 顏色；解析不了用 `fallback`。
pub fn hex_color(s: &str, fallback: Rgba) -> Rgba {
    match st_config::parse_hex_color(s) {
        Some([r, g, b, a]) => Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        },
        None => fallback,
    }
}

/// 打字機漸變的起點：往面板底色混暗（和 `TEXT_DIM` 對 `TEXT` 的比例差不多），保留原本的透明度。
pub fn dim_text(c: Rgba) -> Rgba {
    Rgba { a: c.a, ..mix(c, PANEL, 0.66) }
}

// ───────────────────────── 陰影 ─────────────────────────

/// `blur` 是 CSS 的模糊半徑。CSS 的模糊半徑是 2σ，GPUI 的 `blur_radius` 直接當 σ 用（shaders.hlsl），所以除以 2。
fn shadow(y: f32, blur: f32, color: Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur / 2.0),
        spread_radius: px(0.),
    }]
}

/// `--shadow-pop`：0 12px 32px #000。
pub fn shadow_pop() -> Vec<BoxShadow> {
    shadow(12.0, 32.0, SHADOW_BLACK)
}

/// `--shadow-dialog`：0 24px 64px #000。目前沒有地方用：字幕視窗用視窗區域裁切，陰影會被切掉，所以字幕不畫陰影。
#[allow(dead_code)]
pub fn shadow_dialog() -> Vec<BoxShadow> {
    shadow(24.0, 64.0, SHADOW_BLACK)
}

pub fn to_hsla(c: Rgba) -> Hsla {
    c.into()
}

// ───────────────────────── 減少動態效果 ─────────────────────────

/// 系統設定「動畫效果」關閉時為 true（Windows：SPI_GETCLIENTAREAANIMATION）。
/// 對應 CSS 的 `prefers-reduced-motion: reduce`：轉場縮成 0、無限動畫停住。
pub fn reduced_motion() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        if std::env::var_os("PICULET_REDUCED_MOTION").is_some() {
            return true;
        }
        // 測試不看這台電腦的設定：Windows Server（CI）預設關閉動畫。
        !cfg!(test) && system_reduced_motion()
    })
}

#[cfg(windows)]
fn system_reduced_motion() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
    }
    let mut enabled: i32 = 1;
    // SAFETY：SPI_GETCLIENTAREAANIMATION 把一個 BOOL 寫進 pv 指向的 i32。
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    ok != 0 && enabled == 0
}

#[cfg(not(windows))]
fn system_reduced_motion() -> bool {
    false
}

// ───────────────────────── gpui-component 主題 ─────────────────────────

/// 把 gpui_component 的全域 Theme 換成我們的 tokens（只有深色一套）。
/// 我們的元件大多自己畫；這裡主要影響 `Root` 的底色與文字輸入框（文字、提示字、游標、選取）。
pub fn apply(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.mode = gpui_component::ThemeMode::Dark;
    theme.font_family = FONT_SANS.into();
    theme.font_size = px(FS_MD);
    theme.mono_font_family = FONT_MONO.into();
    theme.mono_font_size = px(FS_SM);
    // 輸入框外觀是我們自己畫的膠囊（`appearance(false)`），用不到 theme.radius；
    // 它只剩 gpui-component 內建彈出選單（輸入框右鍵選單）的圓角在用，設成 999 會把選單裁成圓形。
    theme.radius = px(RADIUS_POP);
    theme.radius_lg = px(RADIUS_POP);
    theme.shadow = false;

    let c = |v: Rgba| -> Hsla { v.into() };
    let colors = &mut theme.colors;
    colors.background = c(PANEL);
    colors.foreground = c(TEXT_STRONG);
    colors.border = c(BORDER);
    colors.input = c(BORDER_STRONG);
    colors.ring = c(FOCUS);
    colors.caret = c(PRIMARY);
    colors.selection = c(selection());
    colors.muted = c(CONTROL);
    colors.muted_foreground = c(TEXT_DIM);
    colors.primary = c(PRIMARY);
    colors.primary_hover = c(brightness(PRIMARY, 1.1));
    colors.primary_active = c(PRIMARY);
    colors.primary_foreground = c(ON_PRIMARY);
    colors.secondary = c(CONTROL_HOVER);
    colors.secondary_hover = c(BORDER_STRONG);
    colors.secondary_active = c(BORDER_STRONG);
    colors.secondary_foreground = c(TEXT_STRONG);
    colors.accent = c(CONTROL);
    colors.accent_foreground = c(TEXT);
    colors.danger = c(DANGER);
    colors.danger_hover = c(brightness(DANGER, 1.1));
    colors.danger_active = c(DANGER);
    colors.danger_foreground = c(ON_DANGER);
    colors.popover = c(PANEL);
    colors.popover_foreground = c(TEXT);
    colors.list = c(PANEL);
    colors.list_hover = c(CONTROL);
    colors.list_active = c(CONTROL_HOVER);
    colors.list_active_border = c(BORDER_STRONG);
    // 捲軸軌道透明：在不透明面板上看起來一樣；背景半透明時不會多出一條不透明的直條。
    colors.scrollbar = transparent_black();
    colors.scrollbar_thumb = c(BORDER_STRONG);
    colors.scrollbar_thumb_hover = c(TEXT_DIM);
    colors.skeleton = c(CONTROL);
    colors.switch = c(CONTROL_HOVER);
    colors.switch_thumb = c(TEXT_DIM);
    colors.window_border = c(BORDER);
    colors.title_bar = c(PANEL);
    colors.title_bar_border = c(BORDER);
    colors.overlay = c(BG);
}
