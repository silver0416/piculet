//! 連續監看固定範圍：畫面上的文字換了，就辨識並回報新的一句。

mod change;
mod detection;
mod stability;
mod track;
mod worker;

use st_i18n::tr;
use st_ocr::{BgraImage, Engine, OcrError, OcrLine};
use st_platform::{PlatformError, ScreenRect};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use worker::ChangeWatch;
pub use worker::WatchHandle;

/// 比較原始擷取與初始影格，每 500 ms 取樣一次。變動格達到比例時呼叫一次。
/// 擷取暫停後會重建基準，門檻須介於 0 和 1 之間（建議 0.08）。
pub fn watch_for_change(
    rect: ScreenRect,
    threshold: f32,
    on_changed: impl FnOnce() + Send + 'static,
) -> Result<ChangeWatch, WatchError> {
    worker::start_change(rect, threshold, on_changed)
}

/// 對話監看的取樣頻率、辨識期限與影格比較門檻。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    pub idle_interval: Duration,
    pub active_interval: Duration,
    pub settle: Duration,
    pub max_wait: Duration,
    pub empty_confirmation: Duration,
    pub fallback_interval: Duration,
    /// Minimum time between OCR attempts triggered by sustained or off-band motion.
    pub motion_interval: Duration,
    /// Paddle lines below this confidence percentage are discarded. Unscored lines are kept.
    pub min_line_confidence_percent: u8,
    pub edge_brightness: u8,
    pub edge_contrast: u8,
    pub changed_samples_per_tile: u8,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            idle_interval: Duration::from_millis(500),
            active_interval: Duration::from_millis(125),
            settle: Duration::from_millis(375),
            max_wait: Duration::from_millis(1750),
            empty_confirmation: Duration::from_millis(250),
            fallback_interval: Duration::from_secs(2),
            motion_interval: Duration::from_secs(1),
            min_line_confidence_percent: 60,
            edge_brightness: 190,
            edge_contrast: 25,
            changed_samples_per_tile: 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WatchOptions {
    /// 實體螢幕座標，建議貼近對話文字。
    pub rect: ScreenRect,
    pub ocr: Engine,
    pub thresholds: Thresholds,
    /// 字幕位置不固定：`rect` 可以圈得很大，由監看自己找出字幕，略過固定不動的介面文字。
    /// false＝`rect` 裡的文字全部當成字幕（範圍貼著字幕圈的用法）。
    pub find_subtitles: bool,
}

#[derive(Clone, Debug)]
pub struct Utterance {
    pub seq: u64,
    pub revision: u32,
    pub text: String,
    /// 相對於 `rect` 左上角的原始像素座標。
    pub lines: Vec<OcrLine>,
    pub rect: ScreenRect,
    pub captured_at: Instant,
    /// The unmodified cropped capture at `captured_at`, before temporal compositing.
    pub original_frame: Arc<BgraImage>,
}

#[derive(Clone, Debug)]
pub enum WatchEvent {
    /// 新句或原句補完。新句 revision 為 0。
    Utterance(Utterance),
    Cleared {
        seq: u64,
    },
    Paused(PauseReason),
    Resumed,
    Failed(WatchError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseReason {
    DesktopLocked,
    RegionOutsideDesktop,
    CaptureFailed(PlatformError),
}

impl From<PlatformError> for PauseReason {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::DesktopLocked => Self::DesktopLocked,
            PlatformError::RegionOutsideDesktop => Self::RegionOutsideDesktop,
            error => Self::CaptureFailed(error),
        }
    }
}

impl fmt::Display for PauseReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DesktopLocked => f.write_str(tr!(
                zh_tw: "畫面已鎖定，連續翻譯暫停",
                zh_cn: "屏幕已锁定，连续翻译暂停",
                ja: "画面がロックされているため、連続翻訳を一時停止しました",
                en: "Continuous translation paused because the screen is locked",
            )),
            Self::RegionOutsideDesktop => f.write_str(tr!(
                zh_tw: "擷取範圍不在螢幕內，連續翻譯暫停",
                zh_cn: "截取区域不在屏幕内，连续翻译暂停",
                ja: "キャプチャ範囲が画面外にあるため、連続翻訳を一時停止しました",
                en: "Continuous translation paused because the region is outside the screen",
            )),
            Self::CaptureFailed(error) => tr!(
                zh_tw: write!(f, "連續翻譯暫停（{error}）"),
                zh_cn: write!(f, "连续翻译暂停（{error}）"),
                ja: write!(f, "連続翻訳を一時停止しました（{error}）"),
                en: write!(f, "Continuous translation paused ({error})"),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WatchError {
    InvalidThresholds,
    Capture(PlatformError),
    Ocr(OcrError),
    Worker(String),
}

impl fmt::Display for WatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThresholds => f.write_str(tr!(
                zh_tw: "連續翻譯的取樣或辨識參數無效",
                zh_cn: "连续翻译的采样或识别参数无效",
                ja: "連続翻訳のサンプリングまたは認識パラメーターが無効です",
                en: "The continuous translation or recognition parameters are invalid",
            )),
            Self::Capture(error) => tr!(
                zh_tw: write!(f, "無法啟動連續翻譯（{error}）"),
                zh_cn: write!(f, "无法启动连续翻译（{error}）"),
                ja: write!(f, "連続翻訳を開始できません（{error}）"),
                en: write!(f, "Could not start continuous translation ({error})"),
            ),
            Self::Ocr(error) => tr!(
                zh_tw: write!(f, "連續翻譯已停止（{error}）"),
                zh_cn: write!(f, "连续翻译已停止（{error}）"),
                ja: write!(f, "連続翻訳を停止しました（{error}）"),
                en: write!(f, "Continuous translation stopped ({error})"),
            ),
            Self::Worker(error) => tr!(
                zh_tw: write!(f, "連續翻譯執行緒無法運作（{error}）"),
                zh_cn: write!(f, "连续翻译线程无法运行（{error}）"),
                ja: write!(f, "連続翻訳のスレッドを実行できません（{error}）"),
                en: write!(f, "The continuous translation thread could not run ({error})"),
            ),
        }
    }
}

impl std::error::Error for WatchError {}

/// 自監看開始起已取得的影格及已送出的 OCR 工作數量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchStats {
    pub captured_frames: u64,
    pub ocr_attempts: u64,
}

/// 在背景監看。事件依序在監看執行緒上傳給 sink；慢速 sink 會延後取樣。
pub fn start(
    options: WatchOptions,
    sink: impl FnMut(WatchEvent) + Send + 'static,
) -> Result<WatchHandle, WatchError> {
    worker::start(options, sink)
}
