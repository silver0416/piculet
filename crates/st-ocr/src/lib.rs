//! 本機文字辨識：Windows 內建 OCR（Windows.Media.Ocr）與 PaddleOCR（st-paddle）的調度、快取、閒置釋放，
//! 以及把一行一行的結果排成適合送給模型的純文字。
//!
//! 全部是阻塞 API，由呼叫端放在背景執行緒跑。不連網（模型下載在 st-paddle）。

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use st_i18n::{Lang, tr};

#[cfg(windows)]
mod install;
mod layout;
#[cfg(feature = "paddle")]
mod paddle;
mod quality;
#[cfg(all(windows, test))]
mod synthetic;
#[cfg(windows)]
mod winocr;
#[cfg(any(windows, feature = "paddle"))]
mod worker;

/// PaddleOCR 模型的下載大小（位元組），設定頁顯示用。
#[cfg(feature = "paddle")]
pub const PADDLE_DOWNLOAD_BYTES: u64 = st_paddle::DOWNLOAD_BYTES;
#[cfg(not(feature = "paddle"))]
pub const PADDLE_DOWNLOAD_BYTES: u64 = 0;

/// 送給 `recognize` 的圖片：未縮圖的原始解析度，BGRA、每列 `width * 4` 位元組、沒有 padding。
#[derive(Clone, Debug)]
pub struct BgraImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// 用哪個引擎辨識。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    /// Windows 內建 OCR。`language` 是已安裝的辨識語言 tag（`OcrLanguage::tag`），
    /// 呼叫端先用 [`resolve_windows_language`] 決定；`None` 表示沒有可用的語言。
    Windows { language: Option<String> },
    /// PaddleOCR PP-OCRv5 mobile，一個模型同時認正體、簡體、日文、英文。`models_dir` = `Settings::models_dir()`。
    Paddle { models_dir: PathBuf },
}

/// 一行文字。座標是輸入圖片的像素（外接矩形）。
#[derive(Clone, Debug, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// PaddleOCR 的辨識信心分數。Windows OCR 未提供分數。
    pub score: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrOutput {
    /// [`layout`] 排好的純文字（最多 `MAX_TEXT_CHARS` 字）。沒辨識到任何字時是空字串。
    pub text: String,
    pub lines: Vec<OcrLine>,
    /// Windows 引擎實際用的語言 tag；Paddle 是 None。
    pub language: Option<String>,
    /// 辨識本身花的時間（含 Paddle 第一次載入模型）。
    pub elapsed: Duration,
}

/// 已安裝的 Windows 辨識語言。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrLanguage {
    /// BCP-47，例如 "ja"、"zh-Hant-TW"、"en-US"（`OcrEngine.AvailableRecognizerLanguages` 的 `LanguageTag`）。
    pub tag: String,
    /// 該語言自己的名稱（`Language.NativeName`），例如「日本語」「中文(台灣)」。
    pub name: String,
}

/// `OcrOutput::text` 的長度上限（字元數），超過就截斷。
pub const MAX_TEXT_CHARS: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub enum OcrError {
    /// 這台電腦沒有任何 Windows 辨識語言。
    NoLanguage,
    /// 指定的語言沒有安裝（tag）。
    LanguageNotInstalled(String),
    /// Paddle 模型還沒下載。
    ModelsMissing,
    Cancelled,
    /// 引擎失敗（細節）。
    Engine(String),
    /// 這個平台或建置不支援（非 Windows、或關掉 `paddle` feature）。
    Unsupported,
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            OcrError::NoLanguage => tr!(
                zh_tw: "未安裝 Windows 文字辨識語言".to_string(),
                zh_cn: "未安装 Windows 文字识别语言".to_string(),
                ja: "Windows の文字認識言語がインストールされていません".to_string(),
                en: "No Windows text recognition language is installed".to_string(),
            ),
            OcrError::LanguageNotInstalled(tag) => tr!(
                zh_tw: format!("未安裝「{tag}」的 Windows 文字辨識語言"),
                zh_cn: format!("未安装“{tag}”的 Windows 文字识别语言"),
                ja: format!("「{tag}」の Windows 文字認識言語がインストールされていません"),
                en: format!("The Windows text recognition language \"{tag}\" isn't installed"),
            ),
            OcrError::ModelsMissing => tr!(
                zh_tw: "尚未下載 PaddleOCR 模型".to_string(),
                zh_cn: "尚未下载 PaddleOCR 模型".to_string(),
                ja: "PaddleOCR モデルがダウンロードされていません".to_string(),
                en: "PaddleOCR model isn't downloaded".to_string(),
            ),
            OcrError::Cancelled => tr!(
                zh_tw: "已停止".to_string(),
                zh_cn: "已停止".to_string(),
                ja: "停止しました".to_string(),
                en: "Stopped".to_string(),
            ),
            OcrError::Engine(m) => tr!(
                zh_tw: format!("文字辨識失敗：{m}"),
                zh_cn: format!("文字识别失败：{m}"),
                ja: format!("文字認識に失敗しました：{m}"),
                en: format!("Text recognition failed: {m}"),
            ),
            OcrError::Unsupported => tr!(
                zh_tw: "此版本不支援所選的辨識引擎".to_string(),
                zh_cn: "此版本不支持所选的识别引擎".to_string(),
                ja: "このバージョンは選択した認識エンジンに対応していません".to_string(),
                en: "This build doesn't support the selected recognition engine".to_string(),
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for OcrError {}

/// 辨識一張圖並排版。阻塞；`cancel` 變 true 時盡快回傳 `Cancelled`。
/// Paddle 的模型第一次用時載入，閒置一段時間（2 分鐘）自動釋放記憶體。
pub fn recognize(
    img: BgraImage,
    engine: &Engine,
    cancel: Arc<AtomicBool>,
) -> Result<OcrOutput, OcrError> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(OcrError::Cancelled);
    }
    match engine {
        #[cfg(windows)]
        Engine::Windows { language } => {
            let tag = language.as_ref().ok_or(OcrError::NoLanguage)?;
            winocr::recognize_each(img, std::slice::from_ref(tag), cancel)
                .pop()
                .expect("a single tag always has one reply")
                .1
        }
        #[cfg(feature = "paddle")]
        Engine::Paddle { models_dir } => {
            let started = std::time::Instant::now();
            validate_image(&img)?;
            let (lines, language) = paddle::recognize(img, models_dir, &cancel)?;
            let elapsed = started.elapsed();
            Ok(OcrOutput {
                text: layout(&lines),
                lines,
                language,
                elapsed,
            })
        }
        #[cfg(not(all(windows, feature = "paddle")))]
        _ => {
            let _ = (img, engine);
            Err(OcrError::Unsupported)
        }
    }
}

#[cfg(any(windows, feature = "paddle"))]
fn validate_image(image: &BgraImage) -> Result<(), OcrError> {
    let bytes = (image.width as usize)
        .checked_mul(image.height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if image.width > 0 && image.height > 0 && bytes == Some(image.data.len()) {
        Ok(())
    } else {
        Err(worker::invalid_image())
    }
}

/// 這台電腦已安裝的 Windows 辨識語言（每次呼叫都重新查，使用者可能剛裝好語言）。
pub fn windows_languages() -> Vec<OcrLanguage> {
    #[cfg(windows)]
    return winocr::languages();
    #[cfg(not(windows))]
    Vec::new()
}

/// 決定 Windows 引擎要用的語言：
/// 1. `setting`（設定裡的 tag）非空且在 `available` 裡 → 它；
/// 2. 否則挑 `available` 中 `Lang::from_tag` 等於介面語言 `ui` 的第一個；
/// 3. 否則 `available` 中第一個能對到四種語言之一的；
/// 4. 否則 `available` 的第一個；`available` 空的就 None。
pub fn resolve_windows_language(
    setting: &str,
    ui: Lang,
    available: &[OcrLanguage],
) -> Option<String> {
    let setting = setting.trim();
    available
        .iter()
        .find(|language| !setting.is_empty() && language.tag.eq_ignore_ascii_case(setting))
        .or_else(|| {
            available
                .iter()
                .find(|language| Lang::from_tag(&language.tag) == Some(ui))
        })
        .or_else(|| {
            available
                .iter()
                .find(|language| Lang::from_tag(&language.tag).is_some())
        })
        .or_else(|| available.first())
        .map(|language| language.tag.clone())
}

/// 同一張圖用多種 Windows 辨識語言各跑一次，依 `languages` 的順序回傳每種的結果（tag, 結果）。
/// 並行跑，但全部加起來的辨識執行緒不超過 4；`cancel` 變 true 時盡快結束（沒跑完的回傳 `Cancelled`）。
pub fn recognize_windows_each(
    img: BgraImage,
    languages: &[String],
    cancel: Arc<AtomicBool>,
) -> Vec<(String, Result<OcrOutput, OcrError>)> {
    #[cfg(windows)]
    return winocr::recognize_each(img, languages, cancel);
    #[cfg(not(windows))]
    {
        let _ = img;
        let error = if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            OcrError::Cancelled
        } else {
            OcrError::Unsupported
        };
        languages
            .iter()
            .cloned()
            .map(|tag| (tag, Err(error.clone())))
            .collect()
    }
}

/// 本機規則估計一段辨識文字像不像正常文字（越高越好）。亂碼符號（例如中文引擎認日文時出現的 ℃、乚、∕）、
/// 被切碎的單字元、連在一起的英文單字都要扣分；空字串最低。決策模型失敗或逾時時用它挑版本。
pub fn text_quality(text: &str) -> f32 {
    quality::score(text)
}

/// 四種介面語言各自對應的 Windows 文字辨識元件 tag（`Language.OCR~~~{tag}~0.0.1.0`）。
pub fn capability_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhTw => "zh-TW",
        Lang::ZhCn => "zh-CN",
        Lang::Ja => "ja-JP",
        Lang::En => "en-US",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InstallError {
    /// 使用者在 Windows 的系統管理員確認視窗（UAC）按了「否」。
    Declined,
    /// 安裝程序失敗（細節，例如結束代碼）。
    Failed(String),
    /// 非 Windows。
    Unsupported,
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            InstallError::Declined => tr!(
                zh_tw: "已取消安裝".to_string(),
                zh_cn: "已取消安装".to_string(),
                ja: "インストールをキャンセルしました".to_string(),
                en: "Installation was cancelled".to_string(),
            ),
            InstallError::Failed(m) => tr!(
                zh_tw: format!("文字辨識語言安裝失敗（{m}）"),
                zh_cn: format!("文字识别语言安装失败（{m}）"),
                ja: format!("文字認識言語のインストールに失敗しました（{m}）"),
                en: format!("Text recognition language installation failed ({m})"),
            ),
            InstallError::Unsupported => tr!(
                zh_tw: "此版本不支援安裝文字辨識語言".to_string(),
                zh_cn: "此版本不支持安装文字识别语言".to_string(),
                ja: "このバージョンは文字認識言語のインストールに対応していません".to_string(),
                en: "This build doesn't support installing text recognition languages".to_string(),
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for InstallError {}

/// 用系統管理員權限安裝 `lang` 的 Windows 文字辨識元件（`Add-WindowsCapability -Online -Name Language.OCR~~~{tag}~0.0.1.0`）。
/// 會跳出 UAC；阻塞到安裝程序結束（要從 Windows Update 下載，可能一兩分鐘）。請在專用背景執行緒呼叫。
/// 已經裝好就直接成功。
/// 指令只由 [`capability_tag`] 的固定表組成，不接受任意字串。
pub fn install_windows_language(lang: Lang) -> Result<(), InstallError> {
    #[cfg(windows)]
    return install::install(lang);
    #[cfg(not(windows))]
    {
        let _ = lang;
        Err(InstallError::Unsupported)
    }
}

/// 把辨識出的行排成純文字：依畫面位置分區塊（左右並排的兩個視窗不能交錯），
/// 區塊由上到下、同高度由左到右；區塊內一行一行用 `\n`，區塊之間空一行。
pub fn layout(lines: &[OcrLine]) -> String {
    layout::layout(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_takes_priority_over_an_unavailable_language() {
        let image = BgraImage {
            width: 0,
            height: 0,
            data: Vec::new(),
        };
        assert_eq!(
            recognize(
                image,
                &Engine::Windows { language: None },
                Arc::new(AtomicBool::new(true))
            ),
            Err(OcrError::Cancelled),
        );
    }

    #[test]
    fn resolves_explicit_language_then_ui_then_supported_then_first() {
        let available =
            ["ko-KR", "en-GB", "zh-Hant-TW", "ja", "en-US", "zh-Hans-CN"].map(|tag| OcrLanguage {
                tag: tag.into(),
                name: tag.into(),
            });
        for (setting, ui, list, expected) in [
            ("en-us", Lang::Ja, &available[..], Some("en-US")),
            ("", Lang::En, &available[..], Some("en-GB")),
            ("zh-HK", Lang::ZhTw, &available[..], Some("zh-Hant-TW")),
            ("", Lang::ZhCn, &available[..], Some("zh-Hans-CN")),
            ("foo", Lang::Ja, &available[..2], Some("en-GB")),
            ("", Lang::Ja, &available[..1], Some("ko-KR")),
            ("ja", Lang::Ja, &[][..], None),
        ] {
            assert_eq!(
                resolve_windows_language(setting, ui, list).as_deref(),
                expected
            );
        }
    }
}

/// PaddleOCR 模型管理（轉手 st-paddle）：狀態、下載、刪除。主程式不直接依賴 st-paddle。
/// `models_dir` 一律是 `Settings::models_dir()`，這裡負責接上 `st_paddle::MODEL_DIR_NAME`。
/// 錯誤是已經翻好的訊息（`PaddleError` 的 `Display`）。關掉 `paddle` feature 時一律是未安裝／Unsupported 的訊息。
pub mod paddle_models {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    /// 模型齊全（檔案在、大小對、下載時驗過 SHA-256）。只看檔案，不載入模型。
    pub fn is_installed(models_dir: &Path) -> bool {
        #[cfg(feature = "paddle")]
        return st_paddle::is_installed(&super::paddle::model_path(models_dir));
        #[cfg(not(feature = "paddle"))]
        {
            let _ = models_dir;
            false
        }
    }

    /// 下載模型（見 `st_paddle::download`）。`progress(已下載, 總共)`。
    pub fn download(
        models_dir: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), String> {
        #[cfg(feature = "paddle")]
        return st_paddle::download(&super::paddle::model_path(models_dir), cancel, progress)
            .map_err(|error| error.to_string());
        #[cfg(not(feature = "paddle"))]
        {
            let _ = (models_dir, cancel, progress);
            Err(super::OcrError::Unsupported.to_string())
        }
    }

    /// 先釋放快取中的 Paddle 引擎（檔案才刪得掉），再刪模型資料夾。
    pub fn remove(models_dir: &Path) -> Result<(), String> {
        #[cfg(feature = "paddle")]
        return super::paddle::remove(models_dir);
        #[cfg(not(feature = "paddle"))]
        {
            let _ = models_dir;
            Err(super::OcrError::Unsupported.to_string())
        }
    }
}
