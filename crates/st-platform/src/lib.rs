//! Windows 平台整合：螢幕擷取、全域快捷鍵、系統匣、視窗小工具、開機自動啟動、單一實例。
//!
//! 只需支援 Windows 10 2004+／Windows 11；非 Windows 平台可以回傳 PlatformError::Unsupported。
//! 所有座標都是「實體像素」、螢幕座標（虛擬桌面，可能為負）。

use st_i18n::tr;
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod foreground;
mod hotkey;
#[cfg(windows)]
mod installed_version;
#[cfg(windows)]
mod region;
#[cfg(windows)]
mod service;
#[cfg(windows)]
mod win32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformError {
    /// 快捷鍵字串無法解析。訊息要能直接給使用者看。
    InvalidHotkey(String),
    /// RegisterHotKey 失敗（多半是被別的程式占用）。
    HotkeyInUse(String),
    Capture(String),
    RegionOutsideDesktop,
    DesktopLocked,
    Tray(String),
    Registry(String),
    Unsupported,
    Other(String),
}

impl fmt::Display for PlatformError {
    /// 使用目前介面語言顯示錯誤訊息。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHotkey(key) => tr!(
                zh_tw: write!(f, "無法使用快捷鍵「{key}」，請設定含修飾鍵的組合或使用 F1–F24"),
                zh_cn: write!(f, "无法使用快捷键“{key}”，请设置含修饰键的组合或使用 F1–F24"),
                ja: write!(f, "ショートカットキー「{key}」は使用できません。修飾キーとの組み合わせか、F1–F24 を指定してください。"),
                en: write!(f, "Shortcut \"{key}\" cannot be used. Choose a combination with a modifier key or use F1–F24."),
            ),
            Self::HotkeyInUse(key) => tr!(
                zh_tw: write!(f, "無法註冊快捷鍵「{key}」，可能已被其他程式或系統占用"),
                zh_cn: write!(f, "无法注册快捷键“{key}”，可能已被其他程序或系统占用"),
                ja: write!(f, "ショートカットキー「{key}」を登録できません。別のアプリやシステムが使用している可能性があります。"),
                en: write!(f, "Could not register shortcut \"{key}\". Another app or Windows may already be using it."),
            ),
            Self::Capture(message) => tr!(
                zh_tw: write!(f, "無法擷取螢幕：{message}"),
                zh_cn: write!(f, "无法截取屏幕：{message}"),
                ja: write!(f, "画面をキャプチャできません：{message}"),
                en: write!(f, "Could not capture the screen: {message}"),
            ),
            Self::RegionOutsideDesktop => f.write_str(tr!(
                zh_tw: "指定範圍不在任何螢幕內",
                zh_cn: "指定区域不在任何屏幕内",
                ja: "指定した範囲はどの画面にも含まれていません",
                en: "The selected region is outside all displays",
            )),
            Self::DesktopLocked => f.write_str(tr!(
                zh_tw: "Windows 畫面已鎖定",
                zh_cn: "Windows 屏幕已锁定",
                ja: "Windows の画面がロックされています",
                en: "The Windows screen is locked",
            )),
            Self::Tray(message) => tr!(
                zh_tw: write!(f, "無法操作系統匣：{message}"),
                zh_cn: write!(f, "无法操作系统托盘：{message}"),
                ja: write!(f, "通知領域を操作できません：{message}"),
                en: write!(f, "Could not access the system tray: {message}"),
            ),
            Self::Registry(message) => tr!(
                zh_tw: write!(f, "無法存取開機自動啟動設定：{message}"),
                zh_cn: write!(f, "无法访问“开机时自动启动”设置：{message}"),
                ja: write!(f, "「Windows の起動時に自動起動」の設定にアクセスできません：{message}"),
                en: write!(f, "Could not access launch at startup settings: {message}"),
            ),
            Self::Unsupported => f.write_str(tr!(
                zh_tw: "此功能需要 Windows 10 2004 或更新版本",
                zh_cn: "此功能需要 Windows 10 2004 或更高版本",
                ja: "この機能には Windows 10 バージョン 2004 以降が必要です。",
                en: "This feature requires Windows 10 version 2004 or later",
            )),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PlatformError {}

// ───────────────────────── 螢幕擷取 ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// 整個螢幕範圍。
    pub bounds: ScreenRect,
    /// 扣掉工作列後的可用範圍。
    pub work_area: ScreenRect,
    /// DPI 縮放（96 DPI = 1.0）。
    pub scale_factor: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureOptions {
    /// 長邊縮到不超過這個像素數；0 表示不縮。縮圖用高品質濾鏡（例如 Lanczos3 或 CatmullRom）。
    pub max_edge: u32,
    /// JPEG 品質 1–100；0 表示輸出 PNG。
    pub jpeg_quality: u8,
    /// 同時保留未縮圖的 BGRA 像素供本機文字辨識。
    pub keep_pixels: bool,
}

/// 原始擷取解析度的 BGRA，alpha 一律 255，每列 `width * 4` 位元組，沒有 padding。
#[derive(Clone, Debug)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// 無縮圖、未編碼的原始擷取。BGRA 依列排列，alpha 為 255。
#[derive(Debug)]
pub struct RegionFrame {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// 實際擷取的實體螢幕座標。
    pub rect: ScreenRect,
    pub captured_at: Instant,
}

/// 在建立它的執行緒重複使用桌面 DC 與 DIB。
pub struct RegionSource {
    #[cfg(windows)]
    inner: capture::RawRegionSource,
}

/// 建立固定範圍的原始像素來源。每次擷取都重新確認範圍和桌面狀態。
pub fn open_region_source(rect: ScreenRect) -> Result<RegionSource, PlatformError> {
    #[cfg(windows)]
    {
        if rect.width == 0 || rect.height == 0 {
            return Err(PlatformError::RegionOutsideDesktop);
        }
        Ok(RegionSource {
            inner: capture::RawRegionSource::new(rect),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = rect;
        Err(PlatformError::Unsupported)
    }
}

impl RegionSource {
    /// 等待到指定取樣時間再擷取。傳入現在或已過去的時間會立即擷取。
    /// 取消時回傳 `Ok(None)`。在其他執行緒設置取消旗標後可喚醒等待中的執行緒。
    pub fn next(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError> {
        #[cfg(windows)]
        return self.inner.next(deadline, cancel);
        #[cfg(not(windows))]
        {
            let _ = (deadline, cancel);
            Err(PlatformError::Unsupported)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    pub exe_name: String,
    pub title: String,
}

/// 回傳目前的前景應用程式，或 Piculet 取得焦點前的外部視窗。
pub fn foreground_app() -> Option<AppIdentity> {
    #[cfg(windows)]
    return foreground::app();
    #[cfg(not(windows))]
    None
}

#[derive(Clone, Debug)]
pub struct Screenshot {
    /// 編碼後的圖片。
    pub bytes: Vec<u8>,
    /// "image/jpeg" 或 "image/png"。
    pub mime: &'static str,
    /// 編碼後（縮圖後）的尺寸。
    pub width: u32,
    pub height: u32,
    /// 實際擷取的範圍（未縮圖，實體螢幕像素）。
    pub rect: ScreenRect,
    /// 被擷取的螢幕。
    pub monitor: MonitorInfo,
    /// 未縮圖的原始像素，只有啟用 `CaptureOptions::keep_pixels` 時才提供。
    pub pixels: Option<Pixels>,
}

/// 擷取滑鼠游標所在的整個螢幕（不含游標本身）。設了 exclude_from_capture 的視窗不會出現在截圖裡。
/// 目標：1080p 螢幕在 150ms 內完成（含縮圖與編碼）。
pub fn capture_cursor_monitor(opts: &CaptureOptions) -> Result<Screenshot, PlatformError> {
    #[cfg(windows)]
    return capture::capture_cursor_monitor(opts);
    #[cfg(not(windows))]
    {
        let _ = opts;
        Err(PlatformError::Unsupported)
    }
}

/// 依指定螢幕的實體像素範圍擷取畫面（不含游標）。
pub fn capture_monitor(
    monitor: &MonitorInfo,
    opts: &CaptureOptions,
) -> Result<Screenshot, PlatformError> {
    #[cfg(windows)]
    return capture::capture_monitor(monitor, opts);
    #[cfg(not(windows))]
    {
        let _ = (monitor, opts);
        Err(PlatformError::Unsupported)
    }
}

/// 擷取指定的實體像素矩形。超出虛擬桌面的部分會裁掉。
pub fn capture_rect(rect: ScreenRect, opts: &CaptureOptions) -> Result<Screenshot, PlatformError> {
    #[cfg(windows)]
    return capture::capture_rect(rect, opts);
    #[cfg(not(windows))]
    {
        let _ = (rect, opts);
        Err(PlatformError::Unsupported)
    }
}

pub struct RegionPick {
    /// 選取的實體像素矩形，座標相對於虛擬桌面。
    pub rect: ScreenRect,
    /// 從選取時的凍結畫面裁出的圖片。呼叫時未提供 options 則為 None。
    pub screenshot: Option<Screenshot>,
}

/// 在專用執行緒上顯示框選畫面，等到選完或取消才回傳。
pub fn select_region(
    hint: &str,
    opts: Option<&CaptureOptions>,
) -> Result<Option<RegionPick>, PlatformError> {
    #[cfg(windows)]
    return region::select_region(hint, opts);
    #[cfg(not(windows))]
    {
        let _ = (hint, opts);
        Err(PlatformError::Unsupported)
    }
}

/// 滑鼠游標所在的螢幕。
pub fn cursor_monitor() -> Option<MonitorInfo> {
    #[cfg(windows)]
    return capture::cursor_monitor();
    #[cfg(not(windows))]
    None
}

/// 矩形重疊面積最大的螢幕。矩形位於所有螢幕之外時，回傳最近的螢幕。
/// 矩形使用實體像素的螢幕座標。
pub fn monitor_from_rect(rect: ScreenRect) -> Option<MonitorInfo> {
    #[cfg(windows)]
    return capture::monitor_from_rect(rect);
    #[cfg(not(windows))]
    {
        let _ = rect;
        None
    }
}

/// 滑鼠游標在虛擬桌面上的位置（實體像素）。
pub fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(windows)]
    return win32::cursor_position();
    #[cfg(not(windows))]
    None
}

/// 目前是否按住滑鼠主按鍵，依系統設定判斷左右鍵。
pub fn is_primary_button_down() -> bool {
    #[cfg(windows)]
    return win32::is_primary_button_down();
    #[cfg(not(windows))]
    false
}

// ───────────────────────── 快捷鍵 ─────────────────────────

/// 全域快捷鍵。字串格式："Ctrl+Shift+Space"、"Alt+Q"、"Ctrl+Alt+F1"、"F8"。
/// 解析不分大小寫，接受別名（Control/Ctl、Option、Win/Super/Meta/Cmd、Esc/Escape、Return/Enter、
/// PgUp/PageUp…），修飾鍵順序不拘。規則：一定要有一個非修飾鍵；沒有修飾鍵時只允許 F1–F24。
/// Display 輸出標準形式：修飾鍵順序 Ctrl+Alt+Shift+Win，按鍵名稱用首字大寫（A、F1、Space、Enter、
/// Up、PageDown、Comma…），保證 `h.to_string().parse() == Ok(h)`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows 虛擬鍵碼（VK_*）。
    pub vk: u32,
}

impl FromStr for Hotkey {
    type Err = PlatformError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        hotkey::parse(s)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        hotkey::display(*self, f)
    }
}

impl Hotkey {
    /// 由 GPUI 的 Keystroke 組出快捷鍵（設定頁「按下新的快捷鍵」用）。
    /// `key` 是 gpui::Keystroke::key 的值：小寫字母 "a"、數字 "1"、"space"、"enter"、"tab"、
    /// "f1"…"f24"、"up"/"down"/"left"/"right"、"home"/"end"/"pageup"/"pagedown"、"insert"/"delete"、
    /// "backspace"、"escape"，以及符號 "-" "=" "[" "]" ";" "'" "," "." "/" "\\" "`"。
    /// Windows 也會依目前鍵盤配置還原 GPUI 合併到字元裡的 Shift。
    /// 按鍵本身是修飾鍵（"control"、"shift"、"alt"、"platform"…）或不認得時回傳 None；
    /// 不符合 FromStr 的規則（例如沒修飾鍵的字母）也回傳 None。
    pub fn from_gpui(
        ctrl: bool,
        alt: bool,
        shift: bool,
        platform: bool,
        key: &str,
    ) -> Option<Hotkey> {
        hotkey::from_gpui(ctrl, alt, shift, platform, key)
    }
}

// ───────────────────────── 背景服務：快捷鍵 + 系統匣 ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// 使用者按下全域快捷鍵。
    HotkeyPressed,
    /// 使用者按下框選擷取的全域快捷鍵。
    RegionHotkeyPressed,
    /// 使用者按下「快捷設定」的全域快捷鍵。
    QuickSettingsHotkeyPressed,
    /// 使用者按下自訂快捷鍵（`SystemService::set_custom_hotkeys` 註冊的其中一個）。
    CustomHotkeyPressed(Hotkey),
    /// 字幕顯示時按下 Esc（只有 set_escape_hotkey(true) 期間才會送）。
    EscapePressed,
    /// 系統匣：左鍵單擊／雙擊，或選單「開啟設定」。
    OpenSettings,
    /// 系統匣選單「立即擷取」。
    CaptureNow,
    /// 系統匣選單「快捷設定」。
    OpenQuickSettings,
    /// 系統匣選單「更新至 …」，或點了 `notify` 的通知。
    OpenUpdate,
    /// 系統匣選單「停止連續翻譯」（`set_watching(true)` 期間才有這一項）。
    StopWatch,
    /// 系統匣選單「結束」。
    Quit,
}

/// 在自己的背景執行緒跑 Win32 訊息迴圈：RegisterHotKey（hwnd 用服務自己的隱藏視窗）、
/// Shell_NotifyIconW 系統匣圖示與右鍵選單（立即擷取／快捷設定／開啟設定／分隔線／結束），
/// 啟動及收到 TaskbarCreated 時加入圖示。Explorer 尚未就緒時，服務保持運作並每兩秒重試。
/// 事件經 async_channel 送出。
/// 圖示用程式產生（32×32 與 16×16，膠囊或圓角方形，主色 #4fb8f5 配深色 #0b0d11），不需要外部檔案。
/// 所有方法都是同步的：送訊息到服務執行緒並等它回覆結果（逾時 2 秒視為失敗）。
/// Drop 時等同 shutdown。
pub struct SystemService {
    #[cfg(windows)]
    inner: service::Service,
}

impl SystemService {
    /// 啟動服務（還沒註冊快捷鍵）。`tooltip` 是系統匣滑過時的文字。
    pub fn start(
        tooltip: &str,
    ) -> Result<(SystemService, async_channel::Receiver<SystemEvent>), PlatformError> {
        #[cfg(windows)]
        {
            let (inner, receiver) = service::Service::start(tooltip)?;
            Ok((Self { inner }, receiver))
        }
        #[cfg(not(windows))]
        {
            let _ = tooltip;
            Err(PlatformError::Unsupported)
        }
    }

    /// 註冊（或替換）全域快捷鍵。失敗時保留舊的快捷鍵並回傳 HotkeyInUse。
    pub fn set_hotkey(&self, hotkey: Hotkey) -> Result<(), PlatformError> {
        #[cfg(windows)]
        return self.inner.set_hotkey(hotkey);
        #[cfg(not(windows))]
        {
            let _ = hotkey;
            Err(PlatformError::Unsupported)
        }
    }

    /// 註冊或替換框選擷取鍵，傳入 None 則取消。註冊失敗時保留原先的框選鍵。
    pub fn set_region_hotkey(&self, hotkey: Option<Hotkey>) -> Result<(), PlatformError> {
        #[cfg(windows)]
        return self.inner.set_region_hotkey(hotkey);
        #[cfg(not(windows))]
        {
            let _ = hotkey;
            Err(PlatformError::Unsupported)
        }
    }

    /// 註冊或替換「快捷設定」的快捷鍵，傳入 None 則取消。和主快捷鍵、框選鍵、自訂快捷鍵相同時不註冊；
    /// 註冊失敗時保留原先的。按下時送 `SystemEvent::QuickSettingsHotkeyPressed`。
    pub fn set_quick_hotkey(&self, hotkey: Option<Hotkey>) -> Result<(), PlatformError> {
        #[cfg(windows)]
        return self.inner.set_quick_hotkey(hotkey);
        #[cfg(not(windows))]
        {
            let _ = hotkey;
            Err(PlatformError::Unsupported)
        }
    }

    /// 把自訂快捷鍵換成這一組：不在清單裡的取消、已經註冊的保留、新的註冊。空清單＝全部取消。
    /// 回傳和 `hotkeys` 同長度、同順序的結果；個別失敗（被占用、無效、和三個內建快捷鍵之一相同、清單裡重複）
    /// 不影響其他鍵。按下時送 `SystemEvent::CustomHotkeyPressed`。
    pub fn set_custom_hotkeys(&self, hotkeys: &[Hotkey]) -> Vec<Result<(), PlatformError>> {
        #[cfg(windows)]
        return self.inner.set_custom_hotkeys(hotkeys);
        #[cfg(not(windows))]
        vec![Err(PlatformError::Unsupported); hotkeys.len()]
    }

    /// 暫時取消註冊目前的快捷鍵（設定頁錄製新快捷鍵時用）；之後用 set_hotkey 重新註冊。
    pub fn clear_hotkey(&self) {
        #[cfg(windows)]
        self.inner.clear_hotkey();
    }

    /// 字幕顯示時註冊沒有修飾鍵的 Esc 快捷鍵（送 EscapePressed），字幕隱藏時取消。
    /// 註冊失敗時回傳 false（不影響其他功能）。
    pub fn set_escape_hotkey(&self, enabled: bool) -> bool {
        #[cfg(windows)]
        return self.inner.set_escape_hotkey(enabled);
        #[cfg(not(windows))]
        {
            let _ = enabled;
            false
        }
    }

    /// 更新系統匣提示文字（例如「Piculet｜Ctrl+Shift+Space」）。
    pub fn set_tooltip(&self, tooltip: &str) {
        #[cfg(windows)]
        self.inner.set_tooltip(tooltip);
        #[cfg(not(windows))]
        let _ = tooltip;
    }

    /// 有新版時在系統匣選單最上面加一項「更新至 v1.2.3」（送 `SystemEvent::OpenUpdate`）；None 拿掉。
    pub fn set_update(&self, version: Option<&str>) {
        #[cfg(windows)]
        self.inner.set_update(version);
        #[cfg(not(windows))]
        let _ = version;
    }

    /// 連續翻譯進行中時，在系統匣選單加一項「停止連續翻譯」（送 `SystemEvent::StopWatch`）。
    pub fn set_watching(&self, watching: bool) {
        #[cfg(windows)]
        self.inner.set_watching(watching);
        #[cfg(not(windows))]
        let _ = watching;
    }

    /// 從系統匣圖示顯示一則 Windows 通知；點了送 `SystemEvent::OpenUpdate`。
    pub fn notify(&self, title: &str, body: &str) {
        #[cfg(windows)]
        self.inner.notify(title, body);
        #[cfg(not(windows))]
        let _ = (title, body);
    }

    /// 移除系統匣圖示、取消快捷鍵、結束執行緒。可重複呼叫。
    pub fn shutdown(&self) {
        #[cfg(windows)]
        self.inner.shutdown();
    }
}

// ───────────────────────── 視窗小工具（hwnd 來自 GPUI 視窗的 raw-window-handle） ─────────────────────────

/// SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)：視窗不會出現在任何螢幕擷取中。失敗回傳 false。
pub fn exclude_from_capture(hwnd: isize) -> bool {
    #[cfg(windows)]
    return win32::exclude_from_capture(hwnd as _);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// 設為最上層（HWND_TOPMOST）且不搶焦點（SWP_NOACTIVATE）。回傳視窗現在是不是真的在要求的狀態。
pub fn set_topmost(hwnd: isize, topmost: bool) -> bool {
    #[cfg(windows)]
    return win32::set_topmost(hwnd as _, topmost);
    #[cfg(not(windows))]
    {
        let _ = (hwnd, topmost);
        true
    }
}

/// 視窗外框在虛擬桌面上的位置與大小（實體像素）。取不到時回傳 None。
pub fn window_rect(hwnd: isize) -> Option<ScreenRect> {
    #[cfg(windows)]
    return win32::window_rect(hwnd as _);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// 在視窗所屬執行緒取消或還原視窗的預設輸入法內容。
pub fn set_ime_enabled(hwnd: isize, enabled: bool) {
    #[cfg(windows)]
    win32::set_ime_enabled(hwnd as _, enabled);
    #[cfg(not(windows))]
    let _ = (hwnd, enabled);
}

/// 視窗內容區（client area）在虛擬桌面上的位置與大小（實體像素）。取不到時回傳 None。
/// GPUI 無標題列視窗的外框比內容區多一圈看不見的縮放邊框，定位與視窗區域都要扣掉它。
pub fn client_rect(hwnd: isize) -> Option<ScreenRect> {
    #[cfg(windows)]
    return win32::client_rect(hwnd as _);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// 這個視窗是否持有滑鼠擷取（GetCapture，只對呼叫端執行緒有意義）。GPUI 在左鍵按下時 SetCapture、
/// 放開時 ReleaseCapture，所以在 GPUI 主執行緒上可用來判斷「按鈕還按著」。
/// 不搶焦點的字幕不是前景視窗，GetAsyncKeyState 這時會回 0，不能用。
pub fn has_mouse_capture(hwnd: isize) -> bool {
    #[cfg(windows)]
    return win32::has_mouse_capture(hwnd as _);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// 移動視窗外框至絕對螢幕座標（實體像素），保留大小、Z 順序和前景焦點。
pub fn move_window(hwnd: isize, x: i32, y: i32) {
    #[cfg(windows)]
    win32::move_window(hwnd as _, x, y);
    #[cfg(not(windows))]
    let _ = (hwnd, x, y);
}

/// 移動並改變視窗外框大小（實體像素、螢幕座標），不搶焦點、不改 Z 順序。
pub fn set_window_rect(hwnd: isize, rect: ScreenRect) {
    #[cfg(windows)]
    win32::set_window_rect(hwnd as _, rect);
    #[cfg(not(windows))]
    let _ = (hwnd, rect);
}

/// 將視窗可見與可點擊的範圍限制為矩形聯集，空切片則取消限制。
/// 矩形以視窗左上角為原點，使用實體像素。
pub fn set_window_region(hwnd: isize, rects: &[ScreenRect]) {
    #[cfg(windows)]
    win32::set_window_region(hwnd as _, rects);
    #[cfg(not(windows))]
    let _ = (hwnd, rects);
}

/// 顯示視窗但不啟用（SW_SHOWNOACTIVATE）。
pub fn show_no_activate(hwnd: isize) {
    #[cfg(windows)]
    win32::show_window(hwnd as _, true);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 隱藏視窗（SW_HIDE）。
pub fn hide_window(hwnd: isize) {
    #[cfg(windows)]
    win32::show_window(hwnd as _, false);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 顯示視窗並嘗試取得前景焦點。Windows 拒絕時，閃爍視窗和工作列按鈕。
pub fn show_and_focus(hwnd: isize) {
    #[cfg(windows)]
    win32::show_and_focus(hwnd as _);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 在視窗所屬執行緒切換 WS_EX_NOACTIVATE 與滑鼠啟用處理。
/// 啟用時，視窗會收到點擊並保留原本的前景焦點。
pub fn set_no_activate(hwnd: isize, enabled: bool) {
    #[cfg(windows)]
    win32::set_no_activate(hwnd as _, enabled);
    #[cfg(not(windows))]
    let _ = (hwnd, enabled);
}

/// 螢幕斷線（DisplayPort 螢幕關閉或休眠）時，GPUI 0.2.2 會對每個視窗 ShowWindow(SW_SHOWNORMAL)，
/// 連隱藏中的視窗也叫出來；之後應用程式仍以為它是隱藏的，關不掉也不會再定位。
/// 裝上之後，收到 WM_DISPLAYCHANGE 前是隱藏的視窗，處理完會再隱藏回去。要在視窗所屬執行緒呼叫。
pub fn keep_hidden_on_display_change(hwnd: isize) {
    #[cfg(windows)]
    win32::keep_hidden_on_display_change(hwnd as _);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 開始用滑鼠拖曳視窗（自畫標題列用）。在左鍵按下時呼叫：放開滑鼠擷取，再「投遞」
/// WM_SYSCOMMAND(SC_MOVE | HTCAPTION)，讓系統在目前的輸入處理結束後進入原生的移動迴圈。
/// GPUI 0.2.2 在 Windows 上的 `start_window_move` 是空的，而且可聚焦的根元素會在按下時
/// prevent_default，讓標題列的 HTCAPTION 預設拖曳失效，所以需要這個。
pub fn begin_window_drag(hwnd: isize) {
    #[cfg(windows)]
    win32::begin_window_drag(hwnd as _);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 停用字幕彈出視窗的 DWM 邊框、陰影與圓角。不支援的屬性會略過。
pub fn set_borderless_popup(hwnd: isize) {
    #[cfg(windows)]
    let _ = win32::set_borderless_popup(hwnd as _);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// 視窗目前是否可見（IsWindowVisible）。
pub fn is_window_visible(hwnd: isize) -> bool {
    #[cfg(windows)]
    return win32::is_window_visible(hwnd as _);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// 讓滑鼠點擊穿透視窗（WS_EX_TRANSPARENT | WS_EX_LAYERED）。字幕預設不穿透，保留給之後的選項。
pub fn set_click_through(hwnd: isize, enabled: bool) {
    #[cfg(windows)]
    win32::set_click_through(hwnd as _, enabled);
    #[cfg(not(windows))]
    let _ = (hwnd, enabled);
}

// ───────────────────────── 系統 ─────────────────────────

/// 開機自動啟動：HKCU\Software\Microsoft\Windows\CurrentVersion\Run 的 "Piculet" =
/// "\"<目前執行檔完整路徑>\" --background"。enabled=false 時刪除該值（不存在不算錯）。
pub fn set_autostart(enabled: bool) -> Result<(), PlatformError> {
    #[cfg(windows)]
    return win32::set_autostart(enabled);
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err(PlatformError::Unsupported)
    }
}

/// 改名遷移：刪掉改名前的 Run 值（"PixCue"、"screenTrans"，指向舊執行檔）。原本有、而且刪掉了才回 true，
/// 呼叫端據此改用新名稱重新登記開機啟動。非 Windows 回 false。
pub fn remove_legacy_autostart() -> bool {
    #[cfg(windows)]
    return win32::remove_legacy_autostart();
    #[cfg(not(windows))]
    false
}

/// Run 機碼裡是否有 "Piculet"。
pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    return win32::is_autostart_enabled();
    #[cfg(not(windows))]
    false
}

/// 同步目前使用者已安裝的 Piculet 版本。只有本次執行檔位於登記的安裝目錄才更新。
pub fn sync_installed_version(version: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    return installed_version::sync(version);
    #[cfg(not(windows))]
    {
        let _ = version;
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// 單一實例鎖（具名 Mutex "Local\\Piculet.singleton"）。已經有另一個實例時回傳 None。
/// 回傳的守衛在程式結束前都要留著。
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    return win32::acquire_single_instance().map(|mutex| SingleInstanceGuard { _mutex: mutex });
    #[cfg(not(windows))]
    None
}

/// 通知已在執行的實例「開啟設定視窗」（例如使用者又雙擊了 exe）。
/// 做法自訂（例如 RegisterWindowMessage + 廣播給服務的隱藏視窗），收到的一方送出 SystemEvent::OpenSettings。
pub fn signal_existing_instance() -> bool {
    #[cfg(windows)]
    return service::signal_existing_instance();
    #[cfg(not(windows))]
    false
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    _mutex: std::os::windows::io::OwnedHandle,
}
