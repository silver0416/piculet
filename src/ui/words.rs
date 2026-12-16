//! 好幾個畫面共用的字串（四種語言）。
//!
//! 都是函式：顯示的當下才呼叫，換語言後下一次 render 就是新的語言。只用在一個地方的字串直接寫在那裡。

use st_i18n::tr;

/// 設定視窗標題列的主要按鈕。
pub fn capture_now() -> &'static str {
    tr!(zh_tw: "立即擷取", zh_cn: "立即截取", ja: "今すぐキャプチャ", en: "Capture now")
}

/// 回應視窗、字幕工具列的設定鈕。
pub fn settings() -> &'static str {
    tr!(zh_tw: "設定", zh_cn: "设置", ja: "設定", en: "Settings")
}

pub fn copy() -> &'static str {
    tr!(zh_tw: "複製", zh_cn: "复制", ja: "コピー", en: "Copy")
}

pub fn stop() -> &'static str {
    tr!(zh_tw: "停止", zh_cn: "停止", ja: "停止", en: "Stop")
}

pub fn cancel() -> &'static str {
    tr!(zh_tw: "取消", zh_cn: "取消", ja: "キャンセル", en: "Cancel")
}

pub fn retry() -> &'static str {
    tr!(zh_tw: "重試", zh_cn: "重试", ja: "再試行", en: "Retry")
}

pub fn close() -> &'static str {
    tr!(zh_tw: "關閉", zh_cn: "关闭", ja: "閉じる", en: "Close")
}

/// 字幕、覆蓋原文的工具列：改用回應視窗看同一筆。
pub fn open_in_window() -> &'static str {
    tr!(zh_tw: "以視窗開啟", zh_cn: "以窗口打开", ja: "ウィンドウで開く", en: "Open in window")
}

/// 「覆蓋原文」（顯示方式、回應視窗的徽章）。
pub fn overlay_mode() -> &'static str {
    tr!(zh_tw: "覆蓋原文", zh_cn: "覆盖原文", ja: "原文に重ねる", en: "Over the original")
}

/// 「翻譯記憶」（設定、連續翻譯進行中的標示）。
pub fn memory() -> &'static str {
    tr!(zh_tw: "翻譯記憶", zh_cn: "翻译记忆", ja: "翻訳メモリ", en: "Translation memory")
}

/// 「自動記憶」開關（設定的記憶頁、快捷設定）。
pub fn auto_memory() -> &'static str {
    tr!(zh_tw: "自動記憶", zh_cn: "自动记忆", ja: "自動記憶", en: "Automatic memory")
}

/// 「記憶專案」：一份翻譯記憶（設定的記憶頁、快捷設定）。
pub fn memory_projects() -> &'static str {
    tr!(zh_tw: "記憶專案", zh_cn: "记忆项目", ja: "メモリプロジェクト", en: "Memory projects")
}

/// 「新增專案」（設定的記憶頁；快捷設定的清單後面加「…」）。
pub fn new_project() -> &'static str {
    tr!(zh_tw: "新增專案", zh_cn: "新建项目", ja: "新規プロジェクト", en: "New project")
}

/// 這個應用程式不使用翻譯記憶。
pub fn no_memory() -> &'static str {
    tr!(zh_tw: "不使用記憶", zh_cn: "不使用记忆", ja: "メモリを使用しない", en: "Don't use memory")
}

/// 認不出目前是哪個應用程式。
pub fn no_app() -> &'static str {
    tr!(zh_tw: "未偵測到應用程式", zh_cn: "未检测到应用程序", ja: "アプリが検出されていません", en: "No app detected")
}

/// 沒有用決策模型時怎麼挑辨識結果（設定的決策模型、回應視窗的辨識摘要）。
pub fn local_rule() -> &'static str {
    tr!(zh_tw: "本機規則", zh_cn: "本地规则", ja: "ローカル規則", en: "Local rule")
}

/// 快捷鍵、固定範圍、模型還沒有值。
pub fn not_set() -> &'static str {
    tr!(zh_tw: "未設定", zh_cn: "未设置", ja: "未設定", en: "Not set")
}

/// Windows 的文字辨識引擎（設定的辨識引擎、回應視窗的辨識摘要）。
pub fn windows_ocr() -> &'static str {
    tr!(zh_tw: "Windows 內建", zh_cn: "Windows 内置", ja: "Windows 標準", en: "Windows built-in")
}

/// 回應沒有完成時的標題（回應視窗的錯誤框）。
pub fn not_finished() -> &'static str {
    tr!(zh_tw: "未完成", zh_cn: "未完成", ja: "未完了", en: "Incomplete")
}

/// 完成或停止了，但是沒有收到任何文字。
pub fn no_content() -> &'static str {
    tr!(zh_tw: "無回應內容", zh_cn: "无回复内容", ja: "応答の内容はありません", en: "No response content")
}

/// 錯誤訊息是不是在講 API 金鑰（決定下一步要叫使用者去設定還是重試）。
/// 訊息是產生當下的介面語言，之後可能換過語言，所以四種語言的說法都認。
pub fn mentions_api_key(msg: &str) -> bool {
    ["金鑰", "密钥", "API キー", "API key"]
        .iter()
        .any(|w| msg.to_lowercase().contains(&w.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::mentions_api_key;

    #[test]
    fn recognizes_key_errors_in_every_language() {
        assert!(mentions_api_key("API 金鑰無效或已停用"));
        assert!(mentions_api_key("API 密钥无效或已停用"));
        assert!(mentions_api_key("API キーが無効です"));
        assert!(mentions_api_key("Invalid or disabled API key"));
        assert!(mentions_api_key("No OpenRouter API Key set"));
        assert!(!mentions_api_key("連不上 OpenRouter：連線逾時"));
    }
}
