//! App 狀態與流程：擷取 → 送出 → 串流 → 完成。
//!
//! UI（src/ui/）只透過這裡的公開欄位讀狀態、呼叫公開方法改狀態；不得自己開執行緒或直接呼叫
//! st-platform／st-openrouter。視窗的顯示、隱藏與定位由 src/windows.rs 處理。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{AsyncApp, ClipboardItem, Context, EventEmitter, Image, ImageFormat, Task, WeakEntity};
use st_config::{
    CaptureRect, DisplayMode, OcrEngine, ReasoningEffort, SendMode, Settings, Shortcut, ShortcutCapture, Translator,
    same_name,
};
use st_i18n::{Lang, tr};
use st_openrouter::{
    ChatRequest, ChoiceAnswer, ChoiceRequest, ImageInput, KeyStatus, ModelInfo, OpenRouterError, StreamEvent, Usage,
};
use st_ocr::{OcrError, OcrLanguage, OcrOutput};
use st_platform::{
    CaptureOptions, Hotkey, MonitorInfo, PlatformError, Pixels, RegionPick, ScreenRect, Screenshot, SystemService,
};

#[path = "update.rs"]
mod update;
#[allow(unused_imports)] // 範例只用到其中幾個。
pub use update::{Update, UpdateStatus, VERSION};
#[path = "overlay.rs"]
mod overlay;
#[allow(unused_imports)] // 畫面還沒接上時用不到。
pub use overlay::{Overlay, OverlayAlign, OverlayBlock};
#[path = "watch.rs"]
mod watch;
#[allow(unused_imports)] // 範例不一定用到。
pub use watch::{NewProjectError, WatchStatus};

/// 保留幾筆歷史（不含目前這筆）。
const HISTORY_LIMIT: usize = 20;
/// 設定變更後多久寫檔。
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

/// 一次擷取的進度。
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// 正在擷取螢幕。
    Capturing,
    /// 只送文字時：正在本機辨識截圖裡的文字。
    Recognizing,
    /// 同時用多種語言辨識、結果不同：決策模型正在挑版本。
    Choosing,
    /// 已送出，等模型開始回應。
    Waiting,
    /// 推理模型正在思考（收到 reasoning、還沒有本文）。
    Thinking,
    /// 本文持續進來。
    Streaming,
    Done,
    /// 失敗原因（繁體中文，可直接顯示）。已收到的文字仍保留在 `text`。
    Failed(String),
    /// 使用者停止。已收到的文字仍保留在 `text`。
    Cancelled,
}

impl Phase {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Phase::Capturing
                | Phase::Recognizing
                | Phase::Choosing
                | Phase::Waiting
                | Phase::Thinking
                | Phase::Streaming
        )
    }

    /// 狀態膠囊上的文字。
    pub fn label(&self) -> &'static str {
        match self {
            Phase::Capturing => tr!(zh_tw: "擷取中", zh_cn: "截取中", ja: "キャプチャ中", en: "Capturing"),
            Phase::Recognizing => tr!(zh_tw: "辨識中", zh_cn: "识别中", ja: "認識中", en: "Recognizing"),
            Phase::Choosing => {
                tr!(zh_tw: "比對辨識結果中", zh_cn: "比对识别结果中", ja: "認識結果を比較中", en: "Comparing results")
            }
            Phase::Waiting => tr!(zh_tw: "等待回應", zh_cn: "等待回复", ja: "応答待ち", en: "Waiting"),
            Phase::Thinking => tr!(zh_tw: "推理中", zh_cn: "推理中", ja: "推論中", en: "Reasoning"),
            Phase::Streaming => tr!(zh_tw: "回應中", zh_cn: "回复中", ja: "応答中", en: "Responding"),
            Phase::Done => tr!(zh_tw: "完成", zh_cn: "完成", ja: "完了", en: "Done"),
            Phase::Failed(_) => tr!(zh_tw: "失敗", zh_cn: "失败", ja: "失敗", en: "Failed"),
            Phase::Cancelled => tr!(zh_tw: "已停止", zh_cn: "已停止", ja: "停止しました", en: "Stopped"),
        }
    }
}

/// 只送文字的那次：本機辨識出的文字與辨識資訊。
#[derive(Clone, Debug, PartialEq)]
pub struct OcrInfo {
    /// 排好的辨識文字，就是送給模型的內容。
    pub text: String,
    pub engine: OcrEngine,
    /// Windows 引擎實際用的語言 tag；Paddle 是 None。
    pub language: Option<String>,
    pub line_count: usize,
    pub elapsed: Duration,
    /// 同時用多種語言辨識時的所有版本（含選中的）；只跑一種時是空的。
    pub candidates: Vec<OcrCandidate>,
    /// 選中的是 `candidates` 的第幾個（`candidates` 空的時是 0）。
    pub chosen: usize,
    /// 怎麼選出來的；只跑一種時是 None。
    pub choice: Option<OcrChoice>,
}

/// 同時用多種語言辨識時的一個版本。
#[derive(Clone, Debug, PartialEq)]
pub struct OcrCandidate {
    pub language: Option<String>,
    pub text: String,
    pub line_count: usize,
}

/// 多個版本是怎麼挑的。
#[derive(Clone, Debug, PartialEq)]
pub enum OcrChoice {
    /// 決策模型挑的；`probability` 是選中版本的機率（0–1；回應沒給時 None）。
    Model { model: String, elapsed: Duration, probability: Option<f32> },
    /// 決策模型失敗、逾時、拒答或回了不存在的代號，改用本機規則挑（原因，已翻好）。
    Fallback(String),
    /// 沒有設定決策模型（留白），直接用本機規則挑。
    Local,
    /// 各語言的結果一樣，不用挑。
    Identical,
}

/// 背景辨識的結果：只跑一種語言（或 Paddle），或每種已安裝的 Windows 語言各跑一次。
enum Recognized {
    Single(Result<OcrOutput, OcrError>),
    /// 覆蓋原文：辨識結果，加上從同一張截圖算出來的各塊位置與顏色。
    Overlay(Result<(OcrOutput, Vec<st_overlay::Block>), OcrError>),
    Each(Vec<(String, Result<OcrOutput, OcrError>)>),
}

/// 決策模型的回覆。
enum DecisionMsg {
    /// 選中的版本與它的機率；`model` 是實際回答的版本（記錄檔用）。
    Chosen { index: usize, probability: Option<f32>, model: String },
    /// 回應是 `refusal`。
    Refused,
    /// 回了不存在的代號。
    Unclear,
    Failed(String),
    Timeout,
}

/// 決策模型多久沒給答案就改用本機規則。
const DECISION_TIMEOUT: Duration = Duration::from_secs(8);

/// 高準確度辨識（PaddleOCR）模型的狀態。
#[derive(Clone, Debug, PartialEq)]
pub enum PaddleState {
    NotInstalled,
    Downloading { done: u64, total: u64 },
    Installed,
    /// 下載或刪除失敗的原因（目前介面語言）。
    Failed(String),
}

/// 在 App 裡安裝 Windows 辨識語言的狀態。
#[derive(Clone, Debug, PartialEq)]
pub enum OcrInstall {
    Idle,
    Installing(Lang),
    /// 失敗原因（目前介面語言）。使用者在 UAC 按「否」不算失敗，直接回到 Idle。
    Failed { lang: Lang, message: String },
}

/// PaddleOCR 模型的下載大小（位元組），設定頁顯示「約 N MB」用。
pub const PADDLE_DOWNLOAD_BYTES: u64 = st_ocr::PADDLE_DOWNLOAD_BYTES;

/// 一次擷取與回應。
pub struct Session {
    pub id: u64,
    pub preset_id: String,
    pub preset_name: String,
    /// 請求時用的模型；完成後改成 OpenRouter 實際回應的模型。
    pub model: String,
    /// 這次要顯示在哪裡（開始時的設定）。
    pub display_mode: DisplayMode,
    /// 截圖（給 UI 顯示縮圖：`img(session.screenshot.clone().unwrap())`）。擷取完成前是 None。
    pub screenshot: Option<Arc<Image>>,
    /// 送出的截圖尺寸（像素）。
    pub screenshot_size: Option<(u32, u32)>,
    /// 被擷取的螢幕（字幕定位用）。
    pub monitor: Option<MonitorInfo>,
    /// 目前收到的回答本文。
    pub text: String,
    /// 收到的思考字數（只用來顯示「思考中」的動畫強度，不顯示內容）。
    pub reasoning_chars: usize,
    pub phase: Phase,
    pub started_at: Instant,
    pub first_token_at: Option<Instant>,
    pub finished_at: Option<Instant>,
    pub usage: Option<Usage>,
    /// 只送文字時才有：辨識出的文字（送出的內容）與辨識資訊。
    pub ocr: Option<OcrInfo>,
    /// 連續翻譯自動送出的一句（不是使用者按的那一次）。
    pub continuous: bool,
    /// 用「覆蓋原文」顯示時：各塊原文的位置、顏色與譯文。辨識完成前是 None。
    pub overlay: Option<Overlay>,
    /// 由哪個自訂快捷鍵觸發（`Shortcut::id`）；一般快捷鍵、按鈕與系統匣是 None。
    shortcut_id: Option<String>,
    /// 送截圖時才有：送出的圖。只送文字時一律是 None，截圖不會離開電腦。
    image_input: Option<ImageInput>,
    /// 連續翻譯時帶給模型的前文（同一輪先前的原文與譯文）。
    context: Option<String>,
    /// 這個記憶專案裡，這一句用得到的部分。
    memory: Option<String>,
    /// 擷取當下在前景的應用程式用的記憶專案（[`Settings::memory_project`]）；不用記憶時是 None。
    project: Option<String>,
    /// 實際擷取到的範圍（實體螢幕像素）。
    capture_rect: Option<ScreenRect>,
    /// 覆蓋原文：送出與接收時的工作資料。
    overlay_work: overlay::Work,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
}

impl Session {
    /// 從開始到現在（或到結束）經過的時間。
    pub fn elapsed(&self) -> Duration {
        self.finished_at
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(self.started_at)
    }

    /// 開始到第一個字的時間。
    pub fn time_to_first_token(&self) -> Option<Duration> {
        self.first_token_at
            .map(|t| t.saturating_duration_since(self.started_at))
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.task = None;
    }
}

/// 模型清單載入狀態。
#[derive(Clone, Debug, PartialEq)]
pub enum ModelsState {
    NotLoaded,
    Loading,
    Loaded(Vec<ModelInfo>),
    Failed(String),
}

/// API 金鑰檢查狀態。
#[derive(Clone, Debug, PartialEq)]
pub enum KeyCheck {
    Idle,
    Checking,
    Valid(KeyStatus),
    Invalid(String),
}

/// AppState 發出的事件。視窗管理（src/windows.rs）訂閱；UI 一般只需要 `cx.observe` 重繪。
#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    /// 新的一次擷取開始（`current` 已換成新的 Session）。
    SessionStarted { id: u64, display_mode: DisplayMode },
    /// 目前這次結束（完成、失敗或停止）。
    SessionFinished { id: u64 },
    /// 設定變了（已套用，稍後寫檔）。
    SettingsChanged,
    /// 要求打開設定視窗（系統匣、第二個實例、UI 按鈕）。
    OpenSettings,
    /// 要求打開設定視窗的「版本與更新」。
    OpenUpdate,
    /// 設定頁開始或結束錄製快捷鍵（期間要暫停字幕的全域 Esc）。
    HotkeyRecording { active: bool },
    /// 框選畫面開啟或關閉（期間要暫停字幕的全域 Esc，Esc 留給框選畫面取消）。
    RegionSelecting { active: bool },
    /// 介面語言換了（`st_i18n::current()` 已更新）：整合層更新視窗標題。
    LanguageChanged,
    /// 連續翻譯開始、停止，或暫停的原因變了（讀 `AppState::watching`）。
    WatchChanged,
    /// 這一次的覆蓋層該收起來了（底下的畫面變了，或被關掉）。
    OverlayClosed { id: u64 },
    /// 要求打開「快捷設定」小視窗（字幕與回應視窗的翻譯記憶按鈕）；`page` 是要切到的分類，None＝維持原本的。
    OpenQuickSettings { page: Option<QuickPage> },
}

/// 「快捷設定」小視窗的分類。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum QuickPage {
    #[default]
    Translate,
    Display,
    Subtitle,
    Memory,
}

impl QuickPage {
    pub const ALL: [QuickPage; 4] = [QuickPage::Translate, QuickPage::Display, QuickPage::Subtitle, QuickPage::Memory];
}

/// 不經過擷取就開始的輸入：送出的圖或辨識文字（兩者擇一）、顯示用的圖、尺寸。
/// 重新產生時沿用上一次的；連續翻譯只有辨識文字，沒有圖。
#[derive(Default)]
struct ReusedShot {
    image: Option<ImageInput>,
    ocr: Option<OcrInfo>,
    screenshot: Option<Arc<Image>>,
    size: Option<(u32, u32)>,
    /// 覆蓋原文：上一次算好的各塊位置與顏色（譯文清空重來），以及當時擷取的範圍。
    overlay: Option<Overlay>,
    /// 連續翻譯自動送出的一句（[`Session::continuous`]）。
    continuous: bool,
}

/// 一次擷取要用的設定。一般快捷鍵用目前的設定，自訂快捷鍵用它的設定集（沒指定的跟隨目前設定）。
#[derive(Clone, Debug, PartialEq)]
struct CapturePlan {
    shortcut_id: Option<String>,
    preset_id: String,
    model: String,
    area: CaptureArea,
    send: SendMode,
    display: DisplayMode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CaptureArea {
    /// 滑鼠所在的螢幕。
    Screen,
    /// 先讓使用者在凍結的畫面上框選。
    Select,
    Fixed(ScreenRect),
    /// 先讓使用者圈選新的固定範圍：存起來，並用圈到的畫面做這一次。
    PickFixed,
}

impl CapturePlan {
    /// 主快捷鍵、系統匣與按鈕：全部照目前的設定。
    fn general(s: &Settings) -> Self {
        Self {
            shortcut_id: None,
            preset_id: s.active_preset().id.clone(),
            model: s.model.clone(),
            area: match s.capture.fixed_region {
                _ if !s.capture.fixed_region_enabled => CaptureArea::Screen,
                Some(r) if !s.capture.picks_region_next() => CaptureArea::Fixed(screen_rect(r)),
                _ => CaptureArea::PickFixed,
            },
            send: if s.display_mode == DisplayMode::Overlay { SendMode::Text } else { send_for(&s.model, s.ocr.send) },
            display: s.display_mode,
        }
    }

    /// 自訂快捷鍵。擷取方式只看設定集自己的，不受一般設定的固定範圍影響。
    fn shortcut(s: &Settings, shortcut: &Shortcut) -> Self {
        let model = shortcut.model.as_ref().unwrap_or(&s.model);
        let display = shortcut.display.unwrap_or(s.display_mode);
        Self {
            shortcut_id: Some(shortcut.id.clone()),
            preset_id: shortcut
                .preset
                .clone()
                .filter(|id| s.presets.iter().any(|p| &p.id == id))
                .unwrap_or_else(|| s.active_preset().id.clone()),
            model: model.clone(),
            area: match (shortcut.capture, shortcut.fixed_region) {
                (ShortcutCapture::Select, _) => CaptureArea::Select,
                (ShortcutCapture::Screen, _) => CaptureArea::Screen,
                (ShortcutCapture::Fixed, Some(r)) if !shortcut.picks_region_next() => {
                    CaptureArea::Fixed(screen_rect(r))
                }
                (ShortcutCapture::Fixed, _) => CaptureArea::PickFixed,
            },
            // 連續翻譯靠本機辨識判斷文字換了沒，覆蓋原文靠它知道每一塊的位置：送出的一律是文字。
            send: if shortcut.watches() || display == DisplayMode::Overlay {
                SendMode::Text
            } else {
                send_for(model, shortcut.send.unwrap_or(s.ocr.send))
            },
            display,
        }
    }
}

/// 實際送出的內容：翻譯服務只收文字，選了它就一律先在本機辨識。
fn send_for(model: &str, send: SendMode) -> SendMode {
    if Translator::from_model(model).is_some() { SendMode::Text } else { send }
}

fn screen_rect(r: CaptureRect) -> ScreenRect {
    ScreenRect { x: r.x, y: r.y, width: r.width, height: r.height }
}

fn fixed_region_hint() -> &'static str {
    tr!(
        zh_tw: "選取固定範圍",
        zh_cn: "选择固定区域",
        ja: "固定範囲を選択",
        en: "Select the fixed region",
    )
}

/// 快捷鍵是給誰用的。
#[derive(Clone, Copy, PartialEq)]
enum HotkeyOwner<'a> {
    Main,
    Region,
    /// 「快捷設定」小視窗。
    Quick,
    /// 自訂快捷鍵的 id。
    Shortcut(&'a str),
}

enum DownloadMsg {
    Progress(u64, u64),
    End(Result<(), String>),
}

enum StreamMsg {
    Event(StreamEvent),
    End(Result<(), OpenRouterError>),
}

pub struct AppState {
    pub settings: Settings,
    /// 目前（或最近一次）的擷取。
    pub current: Option<Session>,
    /// 較舊的擷取，最新的在前面，最多 20 筆。
    pub history: Vec<Session>,
    /// 快捷鍵註冊失敗的原因；None 表示正常。
    pub hotkey_error: Option<String>,
    /// 設定頁正在錄製新的快捷鍵（期間全域快捷鍵暫停）。
    pub recording_hotkey: bool,
    pub models: ModelsState,
    /// 決策模型（Decisions API）清單；設定頁「從清單挑」時用 `load_decision_models` 載入。
    pub decision_models: ModelsState,
    pub key_check: KeyCheck,
    /// 背景服務啟動失敗的原因（系統匣與快捷鍵都不能用）。
    pub system_error: Option<String>,
    /// 框選畫面開著（框選擷取或指定固定範圍）。期間忽略所有擷取觸發。
    pub selecting_region: bool,
    /// 框選擷取快捷鍵註冊失敗的原因。
    pub region_hotkey_error: Option<String>,
    /// 「快捷設定」快捷鍵註冊失敗的原因。
    pub quick_hotkey_error: Option<String>,
    /// 自訂快捷鍵沒有註冊成功的原因（`Shortcut::id` → 目前介面語言的說明）；沒有問題的不在裡面。
    pub shortcut_errors: HashMap<String, String>,
    /// 已安裝的 Windows 辨識語言（`refresh_ocr_languages` 載入；設定頁打開「送出內容」時呼叫）。
    pub ocr_languages: Vec<OcrLanguage>,
    /// 高準確度辨識的模型狀態。
    pub paddle: PaddleState,
    /// 在 App 裡安裝 Windows 辨識語言的狀態。
    pub ocr_install: OcrInstall,
    /// 程式內更新的狀態。
    pub update: Update,
    system: Option<Rc<SystemService>>,
    region_task: Option<Task<()>>,
    next_id: u64,
    watch: Option<watch::Watch>,
    next_watch: u64,
    preview_watch: Option<WatchStatus>,
    preview_memory: Vec<st_memory::Profile>,
    preview_memory_error: Option<std::io::Error>,
    /// 預覽：假裝在前景的應用程式（None＝認不出來）。
    preview_app: Option<String>,
    save_task: Option<Task<()>>,
    models_task: Option<Task<()>>,
    decision_models_task: Option<Task<()>>,
    key_task: Option<Task<()>>,
    ocr_languages_task: Option<Task<()>>,
    ocr_install_task: Option<Task<()>>,
    paddle_task: Option<Task<()>>,
    /// 下載中的取消旗標；下載執行緒結束前一直留著（避免兩個下載同時寫同一批檔案）。
    paddle_cancel: Option<Arc<AtomicBool>>,
    /// false：設定只改記憶體，不寫 settings.json、不動開機啟動登錄值（UI 預覽用）。
    persist: bool,
}

impl EventEmitter<AppEvent> for AppState {}

impl AppState {
    pub fn new(settings: Settings, system: Option<Rc<SystemService>>, system_error: Option<String>) -> Self {
        Self {
            settings,
            current: None,
            history: Vec::new(),
            hotkey_error: None,
            recording_hotkey: false,
            models: ModelsState::NotLoaded,
            decision_models: ModelsState::NotLoaded,
            key_check: KeyCheck::Idle,
            system_error,
            selecting_region: false,
            region_hotkey_error: None,
            quick_hotkey_error: None,
            shortcut_errors: HashMap::new(),
            ocr_languages: Vec::new(),
            // 只看檔案在不在，不載入模型。
            paddle: if st_ocr::paddle_models::is_installed(&Settings::models_dir()) {
                PaddleState::Installed
            } else {
                PaddleState::NotInstalled
            },
            ocr_install: OcrInstall::Idle,
            update: Update::default(),
            system,
            region_task: None,
            next_id: 1,
            watch: None,
            next_watch: 1,
            preview_watch: None,
            preview_memory: Vec::new(),
            preview_memory_error: None,
            preview_app: None,
            save_task: None,
            models_task: None,
            decision_models_task: None,
            key_task: None,
            ocr_languages_task: None,
            ocr_install_task: None,
            paddle_task: None,
            paddle_cancel: None,
            persist: true,
        }
    }

    /// 結束程式：寫好設定、移除系統匣圖示與快捷鍵。
    pub fn quit(&mut self, cx: &mut Context<Self>) {
        self.flush_save();
        self.region_task = None;
        if let Some(mut session) = self.current.take() {
            session.stop();
        }
        drop(self.watch.take());
        if let Some(sys) = self.system() {
            sys.shutdown();
        }
        cx.quit();
    }

    /// 不寫入使用者的設定：給 `examples/ui_preview` 這類用假資料的程式用。
    /// 否則預覽裡任何設定變動都會在 SAVE_DEBOUNCE 後把假資料（假金鑰）寫進真的
    /// `%APPDATA%\Piculet\settings.json`，蓋掉使用者的設定。
    #[allow(dead_code)] // 主程式不用，只有範例用。
    pub fn without_persistence(mut self) -> Self {
        self.persist = false;
        self
    }

    // ───────────────────────── 擷取與回應 ─────────────────────────

    /// 用目前的提示詞擷取並送出（快捷鍵、系統匣「立即擷取」、UI 按鈕）。
    pub fn trigger(&mut self, cx: &mut Context<Self>) {
        self.run_capture(CapturePlan::general(&self.settings), cx);
    }

    /// 框選擷取（第二個快捷鍵）：提示詞、送出內容與顯示方式照目前的設定。
    pub fn trigger_region(&mut self, cx: &mut Context<Self>) {
        let plan = CapturePlan { area: CaptureArea::Select, ..CapturePlan::general(&self.settings) };
        self.run_capture(plan, cx);
    }

    /// 用某個自訂快捷鍵的設定集擷取並送出。只影響這一次，不改動一般設定。id 不存在時什麼都不做。
    pub fn trigger_shortcut(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(shortcut) = self.settings.shortcut(id) {
            if shortcut.watches() {
                return self.toggle_watch(id, cx);
            }
            let plan = CapturePlan::shortcut(&self.settings, shortcut);
            self.run_capture(plan, cx);
        }
    }

    /// 按下了自訂快捷鍵（整合層呼叫）。按鍵剛被改掉、佇列裡還留著的舊事件找不到對象，會被忽略。
    pub fn on_custom_hotkey(&mut self, hotkey: Hotkey, cx: &mut Context<Self>) {
        let id = self
            .settings
            .shortcuts
            .iter()
            .find(|s| !self.shortcut_errors.contains_key(&s.id) && s.hotkey.parse::<Hotkey>() == Ok(hotkey))
            .map(|s| s.id.clone());
        if let Some(id) = id {
            self.trigger_shortcut(&id, cx);
        }
    }

    fn run_capture(&mut self, plan: CapturePlan, cx: &mut Context<Self>) {
        // 框選畫面開著時，凍結畫面蓋住整個桌面，這時擷取只會截到它底下的舊畫面。
        if self.selecting_region {
            return;
        }
        // 另外按了一次擷取：連續翻譯讓出畫面，否則下一句台詞會馬上蓋掉這次的回應。
        self.stop_watch(cx);
        let fixed = match plan.area {
            CaptureArea::Select | CaptureArea::PickFixed => return self.run_region_capture(plan, cx),
            CaptureArea::Fixed(rect) => Some(rect),
            CaptureArea::Screen => None,
        };
        // 觸發當下就決定螢幕：擷取與字幕定位都用同一個，游標之後移到別的螢幕也不會分歧。
        // 固定擷取範圍：字幕放在範圍所在的螢幕。
        let monitor = match fixed {
            Some(rect) => st_platform::monitor_from_rect(rect),
            None => st_platform::cursor_monitor(),
        };
        let opts = self.capture_options(plan.send);
        let id = self.begin_session(plan, monitor, None, cx);
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let shot = cx
                .background_executor()
                .spawn(async move {
                    match (fixed, monitor) {
                        (Some(rect), _) => st_platform::capture_rect(rect, &opts),
                        (None, Some(m)) => st_platform::capture_monitor(&m, &opts),
                        (None, None) => st_platform::capture_cursor_monitor(&opts),
                    }
                })
                .await;
            this.update(cx, |this, cx| this.on_captured(id, shot, cx)).ok();
        });
        if let Some(s) = self.current.as_mut() {
            s.task = Some(task);
        }
    }

    /// 先讓使用者在凍結的畫面上拖出範圍，選完才開始一次擷取，送出的就是選取時看到的畫面。
    /// 取消就什麼都不做（目前顯示的回應維持原樣；圈選固定範圍時，下次按下還是先圈選）。
    fn run_region_capture(&mut self, plan: CapturePlan, cx: &mut Context<Self>) {
        let opts = self.capture_options(plan.send);
        let hint = if plan.area == CaptureArea::PickFixed {
            fixed_region_hint()
        } else {
            tr!(
                zh_tw: "選取擷取範圍",
                zh_cn: "选择截取区域",
                ja: "キャプチャ範囲を選択",
                en: "Select the capture region",
            )
        };
        self.run_region_selection(hint, Some(opts), cx, move |this, result, cx| {
            let shot = match result {
                Ok(Some(RegionPick { rect, screenshot: Some(shot) })) => {
                    if plan.area == CaptureArea::PickFixed {
                        this.save_fixed_region(plan.shortcut_id.as_deref(), rect, cx);
                    }
                    Ok(shot)
                }
                Ok(_) => return,
                Err(e) => Err(e),
            };
            let monitor = shot.as_ref().ok().map(|s| s.monitor).or_else(st_platform::cursor_monitor);
            let id = this.begin_session(plan, monitor, None, cx);
            this.on_captured(id, shot, cx);
        });
    }

    /// 設定頁「固定範圍」／「重新指定」：讓使用者拖出固定擷取範圍，選完存進設定並開啟固定範圍；取消就維持原狀。
    pub fn pick_fixed_region(&mut self, cx: &mut Context<Self>) {
        self.pick_region(None, cx);
    }

    /// 自訂快捷鍵的「固定範圍」／「重新指定」：讓使用者拖出這個快捷鍵自己的固定範圍，選完存進設定集並改成擷取固定範圍；
    /// 取消就維持原狀。
    pub fn pick_shortcut_region(&mut self, id: &str, cx: &mut Context<Self>) {
        self.pick_region(Some(id.to_string()), cx);
    }

    fn pick_region(&mut self, shortcut_id: Option<String>, cx: &mut Context<Self>) {
        self.run_region_selection(fixed_region_hint(), None, cx, move |this, result, cx| match result {
            Ok(Some(pick)) => this.save_fixed_region(shortcut_id.as_deref(), pick.rect, cx),
            Ok(None) => {}
            Err(e) => log::warn!("指定固定擷取範圍失敗：{e}"),
        });
    }

    /// 存下剛圈好的固定範圍並改成擷取它；「下次先重新圈選」已經圈過，關掉。`shortcut_id` 是 None 時存到主快捷鍵的。
    fn save_fixed_region(&mut self, shortcut_id: Option<&str>, r: ScreenRect, cx: &mut Context<Self>) {
        let region = Some(CaptureRect { x: r.x, y: r.y, width: r.width, height: r.height });
        match shortcut_id {
            Some(id) => self.update_shortcut(id, cx, |s| {
                s.fixed_region = region;
                s.fixed_region_repick = false;
                s.capture = ShortcutCapture::Fixed;
            }),
            None => self.update_settings(cx, |s| {
                s.capture.fixed_region = region;
                s.capture.fixed_region_repick = false;
                s.capture.fixed_region_enabled = true;
            }),
        }
    }

    /// 在專用執行緒開框選畫面（它會阻塞到選完），結果回到主執行緒交給 `done`。同時只會有一個。
    fn run_region_selection(
        &mut self,
        hint: &'static str,
        opts: Option<CaptureOptions>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<Option<RegionPick>, PlatformError>, &mut Context<Self>) + 'static,
    ) {
        if self.selecting_region || self.recording_hotkey {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let spawned = std::thread::Builder::new().name("region-select".into()).spawn(move || {
            let _ = tx.send_blocking(st_platform::select_region(hint, opts.as_ref()));
        });
        if let Err(e) = spawned {
            let message = tr!(
                zh_tw: format!("無法開啟範圍選取畫面（{e}）"),
                zh_cn: format!("无法打开区域选择界面（{e}）"),
                ja: format!("範囲選択画面を開けません（{e}）"),
                en: format!("Couldn't open the region selector ({e})"),
            );
            done(self, Err(PlatformError::Other(message)), cx);
            return;
        }
        self.selecting_region = true;
        cx.emit(AppEvent::RegionSelecting { active: true });
        cx.notify();
        self.region_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| {
                    Err(PlatformError::Other(
                        tr!(
                            zh_tw: "範圍選取畫面意外關閉",
                            zh_cn: "区域选择界面意外关闭",
                            ja: "範囲選択画面が予期せず終了しました",
                            en: "The region selector closed unexpectedly",
                        )
                        .into(),
                    ))
                });
            this.update(cx, |this, cx| {
                this.selecting_region = false;
                this.region_task = None;
                cx.emit(AppEvent::RegionSelecting { active: false });
                cx.notify();
                done(this, result, cx);
            })
            .ok();
        }));
    }

    fn capture_options(&self, send: SendMode) -> CaptureOptions {
        CaptureOptions {
            max_edge: self.settings.capture.max_edge,
            jpeg_quality: self.settings.capture.jpeg_quality,
            // 只送文字時要未縮圖的原始像素給本機辨識。
            keep_pixels: send == SendMode::Text,
        }
    }

    /// 用同一張截圖重新送出；`preset_id` 為 None 時沿用這次的提示詞。沒有截圖時照原本的方式重新擷取
    /// （自訂快捷鍵觸發的用它的設定集，其他等同 trigger）。
    pub fn retry(&mut self, preset_id: Option<&str>, cx: &mut Context<Self>) {
        let Some(prev) = self.current.as_ref() else {
            self.trigger(cx);
            return;
        };
        // 自訂快捷鍵觸發的：顯示方式繼續照它的設定集；它已經被刪掉就照目前的設定。
        let mut plan = match prev.shortcut_id.as_deref().and_then(|id| self.settings.shortcut(id)) {
            Some(shortcut) => CapturePlan::shortcut(&self.settings, shortcut),
            None => CapturePlan::general(&self.settings),
        };
        // 沿用上次送出的東西（圖或辨識文字）；之後改了「送出內容」只影響新的擷取。
        // 上次送的是圖、現在改用翻譯服務：沒有文字可送，重新擷取並辨識。
        // 改用覆蓋原文但上次沒有算過各塊的位置：也要重新擷取。
        let lacks_blocks = plan.display == DisplayMode::Overlay && prev.overlay.is_none();
        if lacks_blocks || (prev.ocr.is_none() && !(prev.image_input.is_some() && plan.send == SendMode::Image)) {
            self.run_capture(plan, cx);
            return;
        }
        let reuse = ReusedShot {
            image: prev.image_input.clone(),
            ocr: prev.ocr.clone(),
            screenshot: prev.screenshot.clone(),
            size: prev.screenshot_size,
            overlay: prev.overlay.as_ref().filter(|_| plan.display == DisplayMode::Overlay).map(Overlay::cleared),
            // 使用者按的重送不是連續翻譯自動送出的。
            continuous: false,
        };
        plan.preset_id = preset_id.map(str::to_string).unwrap_or_else(|| prev.preset_id.clone());
        let monitor = prev.monitor;
        let id = self.begin_session(plan, monitor, Some(reuse), cx);
        self.start_request(id, cx);
    }

    /// 停止目前這次（保留已收到的文字）。
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut() else { return };
        if !s.phase.is_busy() {
            return;
        }
        s.stop();
        s.phase = Phase::Cancelled;
        s.finished_at = Some(Instant::now());
        let id = s.id;
        cx.emit(AppEvent::SessionFinished { id });
        cx.notify();
    }

    /// 把目前的回答複製到剪貼簿。沒有文字時回傳 false。
    pub fn copy_current(&self, cx: &mut Context<Self>) -> bool {
        match self.current.as_ref() {
            Some(s) if !s.text.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(s.text.clone()));
                true
            }
            _ => false,
        }
    }

    /// 把目前這次的辨識文字複製到剪貼簿。不是只送文字的那次、或沒有文字時回傳 false。
    pub fn copy_screen_text(&self, cx: &mut Context<Self>) -> bool {
        match self.current.as_ref().and_then(|s| s.ocr.as_ref()) {
            Some(ocr) if !ocr.text.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(ocr.text.clone()));
                true
            }
            _ => false,
        }
    }

    /// 把某筆歷史換回成目前顯示的那筆（UI 的歷史清單用）。
    pub fn show_history(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(pos) = self.history.iter().position(|s| s.id == id) else { return };
        if self.current.as_ref().is_some_and(|s| s.phase.is_busy()) {
            return;
        }
        let picked = self.history.remove(pos);
        if let Some(old) = self.current.replace(picked) {
            self.history.insert(0, old);
        }
        cx.notify();
    }

    /// 預覽／自查用：直接放一筆假的 session（不擷取、不連網），舊的移到歷史。
    /// 只給 examples/ui_preview.rs 之類的工具用，正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_session(
        &mut self,
        preset_name: &str,
        phase: Phase,
        text: &str,
        screenshot: Option<Arc<Image>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = self.current.take() {
            self.history.insert(0, old);
        }
        let id = self.next_id;
        self.next_id += 1;
        let now = Instant::now();
        let done = !phase.is_busy();
        self.current = Some(Session {
            id,
            preset_id: "preview".into(),
            preset_name: preset_name.into(),
            model: self.settings.model.clone(),
            display_mode: self.settings.display_mode,
            screenshot,
            screenshot_size: Some((1920, 1080)),
            monitor: None,
            text: text.into(),
            reasoning_chars: 0,
            phase,
            started_at: now - Duration::from_millis(2300),
            first_token_at: (!text.is_empty()).then(|| now - Duration::from_millis(1500)),
            finished_at: done.then_some(now),
            usage: None,
            ocr: None,
            continuous: false,
            overlay: None,
            shortcut_id: None,
            image_input: None,
            context: None,
            memory: None,
            project: None,
            capture_rect: None,
            overlay_work: overlay::Work::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
        });
        cx.notify();
    }

    /// 預覽用：假裝連續翻譯正在進行（不會真的監看）。None＝沒有在監看。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_watch(&mut self, status: Option<WatchStatus>, cx: &mut Context<Self>) {
        self.preview_watch = status;
        cx.emit(AppEvent::WatchChanged);
        cx.notify();
    }

    /// 預覽用：設定目前這筆的辨識文字（模擬只送文字的那次）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_ocr(&mut self, info: Option<OcrInfo>, cx: &mut Context<Self>) {
        if let Some(s) = self.current.as_mut() {
            s.ocr = info;
            cx.notify();
        }
    }

    /// 預覽用：直接設定高準確度模型的狀態（不下載）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_paddle(&mut self, state: PaddleState, cx: &mut Context<Self>) {
        self.paddle = state;
        cx.notify();
    }

    /// 預覽／自查用：在目前的 session 後面接一段文字（模擬串流）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_append(&mut self, delta: &str, cx: &mut Context<Self>) {
        if let Some(s) = self.current.as_mut() {
            if s.first_token_at.is_none() {
                s.first_token_at = Some(Instant::now());
            }
            s.text.push_str(delta);
            s.phase = Phase::Streaming;
            cx.notify();
        }
    }

    /// 預覽用：假裝在前景的應用程式（None＝認不出來）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_app(&mut self, app: Option<&str>, cx: &mut Context<Self>) {
        self.preview_app = app.map(str::to_string);
        cx.notify();
    }

    /// 要求打開設定視窗。
    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(AppEvent::OpenSettings);
    }

    /// 要求打開「快捷設定」小視窗並切到 `page`（None＝維持原本的分類）。
    pub fn open_quick_settings(&mut self, page: Option<QuickPage>, cx: &mut Context<Self>) {
        cx.emit(AppEvent::OpenQuickSettings { page });
    }

    fn begin_session(
        &mut self,
        plan: CapturePlan,
        monitor: Option<MonitorInfo>,
        reuse: Option<ReusedShot>,
        cx: &mut Context<Self>,
    ) -> u64 {
        // 重送沿用上次擷取時的記憶專案（現在在前景的是回應視窗）；新的擷取看現在是哪個應用程式。
        let project = match &reuse {
            Some(_) => self.current.as_ref().and_then(|s| s.project.clone()),
            None => {
                let app = self.foreground_app().map(|app| app.exe_name).unwrap_or_default();
                self.settings.memory_project(&app).map(str::to_string)
            }
        };
        if let Some(mut old) = self.current.take() {
            if old.phase.is_busy() {
                old.stop();
                old.phase = Phase::Cancelled;
                old.finished_at = Some(Instant::now());
            }
            old.task = None;
            old.overlay_work = overlay::Work::default();
            self.history.insert(0, old);
            self.history.truncate(HISTORY_LIMIT);
        }

        let preset = self
            .settings
            .presets
            .iter()
            .find(|p| p.id == plan.preset_id)
            .unwrap_or_else(|| self.settings.active_preset())
            .clone();
        let id = self.next_id;
        self.next_id += 1;
        let display_mode = plan.display;
        let (image_input, ocr, screenshot, screenshot_size, overlay, continuous, phase) = match reuse {
            Some(r) => (r.image, r.ocr, r.screenshot, r.size, r.overlay, r.continuous, Phase::Waiting),
            None => (None, None, None, None, None, false, Phase::Capturing),
        };
        let capture_rect = overlay.as_ref().map(|o| o.rect);
        self.current = Some(Session {
            id,
            preset_id: preset.id.clone(),
            preset_name: preset.name.clone(),
            model: plan.model,
            display_mode,
            screenshot,
            screenshot_size,
            monitor,
            text: String::new(),
            reasoning_chars: 0,
            phase,
            started_at: Instant::now(),
            first_token_at: None,
            finished_at: None,
            usage: None,
            ocr,
            continuous,
            overlay,
            shortcut_id: plan.shortcut_id,
            image_input,
            context: None,
            memory: None,
            project,
            capture_rect,
            overlay_work: overlay::Work::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            task: None,
        });
        cx.emit(AppEvent::SessionStarted { id, display_mode });
        cx.notify();
        id
    }

    fn on_captured(&mut self, id: u64, shot: Result<Screenshot, st_platform::PlatformError>, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if s.phase != Phase::Capturing {
            return;
        }
        match shot {
            Ok(mut shot) => {
                let format = if shot.mime == "image/png" { ImageFormat::Png } else { ImageFormat::Jpeg };
                s.screenshot_size = Some((shot.width, shot.height));
                s.monitor = Some(shot.monitor);
                s.capture_rect = Some(shot.rect);
                s.task = None;
                // 有原始像素 = 擷取時是「只送文字」：先在本機辨識，截圖只留給畫面顯示縮圖。
                if let Some(pixels) = shot.pixels.take() {
                    s.screenshot = Some(Arc::new(Image::from_bytes(format, shot.bytes)));
                    s.phase = Phase::Recognizing;
                    cx.notify();
                    self.start_recognition(id, pixels, cx);
                } else {
                    s.screenshot = Some(Arc::new(Image::from_bytes(format, shot.bytes.clone())));
                    s.image_input = Some(ImageInput { bytes: shot.bytes, mime: shot.mime.to_string() });
                    s.phase = Phase::Waiting;
                    cx.notify();
                    self.start_request(id, cx);
                }
            }
            Err(e) => {
                let message = tr!(
                    zh_tw: format!("螢幕擷取失敗：{e}"),
                    zh_cn: format!("屏幕截取失败：{e}"),
                    ja: format!("画面キャプチャに失敗しました：{e}"),
                    en: format!("Screen capture failed: {e}"),
                );
                self.fail(id, message, cx)
            }
        }
    }

    /// 在背景本機辨識文字，完成後交給 `on_recognized`。
    fn start_recognition(&mut self, id: u64, pixels: Pixels, cx: &mut Context<Self>) {
        let engine_kind = self.settings.ocr.engine;
        let language_setting = self.settings.ocr.windows_language.clone();
        let all_languages = self.settings.ocr.windows_all;
        let ui_lang = st_i18n::current();
        let models_dir = Settings::models_dir();
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        let cancel = s.cancel.clone();
        let overlay = s.display_mode == DisplayMode::Overlay;
        let image = st_ocr::BgraImage { width: pixels.width, height: pixels.height, data: pixels.bgra };
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let engine = match engine_kind {
                        OcrEngine::Windows => {
                            // 每次重新查：使用者可能剛裝好語言。
                            let available = st_ocr::windows_languages();
                            // 覆蓋原文要每一行的位置，只用一種語言辨識。
                            if all_languages && available.len() > 1 && !overlay {
                                let tags: Vec<String> = available.into_iter().map(|l| l.tag).collect();
                                return Recognized::Each(st_i18n::scoped(ui_lang, || {
                                    st_ocr::recognize_windows_each(image, &tags, cancel)
                                }));
                            }
                            let language = st_ocr::resolve_windows_language(&language_setting, ui_lang, &available);
                            st_ocr::Engine::Windows { language }
                        }
                        OcrEngine::Paddle => st_ocr::Engine::Paddle { models_dir },
                    };
                    if overlay {
                        // 辨識會把圖拿走；分塊與取樣顏色還要用同一張圖。
                        let (width, height, bgra) = (image.width, image.height, image.data.clone());
                        let recognized = st_i18n::scoped(ui_lang, || st_ocr::recognize(image, &engine, cancel));
                        return Recognized::Overlay(recognized.map(|out| {
                            let image = st_overlay::Image { width, height, bgra: &bgra };
                            let blocks = st_overlay::analyze(&image, &out.lines, &st_overlay::Options::default());
                            (out, blocks)
                        }));
                    }
                    Recognized::Single(st_i18n::scoped(ui_lang, || st_ocr::recognize(image, &engine, cancel)))
                })
                .await;
            this.update(cx, |this, cx| this.on_recognized(id, engine_kind, result, cx)).ok();
        });
        s.task = Some(task);
    }

    fn on_recognized(&mut self, id: u64, engine: OcrEngine, result: Recognized, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if s.phase != Phase::Recognizing {
            return;
        }
        let no_text = || {
            tr!(
                zh_tw: "未辨識到文字",
                zh_cn: "未识别到文字",
                ja: "文字を認識できませんでした",
                en: "No text recognized",
            )
            .to_string()
        };
        // 覆蓋原文拿不到可以蓋的區塊：沒有地方顯示原因，改用回應視窗。
        let unusable = match &result {
            Recognized::Overlay(Ok((_, blocks))) => blocks.is_empty() || s.capture_rect.is_none(),
            Recognized::Overlay(Err(e)) => *e != OcrError::Cancelled,
            _ => false,
        };
        if unusable {
            s.display_mode = DisplayMode::Window;
            cx.emit(AppEvent::SessionStarted { id, display_mode: DisplayMode::Window });
        }
        let info = match result {
            Recognized::Overlay(Ok((_, blocks))) if blocks.is_empty() => return self.fail(id, no_text(), cx),
            Recognized::Overlay(Ok((out, blocks))) => {
                log::info!("覆蓋原文：{} 行分成 {} 塊", out.lines.len(), blocks.len());
                if let Some(rect) = s.capture_rect {
                    s.overlay = Some(Overlay::new(rect, blocks));
                }
                OcrInfo {
                    line_count: out.lines.len(),
                    text: out.text,
                    engine,
                    language: out.language,
                    elapsed: out.elapsed,
                    candidates: Vec::new(),
                    chosen: 0,
                    choice: None,
                }
            }
            Recognized::Overlay(Err(OcrError::Cancelled)) => return,
            Recognized::Overlay(Err(e)) => return self.fail(id, e.to_string(), cx),
            Recognized::Single(Ok(out)) if out.text.trim().is_empty() => return self.fail(id, no_text(), cx),
            Recognized::Single(Ok(out)) => OcrInfo {
                line_count: out.lines.len(),
                text: out.text,
                engine,
                language: out.language,
                elapsed: out.elapsed,
                candidates: Vec::new(),
                chosen: 0,
                choice: None,
            },
            Recognized::Single(Err(OcrError::Cancelled)) => return,
            Recognized::Single(Err(e)) => return self.fail(id, e.to_string(), cx),
            Recognized::Each(results) => {
                let elapsed = results
                    .iter()
                    .filter_map(|(_, r)| r.as_ref().ok().map(|o| o.elapsed))
                    .max()
                    .unwrap_or_default();
                let mut error = None;
                let mut candidates = Vec::new();
                for (tag, r) in results {
                    match r {
                        Ok(out) if !out.text.trim().is_empty() => candidates.push(OcrCandidate {
                            language: Some(out.language.unwrap_or(tag)),
                            line_count: out.lines.len(),
                            text: out.text,
                        }),
                        Ok(_) | Err(OcrError::Cancelled) => {}
                        Err(e) => error = error.or(Some(e)),
                    }
                }
                if candidates.is_empty() {
                    return self.fail(id, error.map(|e| e.to_string()).unwrap_or_else(no_text), cx);
                }
                // 先用本機規則選一個；需要決策時再由決策模型改。
                let chosen = best_by_quality(&candidates);
                let picked = candidates[chosen].clone();
                let choice = if candidates.len() == 1 {
                    None
                } else if candidates.iter().all(|c| same_text(&c.text, &picked.text)) {
                    Some(OcrChoice::Identical)
                } else if self.settings.ocr.decision_model.trim().is_empty() {
                    // 決策模型留白：不多發請求，本機規則選的就是答案。
                    Some(OcrChoice::Local)
                } else {
                    None
                };
                let deciding = candidates.len() > 1 && choice.is_none();
                let info = OcrInfo {
                    text: picked.text,
                    engine,
                    language: picked.language,
                    line_count: picked.line_count,
                    elapsed,
                    candidates,
                    chosen,
                    choice,
                };
                if deciding {
                    log::info!("本機辨識：{} 種語言結果不同，交給決策模型", info.candidates.len());
                    s.ocr = Some(info);
                    s.phase = Phase::Choosing;
                    s.task = None;
                    cx.notify();
                    self.start_decision(id, cx);
                    return;
                }
                info
            }
        };
        // 辨識出的文字和截圖一樣不寫進記錄檔。
        log::info!(
            "本機辨識：{} 行、{} 字、{} ms",
            info.line_count,
            info.text.chars().count(),
            info.elapsed.as_millis()
        );
        s.ocr = Some(info);
        s.phase = Phase::Waiting;
        s.task = None;
        cx.notify();
        self.watch_overlay_screen(id, cx);
        self.start_request(id, cx);
    }

    /// 把各語言的辨識版本當成一題單選題送給決策模型（OpenRouter Decisions API，例如 Jev 1.14），
    /// 它只回選中的代號與機率。逾時、出錯、拒答或回了不存在的代號就維持本機規則選的版本。
    fn start_decision(&mut self, id: u64, cx: &mut Context<Self>) {
        let settings = &self.settings;
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        let Some(ocr) = s.ocr.as_ref() else { return };
        let model = settings.ocr.decision_model.trim().to_string();
        let options = decision_options(&ocr.candidates);
        let ids: Vec<String> = options.iter().map(|(id, _)| id.clone()).collect();
        let req = ChoiceRequest {
            api_key: settings.api_key.trim().to_string(),
            model: model.clone(),
            state: st_config::DECISION_STATE.to_string(),
            instructions: st_config::DECISION_INSTRUCTIONS.to_string(),
            options,
        };
        let session_cancel = s.cancel.clone();
        let lang = st_i18n::current();
        let (tx, rx) = async_channel::bounded::<DecisionMsg>(2);
        let thread_tx = tx.clone();
        std::thread::Builder::new()
            .name(format!("ocr-decision-{id}"))
            .spawn(move || {
                let result = st_i18n::scoped(lang, || st_openrouter::decide_choice(&req, &session_cancel));
                let msg = match result {
                    Ok(answer) => read_answer(&answer, &ids),
                    Err(OpenRouterError::Cancelled) => return,
                    Err(e) => DecisionMsg::Failed(e.to_string()),
                };
                let _ = thread_tx.try_send(msg);
            })
            .ok();
        let started = Instant::now();
        let timer = cx.background_executor().timer(DECISION_TIMEOUT);
        cx.background_executor()
            .spawn(async move {
                timer.await;
                let _ = tx.try_send(DecisionMsg::Timeout);
            })
            .detach();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            // 逾時後才到的答案直接丟掉（請求不能中途打斷，執行緒收到回應後自己結束）。
            let Ok(msg) = rx.recv().await else { return };
            this.update(cx, |this, cx| this.on_decided(id, model, msg, started.elapsed(), cx)).ok();
        });
        if let Some(s) = self.current.as_mut().filter(|s| s.id == id) {
            s.task = Some(task);
        }
    }

    fn on_decided(&mut self, id: u64, model: String, msg: DecisionMsg, elapsed: Duration, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if s.phase != Phase::Choosing {
            return;
        }
        let Some(ocr) = s.ocr.as_mut() else { return };
        let fallback = |reason: String| OcrChoice::Fallback(reason);
        let choice = match msg {
            DecisionMsg::Chosen { index, probability, model: answered } => {
                let c = ocr.candidates[index].clone();
                ocr.chosen = index;
                ocr.text = c.text;
                ocr.language = c.language;
                ocr.line_count = c.line_count;
                log::info!(
                    "決策模型 {answered} 選了第 {} 個版本（機率 {}），{} ms",
                    index + 1,
                    probability.map_or_else(|| "-".to_string(), |p| format!("{p:.2}")),
                    elapsed.as_millis()
                );
                OcrChoice::Model { model, elapsed, probability }
            }
            DecisionMsg::Timeout => {
                log::warn!("決策模型 {model} 逾時，改用本機規則");
                fallback(
                    tr!(
                        zh_tw: "決策模型逾時，已改用本機規則",
                        zh_cn: "决策模型超时，已改用本地规则",
                        ja: "判定モデルがタイムアウトしたため、ローカルルールを使用しました",
                        en: "Decision model timed out; local rules were used",
                    )
                    .to_string(),
                )
            }
            DecisionMsg::Refused => {
                log::warn!("決策模型 {model} 拒絕回答，改用本機規則");
                fallback(
                    tr!(
                        zh_tw: "決策模型拒絕回應，已改用本機規則",
                        zh_cn: "决策模型拒绝响应，已改用本地规则",
                        ja: "判定モデルが応答を拒否したため、ローカルルールを使用しました",
                        en: "Decision model declined; local rules were used",
                    )
                    .to_string(),
                )
            }
            DecisionMsg::Unclear => {
                log::warn!("決策模型 {model} 回了不存在的代號，改用本機規則");
                fallback(
                    tr!(
                        zh_tw: "決策模型的回應無效，已改用本機規則",
                        zh_cn: "决策模型的响应无效，已改用本地规则",
                        ja: "判定モデルの応答が無効なため、ローカルルールを使用しました",
                        en: "Decision model response was invalid; local rules were used",
                    )
                    .to_string(),
                )
            }
            DecisionMsg::Failed(e) => {
                log::warn!("決策模型 {model} 失敗，改用本機規則：{e}");
                fallback(tr!(
                    zh_tw: format!("決策模型發生錯誤（{e}），已改用本機規則"),
                    zh_cn: format!("决策模型发生错误（{e}），已改用本地规则"),
                    ja: format!("判定モデルでエラーが発生したため（{e}）、ローカルルールを使用しました"),
                    en: format!("Decision model error ({e}); local rules were used"),
                ))
            }
        };
        ocr.choice = Some(choice);
        s.phase = Phase::Waiting;
        s.task = None;
        cx.notify();
        self.start_request(id, cx);
    }

    fn start_request(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.current.as_ref().is_some_and(|s| s.id == id && s.overlay.is_some()) {
            return self.start_overlay_request(id, cx);
        }
        let model = self.current.as_ref().filter(|s| s.id == id).map(|s| s.model.as_str());
        if let Some(translator) = model.and_then(Translator::from_model) {
            return self.start_translation(id, translator, cx);
        }
        // 單次擷取：這個應用程式的翻譯記憶裡，文字中出現的術語與角色也帶上（連續翻譯自己處理）。
        let recalled = self
            .current
            .as_ref()
            .filter(|s| s.id == id && !s.continuous && s.memory.is_none())
            .and_then(|s| Some((s.project.as_deref()?, s.ocr.as_ref()?)))
            .and_then(|(project, ocr)| self.recall_for_capture(project, &ocr.text));
        let settings = &self.settings;
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if recalled.is_some() {
            s.memory = recalled;
        }
        let lang = st_i18n::current();
        // 只送文字時沒有圖；送截圖時沒有辨識文字。
        let (image, screen_text, system_prompt) = match (s.ocr.as_ref(), s.image_input.as_ref()) {
            (Some(ocr), _) => (None, Some(ocr.text.clone()), st_config::text_system_prompt(lang)),
            (None, Some(image)) => (Some(image.clone()), None, st_config::system_prompt(lang)),
            (None, None) => return,
        };
        let (context, memory) = (s.context.clone(), s.memory.clone());
        let mut system_prompt = system_prompt.to_string();
        if context.is_some() {
            system_prompt.push_str(st_config::context_system_note(lang));
        }
        if memory.is_some() {
            system_prompt.push_str(st_config::memory_system_note(lang));
        }
        // 已知這個模型不吃圖片：不送，直接說明怎麼辦。
        if image.is_some() && find_model(&self.models, &s.model).is_some_and(|m| !m.vision) {
            let message = tr!(
                zh_tw: "此模型不支援影像輸入",
                zh_cn: "此模型不支持图像输入",
                ja: "このモデルは画像入力に対応していません",
                en: "This model doesn't support image input",
            );
            self.fail(id, message.to_string(), cx);
            return;
        }
        let preset = settings
            .presets
            .iter()
            .find(|p| p.id == s.preset_id)
            .unwrap_or_else(|| settings.active_preset());
        let reasoning_effort = resolve_effort(settings.reasoning_effort, find_model(&self.models, &s.model));
        let req = ChatRequest {
            api_key: settings.api_key.trim().to_string(),
            model: s.model.clone(),
            system_prompt,
            user_prompt: settings.render_prompt(preset),
            image,
            screen_text,
            context,
            memory,
            max_tokens: Some(max_tokens_for(reasoning_effort.as_deref())),
            temperature: Some(0.2),
            reasoning_effort,
        };
        self.spawn_chat(id, req, cx);
    }

    /// 在背景送出請求，串流事件交給 `on_stream`。
    fn spawn_chat(&mut self, id: u64, req: ChatRequest, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        let cancel = s.cancel.clone();
        let (tx, rx) = async_channel::unbounded::<StreamMsg>();
        std::thread::Builder::new()
            .name(format!("openrouter-{id}"))
            .spawn(move || {
                let result = st_openrouter::stream_chat(&req, &cancel, |ev| {
                    let _ = tx.send_blocking(StreamMsg::Event(ev));
                });
                let _ = tx.send_blocking(StreamMsg::End(result));
            })
            .ok();

        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(first) = rx.recv().await {
                // 一次把已到的事件都拿出來，減少重繪次數。
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let ended = batch.iter().any(|m| matches!(m, StreamMsg::End(_)));
                if this.update(cx, |this, cx| this.on_stream(id, batch, cx)).is_err() || ended {
                    break;
                }
            }
        });
        if let Some(s) = self.current.as_mut().filter(|s| s.id == id) {
            s.task = Some(task);
        }
    }

    /// 用免金鑰的翻譯服務翻辨識出的文字。提示詞用不上：它只會翻譯。
    fn start_translation(&mut self, id: u64, translator: Translator, cx: &mut Context<Self>) {
        let target_name = self.settings.target_language.trim().to_string();
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        let Some(text) = s.ocr.as_ref().map(|o| o.text.clone()) else { return };
        let Some(target) = st_translate::Language::parse(&target_name) else {
            let message = unsupported_target(translator, &target_name);
            return self.fail(id, message, cx);
        };
        let preferred = match translator {
            Translator::Google => st_translate::Provider::Google,
            Translator::Microsoft => st_translate::Provider::Microsoft,
        };
        let cancel = s.cancel.clone();
        let (tx, rx) = async_channel::bounded(1);
        // 最久要等好幾個服務各自逾時，用自己的執行緒，不佔背景工作的位置。
        std::thread::Builder::new()
            .name(format!("translate-{id}"))
            .spawn(move || {
                let _ = tx.send_blocking(translate_blocks(preferred, &text, &target, &cancel));
            })
            .ok();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(result) = rx.recv().await {
                this.update(cx, |this, cx| this.on_translated(id, result, cx)).ok();
            }
        });
        s.task = Some(task);
    }

    fn on_translated(
        &mut self,
        id: u64,
        result: Result<(String, st_translate::Provider), st_translate::TranslateError>,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if !s.phase.is_busy() {
            return;
        }
        match result {
            Ok((text, provider)) => {
                log::info!("翻譯服務：{provider:?}、{} 字、{} ms", text.chars().count(), s.elapsed().as_millis());
                // 選的服務不通時會自動改用另一家：顯示實際翻譯的那一家。
                s.model = match provider {
                    st_translate::Provider::Google => Translator::Google,
                    st_translate::Provider::Microsoft => Translator::Microsoft,
                }
                .id()
                .to_string();
                s.text = text;
                s.first_token_at = Some(Instant::now());
                s.phase = Phase::Done;
                s.finished_at = Some(Instant::now());
                s.task = None;
                self.remember_line(id, cx);
                cx.emit(AppEvent::SessionFinished { id });
                cx.notify();
            }
            Err(st_translate::TranslateError::Cancelled) => {}
            Err(e) => self.fail(id, e.to_string(), cx),
        }
    }

    fn on_stream(&mut self, id: u64, batch: Vec<StreamMsg>, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if !s.phase.is_busy() {
            return;
        }
        let mut finished = false;
        let mut failure = None;
        for msg in batch {
            match msg {
                StreamMsg::Event(StreamEvent::Started) => {}
                StreamMsg::Event(StreamEvent::Reasoning(r)) => {
                    s.reasoning_chars += r.chars().count();
                    if s.phase == Phase::Waiting {
                        s.phase = Phase::Thinking;
                    }
                }
                StreamMsg::Event(StreamEvent::Delta(d)) => {
                    if d.is_empty() {
                        continue;
                    }
                    if s.overlay_work.receiving() {
                        // 覆蓋原文：收完整的一行才填進對應的那一塊。
                        s.first_token_at.get_or_insert_with(Instant::now);
                        s.fill_overlay(Some(&d));
                    } else if s.first_token_at.is_none() {
                        s.first_token_at = Some(Instant::now());
                        // 模型常在開頭多送換行或空白。
                        s.text.push_str(d.trim_start());
                    } else {
                        s.text.push_str(&d);
                    }
                    s.phase = Phase::Streaming;
                }
                StreamMsg::Event(StreamEvent::Finished { model, usage, .. }) => {
                    if !model.is_empty() {
                        s.model = model;
                    }
                    s.usage = usage;
                    finished = true;
                }
                StreamMsg::End(Ok(())) => finished = true,
                StreamMsg::End(Err(OpenRouterError::Cancelled)) => {}
                StreamMsg::End(Err(e)) => failure = Some(e.to_string()),
            }
        }
        if finished && failure.is_none() && s.overlay_work.receiving() {
            s.fill_overlay(None);
            if s.overlay.as_ref().is_some_and(|o| o.translated() == 0) {
                failure = Some(overlay::unusable_reply().to_string());
            }
        }
        if let Some(msg) = failure {
            self.fail(id, msg, cx);
        } else if finished {
            let trimmed = s.text.trim_end().len();
            s.text.truncate(trimmed);
            s.phase = Phase::Done;
            s.finished_at = Some(Instant::now());
            s.task = None;
            self.remember_line(id, cx);
            cx.emit(AppEvent::SessionFinished { id });
            cx.notify();
        } else {
            cx.notify();
        }
    }

    fn fail(&mut self, id: u64, message: String, cx: &mut Context<Self>) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        s.phase = Phase::Failed(message);
        s.finished_at = Some(Instant::now());
        s.task = None;
        cx.emit(AppEvent::SessionFinished { id });
        cx.notify();
    }

    // ───────────────────────── 設定 ─────────────────────────

    /// 修改設定：立即套用、稍後寫檔。快捷鍵與開機啟動請改用 set_hotkey／set_region_hotkey／set_quick_hotkey／
    /// set_shortcut_hotkey／set_launch_at_startup；新增、刪除自訂快捷鍵用 add_shortcut／remove_shortcut。
    pub fn update_settings(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let before = self.settings.clone();
        f(&mut self.settings);
        // 這幾項要經過系統呼叫，不能直接改。
        self.settings.hotkey = before.hotkey.clone();
        self.settings.region_hotkey = before.region_hotkey.clone();
        self.settings.quick_settings_hotkey = before.quick_settings_hotkey.clone();
        for s in &mut self.settings.shortcuts {
            if let Some(old) = before.shortcut(&s.id) {
                s.hotkey.clone_from(&old.hotkey);
            }
        }
        self.settings.launch_at_startup = before.launch_at_startup;
        if self.settings != before {
            // 「跟隨系統」和明確選同一種語言算沒變；系統語言在執行中換過時，重選「跟隨系統」也會套用。
            let lang = self.settings.language.resolve();
            if lang != st_i18n::current() {
                self.apply_language(lang, cx);
            }
            if self.settings.api_key != before.api_key {
                self.key_check = KeyCheck::Idle;
            }
            // 改成只送文字時先查好辨識語言，設定頁「自動（目前：X）」與提示才不會先閃一下「沒有語言」。
            if sends_text(&self.settings) && !sends_text(&before) {
                self.refresh_ocr_languages(cx);
            }
            // 「關閉」要知道模型能不能關，先把模型資料載下來（失敗過也重試一次）。
            if self.settings.reasoning_effort != before.reasoning_effort
                && matches!(self.models, ModelsState::NotLoaded | ModelsState::Failed(_))
            {
                self.preload_models(cx);
            }
            self.schedule_save(cx);
            cx.emit(AppEvent::SettingsChanged);
            cx.notify();
        }
    }

    /// 換介面語言：全域語言、gpui-component 內建文字、沒改過的內建提示詞、系統匣提示文字，
    /// 以及註冊時產生的快捷鍵錯誤訊息。各 view 收到 notify 重畫時就是新語言。
    fn apply_language(&mut self, lang: Lang, cx: &mut Context<Self>) {
        st_i18n::set_current(lang);
        set_component_locale(lang);
        self.settings.localize(lang);
        if let Some(sys) = self.system.as_ref() {
            sys.set_tooltip(&tray_tooltip(&self.settings.hotkey));
        }
        // 錄製中所有快捷鍵都暫停著，不能註冊回去；錄完會重新產生訊息。
        let has_errors = self.hotkey_error.is_some()
            || self.region_hotkey_error.is_some()
            || self.quick_hotkey_error.is_some()
            || !self.shortcut_errors.is_empty();
        if !self.recording_hotkey && has_errors {
            self.register_saved_hotkey();
        }
        cx.emit(AppEvent::LanguageChanged);
    }

    /// 設定並註冊新的全域快捷鍵。成功時寫入設定；失敗時回傳原因（目前介面語言），舊的快捷鍵保持有效。
    pub fn set_hotkey(&mut self, text: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let hotkey: Hotkey = text.parse().map_err(|e: st_platform::PlatformError| e.to_string())?;
        let result = match hotkey_conflict(&self.settings, hotkey, HotkeyOwner::Main) {
            Some(message) => Err(message),
            None => self.register_main(hotkey),
        };
        let was_recording = std::mem::take(&mut self.recording_hotkey);
        if was_recording {
            cx.emit(AppEvent::HotkeyRecording { active: false });
        }
        match result {
            Ok(()) => {
                self.settings.hotkey = hotkey.to_string();
                self.hotkey_error = None;
                if let Some(sys) = self.system.as_ref() {
                    sys.set_tooltip(&tray_tooltip(&self.settings.hotkey));
                }
                // 錄製期間另外兩個內建快捷鍵也暫停了，要註冊回去。
                if was_recording {
                    self.register_saved_region_hotkey();
                    self.register_saved_quick_hotkey();
                }
                self.register_saved_shortcuts();
                self.schedule_save(cx);
                cx.emit(AppEvent::SettingsChanged);
                cx.notify();
                Ok(())
            }
            Err(e) => {
                // 錄製期間舊的被取消了，要註冊回去。
                self.register_saved_hotkey();
                cx.notify();
                Err(e)
            }
        }
    }

    /// 設定並註冊框選擷取的快捷鍵；空字串＝不使用。成功時寫入設定；失敗時回傳原因，舊的保持有效。
    pub fn set_region_hotkey(&mut self, text: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let text = text.trim();
        let parsed: Option<Hotkey> = if text.is_empty() {
            None
        } else {
            Some(text.parse().map_err(|e: st_platform::PlatformError| e.to_string())?)
        };
        let result = match parsed {
            Some(hk) => match hotkey_conflict(&self.settings, hk, HotkeyOwner::Region) {
                Some(message) => Err(message),
                None => self.register_region(parsed),
            },
            None => self.register_region(None),
        };
        let was_recording = std::mem::take(&mut self.recording_hotkey);
        if was_recording {
            cx.emit(AppEvent::HotkeyRecording { active: false });
        }
        match result {
            Ok(()) => {
                self.settings.region_hotkey = parsed.map(|h| h.to_string()).unwrap_or_default();
                self.region_hotkey_error = None;
                // 錄製期間另外兩個內建快捷鍵也暫停了，要註冊回去。
                if was_recording {
                    self.register_saved_main_hotkey();
                    self.register_saved_quick_hotkey();
                }
                self.register_saved_shortcuts();
                self.schedule_save(cx);
                cx.emit(AppEvent::SettingsChanged);
                cx.notify();
                Ok(())
            }
            Err(e) => {
                self.register_saved_hotkey();
                cx.notify();
                Err(e)
            }
        }
    }

    /// 設定並註冊「快捷設定」的快捷鍵；空字串＝不使用。成功時寫入設定；失敗時回傳原因，舊的保持有效。
    pub fn set_quick_hotkey(&mut self, text: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let text = text.trim();
        let parsed: Option<Hotkey> = if text.is_empty() {
            None
        } else {
            Some(text.parse().map_err(|e: st_platform::PlatformError| e.to_string())?)
        };
        let result = match parsed {
            Some(hk) => match hotkey_conflict(&self.settings, hk, HotkeyOwner::Quick) {
                Some(message) => Err(message),
                None => self.register_quick(parsed),
            },
            None => self.register_quick(None),
        };
        let was_recording = std::mem::take(&mut self.recording_hotkey);
        if was_recording {
            cx.emit(AppEvent::HotkeyRecording { active: false });
        }
        match result {
            Ok(()) => {
                self.settings.quick_settings_hotkey = parsed.map(|h| h.to_string()).unwrap_or_default();
                self.quick_hotkey_error = None;
                // 錄製期間另外兩個內建快捷鍵也暫停了，要註冊回去。
                if was_recording {
                    self.register_saved_main_hotkey();
                    self.register_saved_region_hotkey();
                }
                self.register_saved_shortcuts();
                self.schedule_save(cx);
                cx.emit(AppEvent::SettingsChanged);
                cx.notify();
                Ok(())
            }
            Err(e) => {
                self.register_saved_hotkey();
                cx.notify();
                Err(e)
            }
        }
    }

    /// 新增一個自訂快捷鍵（還沒設定按鍵，其餘跟隨目前設定），回傳新 id（UI 接著讓使用者編輯它）。
    pub fn add_shortcut(&mut self, cx: &mut Context<Self>) -> String {
        let id = self.settings.add_shortcut();
        self.schedule_save(cx);
        cx.emit(AppEvent::SettingsChanged);
        cx.notify();
        id
    }

    /// 刪除自訂快捷鍵並取消註冊。正在錄製快捷鍵時一併結束錄製。
    pub fn remove_shortcut(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.settings.remove_shortcut(id) {
            return;
        }
        self.end_hotkey_recording(cx);
        self.register_saved_shortcuts();
        self.schedule_save(cx);
        cx.emit(AppEvent::SettingsChanged);
        cx.notify();
    }

    /// 修改自訂快捷鍵的設定集（名稱、提示詞、擷取方式、送出內容、顯示方式）。按鍵改用 set_shortcut_hotkey。
    pub fn update_shortcut(&mut self, id: &str, cx: &mut Context<Self>, f: impl FnOnce(&mut Shortcut)) {
        self.update_settings(cx, |s| {
            if let Some(shortcut) = s.shortcut_mut(id) {
                f(shortcut);
            }
        });
    }

    /// 設定並註冊自訂快捷鍵的按鍵；空字串＝不使用。成功時寫入設定；失敗時回傳原因（目前介面語言），舊的保持有效。
    pub fn set_shortcut_hotkey(&mut self, id: &str, text: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let text = text.trim();
        let parsed: Option<Hotkey> = if text.is_empty() {
            None
        } else {
            Some(text.parse().map_err(|e: PlatformError| e.to_string())?)
        };
        let new = parsed.map(|h| h.to_string()).unwrap_or_default();
        let mut result = match parsed {
            Some(hk) => hotkey_conflict(&self.settings, hk, HotkeyOwner::Shortcut(id)).map_or(Ok(()), Err),
            None => Ok(()),
        };
        if result.is_ok() && parsed.is_some() && self.system.is_none() {
            result = Err(self.no_service());
        }
        let was_recording = std::mem::take(&mut self.recording_hotkey);
        let old = match self.settings.shortcut_mut(id) {
            Some(s) if result.is_ok() => Some(std::mem::replace(&mut s.hotkey, new)),
            _ => None,
        };
        // 錄製期間全部快捷鍵都暫停了，要註冊回去（成功或失敗都一樣）。
        if was_recording {
            self.register_saved_hotkey();
        } else {
            self.register_saved_shortcuts();
        }
        if let Some(old) = old {
            match self.shortcut_errors.get(id).cloned() {
                // 新的按鍵註冊不了（被別的程式占用）：換回舊的。
                Some(e) => {
                    if let Some(s) = self.settings.shortcut_mut(id) {
                        s.hotkey = old;
                    }
                    self.register_saved_shortcuts();
                    result = Err(e);
                }
                None => {
                    self.schedule_save(cx);
                    cx.emit(AppEvent::SettingsChanged);
                }
            }
        }
        if was_recording {
            cx.emit(AppEvent::HotkeyRecording { active: false });
        }
        cx.notify();
        result
    }

    fn register_main(&self, hotkey: Hotkey) -> Result<(), String> {
        match self.system.as_ref() {
            Some(sys) => sys.set_hotkey(hotkey).map_err(|e| e.to_string()),
            None => Err(self.no_service()),
        }
    }

    fn register_region(&self, hotkey: Option<Hotkey>) -> Result<(), String> {
        match self.system.as_ref() {
            Some(sys) => sys.set_region_hotkey(hotkey).map_err(|e| e.to_string()),
            None if hotkey.is_none() => Ok(()),
            None => Err(self.no_service()),
        }
    }

    fn register_quick(&self, hotkey: Option<Hotkey>) -> Result<(), String> {
        match self.system.as_ref() {
            Some(sys) => sys.set_quick_hotkey(hotkey).map_err(|e| e.to_string()),
            None if hotkey.is_none() => Ok(()),
            None => Err(self.no_service()),
        }
    }

    fn no_service(&self) -> String {
        self.system_error.clone().unwrap_or_else(|| {
            tr!(
                zh_tw: "背景服務未啟動，無法設定快捷鍵",
                zh_cn: "后台服务未启动，无法设置快捷键",
                ja: "バックグラウンドサービスが起動していないため、ショートカットを設定できません",
                en: "Background service isn't running. Shortcuts are unavailable.",
            )
            .to_string()
        })
    }

    /// 開始錄製新快捷鍵：暫停全域快捷鍵，避免按到目前的組合就觸發擷取。
    pub fn begin_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        // 全部快捷鍵都暫停：錄製時按到任一個目前的組合都不能觸發擷取。
        if let Some(sys) = self.system.as_ref() {
            sys.clear_hotkey();
            let _ = sys.set_region_hotkey(None);
            let _ = sys.set_quick_hotkey(None);
            sys.set_custom_hotkeys(&[]);
        }
        self.recording_hotkey = true;
        cx.emit(AppEvent::HotkeyRecording { active: true });
        cx.notify();
    }

    /// 結束錄製（取消或失去焦點）：恢復設定裡的快捷鍵。
    pub fn end_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording_hotkey {
            self.recording_hotkey = false;
            self.register_saved_hotkey();
            cx.emit(AppEvent::HotkeyRecording { active: false });
            cx.notify();
        }
    }

    /// 開機自動啟動。
    pub fn set_launch_at_startup(&mut self, enabled: bool, cx: &mut Context<Self>) -> Result<(), String> {
        if self.persist {
            st_platform::set_autostart(enabled).map_err(|e| e.to_string())?;
        }
        self.settings.launch_at_startup = enabled;
        self.schedule_save(cx);
        cx.emit(AppEvent::SettingsChanged);
        cx.notify();
        Ok(())
    }

    /// 加入或移除常用模型。
    pub fn toggle_favorite_model(&mut self, id: &str, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| {
            s.toggle_favorite_model(id);
        });
    }

    /// 新增自訂提示詞，回傳新 id（UI 接著讓使用者編輯它）。
    pub fn add_custom_preset(&mut self, cx: &mut Context<Self>) -> String {
        let id = self.settings.add_custom_preset();
        self.schedule_save(cx);
        cx.emit(AppEvent::SettingsChanged);
        cx.notify();
        id
    }

    /// 讀取 OpenRouter 上的文字模型清單（帶 `vision`：支不支援圖片；UI 依送出內容過濾）。
    pub fn load_models(&mut self, cx: &mut Context<Self>) {
        if self.models == ModelsState::Loading {
            return;
        }
        self.models = ModelsState::Loading;
        cx.notify();
        self.models_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { st_openrouter::list_models() })
                .await;
            this.update(cx, |this, cx| {
                this.models = match result {
                    Ok(list) => ModelsState::Loaded(list),
                    Err(e) => ModelsState::Failed(e.to_string()),
                };
                cx.notify();
            })
            .ok();
        }));
    }

    /// 讀取 OpenRouter 上的決策模型清單（Decisions API 用的模型，例如 Jev 1.14；不需要金鑰）。
    pub fn load_decision_models(&mut self, cx: &mut Context<Self>) {
        if self.decision_models == ModelsState::Loading {
            return;
        }
        self.decision_models = ModelsState::Loading;
        cx.notify();
        self.decision_models_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { st_openrouter::list_decision_models() })
                .await;
            this.update(cx, |this, cx| {
                this.decision_models = match result {
                    Ok(list) => ModelsState::Loaded(list),
                    Err(e) => ModelsState::Failed(e.to_string()),
                };
                cx.notify();
            })
            .ok();
        }));
    }

    /// 檢查目前的 API 金鑰。
    pub fn check_key(&mut self, cx: &mut Context<Self>) {
        let key = self.settings.api_key.trim().to_string();
        self.key_check = KeyCheck::Checking;
        cx.notify();
        self.key_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { st_openrouter::check_key(&key) })
                .await;
            this.update(cx, |this, cx| {
                this.key_check = match result {
                    Ok(status) => KeyCheck::Valid(status),
                    Err(e) => KeyCheck::Invalid(e.to_string()),
                };
                cx.notify();
            })
            .ok();
        }));
    }

    /// 思考深度不是「預設」時先載入模型資料（啟動時由 main 呼叫），送出時才查得到模型能不能關閉思考。
    pub fn preload_models(&mut self, cx: &mut Context<Self>) {
        if self.settings.reasoning_effort != ReasoningEffort::Default && !matches!(self.models, ModelsState::Loaded(_)) {
            self.load_models(cx);
        }
    }

    // ───────────────────────── 本機文字辨識 ─────────────────────────

    /// 重新查已安裝的 Windows 辨識語言（設定頁打開「送出內容」時呼叫；使用者可能剛裝好語言）。
    pub fn refresh_ocr_languages(&mut self, cx: &mut Context<Self>) {
        if self.ocr_languages_task.is_some() {
            return;
        }
        self.ocr_languages_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let list = cx.background_executor().spawn(async move { st_ocr::windows_languages() }).await;
            this.update(cx, |this, cx| {
                this.ocr_languages_task = None;
                if this.ocr_languages != list {
                    this.ocr_languages = list;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// 啟動時（整合層呼叫）：只送文字時先查好辨識語言。送截圖時不查，不載入用不到的辨識元件。
    pub fn preload_ocr_languages(&mut self, cx: &mut Context<Self>) {
        if sends_text(&self.settings) {
            self.refresh_ocr_languages(cx);
        }
    }

    /// 安裝某語言的 Windows 文字辨識元件（設定頁選單點了「未安裝」的語言）。Windows 會先跳出系統管理員確認視窗；
    /// 裝好後更新清單並選它。已在安裝中就忽略。
    pub fn install_ocr_language(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if self.ocr_install_task.is_some() || matches!(self.ocr_install, OcrInstall::Installing(_)) {
            return;
        }
        let ui_lang = st_i18n::current();
        let (tx, rx) = async_channel::bounded(1);
        // 安裝可能要一兩分鐘，不佔用背景執行緒池。
        let spawned = std::thread::Builder::new().name("ocr-language-install".into()).spawn(move || {
            let result = st_i18n::scoped(ui_lang, || st_ocr::install_windows_language(lang).map_err(|e| (e.clone(), e.to_string())));
            let languages = st_ocr::windows_languages();
            let _ = tx.send_blocking((result, languages));
        });
        if let Err(e) = spawned {
            self.ocr_install = OcrInstall::Failed { lang, message: e.to_string() };
            cx.notify();
            return;
        }
        self.ocr_install = OcrInstall::Installing(lang);
        cx.notify();
        self.ocr_install_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok((result, languages)) = rx.recv().await else { return };
            this.update(cx, |this, cx| {
                this.ocr_install_task = None;
                this.ocr_languages = languages;
                this.ocr_install = match result {
                    Ok(()) => match this.ocr_languages.iter().find(|l| Lang::from_tag(&l.tag) == Some(lang)) {
                        Some(installed) => {
                            let tag = installed.tag.clone();
                            this.update_settings(cx, |s| s.ocr.windows_language = tag);
                            OcrInstall::Idle
                        }
                        None => OcrInstall::Failed {
                            lang,
                            message: tr!(
                                zh_tw: "安裝完成，請重新啟動 Piculet 以套用",
                                zh_cn: "安装完成，请重新启动 Piculet 以应用",
                                ja: "インストールが完了しました。適用するには Piculet を再起動してください",
                                en: "Installed. Restart Piculet to apply",
                            )
                            .to_string(),
                        },
                    },
                    Err((st_ocr::InstallError::Declined, _)) => OcrInstall::Idle,
                    Err((_, message)) => OcrInstall::Failed { lang, message },
                };
                cx.notify();
            })
            .ok();
        }));
    }

    /// 預覽用：直接設定安裝辨識語言的狀態（不安裝）。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_ocr_install(&mut self, state: OcrInstall, cx: &mut Context<Self>) {
        self.ocr_install = state;
        cx.notify();
    }

    /// 下載高準確度辨識的模型。只有使用者按「下載」才呼叫，不會自動下載。
    pub fn download_paddle(&mut self, cx: &mut Context<Self>) {
        // 上一個下載（含剛取消、還在收尾的）結束前不開新的，免得兩個執行緒寫同一批檔案。
        if self.paddle_cancel.is_some() || self.paddle_task.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let dir = Settings::models_dir();
        let lang = st_i18n::current();
        let (tx, rx) = async_channel::unbounded::<DownloadMsg>();
        let spawned = std::thread::Builder::new().name("paddle-download".into()).spawn({
            let cancel = cancel.clone();
            move || {
                let result = st_i18n::scoped(lang, || {
                    st_ocr::paddle_models::download(&dir, &cancel, &mut |done, total| {
                        let _ = tx.try_send(DownloadMsg::Progress(done, total));
                    })
                });
                let _ = tx.send_blocking(DownloadMsg::End(result));
            }
        });
        if let Err(e) = spawned {
            self.paddle = PaddleState::Failed(e.to_string());
            cx.notify();
            return;
        }
        self.paddle_cancel = Some(cancel.clone());
        self.paddle = PaddleState::Downloading { done: 0, total: PADDLE_DOWNLOAD_BYTES };
        cx.notify();
        self.paddle_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(first) = rx.recv().await {
                // 一次把已到的訊息都拿出來：進度只用最新的，有結束就處理結束。
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let mut progress = None;
                let mut end = None;
                for msg in batch {
                    match msg {
                        DownloadMsg::Progress(done, total) => progress = Some((done, total)),
                        DownloadMsg::End(result) => end = Some(result),
                    }
                }
                let ended = end.is_some();
                let alive = this
                    .update(cx, |this, cx| {
                        let cancelled = cancel.load(Ordering::SeqCst);
                        if let Some(result) = end {
                            this.paddle_cancel = None;
                            this.paddle_task = None;
                            this.paddle = match result {
                                Ok(()) => PaddleState::Installed,
                                Err(_) if cancelled => PaddleState::NotInstalled,
                                Err(message) => PaddleState::Failed(message),
                            };
                        } else if let Some((done, total)) = progress.filter(|_| !cancelled) {
                            this.paddle = PaddleState::Downloading { done, total };
                        }
                        cx.notify();
                    })
                    .is_ok();
                if ended || !alive {
                    break;
                }
            }
        }));
    }

    /// 停止下載（已下載的部分會刪掉）。
    pub fn cancel_paddle_download(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.paddle_cancel.as_ref() {
            cancel.store(true, Ordering::SeqCst);
            self.paddle = PaddleState::NotInstalled;
            cx.notify();
        }
    }

    /// 刪除已下載的模型（先釋放載入中的模型）。
    pub fn remove_paddle(&mut self, cx: &mut Context<Self>) {
        if self.paddle_cancel.is_some() || self.paddle_task.is_some() {
            return;
        }
        let dir = Settings::models_dir();
        let lang = st_i18n::current();
        self.paddle_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_executor()
                .spawn(async move { st_i18n::scoped(lang, || st_ocr::paddle_models::remove(&dir)) })
                .await;
            this.update(cx, |this, cx| {
                this.paddle_task = None;
                this.paddle = match result {
                    Ok(()) => PaddleState::NotInstalled,
                    Err(message) => PaddleState::Failed(message),
                };
                cx.notify();
            })
            .ok();
        }));
    }

    /// 立即寫檔（結束程式前呼叫）。
    pub fn flush_save(&mut self) {
        self.save_task = None;
        if !self.persist {
            return;
        }
        if let Err(e) = self.settings.save() {
            eprintln!("Piculet: 寫入設定失敗：{e}");
        }
    }

    /// 啟動時註冊設定裡的所有快捷鍵（整合層呼叫）；錄製結束或失敗時也用它還原。
    pub fn register_saved_hotkey(&mut self) {
        let Some(sys) = self.system.as_ref() else { return };
        sys.set_tooltip(&tray_tooltip(&self.settings.hotkey));
        self.register_saved_main_hotkey();
        self.register_saved_region_hotkey();
        self.register_saved_quick_hotkey();
        self.register_saved_shortcuts();
    }

    fn register_saved_main_hotkey(&mut self) {
        if self.system.is_none() {
            return;
        }
        self.hotkey_error = match self.settings.hotkey.parse::<Hotkey>() {
            Ok(hk) => self.register_main(hk).err(),
            Err(e) => Some(e.to_string()),
        };
    }

    /// 把自訂快捷鍵註冊成設定裡的那一組，並更新 `shortcut_errors`。要在兩個內建快捷鍵註冊之後呼叫。
    fn register_saved_shortcuts(&mut self) {
        let Some(sys) = self.system.as_ref() else { return };
        self.shortcut_errors.clear();
        let mut wanted = Vec::new();
        for (id, hotkey) in shortcut_bindings(&self.settings) {
            match hotkey {
                Ok(hk) => wanted.push((id, hk)),
                Err(message) => {
                    self.shortcut_errors.insert(id, message);
                }
            }
        }
        let keys: Vec<Hotkey> = wanted.iter().map(|(_, hk)| *hk).collect();
        for ((id, _), result) in wanted.into_iter().zip(sys.set_custom_hotkeys(&keys)) {
            if let Err(e) = result {
                self.shortcut_errors.insert(id, e.to_string());
            }
        }
    }

    fn register_saved_region_hotkey(&mut self) {
        if self.system.is_none() {
            return;
        }
        let text = self.settings.region_hotkey.trim().to_string();
        self.region_hotkey_error = if text.is_empty() {
            self.register_region(None).err()
        } else {
            match text.parse::<Hotkey>() {
                Ok(hk) if self.settings.hotkey.parse::<Hotkey>() == Ok(hk) => {
                    let _ = self.register_region(None);
                    Some(duplicate_not_registered(HotkeyOwner::Main))
                }
                Ok(hk) => self.register_region(Some(hk)).err(),
                Err(e) => Some(e.to_string()),
            }
        };
    }

    /// 「快捷設定」的快捷鍵。設定檔被手動改成和另外兩個內建的相同時不註冊（內建的依序優先）。
    fn register_saved_quick_hotkey(&mut self) {
        if self.system.is_none() {
            return;
        }
        let text = self.settings.quick_settings_hotkey.trim().to_string();
        self.quick_hotkey_error = if text.is_empty() {
            self.register_quick(None).err()
        } else {
            match text.parse::<Hotkey>() {
                Ok(hk) => {
                    let same = |t: &str| t.parse::<Hotkey>() == Ok(hk);
                    let taken = if same(&self.settings.hotkey) {
                        Some(HotkeyOwner::Main)
                    } else if same(&self.settings.region_hotkey) {
                        Some(HotkeyOwner::Region)
                    } else {
                        None
                    };
                    match taken {
                        Some(owner) => {
                            let _ = self.register_quick(None);
                            Some(duplicate_not_registered(owner))
                        }
                        None => self.register_quick(Some(hk)).err(),
                    }
                }
                Err(e) => Some(e.to_string()),
            }
        };
    }

    /// 背景服務（整合層用）。
    pub fn system(&self) -> Option<&Rc<SystemService>> {
        self.system.as_ref()
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            this.update(cx, |this, _| this.flush_save()).ok();
        }));
    }
}

/// gpui-component 內建文字（輸入框右鍵選單等）的語系。它只有英文、簡體與繁體（zh-HK），日文用英文。
pub fn set_component_locale(lang: Lang) {
    gpui_component::set_locale(match lang {
        Lang::ZhTw => "zh-HK",
        Lang::ZhCn => "zh-CN",
        Lang::Ja | Lang::En => "en",
    });
}

pub fn tray_tooltip(hotkey: &str) -> String {
    tr!(
        zh_tw: format!("Piculet｜{hotkey} 擷取"),
        zh_cn: format!("Piculet｜{hotkey} 截取"),
        ja: format!("Piculet｜{hotkey} でキャプチャ"),
        en: format!("Piculet | {hotkey} to capture"),
    )
}

/// 一般設定或任何一個自訂快捷鍵會用到本機辨識。
pub fn sends_text(s: &Settings) -> bool {
    CapturePlan::general(s).send == SendMode::Text
        || s.shortcuts.iter().any(|c| CapturePlan::shortcut(s, c).send == SendMode::Text)
}

fn unsupported_target(translator: Translator, target: &str) -> String {
    tr!(
        zh_tw: format!("{}不支援目標語言「{target}」", translator.name()),
        zh_cn: format!("{}不支持目标语言“{target}”", translator.name()),
        ja: format!("{}は翻訳先の言語「{target}」に対応していません", translator.name()),
        en: format!("{} doesn't support the target language \"{target}\"", translator.name()),
    )
}

/// 一般設定或任何一個自訂快捷鍵用的是 OpenRouter 的模型（要金鑰）。全部都用翻譯服務時是 false。
#[allow(dead_code)] // 給設定畫面用。
pub fn needs_api_key(s: &Settings) -> bool {
    let uses_model = |model: &str| Translator::from_model(model).is_none();
    uses_model(&s.model) || s.shortcuts.iter().any(|c| c.model.as_deref().is_some_and(uses_model))
}

/// 翻譯服務認不認得這個「目標語言」（使用者自己打的文字）。
#[allow(dead_code)] // 給設定畫面用。
pub fn translators_support(target_language: &str) -> bool {
    st_translate::Language::parse(target_language).is_some()
}

/// 辨識出的文字用空行分成畫面上的各個區塊：一塊一段送去翻，譯文照原本的分段接回來。
/// 回傳譯文，以及實際翻譯的服務（各段不同時取第一段的）。
fn translate_blocks(
    preferred: st_translate::Provider,
    text: &str,
    target: &st_translate::Language,
    cancel: &AtomicBool,
) -> Result<(String, st_translate::Provider), st_translate::TranslateError> {
    let blocks: Vec<&str> = text.split("\n\n").map(str::trim).filter(|b| !b.is_empty()).collect();
    let translated = st_translate::translate(preferred, &blocks, target, cancel)?;
    let provider = translated.first().map_or(preferred, |t| t.provider);
    let text = translated.iter().map(|t| t.text.trim()).collect::<Vec<_>>().join("\n\n");
    Ok((text, provider))
}

/// 內建快捷鍵的名稱（和設定頁的群組名稱相同）。
fn builtin_name(owner: HotkeyOwner) -> &'static str {
    match owner {
        HotkeyOwner::Main => tr!(zh_tw: "螢幕擷取", zh_cn: "屏幕截取", ja: "画面キャプチャ", en: "Screen capture"),
        HotkeyOwner::Region => tr!(zh_tw: "範圍擷取", zh_cn: "区域截取", ja: "範囲キャプチャ", en: "Region capture"),
        HotkeyOwner::Quick | HotkeyOwner::Shortcut(_) => quick_settings_name(),
    }
}

/// 「快捷設定」（小視窗、系統匣選單、設定頁的群組）。
pub fn quick_settings_name() -> &'static str {
    tr!(zh_tw: "快捷設定", zh_cn: "快捷设置", ja: "クイック設定", en: "Quick settings")
}

/// 設定檔裡的內建快捷鍵和前面的另一個內建快捷鍵相同，沒有註冊。
fn duplicate_not_registered(owner: HotkeyOwner) -> String {
    let name = builtin_name(owner);
    tr!(
        zh_tw: format!("與「{name}」重複，未註冊"),
        zh_cn: format!("与“{name}”重复，未注册"),
        ja: format!("「{name}」と重複しているため、登録されていません"),
        en: format!("Not registered: already used by {name}"),
    )
}

/// `hotkey` 已經給別的用途用了 → 說明是誰（目前介面語言）。`owner` 是要用它的那個，不和自己比。
fn hotkey_conflict(s: &Settings, hotkey: Hotkey, owner: HotkeyOwner) -> Option<String> {
    let same = |text: &str| text.parse::<Hotkey>() == Ok(hotkey);
    let builtins = [
        (HotkeyOwner::Main, &s.hotkey),
        (HotkeyOwner::Region, &s.region_hotkey),
        (HotkeyOwner::Quick, &s.quick_settings_hotkey),
    ];
    if let Some((other, _)) = builtins.into_iter().find(|(other, text)| *other != owner && same(text)) {
        let name = builtin_name(other);
        return Some(tr!(
            zh_tw: format!("與「{name}」的快捷鍵重複"),
            zh_cn: format!("与“{name}”的快捷键重复"),
            ja: format!("「{name}」のショートカットと重複しています"),
            en: format!("Already used by {name}"),
        ));
    }
    let other = s.shortcuts.iter().find(|c| owner != HotkeyOwner::Shortcut(&c.id) && same(&c.hotkey))?;
    let name = other.display_name();
    Some(tr!(
        zh_tw: format!("與自訂快捷鍵「{name}」重複"),
        zh_cn: format!("与自定义快捷键“{name}”重复"),
        ja: format!("カスタムショートカット「{name}」と重複しています"),
        en: format!("Already used by custom shortcut \"{name}\""),
    ))
}

/// 有設定按鍵的自訂快捷鍵要註冊什麼；不能註冊的給原因。
/// 設定檔可能被手動改過而重複：和內建的相同就不註冊，自訂的彼此相同時只註冊前面那個。
fn shortcut_bindings(s: &Settings) -> Vec<(String, Result<Hotkey, String>)> {
    let mut seen = Vec::new();
    s.shortcuts
        .iter()
        .filter(|c| !c.hotkey.trim().is_empty())
        .map(|c| {
            let binding = c.hotkey.parse::<Hotkey>().map_err(|e| e.to_string()).and_then(|hk| {
                let builtin = [&s.hotkey, &s.region_hotkey, &s.quick_settings_hotkey]
                    .iter()
                    .any(|t| t.parse::<Hotkey>() == Ok(hk));
                if builtin || seen.contains(&hk) {
                    return Err(hotkey_conflict(s, hk, HotkeyOwner::Shortcut(&c.id)).unwrap_or_default());
                }
                seen.push(hk);
                Ok(hk)
            });
            (c.id.clone(), binding)
        })
        .collect()
}

/// 去掉空白後一樣就算同一份辨識結果。
fn same_text(a: &str, b: &str) -> bool {
    a.chars().filter(|c| !c.is_whitespace()).eq(b.chars().filter(|c| !c.is_whitespace()))
}

/// 本機規則：`text_quality` 最高的版本（同分取前面的）。
fn best_by_quality(candidates: &[OcrCandidate]) -> usize {
    let mut best = 0;
    let mut best_score = f32::NEG_INFINITY;
    for (i, c) in candidates.iter().enumerate() {
        let score = st_ocr::text_quality(&c.text);
        if score > best_score {
            best = i;
            best_score = score;
        }
    }
    best
}

/// 決策題的選項：代號 A、B、C… 依語言清單順序，說明是 `OCR recognition language: {tag}\n\n{text}`。
fn decision_options(candidates: &[OcrCandidate]) -> Vec<(String, String)> {
    candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let id = ((b'A' + i as u8) as char).to_string();
            let language = c.language.as_deref().unwrap_or("unknown");
            (id, format!("OCR recognition language: {language}\n\n{}", c.text))
        })
        .collect()
}

/// 決策模型的回答 → 選中第幾個版本。代號必須是 `ids` 之一；機率依代號取（不依位置）。
fn read_answer(answer: &ChoiceAnswer, ids: &[String]) -> DecisionMsg {
    let Some(choice) = answer.choice.as_deref() else { return DecisionMsg::Refused };
    let Some(index) = ids.iter().position(|id| id == choice) else { return DecisionMsg::Unclear };
    let probability = answer
        .probabilities
        .iter()
        .find(|(id, _)| id == choice)
        .map(|(_, p)| p.clamp(0.0, 1.0) as f32);
    DecisionMsg::Chosen { index, probability, model: answer.model.clone() }
}

/// 在已載入的模型清單裡找這個模型；還沒載入或不在清單裡 → None。
fn find_model<'a>(models: &'a ModelsState, id: &str) -> Option<&'a ModelInfo> {
    match models {
        ModelsState::Loaded(list) => list.iter().find(|m| m.id == id),
        _ => None,
    }
}

/// OpenRouter 的 effort 由低到高。
const EFFORT_RANK: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// 實際要送的 `reasoning.effort`；None 表示不送（由模型決定）。
/// `model` 是 None 時（模型資料還沒載入）照設定送，OpenRouter 會換成最接近的等級。
fn resolve_effort(choice: ReasoningEffort, model: Option<&ModelInfo>) -> Option<String> {
    // 已知模型不會思考：送了也沒用，不送。
    if model.is_some_and(|m| m.reasoning.is_none()) {
        return None;
    }
    let value = match choice {
        ReasoningEffort::Default => return None,
        ReasoningEffort::Off => match model.and_then(|m| m.reasoning.as_ref()) {
            // 不能關閉的模型送 none 會被拒絕：改用它支援的最低等級。
            Some(r) if r.mandatory => {
                let lowest = r.supported_efforts.as_ref().and_then(|list| {
                    list.iter()
                        .filter(|e| e.as_str() != "none")
                        .filter_map(|e| EFFORT_RANK.iter().position(|r| r == e).map(|i| (i, e)))
                        .min_by_key(|(i, _)| *i)
                        .map(|(_, e)| e.clone())
                });
                return Some(lowest.unwrap_or_else(|| "minimal".to_string()));
            }
            _ => "none",
        },
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
    };
    Some(value.to_string())
}

/// Anthropic 的思考預算是 max_tokens 的比例（中 50%、高 80%），思考深時要給大一點，才有空間輸出答案。
/// 依實際送出的 effort 決定；沒送（預設、模型不會思考）維持 4096。
fn max_tokens_for(effort: Option<&str>) -> u32 {
    match effort {
        Some("medium") => 8192,
        Some("high") => 16384,
        _ => 4096,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CaptureArea, CapturePlan, DecisionMsg, HotkeyOwner, ModelsState, OcrCandidate, decision_options,
        duplicate_not_registered, find_model, hotkey_conflict, max_tokens_for, read_answer, resolve_effort, same_text,
        sends_text, shortcut_bindings,
        Translator, needs_api_key, translators_support,
    };
    use st_config::{CaptureRect, DisplayMode, ReasoningEffort, SendMode, Settings, Shortcut, ShortcutCapture};
    use st_openrouter::{ChoiceAnswer, ModelInfo, ModelReasoning};

    fn model(id: &str, reasoning: Option<ModelReasoning>) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: id.into(),
            context_length: None,
            created: None,
            prompt_price_per_m: None,
            completion_price_per_m: None,
            reasoning,
            vision: true,
        }
    }

    fn answer(choice: Option<&str>, probabilities: &[(&str, f64)]) -> ChoiceAnswer {
        ChoiceAnswer {
            model: "typesafe/jev-1.14-20261014".into(),
            choice: choice.map(Into::into),
            probabilities: probabilities.iter().map(|(id, p)| (id.to_string(), *p)).collect(),
            usage: None,
        }
    }

    #[test]
    fn reads_decision_answers_by_option_id() {
        let ids = vec!["A".to_string(), "B".to_string()];
        // 機率依代號取，不依位置。
        match read_answer(&answer(Some("B"), &[("B", 0.93), ("A", 0.07)]), &ids) {
            DecisionMsg::Chosen { index, probability, model } => {
                assert_eq!(index, 1);
                assert_eq!(probability, Some(0.93));
                assert_eq!(model, "typesafe/jev-1.14-20261014");
            }
            _ => panic!("expected Chosen"),
        }
        // 沒給機率也算選中。
        assert!(matches!(
            read_answer(&answer(Some("A"), &[]), &ids),
            DecisionMsg::Chosen { index: 0, probability: None, .. }
        ));
        // 拒答、不存在的代號。
        assert!(matches!(read_answer(&answer(None, &[]), &ids), DecisionMsg::Refused));
        assert!(matches!(read_answer(&answer(Some("C"), &[("C", 1.0)]), &ids), DecisionMsg::Unclear));
        assert!(matches!(read_answer(&answer(Some("a"), &[]), &ids), DecisionMsg::Unclear));
    }

    #[test]
    fn decision_options_label_each_version_with_its_language() {
        let c = |lang: Option<&str>, text: &str| OcrCandidate {
            language: lang.map(Into::into),
            text: text.into(),
            line_count: 1,
        };
        let options = decision_options(&[c(Some("zh-Hant-TW"), "你好"), c(Some("ja"), "こんにちは\n2行目"), c(None, "x")]);
        assert_eq!(
            options,
            vec![
                ("A".to_string(), "OCR recognition language: zh-Hant-TW\n\n你好".to_string()),
                ("B".to_string(), "OCR recognition language: ja\n\nこんにちは\n2行目".to_string()),
                ("C".to_string(), "OCR recognition language: unknown\n\nx".to_string()),
            ]
        );
    }

    const RECT: CaptureRect = CaptureRect { x: -1920, y: 340, width: 800, height: 600 };
    const OTHER_RECT: CaptureRect = CaptureRect { x: 10, y: 20, width: 30, height: 40 };

    fn shortcut(id: &str, hotkey: &str) -> Shortcut {
        Shortcut { id: id.into(), name: id.into(), hotkey: hotkey.into(), ..Shortcut::default() }
    }

    #[test]
    fn shortcut_plan_follows_general_settings_when_unset() {
        let mut s = Settings {
            active_preset: "summarize".into(),
            display_mode: DisplayMode::Subtitle,
            ..Settings::default()
        };
        s.ocr.send = SendMode::Text;
        // 一般設定的固定範圍不影響自訂快捷鍵：擷取方式看它自己的。
        s.capture.fixed_region = Some(RECT);
        s.capture.fixed_region_enabled = true;
        let plan = CapturePlan::shortcut(&s, &shortcut("a", "F9"));
        assert_eq!(plan.shortcut_id.as_deref(), Some("a"));
        assert_eq!(plan.preset_id, "summarize");
        assert_eq!(plan.model, s.model);
        assert_eq!(plan.area, CaptureArea::Screen);
        assert_eq!((plan.send, plan.display), (SendMode::Text, DisplayMode::Subtitle));

        let general = CapturePlan::general(&s);
        assert_eq!(general.shortcut_id, None);
        assert!(matches!(general.area, CaptureArea::Fixed(r) if (r.x, r.y, r.width, r.height) == (-1920, 340, 800, 600)));
    }

    #[test]
    fn shortcut_plan_overrides_every_setting() {
        let mut s = Settings::default();
        s.capture.fixed_region = Some(RECT);
        s.capture.fixed_region_enabled = true;
        let mut c = Shortcut {
            preset: Some("answer".into()),
            model: Some("openai/gpt-5.6-luna".into()),
            capture: ShortcutCapture::Fixed,
            fixed_region: Some(OTHER_RECT),
            send: Some(SendMode::Text),
            display: Some(DisplayMode::Subtitle),
            ..shortcut("a", "F9")
        };
        let plan = CapturePlan::shortcut(&s, &c);
        assert_eq!(plan.preset_id, "answer");
        assert_eq!(plan.model, "openai/gpt-5.6-luna");
        assert!(matches!(plan.area, CaptureArea::Fixed(r) if (r.x, r.y, r.width, r.height) == (10, 20, 30, 40)));
        assert_eq!((plan.send, plan.display), (SendMode::Text, DisplayMode::Subtitle));

        c.capture = ShortcutCapture::Select;
        assert_eq!(CapturePlan::shortcut(&s, &c).area, CaptureArea::Select);
        // 提示詞已經不存在：用目前的提示詞。
        c.preset = Some("gone".into());
        assert_eq!(CapturePlan::shortcut(&s, &c).preset_id, s.active_preset);
    }

    #[test]
    fn continuous_translation_keeps_the_overlay_display() {
        let s = Settings { display_mode: DisplayMode::Overlay, ..Settings::default() };
        let mut c = Shortcut {
            capture: ShortcutCapture::Fixed,
            fixed_region: Some(OTHER_RECT),
            continuous: true,
            send: Some(SendMode::Image),
            ..shortcut("a", "F9")
        };
        // 連續翻譯也能即時蓋字：跟著一般設定的覆蓋原文，送出的一律是文字。
        let plan = CapturePlan::shortcut(&s, &c);
        assert_eq!((plan.send, plan.display), (SendMode::Text, DisplayMode::Overlay));
        c.display = Some(DisplayMode::Subtitle);
        assert_eq!(CapturePlan::shortcut(&s, &c).display, DisplayMode::Subtitle);
    }

    #[test]
    fn fixed_region_is_picked_first_when_asked_or_missing() {
        let mut s = Settings::default();
        let mut c = Shortcut {
            capture: ShortcutCapture::Fixed,
            fixed_region: Some(OTHER_RECT),
            fixed_region_repick: true,
            ..shortcut("a", "F9")
        };
        assert_eq!(CapturePlan::shortcut(&s, &c).area, CaptureArea::PickFixed);
        c.fixed_region_repick = false;
        assert!(matches!(CapturePlan::shortcut(&s, &c).area, CaptureArea::Fixed(_)));
        c.fixed_region = None;
        assert_eq!(CapturePlan::shortcut(&s, &c).area, CaptureArea::PickFixed);
        // 只有擷取固定範圍時才看這個開關。
        c.fixed_region_repick = true;
        c.capture = ShortcutCapture::Screen;
        assert_eq!(CapturePlan::shortcut(&s, &c).area, CaptureArea::Screen);

        s.capture.fixed_region = Some(RECT);
        s.capture.fixed_region_repick = true;
        assert_eq!(CapturePlan::general(&s).area, CaptureArea::Screen);
        s.capture.fixed_region_enabled = true;
        assert_eq!(CapturePlan::general(&s).area, CaptureArea::PickFixed);
        s.capture.fixed_region_repick = false;
        assert!(matches!(CapturePlan::general(&s).area, CaptureArea::Fixed(_)));
        s.capture.fixed_region = None;
        assert_eq!(CapturePlan::general(&s).area, CaptureArea::PickFixed);
    }

    #[test]
    fn hotkey_conflicts_name_the_other_binding() {
        let s = Settings {
            hotkey: "Ctrl+Shift+Space".into(),
            region_hotkey: "Ctrl+Alt+Space".into(),
            shortcuts: vec![shortcut("日文遊戲", "Ctrl+Alt+Q"), shortcut("b", "")],
            ..Settings::default()
        };
        let conflict = |key: &str, owner: HotkeyOwner| {
            st_i18n::scoped(st_i18n::Lang::ZhTw, || hotkey_conflict(&s, key.parse().unwrap(), owner))
        };
        // 修飾鍵順序不同也算同一個。
        assert!(conflict("Shift+Ctrl+Space", HotkeyOwner::Shortcut("b")).unwrap().contains("螢幕擷取"));
        assert!(conflict("Ctrl+Alt+Space", HotkeyOwner::Main).unwrap().contains("範圍擷取"));
        assert!(conflict("Ctrl+Alt+Q", HotkeyOwner::Main).unwrap().contains("日文遊戲"));
        assert!(conflict("Ctrl+Alt+Q", HotkeyOwner::Region).unwrap().contains("日文遊戲"));
        // 重設成自己目前的按鍵不算衝突。
        assert_eq!(conflict("Ctrl+Alt+Q", HotkeyOwner::Shortcut("日文遊戲")), None);
        assert_eq!(conflict("Ctrl+Shift+Space", HotkeyOwner::Main), None);
        assert_eq!(conflict("F9", HotkeyOwner::Shortcut("b")), None);
    }

    #[test]
    fn quick_settings_hotkey_conflicts_with_every_other_hotkey() {
        let s = Settings {
            hotkey: "Ctrl+Shift+Space".into(),
            region_hotkey: "Ctrl+Alt+Space".into(),
            quick_settings_hotkey: "Ctrl+Alt+Shift+Space".into(),
            shortcuts: vec![shortcut("日文遊戲", "Ctrl+Alt+Q")],
            ..Settings::default()
        };
        let conflict = |key: &str, owner: HotkeyOwner| {
            st_i18n::scoped(st_i18n::Lang::ZhTw, || hotkey_conflict(&s, key.parse().unwrap(), owner))
        };
        // 另外兩個內建的、自訂快捷鍵都不能用「快捷設定」的鍵，反過來也一樣。
        for owner in [HotkeyOwner::Main, HotkeyOwner::Region, HotkeyOwner::Shortcut("日文遊戲")] {
            assert_eq!(conflict("Shift+Alt+Ctrl+Space", owner).as_deref(), Some("與「快捷設定」的快捷鍵重複"));
        }
        assert_eq!(conflict("Ctrl+Shift+Space", HotkeyOwner::Quick).as_deref(), Some("與「螢幕擷取」的快捷鍵重複"));
        assert_eq!(conflict("Ctrl+Alt+Space", HotkeyOwner::Quick).as_deref(), Some("與「範圍擷取」的快捷鍵重複"));
        assert!(conflict("Ctrl+Alt+Q", HotkeyOwner::Quick).unwrap().contains("日文遊戲"));
        assert_eq!(conflict("Ctrl+Alt+Shift+Space", HotkeyOwner::Quick), None);
        // 清掉之後同一個組合可以給別人用。
        let cleared = Settings { quick_settings_hotkey: String::new(), ..s.clone() };
        let free = hotkey_conflict(&cleared, "Ctrl+Alt+Shift+Space".parse().unwrap(), HotkeyOwner::Main);
        assert_eq!(free, None);
        // 自訂快捷鍵的清單也把它當內建的。
        let taken = Settings { shortcuts: vec![shortcut("x", "Ctrl+Alt+Shift+Space")], ..s };
        assert!(shortcut_bindings(&taken)[0].1.is_err());
    }

    #[test]
    fn duplicate_builtins_from_a_hand_edited_file_are_explained() {
        st_i18n::scoped(st_i18n::Lang::ZhTw, || {
            assert_eq!(duplicate_not_registered(HotkeyOwner::Main), "與「螢幕擷取」重複，未註冊");
            assert_eq!(duplicate_not_registered(HotkeyOwner::Region), "與「範圍擷取」重複，未註冊");
        });
        st_i18n::scoped(st_i18n::Lang::En, || {
            assert_eq!(duplicate_not_registered(HotkeyOwner::Main), "Not registered: already used by Screen capture");
        });
    }

    #[test]
    fn shortcut_bindings_skip_unset_and_report_duplicates() {
        let s = Settings {
            hotkey: "Ctrl+Shift+Space".into(),
            region_hotkey: String::new(),
            shortcuts: vec![
                shortcut("a", "F9"),
                shortcut("unset", " "),
                shortcut("dup", "f9"),
                shortcut("main", "Ctrl+Shift+Space"),
                shortcut("bad", "Ctrl+???"),
                shortcut("b", "Ctrl+Alt+1"),
            ],
            ..Settings::default()
        };
        let got = shortcut_bindings(&s);
        let ids: Vec<&str> = got.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["a", "dup", "main", "bad", "b"]);
        let ok: Vec<bool> = got.iter().map(|(_, r)| r.is_ok()).collect();
        assert_eq!(ok, [true, false, false, false, true]);
        assert!(got.iter().all(|(_, r)| r.as_ref().err().is_none_or(|e| !e.is_empty())));
    }

    #[test]
    fn sends_text_looks_at_shortcuts_too() {
        let mut s = Settings::default();
        assert!(!sends_text(&s));
        s.shortcuts.push(Shortcut { send: Some(SendMode::Text), ..shortcut("a", "") });
        assert!(sends_text(&s));
    }

    #[test]
    fn translators_always_send_text() {
        let mut s = Settings::default();
        assert_eq!(CapturePlan::general(&s).send, SendMode::Image);
        s.model = Translator::Google.id().to_string();
        assert_eq!(CapturePlan::general(&s).send, SendMode::Text);
        assert!(sends_text(&s));

        // 快捷鍵自己指定送截圖，但模型跟著一般設定用翻譯服務：還是送文字。
        let image = Shortcut { send: Some(SendMode::Image), ..shortcut("a", "") };
        assert_eq!(CapturePlan::shortcut(&s, &image).send, SendMode::Text);
        // 快捷鍵改用一般模型：照它自己的設定送截圖。
        let model = Shortcut { model: Some("openai/gpt-5.6".into()), ..image };
        assert_eq!(CapturePlan::shortcut(&s, &model).send, SendMode::Image);

        // 一般設定用模型送截圖，只有某個快捷鍵用翻譯服務：仍然需要本機辨識。
        let mut s = Settings::default();
        assert!(!sends_text(&s));
        s.shortcuts.push(Shortcut { model: Some(Translator::Microsoft.id().into()), ..shortcut("b", "") });
        assert!(sends_text(&s));

        // 連續翻譯的快捷鍵一律送文字，就算設定寫的是送截圖。
        let mut s = Settings::default();
        let watch = Shortcut {
            capture: ShortcutCapture::Fixed,
            continuous: true,
            send: Some(SendMode::Image),
            ..shortcut("c", "")
        };
        assert_eq!(CapturePlan::shortcut(&s, &watch).send, SendMode::Text);
        s.shortcuts.push(watch);
        assert!(sends_text(&s));
    }

    #[test]
    fn api_key_is_only_needed_when_a_model_is_used() {
        let mut s = Settings::default();
        assert!(needs_api_key(&s));
        s.model = Translator::Google.id().to_string();
        assert!(!needs_api_key(&s));
        // 沒指定模型的快捷鍵跟著一般設定。
        s.shortcuts.push(shortcut("a", ""));
        assert!(!needs_api_key(&s));
        s.shortcuts.push(Shortcut { model: Some("openai/gpt-5.6".into()), ..shortcut("b", "") });
        assert!(needs_api_key(&s));

        assert!(translators_support("繁體中文"));
        assert!(translators_support(" English "));
        assert!(!translators_support("克林貢語"));
    }

    #[test]
    fn same_text_ignores_whitespace() {
        assert!(same_text("設定 視窗\nA b", "設定視窗Ab"));
        assert!(!same_text("設定視窗", "設定視窓"));
    }

    fn reasoning(mandatory: bool, efforts: Option<&[&str]>) -> Option<ModelReasoning> {
        Some(ModelReasoning {
            mandatory,
            supported_efforts: efforts.map(|l| l.iter().map(|e| e.to_string()).collect()),
            default_effort: Some("medium".into()),
        })
    }

    #[test]
    fn default_never_sends_reasoning() {
        let m = model("a", reasoning(false, None));
        assert_eq!(resolve_effort(ReasoningEffort::Default, Some(&m)), None);
        assert_eq!(resolve_effort(ReasoningEffort::Default, None), None);
    }

    #[test]
    fn off_uses_lowest_supported_effort_on_mandatory_models() {
        let gemini = model("g", reasoning(true, Some(&["high", "medium", "low"])));
        assert_eq!(resolve_effort(ReasoningEffort::Off, Some(&gemini)).as_deref(), Some("low"));
        let lite = model("l", reasoning(true, Some(&["high", "medium", "low", "minimal"])));
        assert_eq!(resolve_effort(ReasoningEffort::Off, Some(&lite)).as_deref(), Some("minimal"));
        let unlisted = model("u", reasoning(true, None));
        assert_eq!(resolve_effort(ReasoningEffort::Off, Some(&unlisted)).as_deref(), Some("minimal"));
    }

    #[test]
    fn off_sends_none_when_allowed_or_unknown() {
        let haiku = model("h", reasoning(false, Some(&["high", "medium", "low", "none"])));
        assert_eq!(resolve_effort(ReasoningEffort::Off, Some(&haiku)).as_deref(), Some("none"));
        assert_eq!(resolve_effort(ReasoningEffort::Off, None).as_deref(), Some("none"));
    }

    #[test]
    fn levels_map_directly_and_non_thinking_models_get_nothing() {
        assert_eq!(resolve_effort(ReasoningEffort::High, None).as_deref(), Some("high"));
        let m = model("g", reasoning(true, Some(&["high", "medium", "low"])));
        assert_eq!(resolve_effort(ReasoningEffort::Medium, Some(&m)).as_deref(), Some("medium"));
        let plain = model("p", None);
        assert_eq!(resolve_effort(ReasoningEffort::High, Some(&plain)), None);
        assert_eq!(resolve_effort(ReasoningEffort::Off, Some(&plain)), None);
    }

    #[test]
    fn find_model_only_looks_in_loaded_list() {
        let list = ModelsState::Loaded(vec![model("a", None), model("b", None)]);
        assert_eq!(find_model(&list, "b").map(|m| m.id.as_str()), Some("b"));
        assert!(find_model(&list, "c").is_none());
        assert!(find_model(&ModelsState::Loading, "a").is_none());
        assert_eq!(max_tokens_for(Some("high")), 16384);
        assert_eq!(max_tokens_for(Some("medium")), 8192);
        assert_eq!(max_tokens_for(Some("none")), 4096);
        assert_eq!(max_tokens_for(None), 4096);
    }
}
