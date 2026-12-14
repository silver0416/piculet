//! 免安裝版的程式內更新。
//!
//! 1. [`check`]：查 GitHub 最新的正式 Release，有新版時回傳 [`UpdateInfo`]。
//! 2. [`download`]：把新版下載到執行檔旁邊的暫存檔，大小與 SHA-256 都符合才算完成。
//! 3. [`install`]：目前的執行檔改名讓位，新版放到原本的路徑（檔名不變，捷徑與開機啟動不受影響），
//!    再以 `--updated-from <舊檔>` 開啟新版；任何一步失敗都還原。
//! 4. 新版啟動後用 [`finish`] 刪除舊檔。啟動參數誰都能帶，所以只刪確定是舊版 Piculet 的那個檔案。

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use st_i18n::tr;

mod files;
mod release;
#[cfg(test)]
mod test_support;
#[cfg(windows)]
mod windows;

/// 所有版本的頁面。
pub const RELEASES_URL: &str = "https://github.com/silver0416/piculet/releases";
/// Release 附件的檔名。固定不變，`releases/latest/download/Piculet.exe` 才會一直是最新版。
pub const ASSET_NAME: &str = "Piculet.exe";
/// 新版啟動時帶的參數，後面接舊檔的路徑。
pub const UPDATED_FROM_ARG: &str = "--updated-from";

/// Identifies Piculet executables when validating or cleaning up an update.
#[used]
pub static UPDATE_MARKER: &[u8] = b"dev.silver0416.piculet/self-update/1";

/// 有新版。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    /// `1.2.3`（沒有前導 v）。
    pub version: String,
    /// 這一版的 Release 頁，一定在 [`RELEASES_URL`] 底下。
    pub page_url: String,
    /// 可以在程式內下載的執行檔；None＝只能到 Release 頁手動下載。
    pub asset: Option<UpdateAsset>,
}

/// Release 附件。只有網址、大小、SHA-256 都有效才會建立。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsset {
    pub url: String,
    pub size: u64,
    /// GitHub 提供的 SHA-256（小寫十六進位）。
    pub sha256: String,
}

/// 下載並驗證過、還沒替換的新版。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedUpdate {
    pub version: String,
    pub path: PathBuf,
    pub sha256: String,
}

/// 這次啟動是從舊版更新過來的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    /// 舊檔是否已刪除。
    pub removed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// 連不上 GitHub、逾時、下載中斷。
    Network(String),
    /// GitHub API 限流。
    RateLimited,
    /// 還沒有任何正式版本。
    NoRelease,
    /// 回應無法解析或 HTTP 狀態異常。
    BadResponse(String),
    /// 執行檔所在的資料夾無法寫入。
    NotWritable,
    /// 下載的檔案大小或 SHA-256 不符。
    Verification,
    Io(String),
    /// 無法開啟新版（已還原）。
    Launch(String),
    Cancelled,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            UpdateError::Network(m) => tr!(
                zh_tw: format!("無法連線至 GitHub：{m}"),
                zh_cn: format!("无法连接到 GitHub：{m}"),
                ja: format!("GitHub に接続できません：{m}"),
                en: format!("Couldn't connect to GitHub: {m}"),
            ),
            UpdateError::RateLimited => tr!(
                zh_tw: "GitHub 請求次數超過限制，請稍後再試".to_string(),
                zh_cn: "GitHub 请求次数超过限制，请稍后再试".to_string(),
                ja: "GitHub のリクエスト数が上限を超えました。しばらくしてから再試行してください".to_string(),
                en: "GitHub rate limit exceeded, try again later".to_string(),
            ),
            UpdateError::NoRelease => tr!(
                zh_tw: "尚無正式版本".to_string(),
                zh_cn: "尚无正式版本".to_string(),
                ja: "正式版はまだありません".to_string(),
                en: "No release is available yet".to_string(),
            ),
            UpdateError::BadResponse(m) => tr!(
                zh_tw: format!("GitHub 回應錯誤：{m}"),
                zh_cn: format!("GitHub 响应错误：{m}"),
                ja: format!("GitHub の応答エラー：{m}"),
                en: format!("GitHub returned an error: {m}"),
            ),
            UpdateError::NotWritable => tr!(
                zh_tw: "程式所在的資料夾無法寫入".to_string(),
                zh_cn: "程序所在的文件夹无法写入".to_string(),
                ja: "プログラムのフォルダーに書き込めません".to_string(),
                en: "The app folder isn't writable".to_string(),
            ),
            UpdateError::Verification => tr!(
                zh_tw: "更新檔驗證失敗，已刪除".to_string(),
                zh_cn: "更新文件验证失败，已删除".to_string(),
                ja: "更新ファイルの検証に失敗したため、削除しました".to_string(),
                en: "The update failed verification and was deleted".to_string(),
            ),
            UpdateError::Io(m) => tr!(
                zh_tw: format!("無法寫入更新檔：{m}"),
                zh_cn: format!("无法写入更新文件：{m}"),
                ja: format!("更新ファイルを書き込めません：{m}"),
                en: format!("Couldn't write the update: {m}"),
            ),
            UpdateError::Launch(m) => tr!(
                zh_tw: format!("無法開啟新版：{m}"),
                zh_cn: format!("无法打开新版本：{m}"),
                ja: format!("新しいバージョンを起動できません：{m}"),
                en: format!("Couldn't start the new version: {m}"),
            ),
            UpdateError::Cancelled => tr!(
                zh_tw: "已取消".to_string(),
                zh_cn: "已取消".to_string(),
                ja: "キャンセルしました".to_string(),
                en: "Cancelled".to_string(),
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for UpdateError {}

/// 這份建置要不要檢查更新：debug 版只有指定了測試用的 `PICULET_UPDATE_API` 才檢查。
pub fn enabled() -> bool {
    !cfg!(debug_assertions) || release::debug_api().is_some()
}

/// 查最新的正式版本。`current` 是目前的版本號；沒有更新的版本時回傳 None。會連網，不要在 UI 執行緒呼叫。
pub fn check(current: &str) -> Result<Option<UpdateInfo>, UpdateError> {
    release::Api::configured().check(current)
}

/// 下載新版到 `exe` 旁邊的暫存檔並驗證。`progress(已下載, 總共)`。
pub fn download(
    info: &UpdateInfo,
    exe: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<StagedUpdate, UpdateError> {
    files::download(&release::Api::configured(), info, exe, cancel, progress)
}

/// 用下載好的新版替換 `exe` 並開啟它。成功後呼叫端要立刻結束程式；失敗時 `exe` 維持原樣。
pub fn install(staged: &StagedUpdate, exe: &Path) -> Result<(), UpdateError> {
    files::install(staged, exe)
}

/// 啟動參數裡的 `--updated-from <舊檔>`。
pub fn previous_from_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<PathBuf> {
    files::previous_from_args(args)
}

/// 新版啟動後刪除舊檔 `previous`；舊程式可能還在結束，最多等 10 秒。會等待，不要在 UI 執行緒呼叫。
/// `previous` 不是舊版 Piculet 時什麼都不做，回傳 None。
pub fn finish(previous: &Path, exe: &Path) -> Option<Finished> {
    files::finish(previous, exe)
}
