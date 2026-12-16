//! 介面自查：用假的 AppState 資料開設定、回應、字幕三個視窗（不擷取、不連網、不讀寫設定檔）。
//!
//! ```text
//! cargo run --example ui_preview -- [場景] [--page general|model|prompts|memory|capture|hotkey|display|subtitle] [--model ID]
//!     [--update idle|checking|latest|available|manual|downloading|ready|installing|failed|updated|demo]
//!     [--picker default|shortcut|decision] [--no-key] [--no-favorites] [--top] [--anchor]
//!     [--opacity 0..100] [--panel WxH] [--styled] [--font 名稱] [--no-check] [--fixed] [--selecting]
//!     [--no-region-hotkey] [--no-region] [--lang zh-TW|zh-CN|ja|en] [--size WxH]
//!     [--response-size WxH] [--scale N] [--max-width N] [--screenshot PNG] [--showcase] [--follow TXT]
//!     [--fixed-unset] [--repick] [--shortcuts] [--shortcut-open N[:record|picking|preset|capture|send|display]]
//!     [--send image|text] [--engine windows|paddle] [--paddle none|downloading|installed|failed]
//!     [--ocr-langs none|nolocal|fake] [--ocr-open] [--ocr-install installing|failed]
//!     [--windows-all] [--choice model|fallback|local|identical] [--decision-models loading|failed]
//!     [--no-focus] [--models loading|failed] [--target-language 名稱]
//!     [--watch waiting|first|active|next|paused|failed|demo] [--watch-in subtitle|window] [--watch-app 執行檔名]
//!     [--memory none|list|terms|characters|summary[-locked]|confirm|add|edit[:N]|invalid|search:文字|unsaved[-list|-summary]]
//!     [--memory-app 執行檔名] [--memory new-project[:名稱]]
//!     [--no-auto-memory] [--quick translate|display|subtitle|memory] [--quick-app 執行檔名] [--no-app] [--bindings]
//!     [--display window|subtitle|overlay] [--shortcut-display window|subtitle|overlay] [--shortcut-continuous]
//!     [--overlay recognizing|waiting|translating|done|original|missing|failed|key|cancelled|nothing|demo|live]
//!     [--overlay-scene menu|dialog|poster] [--overlay-at X,Y] [--overlay-image PNG] [--overlay-blocks TXT] [--no-backdrop]
//! ```
//!
//! 執行前先把 APPDATA 和 LOCALAPPDATA 都指到暫存資料夾（PowerShell：`$env:APPDATA = "<暫存資料夾>"`、
//! `$env:LOCALAPPDATA = "<暫存資料夾>"`），不要用使用者真的資料夾（PaddleOCR 的模型放在 LOCALAPPDATA）。
//!
//! 場景：
//! - `demo`（預設）：循環播放 擷取 → 等待 → 思考 → 串流 → 完成，下一輪換成失敗、停止。
//! - `empty`、`capturing`、`waiting`、`thinking`、`streaming`、`done`、`failed`、`cancelled`、`history`：停在那個狀態。
//! - `long`：慢慢串流一段很長的回答再完成（測字幕捲動、跟隨與「下方 N 行」提示）。
//! - `caption`：一段譯文已完成；`summary`：摘要已完成（拍 README 的圖用）。
//! - `recognizing`：停在「辨識文字中」（本機辨識文字）。
//! - `ocr`：只送文字的那次已完成（回應視窗有「辨識 N 行・引擎（語言）・耗時」與「辨識文字」）；
//!   `--ocr-open` 直接展開辨識文字。`--engine paddle` 時摘要是 PaddleOCR。
//!   加 `--choice model|fallback|local|identical`：同時用三種語言辨識（en-US、ja、zh-Hant-TW，其中兩個是故意弄錯的版本），
//!   決策模型選了（帶機率 93%）／決策模型沒回應改用本機規則／沒設定決策模型用本機規則／各語言結果相同。
//! - `choosing`：停在「挑選辨識結果中」（三個版本、決策模型還沒回答）。
//!
//! 文字辨識（`--page capture`）：
//! - `--send text`：傳送內容選「文字辨識（OCR）」（`recognizing`、`ocr` 情境會自動用 text；`demo` 用 text 時多一段辨識）。
//! - `--engine paddle`：辨識引擎選 PaddleOCR。
//! - `--paddle none|downloading|installed|failed`：模型的狀態（假的，不會下載；也會把傳送內容設成 text、引擎設成 paddle）。
//!   `downloading` 會慢慢跑進度條（跑完從頭再來）。這幾種狀態下不要按「下載」「刪除」：那是真的動作。
//! - `--ocr-langs fake|nolocal|none`：已安裝的 Windows 辨識語言換成假的（三種語言／沒有介面語言的／一個都沒有）。
//!   沒給就是這台電腦實際裝的（打開「擷取」頁時重新查）。給了的話開啟後 0.5 秒再蓋一次，蓋掉重新查的結果。
//! - `--ocr-install installing|failed`：假裝正在安裝 Windows 辨識語言／安裝失敗（`preview_set_ocr_install`，
//!   語言是清單裡第一個沒裝的；不會真的安裝）。辨識語言選單裡沒裝的語言點了會**真的**安裝（跳出 UAC），自查時不要點。
//!
//! - `--windows-all`：設定裡打開「多語言辨識」（看「決策模型」）。`choosing`、`--choice` 也會打開；
//!   `demo` 開著時多一段「挑選辨識結果中」。
//! - 決策模型清單預設是假的 10 個（`fake_decision_models`，不連網）；
//!   `--decision-models loading|failed` 換成載入中／載入失敗（打開選擇畫面時會**真的**再載入一次）。
//!
//! 選擇模型：`--picker default|shortcut|decision`：開好視窗後從設定頁的那個入口打開「選擇模型」
//! （預設模型、第一個自訂快捷鍵、決策模型；shortcut 也會打開 `--shortcuts`）。
//! `--no-key`：沒有 API 金鑰（第一次啟動的樣子，直接停在「模型」頁）。`--no-favorites`：沒有常用模型。
//!
//! 模型清單有三個不支援影像的模型（`amazon/ergo-1.0`、`microsoft/phi-4`、`z-ai/glm-5.3-prime`）：
//! `--model z-ai/glm-5.3-prime` 看「此模型不支援影像輸入」。
//!
//! 翻譯服務：`--model translate:google`（或 `translate:microsoft`）把預設模型換成它，回應也當作是它翻的
//! （沒有 token、費用）。`--shortcuts` 的第 1 個跟著預設模型、第 3 個指定了模型，可以對照「不適用」的呈現。
//! 加 `--no-key`：沒有金鑰、也不需要。`--target-language 克林貢語`：翻譯服務不支援的目標語言（`--page prompts`）。
//! `--models loading|failed`：模型清單載入中／載入失敗（`--picker default` 看這時仍然選得到翻譯服務；
//! 打開選擇畫面時會**真的**再載入一次，結果出來之前停在指定的樣子）。
//!
//! 翻譯記憶：一定是假資料（四個應用程式：一般的、填滿上限的 `TideChronicle.exe`、文字很長的、空的）。`--memory none`：
//! 沒有任何記憶。`list`：停在清單。其他的打開 `--memory-app`（預設 `Lighthouse.exe`）的明細，再停在那個樣子：
//! `terms`、`characters`、`summary`、`confirm`（問要不要清除）、`add`（新增）、`edit[:N]`（編輯第 N 列，從 0 算）、
//! `invalid`（不能存）、`search:文字`、`summary-locked`（情境摘要鎖定）、`unsaved`／`unsaved-list`／
//! `unsaved-summary`（寫不進磁碟；按「重試」會成功）。編輯、鎖定、刪除都會作用，只是不存檔。
//! `--no-auto-memory`：關閉自動記憶。
//! `--memory new-project`：記憶頁打開「新增專案」的欄位；`new-project:名稱` 再填入名稱並按「建立」（填現有的名稱看錯誤）。
//! `--bindings`：多一個自己取名的記憶專案「潮待ち岬シリーズ」，`Lighthouse.exe` 與 `Tidewait.exe` 對照到它
//! （記憶頁的清單看得到「應用程式：…」）。
//!
//! 快捷設定：`--quick 分類` 只開「快捷設定」小視窗（不開其他視窗；沒有標題，拍圖時找沒有標題的視窗），停在那個分類。
//! `--quick-app 執行檔名`：假裝在前景的應用程式（預設 `Lighthouse.exe`）；`--no-app`：認不出應用程式。
//! `--quick-end`：開好之後捲到最下面（看超過高度上限的部分）。
//! `--quick-wm`：改由正式程式的 `WindowManager` 開（位置、不搶焦點、高度跟著內容都和正式程式一樣），看擺放的位置。
//! 加 `--watch 狀態`：連續翻譯進行中的樣子（第 0 個自訂快捷鍵，`--watch-app` 預設跟著 `--quick-app`）。
//! 「開啟完整設定」「新增專案…」「編輯內容」在這裡只會印出要求，不會開設定視窗。
//!
//! 連續翻譯：`--watch 狀態` 假裝第 0 個自訂快捷鍵正在監看（也會打開 `--shortcuts`，那一個有「連續翻譯中」與停止），
//! 蓋過場景。`--watch-in window`：顯示在回應視窗（預設是字幕）。按「停止」沒有作用：沒有真的在監看。
//! - `waiting`：還沒有第一句。`first`：第一句還沒翻好。`active`：停在一句譯文。`next`：下一句還沒翻好（上一句留著、變暗）。
//!   `paused`：暫停。`failed`：這一句失敗。
//! - `--watch-app Lighthouse.exe`：這一輪用到這個應用程式的翻譯記憶（標示與打開記憶的按鈕）。
//! - `demo`：一句接一句，看換句會不會閃；有 `--watch-app` 時每一句替它的記憶加一筆術語；每一輪暫停一次，第二輪起有一句失敗。`--model` 是翻譯服務時整句一次到，
//!   否則逐字串流。
//!
//! 覆蓋原文：`--overlay 狀態` 只開覆蓋層與工具列，底下墊一張 1280×720 的假畫面，其他視窗不開。視窗由正式程式的
//! `WindowManager`（`src/windows.rs`）開與定位。
//! - `recognizing`：還在辨識（工具列在螢幕右下角）。`waiting`：一塊都還沒譯好。`translating`：譯好三分之一。
//!   `done`：完成。`original`：切到看原文。`missing`：完成，但有一塊沒譯到。`failed`：譯到一半失敗。
//!   `key`：沒有金鑰。`cancelled`：譯到一半取消。`nothing`：沒有辨識到文字（改用回應視窗）。`demo`：整個流程一直重播。
//!   `live`：連續翻譯的即時蓋字（`run_live_overlay`）：一句接一句，平常沒有工具列，失敗的那一句才出現。
//!   加 `--follow TXT` 停在檔案寫的那一步（`live_step`）。
//! - `--overlay-scene`：哪一個假畫面（預設 `menu`；英文介面是 `dialog`，原文才不會本來就是英文）。
//!   `--overlay-at X,Y`：放在哪裡（實體螢幕像素，預設 200,160）。`--overlay-image PNG`：底圖（1280×720）；
//!   沒給就用各塊的底色與原文大概畫一下。`--no-backdrop`：不墊底圖，覆蓋層就是程式的第一個視窗（和背景啟動時一樣）。
//!   `--overlay-blocks TXT`：改用檔案裡的範圍大小與各塊文字（`read_blocks`），不用內建的假畫面。
//! - 「重試」會**真的**擷取螢幕，自查時不要按。視窗排除在螢幕擷取之外，要截圖時設環境變數 `PICULET_ALLOW_CAPTURE=1`。
//!
//! 顯示方式：`--display` 是一般設定的（預設字幕），`--shortcut-display` 是第 0 個自訂快捷鍵的（也會打開 `--shortcuts`；
//! 加 `--shortcut-continuous` 打開它的「連續翻譯」：`--page hotkey --shortcut-open 0`）。
//! `--find-subtitles`：第 0 個自訂快捷鍵的「字幕位置」是「自動尋找」（說明文字、快捷設定裡的「字幕位置」）。
//! `--watch-in overlay`：連續翻譯用覆蓋原文顯示（只影響設定與快捷設定的樣子；蓋字本身看 `--overlay live`）。
//!
//! `--anchor`：設定裡放一個假的字幕自訂位置（字幕頁的「位置」是「自訂」）。
//! `--page model --model <id>`：看「推理強度」哪些選項停用（見 `fake_models`）。
//! `--panel WxH`：字幕固定大小（設定裡的 `panel_size`，例如 `--panel 720x180`），看捲動與「重設」。
//! `--styled`：字幕套一組明顯的外觀（粗體、黃字、2px 黑色文字外框、2px 主色邊框、40% 不透明），看文字外框與邊框。
//! `--font 名稱`：字幕字型（例如 `--font "Microsoft JhengHei"`）。
//! `--opacity N`：字幕與回應視窗的背景不透明度（百分比；字幕 0–100，0＝全透明、滑過或按住時有黃框；
//! 回應視窗最低 20。也可以之後在設定裡調）。
//! `--no-check`：字幕關掉「顯示完成圖示」（完成時勾勾的位置留空）。
//! `--fixed`：設定裡放一個假的固定擷取範圍並打開（看「快捷鍵」頁的「擷取範圍」）。
//! `--fixed-unset`：打開固定範圍，但還沒有範圍（未設定）。
//! `--repick`：打開「下次執行時重新選取」（`--fixed` 的固定範圍與第 0 個假的自訂快捷鍵）。
//! `--selecting`：假裝正在框選（state.selecting_region），看「選取中…」。
//! `--no-region-hotkey`：範圍擷取的快捷鍵設成空的（看「未設定」）。
//! `--size WxH`：設定視窗開啟時的大小（預設 880x600，最小 720x520）；`--response-size WxH`：回應視窗（預設 520x440）。
//! `--no-focus`：開視窗時不搶走焦點（截圖用）。
//! `--scale N`：不管螢幕的縮放，一律以 N 倍繪製（例如 1、1.5、2），看各種縮放下的樣子與拍高解析度的圖。
//!
//! 拍圖用（`assets/readme/build.py`）：`--screenshot PNG` 換掉假的螢幕截圖；`--max-width N` 字幕最大寬度；
//! `--showcase`：自訂快捷鍵換成三個設定完整、沒有錯誤的；翻譯記憶只有一份（`showcase_memory`，`Tidewait.exe`）。
//! `--follow TXT`：不照時間播，畫面停在檔案寫的那一步，檔案一改就換過去（一格一格拍動畫用，見 `follow`）。
//!
//! 自訂快捷鍵（`--page hotkey`）：沒給下面的旗標時清單是空的。
//! - `--shortcuts`：放五個假的（`add_fake_shortcuts`）：0 固定範圍＋送文字＋置頂字幕＋指定模型、1 手動選取＋沒有名稱＋註冊失敗、
//!   2 游標所在螢幕＋名稱很長＋按鍵很長、3 還沒設定按鍵＋指定不支援影像的模型、4 固定範圍但還沒有範圍。
//!   另外多放十個自訂提示詞，看提示詞選單的捲動。
//! - `--shortcut-open N`：展開第 N 個（從 0 開始，也會打開 `--shortcuts`）。後面可以再加：
//!   `:record` 錄製中、`:picking` 正在選取固定範圍（「選取中…」）、`:preset`／`:capture`／`:send`／`:display` 開著那個選單。
//! - 按「選取」「重新選取」會**真的**開始在螢幕上框選，自查時不要按。
//!   這裡沒有背景服務，錄製新的按鍵一定會失敗（正好看錯誤訊息）。
//!
//! 動畫：開發版設環境變數 `PICULET_SLOW_MOTION=N`，所有動畫放慢 N 倍，才截得到中間影格。
//!
//! `--lang`：介面語言（也寫進設定的「介面語言」）；沒給就和正式程式一樣跟隨系統。
//! 內建提示詞、假的回答與錯誤訊息也用那個語言。執行中可以在設定的「介面語言」切換（`AppState` 會套用）。
//! 設定視窗的 TextInputFocused 印在 stderr。
//! 回應視窗和正式程式一樣是透明視窗、不用 Root 包，底色由 ResponseView 自己畫。
//! 字幕的 HitRegion 會像正式程式一樣用 `st_platform::set_window_region` 設成視窗區域（區域外不畫、點擊穿透）；
//! `--no-region` 不設，用來對照。HitRegion 是內容區（client）座標，SetWindowRgn 要的是視窗外框座標，
//! GPUI 的無標題列視窗左右下各有一圈看不見的縮放邊框（125% 時左 9、上 1），所以這裡先加上內容區原點的位移。
//! 字幕的 DragStarted／ResizeStarted／OpenInWindow 只印在 stderr（拖動、調整大小與開視窗由主程式的視窗管理做）；
//! OpenSettings 會把設定視窗切到「字幕」並帶到前面。
//!
//! 畫面上的資料都是假的（截圖是畫出來的 SVG）。

#![allow(dead_code)]

#[path = "../src/state.rs"]
mod state;
#[path = "../src/ui/mod.rs"]
mod ui;
#[path = "../src/windows.rs"]
mod windows;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::*;
use gpui_component::Root;
use st_config::{
    CaptureRect, DisplayMode, OcrEngine, SendMode, Settings, Shortcut, ShortcutCapture, SubtitleAnchor, SubtitlePosition,
    SubtitleSize, Translator, UiLanguage,
};
use st_i18n::{Lang, tr};
use st_memory::{Character, Profile, Term};
use st_ocr::OcrLanguage;
use st_openrouter::{KeyStatus, ModelInfo, ModelReasoning, OpenRouterError, Usage};
use st_platform::ScreenRect;
use st_update::{UpdateAsset, UpdateError, UpdateInfo};

use state::{
    AppEvent, AppState, KeyCheck, ModelsState, OcrCandidate, OcrChoice, OcrInfo, OcrInstall, Overlay, OverlayAlign,
    OverlayBlock, PaddleState, Phase, WatchStatus,
};
use ui::{QUICK_W, QuickEvent, QuickSettingsView, ResponseView, SettingsView, SubtitleEvent, SubtitleView, ViewEvent};

/// 假的回應：畫面上那份文件（[`OCR_EN`]、[`OCR_JA`]）的譯文，目前介面語言。
fn sample() -> &'static str {
    tr!(
        zh_tw: "選擇觀測地點\n\n\
請將感測器支架安裝於平坦地面，並與建築物及樹木保持至少十公尺的距離。鄰近的障礙物會減弱風速並遮蔽溫度感測器，降低測量的準確度。\n\n\
雨量計須保持水平，並每年檢查兩次。落葉與灰塵可能阻塞漏斗，造成讀數延遲。\n\n\
首次測量前，請記錄觀測地點的海拔高度。觀測站會依此將氣壓換算為海平面氣壓。",
        zh_cn: "选择观测地点\n\n\
请将传感器支架安装在平坦的地面上，并与建筑物和树木保持至少十米的距离。附近的障碍物会减弱风速并遮挡温度传感器，降低测量的准确度。\n\n\
雨量计须保持水平，并每年检查两次。落叶与灰尘可能堵塞漏斗，造成读数延迟。\n\n\
首次测量前，请记录观测地点的海拔高度。观测站会据此将气压换算为海平面气压。",
        ja: "観測場所の選び方\n\n\
センサー支柱は平坦な地面に設置し、建物や樹木から 10 メートル以上離してください。近くの障害物は風を弱め、温度センサーに影を落とすため、測定精度が低下します。\n\n\
雨量計は水平に保ち、年に 2 回点検してください。落ち葉やほこりが漏斗をふさぐと、測定が遅れます。\n\n\
最初の測定の前に、設置場所の標高を記録してください。気圧を海面気圧に換算する際に使用します。",
        en: "Choosing a Measurement Site\n\n\
Install the sensor mast on level ground, at least ten metres from buildings and trees. \
Nearby obstacles slow the wind and shade the temperature sensor, which reduces accuracy.\n\n\
Keep the rain gauge horizontal and inspect it twice a year. Leaves and dust can block the funnel and delay readings.\n\n\
Record the elevation of the site before the first measurement. The station uses it to convert air pressure to sea level.",
    )
}

/// 只有一段的譯文（`caption`：字幕的長度）。
fn caption() -> &'static str {
    sample().split("\n\n").nth(1).unwrap_or_default()
}

/// 同一份文件的摘要。
fn summary() -> &'static str {
    tr!(
        zh_tw: "・感測器支架應安裝於平坦地面，並與建築物及樹木相距至少十公尺。\n\
・鄰近的障礙物會影響風速與溫度的測量結果。\n\
・雨量計須保持水平，並每年檢查兩次。\n\
・首次測量前應記錄海拔高度，供氣壓換算使用。",
        zh_cn: "• 传感器支架应安装在平坦的地面上，并与建筑物和树木相距至少十米。\n\
• 附近的障碍物会影响风速与温度的测量结果。\n\
• 雨量计须保持水平，并每年检查两次。\n\
• 首次测量前应记录海拔高度，供气压换算使用。",
        ja: "・センサー支柱は平坦な地面に設置し、建物や樹木から 10 メートル以上離す。\n\
・近くの障害物は、風速と気温の測定結果に影響する。\n\
・雨量計は水平に保ち、年に 2 回点検する。\n\
・最初の測定の前に標高を記録し、気圧の換算に使用する。",
        en: "• Install the sensor mast on level ground, at least ten metres from buildings and trees.\n\
• Nearby obstacles affect wind speed and temperature readings.\n\
• Keep the rain gauge horizontal and inspect it twice a year.\n\
• Record the elevation before the first measurement to convert air pressure.",
    )
}

/// 內建提示詞在目前語言的名稱（`translate`、`answer`、`summarize`、`explain`、`ocr`）。
fn preset(id: &str) -> String {
    st_config::builtin_presets()
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| p.name)
        .unwrap_or_else(|| id.to_string())
}

/// 假的連線錯誤（和正式程式一樣經過 OpenRouterError 的訊息）。
fn network_error() -> String {
    let detail = tr!(zh_tw: "連線逾時", zh_cn: "连接超时", ja: "タイムアウトしました", en: "connection timed out");
    OpenRouterError::Network(detail.into()).to_string()
}

const SCREENSHOT_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180">
<rect width="320" height="180" fill="#f4f6fa"/>
<rect width="320" height="22" fill="#2b323d"/>
<circle cx="12" cy="11" r="4" fill="#ef5f78"/><circle cx="26" cy="11" r="4" fill="#f0b429"/><circle cx="40" cy="11" r="4" fill="#4fb8f5"/>
<rect x="16" y="36" width="180" height="10" rx="2" fill="#3d4756"/>
<rect x="16" y="56" width="288" height="6" rx="2" fill="#9ba6b6"/>
<rect x="16" y="68" width="260" height="6" rx="2" fill="#9ba6b6"/>
<rect x="16" y="80" width="276" height="6" rx="2" fill="#9ba6b6"/>
<rect x="16" y="100" width="140" height="64" rx="4" fill="#4fb8f5"/>
<rect x="168" y="100" width="136" height="6" rx="2" fill="#9ba6b6"/>
<rect x="168" y="112" width="120" height="6" rx="2" fill="#9ba6b6"/>
<rect x="168" y="124" width="128" height="6" rx="2" fill="#9ba6b6"/>
</svg>"##;

/// `--screenshot` 指定的圖。
static SCREENSHOT: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();

/// PNG 的寬高（IHDR 一定是第一個區塊）。
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let read = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((read(16)?, read(20)?))
}

fn screenshot() -> Arc<Image> {
    SCREENSHOT
        .get()
        .cloned()
        .unwrap_or_else(|| Arc::new(Image::from_bytes(ImageFormat::Svg, SCREENSHOT_SVG.as_bytes().to_vec())))
}

/// 模型清單：OpenRouter 公開清單 2026-12-13 的部分內容（不連網）。`reasoning` 涵蓋「推理強度」的每種情況
/// （用 `--model <id>` 切換目前模型來看）：
/// - 不能關閉：`google/gemini-3.8-flash`（預設模型）、沒列等級的 `amazon/ergo-1.0` →「關閉」停用
/// - 可以關閉：`anthropic/claude-haiku-5.5`、`openai/gpt-5.6-luna` → 都能選
/// - 不會推理（None）：`meta-llama/llama-4-scout` → 只剩「預設」
/// - 不在清單裡（例如 `--model x/unknown`）→ 都能選
fn fake_models() -> Vec<ModelInfo> {
    let r = |mandatory: bool, supported: Option<&[&str]>, default: Option<&str>| {
        Some(ModelReasoning {
            mandatory,
            supported_efforts: supported.map(|l| l.iter().map(|s| s.to_string()).collect()),
            default_effort: default.map(str::to_string),
        })
    };
    let model = |id: &str,
                 name: &str,
                 context: u32,
                 created: u64,
                 (prompt, completion): (f64, f64),
                 reasoning: Option<ModelReasoning>,
                 vision: bool| ModelInfo {
        id: id.into(),
        name: name.into(),
        context_length: Some(context),
        created: Some(created),
        prompt_price_per_m: Some(prompt),
        completion_price_per_m: Some(completion),
        reasoning,
        vision,
    };
    vec![
        model(
            "amazon/ergo-1.0",
            "Amazon Ergo",
            1_048_576,
            1796147413,
            (1.0, 3.0),
            r(true, None, None),
            false,
        ),
        model(
            "anthropic/claude-haiku-5.5",
            "Anthropic: Claude Haiku 5.5",
            1_000_000,
            1791397883,
            (0.1, 0.5),
            r(false, Some(&["max", "xhigh", "high", "medium", "low", "none"]), Some("medium")),
            true,
        ),
        model(
            "anthropic/claude-opus-5.5",
            "Anthropic: Claude Opus 5.5",
            1_000_000,
            1790094732,
            (4.0, 20.0),
            r(true, Some(&["max", "xhigh", "high", "medium", "low"]), Some("high")),
            true,
        ),
        model(
            "anthropic/claude-sonnet-5.5",
            "Anthropic: Claude Sonnet 5.5",
            1_000_000,
            1790618686,
            (2.0, 10.0),
            r(true, Some(&["max", "xhigh", "high", "medium", "low"]), Some("high")),
            true,
        ),
        model(
            "deepseek/deepseek-v4.1-flash",
            "DeepSeek: DeepSeek V4.1 Flash",
            1_048_576,
            1789021285,
            (0.0498, 0.1992),
            r(false, Some(&["max", "high", "low", "none"]), Some("high")),
            true,
        ),
        model(
            "google/gemini-3.5-flash-lite",
            "Google: Gemini 3.5 Flash Lite",
            1_048_576,
            1784646726,
            (0.3, 2.5),
            r(true, Some(&["high", "medium", "low", "minimal"]), Some("minimal")),
            true,
        ),
        model(
            "google/gemini-3.8-flash",
            "Google: Gemini 3.8 Flash",
            1_048_576,
            1788362056,
            (0.825, 4.125),
            r(true, Some(&["high", "medium", "low"]), Some("medium")),
            true,
        ),
        model(
            "meta-llama/llama-4-maverick",
            "Meta: Llama 4 Maverick",
            524_288,
            1743881822,
            (0.35, 1.0),
            None,
            true,
        ),
        model(
            "meta-llama/llama-4-scout",
            "Meta: Llama 4 Scout",
            1_310_720,
            1743881519,
            (0.1, 0.3),
            None,
            true,
        ),
        model(
            "microsoft/phi-4",
            "Microsoft: Phi 4",
            16_384,
            1736489872,
            (0.07, 0.14),
            None,
            false,
        ),
        model(
            "mistralai/mistral-large-4-0",
            "Mistral: Mistral Large 4",
            1_048_576,
            1791294122,
            (0.7, 2.1),
            r(false, Some(&["high", "none"]), Some("high")),
            true,
        ),
        model(
            "moonshotai/kimi-k3",
            "MoonshotAI: Kimi K3",
            1_048_576,
            1784215858,
            (1.5, 7.5),
            r(false, Some(&["max", "high", "low", "none"]), Some("max")),
            true,
        ),
        model(
            "openai/gpt-5.6-luna",
            "OpenAI: GPT-5.6 Luna",
            1_050_000,
            1783590864,
            (0.2, 1.2),
            r(false, Some(&["max", "xhigh", "high", "medium", "low", "none"]), Some("medium")),
            true,
        ),
        model(
            "openai/gpt-5.6-sol",
            "OpenAI: GPT-5.6 Sol",
            1_050_000,
            1783590850,
            (5.5, 33.0),
            r(false, Some(&["max", "xhigh", "high", "medium", "low", "none"]), Some("medium")),
            true,
        ),
        model(
            "openai/gpt-5.6-terra",
            "OpenAI: GPT-5.6 Terra",
            1_050_000,
            1783590857,
            (2.0, 12.0),
            r(false, Some(&["max", "xhigh", "high", "medium", "low", "none"]), Some("medium")),
            true,
        ),
        model(
            "qwen/qwen3.8-omni-flash",
            "Qwen: Qwen3.8 Omni Flash",
            1_000_000,
            1789959954,
            (0.15, 0.47),
            r(false, None, None),
            true,
        ),
        model(
            "x-ai/grok-4.7",
            "SpaceXSI: Grok 4.7",
            500_000,
            1790007541,
            (2.0, 6.0),
            r(true, Some(&["xhigh", "high", "medium", "low"]), Some("high")),
            true,
        ),
        model(
            "z-ai/glm-5.3-prime",
            "Z.ai: GLM 5.3 Prime",
            1_000_000,
            1790199651,
            (1.68, 5.28),
            r(true, Some(&["max", "high", "low"]), Some("max")),
            false,
        ),
        model(
            "z-ai/glm-5.4",
            "Z.ai: GLM 5.4",
            1_048_576,
            1796186836,
            (1.4, 4.4),
            r(true, Some(&["max", "high", "low"]), Some("max")),
            true,
        ),
    ]
}

/// 假的決策模型清單（Decisions API，只收輸入費）：預設的 Jev 1.14 加幾個假的，共 10 個。
fn fake_decision_models() -> Vec<ModelInfo> {
    let model = |id: &str, name: &str, input: f64| ModelInfo {
        id: id.into(),
        name: name.into(),
        context_length: Some(128_000),
        created: None,
        prompt_price_per_m: Some(input),
        completion_price_per_m: Some(0.0),
        reasoning: None,
        vision: false,
    };
    let mut list = vec![
        model("example/decider-free", "Example: Decider Free", 0.0),
        model("typesafe/jev-1.13", "TypeSafe: Jev 1.13", 0.042),
        model("typesafe/jev-1.14", "TypeSafe: Jev 1.14", 0.042),
    ];
    for (k, price) in [0.02, 0.05, 0.08, 0.1, 0.15, 0.3, 1.2].into_iter().enumerate() {
        list.push(model(&format!("example/decider-{}", k + 1), &format!("Example: Decider {}", k + 1), price));
    }
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

/// 假的辨識文字（翻譯的原文）：介面是英文時是日文，其他是英文。回傳（文字, Windows 語言 tag）。
fn ocr_sample() -> (&'static str, &'static str) {
    tr!(
        zh_tw: (OCR_EN, "en-US"),
        zh_cn: (OCR_EN, "en-US"),
        ja: (OCR_EN, "en-US"),
        en: (OCR_JA, "ja"),
    )
}

const OCR_EN: &str = "Choosing a Measurement Site\n\
Install the sensor mast on level ground, at least ten metres\n\
from buildings and trees. Nearby obstacles slow the wind and\n\
shade the temperature sensor, which reduces accuracy.\n\n\
Keep the rain gauge horizontal and inspect it twice a year.\n\
Leaves and dust can block the funnel and delay readings.\n\n\
Record the elevation of the site before the first measurement.\n\
The station uses it to convert air pressure to sea level.";

const OCR_JA: &str = "観測場所の選び方\n\
センサー支柱は平坦な地面に設置し、建物や樹木から\n\
10 メートル以上離してください。近くの障害物は風を弱め、\n\
温度センサーに影を落とすため、測定精度が低下します。\n\n\
雨量計は水平に保ち、年に 2 回点検してください。\n\
落ち葉やほこりが漏斗をふさぐと、測定が遅れます。\n\n\
最初の測定の前に、設置場所の標高を記録してください。\n\
気圧を海面気圧に換算する際に使用します。";

fn fake_ocr(engine: OcrEngine) -> OcrInfo {
    let (text, tag) = ocr_sample();
    let paddle = engine == OcrEngine::Paddle;
    OcrInfo {
        text: text.to_string(),
        engine,
        language: (!paddle).then(|| tag.to_string()),
        line_count: count_lines(text),
        elapsed: Duration::from_millis(if paddle { 1240 } else { 48 }),
        candidates: Vec::new(),
        chosen: 0,
        choice: None,
    }
}

fn count_lines(text: &str) -> usize {
    text.lines().filter(|l| !l.trim().is_empty()).count()
}

/// 假的「同時用所有語言辨識」：en-US、ja、zh-Hant-TW 三個版本，原文語言那個是對的，其他兩個故意弄錯幾個字。
/// `choice`：`model`（決策模型選了，機率 93%）、`fallback`（沒回應，改用本機規則）、`local`（沒設定決策模型）、
/// `identical`（三個一樣）；None＝還在挑。
fn fake_multi_ocr(choice: Option<&str>) -> OcrInfo {
    let (text, tag) = ocr_sample();
    let langs = ["en-US", "ja", "zh-Hant-TW"];
    let identical = choice == Some("identical");
    let candidates: Vec<OcrCandidate> = langs
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let t = if identical || *l == tag { text.to_string() } else { garble(text, k) };
            OcrCandidate {
                language: Some(l.to_string()),
                line_count: count_lines(&t),
                text: t,
            }
        })
        .collect();
    let chosen = langs.iter().position(|l| *l == tag).unwrap_or(0);
    let choice = match choice {
        // 回應的 model 是實際回答的版本（帶日期）。
        Some("model") => Some(OcrChoice::Model {
            model: format!("{}-20261014", st_config::DEFAULT_DECISION_MODEL),
            elapsed: Duration::from_millis(640),
            probability: Some(0.93),
        }),
        Some("local") => Some(OcrChoice::Local),
        Some("fallback") => Some(OcrChoice::Fallback(
            tr!(
                zh_tw: "決策模型未回應，已改用本機規則",
                zh_cn: "决策模型未响应，已改用本地规则",
                ja: "判定モデルが応答しなかったため、ローカル規則を使用しました",
                en: "Decision model didn't respond. Used the local rule",
            )
            .into(),
        )),
        Some("identical") => Some(OcrChoice::Identical),
        _ => None,
    };
    let c = candidates[chosen].clone();
    OcrInfo {
        text: c.text,
        engine: OcrEngine::Windows,
        language: c.language,
        line_count: c.line_count,
        elapsed: Duration::from_millis(96),
        candidates,
        chosen,
        choice,
    }
}

/// 把幾個字換成形狀相近的錯字（模擬用不對的語言辨識）。
fn garble(text: &str, kind: usize) -> String {
    let map: &[(char, &str)] = if kind.is_multiple_of(2) {
        &[('i', "1"), ('o', "0"), ('の', "0"), ('ン', "ソ"), ('ー', "一"), ('ト', "卜"), ('す', "ず")]
    } else {
        &[('e', "c"), ('l', "I"), ('m', "rn"), ('シ', "ツ"), ('る', "ろ"), ('ル', "jレ"), ('は', "lま")]
    };
    text.chars()
        .map(|c| match map.iter().find(|(from, _)| *from == c) {
            Some((_, to)) => to.to_string(),
            None => c.to_string(),
        })
        .collect()
}

/// 假的已安裝 Windows 辨識語言：`fake` 三種、`nolocal` 沒有目前介面語言的、`none` 一個都沒有。
fn fake_ocr_languages(kind: &str) -> Vec<OcrLanguage> {
    let lang = |tag: &str, name: &str| OcrLanguage { tag: tag.into(), name: name.into() };
    match kind {
        "none" => Vec::new(),
        "nolocal" => {
            if st_i18n::current() == Lang::En {
                vec![lang("ja", "日本語")]
            } else {
                vec![lang("en-US", "English (United States)")]
            }
        }
        _ => vec![
            lang("en-US", "English (United States)"),
            lang("ja", "日本語"),
            lang("zh-Hant-TW", "中文(台灣)"),
        ],
    }
}

/// 假的辨識語言安裝失敗原因（和正式程式一樣經過 `InstallError` 的訊息）。
fn install_error() -> String {
    let code = tr!(zh_tw: "結束代碼 1", zh_cn: "退出代码 1", ja: "終了コード 1", en: "exit code 1");
    st_ocr::InstallError::Failed(code.into()).to_string()
}

/// 假的自訂快捷鍵（`--shortcuts`）與多放的提示詞。第二個另外有註冊失敗的原因，見 [`shortcut_error`]。
fn add_fake_shortcuts(settings: &mut Settings, repick: bool) {
    // 最後一個的名稱很長：第 2 個快捷鍵用它，看選單按鈕與摘要怎麼截斷。
    let mut last = String::new();
    for n in 1..=10 {
        let id = settings.add_custom_preset();
        last.clone_from(&id);
        if let Some(p) = settings.presets.iter_mut().find(|p| p.id == id) {
            p.name = tr!(
                zh_tw: format!("自訂提示詞 {n}"),
                zh_cn: format!("自定义提示词 {n}"),
                ja: format!("カスタムプロンプト {n}"),
                en: format!("Custom prompt {n}"),
            );
            if n == 10 {
                p.name += tr!(
                    zh_tw: "：逐段翻譯、保留專有名詞並在最後整理重點",
                    zh_cn: "：逐段翻译、保留专有名词并在最后整理重点",
                    ja: "：段落ごとに訳し、専門用語を残して最後に要点をまとめる",
                    en: ": translate by paragraph, keep technical terms, and list the key points",
                );
            }
        }
    }
    let shortcut = |n: usize, name: &str, hotkey: &str| Shortcut {
        id: format!("shortcut-{n}"),
        name: name.into(),
        hotkey: hotkey.into(),
        ..Default::default()
    };
    settings.shortcuts = vec![
        Shortcut {
            preset: Some("translate".into()),
            capture: ShortcutCapture::Fixed,
            fixed_region: Some(CaptureRect { x: 320, y: 1080, width: 1920, height: 240 }),
            fixed_region_repick: repick,
            send: Some(SendMode::Text),
            display: Some(DisplayMode::Subtitle),
            model: Some("anthropic/claude-haiku-5.5".into()),
            ..shortcut(0, tr!(zh_tw: "遊戲字幕", zh_cn: "游戏字幕", ja: "ゲームの字幕", en: "Game subtitles"), "Ctrl+Alt+1")
        },
        Shortcut {
            preset: Some("summarize".into()),
            capture: ShortcutCapture::Select,
            ..shortcut(1, "", "Ctrl+Alt+2")
        },
        Shortcut {
            preset: Some(last),
            display: Some(DisplayMode::Window),
            ..shortcut(
                2,
                tr!(
                    zh_tw: "將英文論文的整個螢幕畫面翻譯為中文並保留專有名詞的原文",
                    zh_cn: "将英文论文的整个屏幕画面翻译为中文并保留专有名词的原文",
                    ja: "英語論文の画面全体を日本語に翻訳し専門用語は原文のまま保持",
                    en: "Translate the whole screen while reading papers and keep technical terms in the original",
                ),
                "Ctrl+Alt+Shift+F12",
            )
        },
        Shortcut {
            preset: Some("explain".into()),
            model: Some("z-ai/glm-5.3-prime".into()),
            ..shortcut(3, tr!(zh_tw: "解釋錯誤訊息", zh_cn: "解释错误信息", ja: "エラーの説明", en: "Explain errors"), "")
        },
        Shortcut {
            capture: ShortcutCapture::Fixed,
            ..shortcut(4, tr!(zh_tw: "漫畫對話框", zh_cn: "漫画对话框", ja: "漫画の吹き出し", en: "Comic bubbles"), "Ctrl+Alt+4")
        },
    ];
}

/// `--showcase`：三個設定完整的自訂快捷鍵。
fn add_showcase_shortcuts(settings: &mut Settings) {
    let shortcut = |n: usize, name: &str, preset: &str, model: &str| Shortcut {
        id: format!("shortcut-{n}"),
        name: name.into(),
        hotkey: format!("Ctrl+Alt+{n}"),
        preset: Some(preset.into()),
        model: Some(model.into()),
        ..Default::default()
    };
    settings.shortcuts = vec![
        Shortcut {
            capture: ShortcutCapture::Fixed,
            fixed_region: Some(CaptureRect { x: 320, y: 1080, width: 1920, height: 240 }),
            send: Some(SendMode::Text),
            display: Some(DisplayMode::Subtitle),
            ..shortcut(
                1,
                tr!(zh_tw: "遊戲字幕", zh_cn: "游戏字幕", ja: "ゲームの字幕", en: "Game subtitles"),
                "translate",
                "anthropic/claude-haiku-5.5",
            )
        },
        Shortcut {
            capture: ShortcutCapture::Select,
            display: Some(DisplayMode::Window),
            ..shortcut(
                2,
                tr!(zh_tw: "文件摘要", zh_cn: "文档摘要", ja: "文書の要約", en: "Document summary"),
                "summarize",
                "anthropic/claude-sonnet-5.5",
            )
        },
        Shortcut {
            display: Some(DisplayMode::Window),
            ..shortcut(
                3,
                tr!(zh_tw: "圖表解釋", zh_cn: "图表解释", ja: "図表の解説", en: "Chart explanation"),
                "explain",
                "openai/gpt-5.6-terra",
            )
        },
    ];
}

/// 假的註冊失敗原因（和正式程式一樣經過 `PlatformError` 的訊息）。
fn shortcut_error() -> String {
    st_platform::PlatformError::HotkeyInUse("Ctrl+Alt+2".into()).to_string()
}

/// 假的更新狀態（`--update`）。不連網；`downloading` 停在 42%，`demo` 輪流換成每一種。
fn fake_update(update: &mut state::Update, kind: &str) {
    use state::UpdateStatus as S;
    let info = |asset: bool| {
        Some(UpdateInfo {
            version: "0.2.0".into(),
            page_url: format!("{}/tag/v0.2.0", st_update::RELEASES_URL),
            asset: asset.then(|| UpdateAsset { url: String::new(), size: 30_000_000, sha256: String::new() }),
        })
    };
    let (status, found) = match kind {
        "checking" => (S::Checking, None),
        "latest" => (S::UpToDate, None),
        "available" => (S::Available, info(true)),
        "manual" => (S::Available, info(false)),
        "downloading" => (S::Downloading { done: 12_600_000, total: 30_000_000 }, info(true)),
        "ready" => (S::Ready, info(true)),
        "installing" => (S::Installing, info(true)),
        "failed" => (S::Failed(UpdateError::Verification.to_string()), info(true)),
        _ => (S::Idle, None),
    };
    update.status = status;
    update.info = found;
    update.just_updated = kind == "updated";
}

/// 假的模型下載失敗原因。
fn paddle_error() -> String {
    tr!(
        zh_tw: "模型下載失敗：連線逾時",
        zh_cn: "模型下载失败：连接超时",
        ja: "モデルのダウンロードに失敗しました：タイムアウトしました",
        en: "Model download failed: connection timed out",
    )
    .to_string()
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    // 和主程式一樣把 log 印到 stderr（例如框選失敗的 log::warn）。
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scene = args
        .iter()
        .enumerate()
        .find(|(i, a)| {
            !a.starts_with("--")
                && (*i == 0
                    || !matches!(
                        args[i - 1].as_str(),
                        "--page"
                            | "--ocr-install"
                            | "--choice"
                            | "--decision-models"
                            | "--opacity"
                            | "--model"
                            | "--panel"
                            | "--font"
                            | "--lang"
                            | "--send"
                            | "--engine"
                            | "--paddle"
                            | "--ocr-langs"
                            | "--size"
                            | "--shortcut-open"
                            | "--picker"
                            | "--update"
                            | "--scale"
                            | "--response-size"
                            | "--max-width"
                            | "--screenshot"
                            | "--follow"
                            | "--models"
                            | "--target-language"
                            | "--watch"
                            | "--watch-in"
                            | "--watch-app"
                            | "--memory"
                            | "--memory-app"
                            | "--quick"
                            | "--quick-app"
                            | "--display"
                            | "--shortcut-display"
                            | "--overlay"
                            | "--overlay-scene"
                            | "--overlay-at"
                            | "--overlay-image"
                            | "--overlay-blocks"
                    ))
        })
        .map(|(_, a)| a.clone())
        .unwrap_or_else(|| "demo".into());
    let memory = arg_value(&args, "--memory");
    let memory_app = arg_value(&args, "--memory-app").unwrap_or_else(|| {
        if args.iter().any(|a| a == "--showcase") { "Tidewait.exe" } else { "Lighthouse.exe" }.into()
    });
    let no_auto_memory = args.iter().any(|a| a == "--no-auto-memory");
    let quick = arg_value(&args, "--quick");
    let quick_app = if args.iter().any(|a| a == "--no-app") {
        None
    } else {
        Some(arg_value(&args, "--quick-app").unwrap_or_else(|| "Lighthouse.exe".into()))
    };
    let bindings = args.iter().any(|a| a == "--bindings");
    let page = arg_value(&args, "--page").or_else(|| memory.is_some().then(|| "memory".into()));
    let model = arg_value(&args, "--model");
    let font = arg_value(&args, "--font");
    let styled = args.iter().any(|a| a == "--styled");
    let size_arg = |name: &str| -> Option<(f32, f32)> {
        let v = arg_value(&args, name)?;
        let (w, h) = v.split_once(['x', 'X', '×'])?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
    };
    let panel = size_arg("--panel").map(|(width, height)| SubtitleSize { width, height });
    let settings_size = size_arg("--size").unwrap_or((880., 600.));
    let response_size = size_arg("--response-size").unwrap_or((520., 440.));
    let scale = arg_value(&args, "--scale").and_then(|v| v.parse::<f32>().ok()).filter(|s| (0.5..=4.0).contains(s));
    // `N` 或 `N:樣子`。
    let shortcut_open: Option<(usize, String)> = arg_value(&args, "--shortcut-open").and_then(|v| {
        let (index, then) = v.split_once(':').unwrap_or((&v, ""));
        Some((index.parse().ok()?, then.to_string()))
    });
    if let Some(png) = arg_value(&args, "--screenshot").and_then(|path| std::fs::read(path).ok()) {
        SCREENSHOT.set(Arc::new(Image::from_bytes(ImageFormat::Png, png))).ok();
    }
    let max_width = arg_value(&args, "--max-width").and_then(|v| v.parse::<f32>().ok());
    let showcase = args.iter().any(|a| a == "--showcase");
    let follow_path = arg_value(&args, "--follow");
    let picker = arg_value(&args, "--picker");
    let update = arg_value(&args, "--update");
    let no_key = args.iter().any(|a| a == "--no-key");
    let no_favorites = args.iter().any(|a| a == "--no-favorites");
    let focus = !args.iter().any(|a| a == "--no-focus");
    let models = arg_value(&args, "--models");
    let target_language = arg_value(&args, "--target-language");
    let watch = arg_value(&args, "--watch");
    let watch_app = arg_value(&args, "--watch-app").or_else(|| quick.as_ref().and(quick_app.clone()));
    let watch_in = match arg_value(&args, "--watch-in").as_deref() {
        Some("window") => DisplayMode::Window,
        Some("overlay") => DisplayMode::Overlay,
        _ => DisplayMode::Subtitle,
    };
    let mode_arg = |name: &str| match arg_value(&args, name)?.as_str() {
        "window" => Some(DisplayMode::Window),
        "subtitle" => Some(DisplayMode::Subtitle),
        "overlay" => Some(DisplayMode::Overlay),
        _ => None,
    };
    let display = mode_arg("--display");
    let shortcut_display = mode_arg("--shortcut-display");
    let overlay = arg_value(&args, "--overlay");
    let overlay_preview = OverlayPreview {
        scene: arg_value(&args, "--overlay-scene").unwrap_or_default(),
        at: arg_value(&args, "--overlay-at")
            .and_then(|v| v.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))))
            .unwrap_or((200, 160)),
        image: arg_value(&args, "--overlay-image")
            .and_then(|path| std::fs::read(path).ok())
            .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png))),
        blocks: arg_value(&args, "--overlay-blocks").and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| read_blocks(&text)),
        backdrop: !args.iter().any(|a| a == "--no-backdrop"),
        follow: follow_path.clone(),
        scale,
    };
    let shortcuts = watch.is_some() || shortcut_display.is_some() || shortcut_open.is_some() || picker.as_deref() == Some("shortcut") || args.iter().any(|a| a == "--shortcuts");
    let top = args.iter().any(|a| a == "--top");
    let anchor = args.iter().any(|a| a == "--anchor");
    let use_region = !args.iter().any(|a| a == "--no-region");
    let opacity = arg_value(&args, "--opacity")
        .and_then(|v| v.trim_end_matches('%').parse::<f32>().ok())
        .map(|pct| (pct / 100.0).clamp(0.0, 1.0));
    let no_check = args.iter().any(|a| a == "--no-check");
    let fixed = args.iter().any(|a| a == "--fixed");
    let fixed_unset = args.iter().any(|a| a == "--fixed-unset");
    let repick = args.iter().any(|a| a == "--repick");
    let selecting = args.iter().any(|a| a == "--selecting")
        || shortcut_open.as_ref().is_some_and(|(_, then)| then == "picking");
    let no_region_hotkey = args.iter().any(|a| a == "--no-region-hotkey");
    let lang_arg = arg_value(&args, "--lang").and_then(|v| Lang::from_tag(&v));
    let paddle_arg = arg_value(&args, "--paddle");
    let ocr_langs = arg_value(&args, "--ocr-langs");
    let ocr_open = args.iter().any(|a| a == "--ocr-open");
    let ocr_install = arg_value(&args, "--ocr-install");
    let choice = arg_value(&args, "--choice");
    let decision_models = arg_value(&args, "--decision-models");
    let windows_all = args.iter().any(|a| a == "--windows-all") || choice.is_some() || scene == "choosing";
    // 只送文字：明講 --send text、看 Paddle 狀態、看安裝辨識語言、或辨識的情境。
    let text_mode = arg_value(&args, "--send").as_deref() == Some("text")
        || paddle_arg.is_some()
        || ocr_install.is_some()
        || windows_all
        || matches!(scene.as_str(), "recognizing" | "ocr" | "choosing");
    let engine = if paddle_arg.is_some() || arg_value(&args, "--engine").as_deref() == Some("paddle") {
        OcrEngine::Paddle
    } else {
        OcrEngine::Windows
    };
    // 和正式程式一樣：先定好語言，Settings::default() 的內建提示詞與目標語言才會是那個語言。
    let ui_language = lang_arg
        .and_then(|l| UiLanguage::ALL.into_iter().find(|u| u.lang() == Some(l)))
        .unwrap_or(UiLanguage::System);
    st_i18n::set_current(ui_language.resolve());

    Application::new().with_assets(ui::Assets).run(move |cx| {
        ui::init(cx);
        state::set_component_locale(st_i18n::current());

        let mut settings = Settings {
            api_key: "sk-or-v1-0000preview0000".into(),
            display_mode: if overlay.is_some() { DisplayMode::Overlay } else { display.unwrap_or(DisplayMode::Subtitle) },
            language: ui_language,
            ..Default::default()
        };
        if no_key {
            settings.api_key.clear();
        }
        if no_favorites {
            settings.favorite_models.clear();
        }
        if top {
            settings.subtitle.position = SubtitlePosition::Top;
        }
        if anchor {
            settings.subtitle.custom_anchor = Some(SubtitleAnchor {
                x: 0.3,
                y: 0.7,
                edge: SubtitlePosition::Bottom,
            });
        }
        if let Some(o) = opacity {
            settings.subtitle.background_opacity = o.max(st_config::MIN_SUBTITLE_BACKGROUND_OPACITY);
            settings.response_window.background_opacity = o.max(st_config::MIN_BACKGROUND_OPACITY);
        }
        if no_check {
            settings.subtitle.show_done_icon = false;
        }
        if fixed {
            settings.capture.fixed_region = Some(CaptureRect {
                x: 120,
                y: 340,
                width: 800,
                height: 600,
            });
            settings.capture.fixed_region_enabled = true;
        }
        if fixed_unset {
            settings.capture.fixed_region_enabled = true;
        }
        settings.capture.fixed_region_repick = repick;
        if no_region_hotkey {
            settings.region_hotkey.clear();
        }
        if showcase {
            add_showcase_shortcuts(&mut settings);
        } else if shortcuts {
            add_fake_shortcuts(&mut settings, repick);
        }
        if let Some(width) = max_width {
            settings.subtitle.max_width = width;
        }
        if let Some(m) = &model {
            settings.model = m.clone();
        }
        if let Some(language) = &target_language {
            settings.target_language = language.clone();
        }
        if watch.is_some() && let Some(shortcut) = settings.shortcuts.first_mut() {
            shortcut.continuous = true;
            shortcut.display = Some(watch_in);
            // 用翻譯服務看連續翻譯時，這一個也跟著用。
            if model.is_some() {
                shortcut.model = None;
            }
        }
        if shortcut_display.is_some() && let Some(shortcut) = settings.shortcuts.first_mut() {
            shortcut.continuous = args.iter().any(|a| a == "--shortcut-continuous");
            shortcut.display = shortcut_display;
        }
        if args.iter().any(|a| a == "--find-subtitles") && let Some(shortcut) = settings.shortcuts.first_mut() {
            shortcut.find_subtitles = true;
        }
        if styled {
            let sub = &mut settings.subtitle;
            sub.font_weight = 700;
            sub.text_color = "#FFD54A".into();
            sub.outline_width = 2.0;
            sub.outline_color = "#000000".into();
            sub.border_width = 2.0;
            sub.border_color = "#4FB8F5".into();
            sub.background_opacity = 0.4;
        }
        if let Some(f) = &font {
            settings.subtitle.font_family = f.clone();
        }
        settings.subtitle.panel_size = panel;
        settings.auto_memory = !no_auto_memory;
        if text_mode {
            settings.ocr.send = SendMode::Text;
        }
        settings.ocr.engine = engine;
        settings.ocr.windows_all = windows_all;
        // `--choice local`：決策模型留白（擷取頁的決策模型是「停用」）。
        if choice.as_deref() == Some("local") {
            settings.ocr.decision_model.clear();
        }
        // 假資料只留在記憶體：不寫使用者的 settings.json、不動開機啟動。
        let state = cx.new(|_| AppState::new(settings, None, None).without_persistence());
        state.update(cx, |s, cx| {
            s.selecting_region = selecting;
            if shortcuts && !showcase {
                s.shortcut_errors.insert("shortcut-1".into(), shortcut_error());
            }
            s.models = match models.as_deref() {
                Some("loading") => ModelsState::Loading,
                Some("failed") => ModelsState::Failed(network_error()),
                _ => ModelsState::Loaded(fake_models()),
            };
            if let Some(kind) = update.as_deref() {
                fake_update(&mut s.update, kind);
            }
            s.decision_models = match decision_models.as_deref() {
                Some("loading") => ModelsState::Loading,
                Some("failed") => ModelsState::Failed(network_error()),
                _ => ModelsState::Loaded(fake_decision_models()),
            };
            if let Some(kind) = ocr_langs.as_deref() {
                s.ocr_languages = fake_ocr_languages(kind);
            }
            // 假的安裝狀態：清單裡第一個沒裝的語言（沒給 --ocr-langs 就當作簡體）。
            let missing = ocr_langs
                .as_deref()
                .map(fake_ocr_languages)
                .and_then(|list| {
                    Lang::ALL
                        .into_iter()
                        .find(|lang| !list.iter().any(|l| Lang::from_tag(&l.tag) == Some(*lang)))
                })
                .unwrap_or(Lang::ZhCn);
            let install = match ocr_install.as_deref() {
                Some("installing") => OcrInstall::Installing(missing),
                Some("failed") => OcrInstall::Failed {
                    lang: missing,
                    message: install_error(),
                },
                _ => OcrInstall::Idle,
            };
            s.preview_set_ocr_install(install, cx);
            match paddle_arg.as_deref() {
                Some("installed") => s.paddle = PaddleState::Installed,
                Some("failed") => s.paddle = PaddleState::Failed(paddle_error()),
                Some("downloading") => {
                    s.paddle = PaddleState::Downloading {
                        done: 0,
                        total: state::PADDLE_DOWNLOAD_BYTES.max(1),
                    }
                }
                Some(_) => s.paddle = PaddleState::NotInstalled,
                None => {}
            }
            s.key_check = KeyCheck::Valid(KeyStatus {
                label: Some("preview".into()),
                limit_remaining: Some(4.37),
                usage: Some(0.63),
                is_free_tier: false,
            });
        });

        if let Some(kind) = overlay {
            let mut preview = overlay_preview;
            if preview.scene.is_empty() {
                preview.scene = if st_i18n::current() == Lang::En { "dialog" } else { "menu" }.into();
            }
            if kind == "live" {
                return run_live_overlay(cx, state, preview);
            }
            return run_overlay(cx, state, kind, preview);
        }

        if memory.as_deref() != Some("none") {
            let mut profiles = if showcase { vec![showcase_memory()] } else { fake_memory() };
            if bindings {
                profiles.push(shared_memory());
            }
            state.update(cx, |s, cx| s.preview_set_memory(profiles, cx));
        }
        if bindings {
            state.update(cx, |s, _| {
                s.settings.bind_memory("Lighthouse.exe", SHARED_PROJECT);
                s.settings.bind_memory("Tidewait.exe", SHARED_PROJECT);
            });
        }
        state.update(cx, |s, cx| s.preview_set_app(quick_app.as_deref(), cx));

        if let Some(page) = quick {
            if let Some(kind) = &watch {
                run_watch(cx, state.clone(), kind, watch_in, watch_app.clone());
            }
            if args.iter().any(|a| a == "--quick-wm") {
                let page = match page.as_str() {
                    "display" => state::QuickPage::Display,
                    "subtitle" => state::QuickPage::Subtitle,
                    "memory" => state::QuickPage::Memory,
                    _ => state::QuickPage::Translate,
                };
                let windows = windows::WindowManager::new(state.clone(), cx);
                windows.update(cx, |wm, cx| wm.show_quick_settings(Some(page), cx));
                // 收起來時結束預覽（沒有其他視窗）。
                cx.spawn(async move |cx: &mut AsyncApp| {
                    loop {
                        sleep(cx, 500).await;
                        if windows.update(cx, |wm, _| wm.quick_settings_visible()).unwrap_or(false) {
                            continue;
                        }
                        cx.update(|cx| cx.quit()).ok();
                        break;
                    }
                })
                .detach();
                return;
            }
            let to_end = args.iter().any(|a| a == "--quick-end");
            return open_quick(cx, state, &page, to_end);
        }

        let settings_window = open_settings(cx, state.clone(), page.clone(), settings_size, focus);
        if let Some(step) = memory.clone().filter(|m| !matches!(m.as_str(), "none" | "list")) {
            let ((handle, view), app) = (settings_window.clone(), memory_app.clone());
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 500).await;
                handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.preview_memory(&app, &step, window, cx))).ok();
            })
            .detach();
        }
        let response = open_response(cx, state.clone(), response_size, focus);
        if let Some((index, then)) = shortcut_open.clone() {
            // 等其他視窗都開好：它們搶走焦點時會結束錄製。
            let (handle, view) = settings_window.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 500).await;
                handle
                    .update(cx, |_, window, cx| {
                        view.update(cx, |v, cx| v.preview_shortcut(index, &then, window, cx));
                    })
                    .ok();
            })
            .detach();
        }
        if let Some(entry) = picker.clone() {
            let (handle, view) = settings_window.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 500).await;
                handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.preview_picker(&entry, window, cx))).ok();
            })
            .detach();
        }
        open_subtitle(cx, state.clone(), top, use_region, settings_window);
        if let Some(kind) = ocr_langs.clone() {
            // 打開「擷取」頁會重新查這台電腦的辨識語言：等它查完再蓋回假的。
            let state = state.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 500).await;
                state.update(cx, |s, cx| {
                    s.ocr_languages = fake_ocr_languages(&kind);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        if update.as_deref() == Some("demo") {
            let state = state.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                for kind in ["checking", "available", "downloading", "ready", "installing", "failed", "checking", "latest"]
                    .into_iter()
                    .cycle()
                {
                    sleep(cx, 1500).await;
                    let alive = state.update(cx, |s, cx| {
                        fake_update(&mut s.update, kind);
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if paddle_arg.as_deref() == Some("downloading") {
            // 假的下載進度：約 8 秒跑完，跑完從頭再來（不會真的下載）。
            let state = state.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let total = state::PADDLE_DOWNLOAD_BYTES.max(1);
                let mut done = 0u64;
                loop {
                    sleep(cx, 200).await;
                    done = if done >= total { 0 } else { (done + total / 40 + 1).min(total) };
                    let next = PaddleState::Downloading { done, total };
                    if state.update(cx, |s, cx| s.preview_set_paddle(next, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if let Some(scale) = scale {
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 200).await;
                cx.update(|cx| force_scale(cx, scale)).ok();
            })
            .detach();
        }
        if models.as_deref() == Some("failed") && picker.is_some() {
            // 打開選擇畫面時會重新載入：等它打開後再蓋回失敗。
            let state = state.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                for _ in 0..20 {
                    sleep(cx, 100).await;
                    let failed = |s: &mut AppState, cx: &mut Context<AppState>| {
                        s.models = ModelsState::Failed(network_error());
                        cx.notify();
                    };
                    if state.update(cx, failed).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if let Some(path) = follow_path {
            let mode = watch.is_some().then_some(watch_in);
            if let Some(mode) = mode {
                let status = watch_status(&state, mode, watch_app, cx);
                state.update(cx, |s, cx| s.preview_set_watch(Some(status), cx));
            }
            return follow(cx, path, move |step, cx| follow_step(&state, mode, step, cx));
        }
        match &watch {
            Some(kind) => run_watch(cx, state, kind, watch_in, watch_app.clone()),
            None => run_scene(cx, state, scene.clone(), engine, choice.clone()),
        }
        if matches!(scene.as_str(), "ocr" | "choosing") && ocr_open {
            cx.spawn({
                let response = response.clone();
                async move |cx: &mut AsyncApp| {
                    sleep(cx, 300).await;
                    response.update(cx, |v, cx| v.preview_ocr_open(true, cx)).ok();
                }
            })
            .detach();
        }
        if scene == "history" {
            // 等新 session 的通知處理完（那時會把歷史清單關掉）再打開。
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 300).await;
                response.update(cx, |v, cx| v.preview_history(true, cx)).ok();
            })
            .detach();
        }
        if focus {
            cx.activate(true);
        }
    });
}

// ───────────────────────── 覆蓋原文 ─────────────────────────

/// 一塊假的原文：位置、字級與顏色是對研究時的假畫面實際辨識、取樣的結果（docs/research/overlay.md）。
#[allow(clippy::too_many_arguments)]
fn fake_block(
    [x, y, width, height]: [i32; 4],
    font_px: f32,
    bold: bool,
    align: OverlayAlign,
    background: u32,
    foreground: u32,
    source: &str,
    translation: &str,
) -> OverlayBlock {
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    OverlayBlock {
        x: x as f32,
        y: y as f32,
        width: width as f32,
        height: height as f32,
        background: rgb(background),
        foreground: rgb(foreground),
        font_px,
        bold,
        align,
        // 假畫面沒有經過分塊：照高度估行數（行距約 1.5 倍字級，字級約筆畫高 ÷ 0.73）。
        lines: 1 + ((height as f32 - font_px * 1.2) / (font_px / 0.73 * 1.5)).round().max(0.0) as u32,
        source: source.into(),
        translation: Some(translation.into()),
    }
}

/// 假畫面（1280×720 實體像素）上的每一塊，譯文是目前介面語言。
/// `menu`：英文的設定選單；`dialog`：日文的對話框；`poster`：漸層上的英文大標題。
fn fake_blocks(scene: &str) -> Vec<OverlayBlock> {
    use OverlayAlign::{Center, Start};
    match scene {
        "menu" => vec![
            fake_block([46, 48, 119, 36], 30.0, true, Start, 0x141820, 0xffffff, "Settings", tr!(
                zh_tw: "設定",
                zh_cn: "设置",
                ja: "設定",
                en: "Settings",
            )),
            fake_block([400, 53, 88, 29], 25.0, true, Start, 0x1c212b, 0xffffff, "Display", tr!(
                zh_tw: "顯示",
                zh_cn: "显示",
                ja: "表示",
                en: "Display",
            )),
            fake_block([401, 125, 87, 16], 14.0, false, Start, 0x1c212b, 0xe6e9ef, "Resolution", tr!(
                zh_tw: "解析度",
                zh_cn: "分辨率",
                ja: "解像度",
                en: "Resolution",
            )),
            fake_block([47, 136, 91, 24], 20.0, false, Start, 0x141820, 0xa8b4c3, "Gameplay", tr!(
                zh_tw: "遊戲玩法",
                zh_cn: "游戏玩法",
                ja: "ゲームプレイ",
                en: "Gameplay",
            )),
            fake_block([399, 183, 124, 16], 14.0, false, Start, 0x1c212b, 0xe6e9ef, "Window mode", tr!(
                zh_tw: "視窗模式",
                zh_cn: "窗口模式",
                ja: "ウィンドウモード",
                en: "Window mode",
            )),
            fake_block([961, 183, 157, 16], 14.0, false, Start, 0x1c212b, 0x9fb0c8, "Borderless window", tr!(
                zh_tw: "無邊框視窗",
                zh_cn: "无边框窗口",
                ja: "ボーダーレスウィンドウ",
                en: "Borderless window",
            )),
            fake_block([48, 192, 66, 24], 20.0, false, Start, 0x141820, 0xfbfefc, "Display", tr!(
                zh_tw: "顯示",
                zh_cn: "显示",
                ja: "表示",
                en: "Display",
            )),
            fake_block([401, 241, 131, 16], 14.0, false, Start, 0x1c212b, 0xe6e9ef, "Frame rate limit", tr!(
                zh_tw: "影格率上限",
                zh_cn: "帧率上限",
                ja: "フレームレートの上限",
                en: "Frame rate limit",
            )),
            fake_block([960, 241, 81, 16], 14.0, false, Start, 0x1c212b, 0x9fb0c8, "Unlimited", tr!(
                zh_tw: "無限制",
                zh_cn: "无限制",
                ja: "無制限",
                en: "Unlimited",
            )),
            fake_block([47, 249, 54, 17], 15.0, false, Start, 0x141820, 0xa8b4c3, "Audio", tr!(
                zh_tw: "音訊",
                zh_cn: "音频",
                ja: "オーディオ",
                en: "Audio",
            )),
            fake_block([401, 299, 99, 16], 14.0, false, Start, 0x1c212b, 0xe6e9ef, "Motion blur", tr!(
                zh_tw: "動態模糊",
                zh_cn: "动态模糊",
                ja: "モーションブラー",
                en: "Motion blur",
            )),
            fake_block([960, 299, 28, 16], 14.0, false, Start, 0x1c212b, 0x9fb0c8, "Off", tr!(
                zh_tw: "關閉",
                zh_cn: "关闭",
                ja: "オフ",
                en: "Off",
            )),
            fake_block([48, 305, 75, 17], 15.0, false, Start, 0x141820, 0xa7b4c3, "Controls", tr!(
                zh_tw: "操作",
                zh_cn: "操作",
                ja: "操作",
                en: "Controls",
            )),
            fake_block([46, 360, 110, 24], 20.0, false, Start, 0x141820, 0xa8b4c3, "Accessibility", tr!(
                zh_tw: "無障礙",
                zh_cn: "无障碍",
                ja: "アクセシビリティ",
                en: "Accessibility",
            )),
            fake_block([400, 385, 461, 42], 16.0, false, Start, 0x1c212b, 0x9aa6b8, "Higher settings may reduce performance on older graphics cards. Restart the game to apply changes to the resolution.", tr!(
                zh_tw: "較高的設定可能會讓較舊的顯示卡效能下降。重新啟動遊戲後，解析度的變更才會生效。",
                zh_cn: "较高的设置可能会让较旧的显卡性能下降。重新启动游戏后，分辨率的更改才会生效。",
                ja: "設定を高くすると、古いグラフィックカードでは性能が低下することがあります。解像度の変更はゲームの再起動後に反映されます。",
                en: "Higher settings may reduce performance on older graphics cards. Restart the game to apply changes to the resolution.",
            )),
            fake_block([434, 638, 137, 24], 20.0, true, Center, 0x3f7de0, 0xffffff, "Apply changes", tr!(
                zh_tw: "套用變更",
                zh_cn: "应用更改",
                ja: "変更を適用",
                en: "Apply changes",
            )),
            fake_block([653, 639, 138, 17], 15.0, false, Center, 0x2e3644, 0xe5e8ed, "Reset to default", tr!(
                zh_tw: "還原為預設值",
                zh_cn: "恢复默认值",
                ja: "既定値に戻す",
                en: "Reset to default",
            )),
        ],
        "dialog" => vec![
            fake_block([156, 487, 35, 24], 20.0, true, Start, 0x2c3f7a, 0xffe9a8, "ミオ", tr!(
                zh_tw: "澪",
                zh_cn: "澪",
                ja: "ミオ",
                en: "Mio",
            )),
            fake_block([118, 544, 604, 81], 28.0, false, Start, 0x10142a, 0xfefefe, "この先の灯台まで行けば、港の明かりが見えるはずです。霧が濃くなる前に、急いで出発しましょう。", tr!(
                zh_tw: "只要走到前面的燈塔，應該就能看見港口的燈火。趁霧還沒變濃，我們趕快出發吧。",
                zh_cn: "只要走到前面的灯塔，应该就能看见港口的灯火。趁雾还没变浓，我们赶快出发吧。",
                ja: "この先の灯台まで行けば、港の明かりが見えるはずです。霧が濃くなる前に、急いで出発しましょう。",
                en: "If we make it to the lighthouse ahead, we should be able to see the harbor lights. Let's hurry and set out before the fog gets any thicker.",
            )),
            fake_block([1010, 654, 29, 16], 14.0, false, Start, 0x11152b, 0xc6d2f5, "次へ", tr!(
                zh_tw: "下一步",
                zh_cn: "下一步",
                ja: "次へ",
                en: "Next",
            )),
            fake_block([1080, 654, 32, 16], 14.0, false, Center, 0x11152b, 0xc6d2f5, "設定", tr!(
                zh_tw: "設定",
                zh_cn: "设置",
                ja: "設定",
                en: "Settings",
            )),
            fake_block([1140, 654, 32, 16], 14.0, false, Center, 0x11152b, 0xc6d2f5, "保存", tr!(
                zh_tw: "儲存",
                zh_cn: "保存",
                ja: "保存",
                en: "Save",
            )),
        ],
        _ => vec![
            fake_block([87, 93, 605, 71], 63.0, true, Start, 0x2a3357, 0xffffff, "The Last Lighthouse", tr!(
                zh_tw: "最後的燈塔",
                zh_cn: "最后的灯塔",
                ja: "最後の灯台",
                en: "The Last Lighthouse",
            )),
            fake_block([92, 177, 505, 29], 25.0, true, Start, 0x3a3d63, 0xfee2b7, "A story of fog, light and an unfinished letter", tr!(
                zh_tw: "關於霧、光與一封未完成的信的故事",
                zh_cn: "关于雾、光与一封未完成的信的故事",
                ja: "霧と光と、書きかけの手紙の物語",
                en: "A story of fog, light and an unfinished letter",
            )),
            fake_block([92, 616, 218, 21], 17.0, false, Start, 0x262b4a, 0xfcfefd, "Available on 12 March", tr!(
                zh_tw: "3 月 12 日推出",
                zh_cn: "3 月 12 日推出",
                ja: "3 月 12 日発売",
                en: "Available on 12 March",
            )),
            fake_block([93, 652, 203, 22], 18.0, false, Start, 0x262b4a, 0xe9d8c8, "Six chapters, two endings", tr!(
                zh_tw: "六個章節，兩種結局",
                zh_cn: "六个章节，两种结局",
                ja: "全六章、二つの結末",
                en: "Six chapters, two endings",
            )),
        ],
    }
}

/// 墊在覆蓋層底下的假畫面：`--overlay-image` 的圖，沒給就用各塊的底色與原文大概畫一下。
struct Backdrop {
    /// 假畫面四周多留的邊（實體像素）：工具列放在範圍外時也落在自己的底圖上，截圖不會拍到別人的視窗。
    margin: i32,
    image: Option<Arc<Image>>,
    blocks: Vec<OverlayBlock>,
}

impl Render for Backdrop {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let color = |[r, g, b]: [u8; 3]| rgb(u32::from_be_bytes([0, r, g, b]));
        let background = self.blocks.first().map_or([32, 32, 32], |b| b.background);
        let root = div().relative().size_full().overflow_hidden().bg(color(background));
        let scene = match &self.image {
            Some(image) => root.child(img(image.clone()).size_full()),
            None => root.children(self.blocks.iter().map(|b| {
                div()
                    .absolute()
                    .left(px(b.x / scale))
                    .top(px(b.y / scale))
                    .w(px(b.width / scale))
                    .h(px(b.height / scale))
                    .bg(color(b.background))
                    .text_color(color(b.foreground))
                    .text_size(px(b.font_px / scale))
                    .line_height(relative(1.2))
                    .child(b.source.clone())
            })),
        };
        div().size_full().p(px(self.margin as f32 / scale)).bg(rgb(0x3a404a)).child(scene)
    }
}

struct OverlayPreview {
    scene: String,
    /// 假畫面左上角的位置（實體螢幕像素）。
    at: (i32, i32),
    image: Option<Arc<Image>>,
    /// `--overlay-blocks`：範圍的寬、高與各塊文字。
    blocks: Option<(u32, u32, Vec<OverlayBlock>)>,
    backdrop: bool,
    /// `--follow`。
    follow: Option<String>,
    /// `--scale`：只影響工具列（覆蓋層照實體像素畫）。
    scale: Option<f32>,
}

/// `--overlay-blocks` 的檔案：第一行是範圍的 `寬 高`，之後一行一塊，用 Tab 分開：
/// `x y 寬 高 字高 粗體(0/1) 對齊(start/center) 底色 字色 原文行數 原文 譯文`（實體像素；顏色是 RRGGBB）。
fn read_blocks(text: &str) -> Option<(u32, u32, Vec<OverlayBlock>)> {
    let mut rows = text.lines();
    let (width, height) = rows.next()?.split_once(' ')?;
    let color = |hex: &str| u32::from_str_radix(hex, 16).ok().map(|c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    let blocks: Option<Vec<_>> = rows
        .map(|row| {
            let [x, y, w, h, font_px, bold, align, background, foreground, lines, source, translation] =
                row.split('\t').collect::<Vec<_>>().try_into().ok()?;
            Some(OverlayBlock {
                x: x.parse().ok()?,
                y: y.parse().ok()?,
                width: w.parse().ok()?,
                height: h.parse().ok()?,
                background: color(background)?,
                foreground: color(foreground)?,
                font_px: font_px.parse().ok()?,
                bold: bold == "1",
                align: if align == "center" { OverlayAlign::Center } else { OverlayAlign::Start },
                lines: lines.parse().ok()?,
                source: source.into(),
                translation: Some(translation.into()),
            })
        })
        .collect();
    let read = Some((width.parse().ok()?, height.parse().ok()?, blocks?));
    if read.is_none() {
        eprintln!("--overlay-blocks 的格式不對");
    }
    read
}

/// `--overlay`：覆蓋原文。視窗由正式程式的 [`WindowManager`] 開，走的是一樣的定位、置頂與滑鼠穿透。
fn run_overlay(cx: &mut App, state: Entity<AppState>, kind: String, preview: OverlayPreview) {
    let (width, height, blocks) = preview.blocks.unwrap_or_else(|| (1280, 720, fake_blocks(&preview.scene)));
    let rect = ScreenRect { x: preview.at.0, y: preview.at.1, width, height };
    if preview.backdrop {
        open_backdrop(cx, rect, Backdrop { margin: 120, image: preview.image, blocks: blocks.clone() });
    }
    let windows = windows::WindowManager::new(state.clone(), cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        // 等底圖先置頂，覆蓋層才會疊在它上面。
        sleep(cx, 300).await;
        loop {
            let total = blocks.len();
            // 譯好前 `done` 塊的樣子。
            let overlay = |done: usize| Overlay {
                rect,
                blocks: blocks
                    .iter()
                    .enumerate()
                    .map(|(i, b)| OverlayBlock { translation: b.translation.clone().filter(|_| i < done), ..b.clone() })
                    .collect(),
                showing_original: kind == "original",
            };
            let some = total.div_ceil(3).max(1);
            let key_error = OpenRouterError::MissingKey.to_string();
            let (phase, shown) = match kind.as_str() {
                "recognizing" => (Phase::Recognizing, None),
                "nothing" => (Phase::Failed(no_text_error()), None),
                "waiting" => (Phase::Waiting, Some(overlay(0))),
                "translating" => (Phase::Streaming, Some(overlay(some))),
                "missing" => (Phase::Done, Some(overlay(total - 1))),
                "failed" => (Phase::Failed(network_error()), Some(overlay(some))),
                "key" => (Phase::Failed(key_error), Some(overlay(0))),
                "cancelled" => (Phase::Cancelled, Some(overlay(some))),
                "demo" => (Phase::Recognizing, None),
                _ => (Phase::Done, Some(overlay(total))),
            };
            if cx.update(|cx| start_overlay_session(&state, rect, phase, shown, cx)).is_err() {
                return;
            }
            if let Some(scale) = preview.scale {
                // 等視窗擺好。
                sleep(cx, 800).await;
                cx.update(|cx| force_scale(cx, scale)).ok();
            }
            if let Some(path) = preview.follow.clone() {
                // 每一步是譯好幾塊；全部譯好就是完成。
                let (state, blocks) = (state.clone(), blocks.clone());
                cx.update(|cx| {
                    follow(cx, path, move |step, cx| {
                        let Ok(done) = step.parse::<usize>() else { return };
                        let blocks = blocks.iter().enumerate();
                        let blocks = blocks.map(|(i, b)| OverlayBlock { translation: b.translation.clone().filter(|_| i < done), ..b.clone() });
                        let overlay = Overlay { rect, blocks: blocks.collect(), showing_original: false };
                        state.update(cx, |s, cx| {
                            set_overlay(s, Some(overlay), cx);
                            if let Some(current) = s.current.as_mut() {
                                current.phase = Phase::Streaming;
                            }
                        });
                        if done >= total {
                            finish_overlay_session(&state, Phase::Done, cx);
                        }
                    })
                })
                .ok();
            }
            if kind != "demo" {
                // 視窗管理要一直留著。
                std::future::pending::<()>().await;
            }
            sleep(cx, 700).await;
            for done in 0..=total {
                let alive = state.update(cx, |s, cx| {
                    set_overlay(s, Some(overlay(done)), cx);
                    if let Some(current) = s.current.as_mut() {
                        current.phase = Phase::Streaming;
                    }
                });
                if alive.is_err() {
                    return;
                }
                sleep(cx, 160).await;
            }
            cx.update(|cx| finish_overlay_session(&state, Phase::Done, cx)).ok();
            for wait in [2500, 1200, 1500] {
                sleep(cx, wait).await;
                state.update(cx, |s, cx| s.toggle_overlay_original(cx)).ok();
            }
            windows.update(cx, |wm, cx| wm.dismiss_overlay(cx)).ok();
            sleep(cx, 900).await;
        }
    })
    .detach();
}

/// `--overlay live`：連續翻譯用覆蓋原文顯示。假裝第 0 個自訂快捷鍵正在監看，每一句是一筆連續翻譯送出的；
/// 視窗由正式程式的 [`WindowManager`] 開：平常沒有工具列，失敗的那一句才出現，下一句成功就收起來，停止時全部收掉。
/// 換句、補完與字幕消失時蓋什麼由 `AppState::shown_overlay` 決定（單元測試涵蓋），這裡只看畫出來的樣子。
/// 沒給 `--follow` 就一直重播：第一句、第二句、失敗的第三句、第四句、停止。
fn run_live_overlay(cx: &mut App, state: Entity<AppState>, preview: OverlayPreview) {
    let (width, height, blocks) = preview.blocks.unwrap_or_else(|| (1280, 720, fake_blocks(&preview.scene)));
    let rect = ScreenRect { x: preview.at.0, y: preview.at.1, width, height };
    if preview.backdrop {
        open_backdrop(cx, rect, Backdrop { margin: 120, image: preview.image, blocks: blocks.clone() });
    }
    let windows = windows::WindowManager::new(state.clone(), cx);
    let live = Rc::new(LiveScene { state, rect, blocks, line: Cell::new(0) });
    cx.spawn(async move |cx: &mut AsyncApp| {
        // 等底圖先置頂，覆蓋層才會疊在它上面。
        sleep(cx, 300).await;
        if let Some(path) = preview.follow.clone() {
            let live = live.clone();
            cx.update(|cx| follow(cx, path, move |step, cx| live.step(step, cx))).ok();
            let _windows = windows;
            std::future::pending::<()>().await;
        }
        let steps: [(&str, u64); 9] = [
            ("line 1 waiting", 600),
            ("line 1 done", 2200),
            ("line 2 waiting", 700),
            ("line 2 done", 2200),
            ("line 3 waiting", 600),
            ("line 3 failed", 2400),
            ("line 4 waiting", 600),
            ("line 4 done", 2200),
            ("stop", 1200),
        ];
        loop {
            for (step, wait) in steps {
                if cx.update(|cx| live.step(step, cx)).is_err() {
                    return;
                }
                sleep(cx, wait).await;
            }
            live.line.set(0);
        }
    })
    .detach();
}

/// `--overlay live` 的假監看。
struct LiveScene {
    state: Entity<AppState>,
    rect: ScreenRect,
    blocks: Vec<OverlayBlock>,
    /// 畫面上是第幾句（0＝還沒開始或已經停止）。
    line: Cell<u64>,
}

impl LiveScene {
    /// 一步，用空白分開：
    /// - `line 第幾句 waiting|done|failed`：換句時開新的一筆（像正式流程一樣通知視窗管理），不然只換狀態。
    ///   `waiting` 一塊都還沒譯好（什麼都不蓋），`done` 全部譯好，`failed` 這一句失敗（工具列出現）。
    /// - `stop`：停止連續翻譯。
    fn step(&self, step: &str, cx: &mut App) {
        let state = &self.state;
        match step.split_whitespace().collect::<Vec<_>>()[..] {
            ["line", line, phase] => {
                let line = line.parse::<u64>().unwrap_or(1);
                if self.line.get() == 0 {
                    let status = watch_status(state, DisplayMode::Overlay, None, cx);
                    state.update(cx, |s, cx| s.preview_set_watch(Some(status), cx));
                }
                if self.line.replace(line) != line {
                    new_session(state, &preset("translate"), Phase::Waiting, "", false, cx);
                    let rect = self.rect;
                    state.update(cx, |s, cx| {
                        if let Some(current) = s.current.as_mut() {
                            current.continuous = true;
                            current.display_mode = DisplayMode::Overlay;
                            current.monitor = st_platform::monitor_from_rect(rect);
                            let id = current.id;
                            cx.emit(AppEvent::SessionStarted { id, display_mode: DisplayMode::Overlay });
                        }
                    });
                    set_watch(state, DisplayMode::Overlay, line, false, cx);
                }
                let done = phase == "done";
                let blocks = self.blocks.iter().map(|b| OverlayBlock {
                    translation: b.translation.clone().filter(|_| done),
                    ..b.clone()
                });
                let overlay = Overlay { rect: self.rect, blocks: blocks.collect(), showing_original: false };
                state.update(cx, |s, cx| set_overlay(s, Some(overlay), cx));
                match phase {
                    "done" => finish_overlay_session(state, Phase::Done, cx),
                    "failed" => finish_overlay_session(state, Phase::Failed(network_error()), cx),
                    _ => set_phase(state, Phase::Waiting, cx),
                }
            }
            ["stop"] => {
                self.line.set(0);
                state.update(cx, |s, cx| s.preview_set_watch(None, cx));
            }
            _ => eprintln!("--follow：看不懂這一步：{step}"),
        }
    }
}

/// 放一筆假的覆蓋原文，並像正式流程一樣通知視窗管理。
fn start_overlay_session(
    state: &Entity<AppState>,
    rect: ScreenRect,
    phase: Phase,
    overlay: Option<Overlay>,
    cx: &mut App,
) {
    new_session(state, &preset("translate"), Phase::Waiting, "", true, cx);
    state.update(cx, |s, cx| {
        if let Some(current) = s.current.as_mut() {
            current.display_mode = DisplayMode::Overlay;
            current.monitor = st_platform::monitor_from_rect(rect);
            if phase.is_busy() {
                current.phase = phase.clone();
            }
            let id = current.id;
            cx.emit(AppEvent::SessionStarted { id, display_mode: DisplayMode::Overlay });
        }
        set_overlay(s, overlay, cx);
    });
    if !phase.is_busy() {
        finish_overlay_session(state, phase, cx);
    }
}

/// 換掉覆蓋內容。和正式流程一樣把目前的譯文同步到 `text`（複製與回應視窗用）。
fn set_overlay(s: &mut AppState, overlay: Option<Overlay>, cx: &mut Context<AppState>) {
    let text = overlay.as_ref().map(|o| o.text()).unwrap_or_default();
    s.preview_set_overlay(overlay, cx);
    if let Some(current) = s.current.as_mut() {
        current.text = text;
    }
}

fn finish_overlay_session(state: &Entity<AppState>, phase: Phase, cx: &mut App) {
    set_phase(state, phase, cx);
    state.update(cx, |s, cx| {
        if let Some(id) = s.current.as_ref().map(|s| s.id) {
            cx.emit(AppEvent::SessionFinished { id });
        }
    });
}

fn no_text_error() -> String {
    tr!(
        zh_tw: "畫面中沒有辨識到文字",
        zh_cn: "画面中没有识别到文字",
        ja: "画面に文字が見つかりませんでした",
        en: "No text was found on the screen",
    )
    .into()
}

fn open_backdrop(cx: &mut App, scene: ScreenRect, view: Backdrop) {
    let margin = view.margin;
    let rect = ScreenRect {
        x: scene.x - margin,
        y: scene.y - margin,
        width: scene.width + 2 * margin as u32,
        height: scene.height + 2 * margin as u32,
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds_at(cx, 0., 0., 64., 64.))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    };
    let mut hwnd = 0;
    let opened = cx.open_window(options, |window, cx| {
        hwnd = windows::hwnd_of(window).unwrap_or(0);
        cx.new(|_| view)
    });
    if let Err(e) = opened {
        return eprintln!("無法開啟底圖：{e}");
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        st_platform::set_no_activate(hwnd, true);
        st_platform::set_borderless_popup(hwnd);
        for _ in 0..3 {
            // 內容區比外框小一圈：補上差距，讓內容區剛好是 `rect`。
            if let (Some(outer), Some(client)) = (st_platform::window_rect(hwnd), st_platform::client_rect(hwnd)) {
                let wanted = ScreenRect {
                    x: rect.x - (client.x - outer.x),
                    y: rect.y - (client.y - outer.y),
                    width: rect.width + (outer.width - client.width),
                    height: rect.height + (outer.height - client.height),
                };
                st_platform::set_window_rect(hwnd, wanted);
            }
            sleep(cx, 40).await;
        }
        // 設兩次：程式的第一個視窗第一次設置頂沒有作用（見 windows.rs 的 raise_topmost）。
        st_platform::set_topmost(hwnd, true);
        st_platform::set_topmost(hwnd, false);
        st_platform::set_topmost(hwnd, true);
        st_platform::show_no_activate(hwnd);
    })
    .detach();
}

fn bounds_at(cx: &App, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    let origin = cx
        .primary_display()
        .map(|d| d.bounds().origin)
        .unwrap_or_default();
    Bounds::new(origin + point(px(x), px(y)), size(px(w), px(h)))
}

fn open_settings(
    cx: &mut App,
    state: Entity<AppState>,
    page: Option<String>,
    (width, height): (f32, f32),
    focus: bool,
) -> (AnyWindowHandle, Entity<SettingsView>) {
    let options = WindowOptions {
        focus,
        window_bounds: Some(WindowBounds::Windowed(bounds_at(cx, 40., 40., width, height))),
        titlebar: Some(TitlebarOptions {
            title: Some(
                tr!(
                    zh_tw: "Piculet 預覽：設定",
                    zh_cn: "Piculet 预览：设置",
                    ja: "Piculet プレビュー：設定",
                    en: "Piculet preview: Settings",
                )
                .into(),
            ),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_min_size: Some(size(px(720.), px(520.))),
        ..Default::default()
    };
    let mut out = None;
    let handle = cx
        .open_window(options, |window, cx| {
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            let view = cx.new(|cx| SettingsView::new(state, window, cx));
            if let Some(page) = page {
                view.update(cx, |v, cx| v.preview_page(&page, cx));
            }
            out = Some(view.clone());
            cx.subscribe(&view, |_, ev: &ViewEvent, cx| match ev {
                ViewEvent::CloseRequested => cx.quit(),
                ViewEvent::TextInputFocused(on) => eprintln!("設定 TextInputFocused({on})"),
            })
            .detach();
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("無法開啟設定視窗");
    (handle.into(), out.expect("設定視窗"))
}

fn open_response(
    cx: &mut App,
    state: Entity<AppState>,
    (width, height): (f32, f32),
    focus: bool,
) -> Entity<ResponseView> {
    let options = WindowOptions {
        focus,
        window_bounds: Some(WindowBounds::Windowed(bounds_at(cx, 940., 40., width, height))),
        titlebar: Some(TitlebarOptions {
            title: Some(
                tr!(
                    zh_tw: "Piculet 預覽：回應",
                    zh_cn: "Piculet 预览：回复",
                    ja: "Piculet プレビュー：応答",
                    en: "Piculet preview: Response",
                )
                .into(),
            ),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_min_size: Some(size(px(380.), px(280.))),
        // 和正式程式一樣：視窗透明，底色（含不透明度）由 ResponseView 畫。
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let mut out = None;
    cx.open_window(options, |window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        let view = cx.new(|cx| ResponseView::new(state, window, cx));
        out = Some(view.clone());
        cx.subscribe(&view, |_, ev: &ViewEvent, cx| match ev {
            ViewEvent::CloseRequested => cx.quit(),
            ViewEvent::TextInputFocused(on) => eprintln!("回應 TextInputFocused({on})"),
        })
        .detach();
        // 不用 Root 包：Root 一定畫不透明的 theme.background（和 src/windows.rs 一致）。
        view
    })
    .expect("無法開啟回應視窗");
    out.expect("回應視窗")
}

/// 讓所有視窗以 `scale` 倍繪製（`--scale`）：和視窗移到另一個縮放的螢幕時一樣，送 `WM_DPICHANGED`。
#[cfg(windows)]
fn force_scale(cx: &mut App, scale: f32) {
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    const WM_DPICHANGED: u32 = 0x02E0;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
        fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
        fn GetDpiForWindow(hwnd: isize) -> u32;
        fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: *const Rect) -> isize;
    }
    let windows: Vec<isize> =
        cx.windows().into_iter().filter_map(|w| w.update(cx, |_, window, _| native_hwnd(window)).ok()?).collect();
    // 從別的執行緒送：處理訊息時 GPUI 要能借用 App。
    std::thread::spawn(move || {
        for hwnd in windows {
            let (mut outer, mut client) = (Rect::default(), Rect::default());
            // SAFETY：前三個呼叫只寫入區域變數；WM_DPICHANGED 的 lparam 是同一個程序裡的 RECT，SendMessageW 處理完才返回。
            unsafe {
                if GetWindowRect(hwnd, &mut outer) == 0 || GetClientRect(hwnd, &mut client) == 0 {
                    continue;
                }
                let k = scale * 96.0 / GetDpiForWindow(hwnd).max(1) as f32;
                let grow = |v: i32| (v as f32 * k).round() as i32 - v;
                outer.right += grow(client.right);
                outer.bottom += grow(client.bottom);
                let dpi = (scale * 96.0).round() as usize;
                SendMessageW(hwnd, WM_DPICHANGED, dpi | (dpi << 16), &outer);
            }
        }
    });
}

#[cfg(not(windows))]
fn force_scale(_cx: &mut App, _scale: f32) {}

/// 內容區原點相對視窗外框左上角的位移（實體像素）。
#[cfg(windows)]
fn client_offset(hwnd: isize) -> (i32, i32) {
    #[repr(C)]
    struct Pt {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ClientToScreen(hwnd: isize, point: *mut Pt) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
    }
    let mut origin = Pt { x: 0, y: 0 };
    let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY：兩個呼叫都只寫入傳進去的區域變數。
    let ok = unsafe { ClientToScreen(hwnd, &mut origin) != 0 && GetWindowRect(hwnd, &mut rect) != 0 };
    if ok { (origin.x - rect.left, origin.y - rect.top) } else { (0, 0) }
}

#[cfg(not(windows))]
fn client_offset(_hwnd: isize) -> (i32, i32) {
    (0, 0)
}

fn native_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// 自己取名、給好幾個應用程式共用的記憶專案（`--bindings`）。
const SHARED_PROJECT: &str = "潮待ち岬シリーズ";

fn shared_memory() -> Profile {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut profile = Profile::new(SHARED_PROJECT);
    profile.updated_at = now - 60 * 30;
    profile.terms = vec![Term {
        source: "潮待ち岬".into(),
        target: tr!(zh_tw: "待潮岬", zh_cn: "待潮岬", ja: "潮待ち岬", en: "Tidewait Cape").into(),
        locked: true,
        last_seen: now,
        ..Term::default()
    }];
    profile
}

/// 「快捷設定」小視窗（`--quick`）：和正式程式一樣是不搶焦點的置頂小視窗，高度跟著內容。
fn open_quick(cx: &mut App, state: Entity<AppState>, page: &str, to_end: bool) {
    let page = page.to_string();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds_at(cx, 120., 80., QUICK_W, 320.))),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let handle = window.window_handle();
        // 和正式程式一樣等這次更新結束才做原生操作（見 src/windows.rs 的 `native`）。
        if let Some(hwnd) = native_hwnd(window) {
            cx.foreground_executor().spawn(async move { st_platform::set_borderless_popup(hwnd) }).detach();
        }
        window.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        let view = cx.new(|cx| QuickSettingsView::new(state, window, cx));
        view.update(cx, |v, cx| v.preview_page(&page, cx));
        if to_end {
            let view = view.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 800).await;
                view.update(cx, |v, cx| v.preview_scroll_to_end(cx)).ok();
            })
            .detach();
        }
        cx.subscribe(&view, move |_, ev: &QuickEvent, cx| match ev {
            QuickEvent::DesiredHeight(h) => {
                let h = *h;
                eprintln!("快捷設定 DesiredHeight {h:.0}");
                handle.update(cx, |_, window, _| window.resize(size(px(QUICK_W), px(h)))).ok();
            }
            QuickEvent::Close => eprintln!("快捷設定 Close"),
            QuickEvent::DragStarted => eprintln!("快捷設定 DragStarted"),
        })
        .detach();
        view
    })
    .ok();
}

fn open_subtitle(
    cx: &mut App,
    state: Entity<AppState>,
    top: bool,
    use_region: bool,
    settings: (AnyWindowHandle, Entity<SettingsView>),
) {
    let y = if top { 40. } else { 640. };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds_at(cx, 900., y, 1088., 260.))),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let handle = window.window_handle();
        let hwnd = native_hwnd(window);
        let view = cx.new(|cx| SubtitleView::new(state, window, cx));
        cx.subscribe(&view, move |_, ev: &SubtitleEvent, cx| match ev {
            SubtitleEvent::DesiredSize(s) => {
                let s = *s;
                eprintln!("字幕 DesiredSize {:.0}×{:.0}", f32::from(s.width), f32::from(s.height));
                handle.update(cx, |_, window, _| window.resize(s)).ok();
            }
            SubtitleEvent::CloseRequested => eprintln!("字幕 CloseRequested"),
            SubtitleEvent::DragStarted => eprintln!("字幕 DragStarted"),
            SubtitleEvent::OpenInWindow => eprintln!("字幕 OpenInWindow"),
            SubtitleEvent::ResizeStarted(edge, min) => eprintln!(
                "字幕 ResizeStarted {edge:?} 最小 {:.0}×{:.0}",
                f32::from(min.width),
                f32::from(min.height)
            ),
            SubtitleEvent::OpenSettings => {
                eprintln!("字幕 OpenSettings");
                let (handle, view) = settings.clone();
                view.update(cx, |v, cx| v.show_subtitle_section(cx));
                handle.update(cx, |_, window, _| window.activate_window()).ok();
            }
            SubtitleEvent::HitRegion(rects, scale) => {
                // 和 src/windows.rs 的 region_rects 一樣：乘上縮放、往外取整。
                let phys: Vec<st_platform::ScreenRect> = rects
                    .iter()
                    .map(|b| {
                        let x0 = (f32::from(b.left()) * scale).floor() as i32;
                        let y0 = (f32::from(b.top()) * scale).floor() as i32;
                        let x1 = (f32::from(b.right()) * scale).ceil() as i32;
                        let y1 = (f32::from(b.bottom()) * scale).ceil() as i32;
                        st_platform::ScreenRect {
                            x: x0,
                            y: y0,
                            width: (x1 - x0).max(0) as u32,
                            height: (y1 - y0).max(0) as u32,
                        }
                    })
                    .collect();
                let log: Vec<String> = phys
                    .iter()
                    .map(|r| format!("({},{} {}x{})", r.x, r.y, r.width, r.height))
                    .collect();
                eprintln!("字幕 HitRegion ×{scale} {}", log.join(" "));
                if use_region && let Some(hwnd) = hwnd {
                    let (dx, dy) = client_offset(hwnd);
                    let framed: Vec<st_platform::ScreenRect> = phys
                        .iter()
                        .map(|r| st_platform::ScreenRect { x: r.x + dx, y: r.y + dy, ..*r })
                        .collect();
                    st_platform::set_window_region(hwnd, &framed);
                }
            }
        })
        .detach();
        view
    })
    .expect("無法開啟字幕視窗");
}

fn set_phase(state: &Entity<AppState>, phase: Phase, cx: &mut App) {
    state.update(cx, |s, cx| {
        if let Some(cur) = s.current.as_mut() {
            if !phase.is_busy() {
                cur.finished_at = Some(Instant::now());
            }
            cur.phase = phase;
            cx.notify();
        }
    });
}

fn new_session(state: &Entity<AppState>, preset: &str, phase: Phase, text: &str, shot: bool, cx: &mut App) {
    state.update(cx, |s, cx| {
        s.preview_session(preset, phase, text, shot.then(screenshot), cx);
        if let Some(cur) = s.current.as_mut() {
            cur.display_mode = DisplayMode::Subtitle;
            if let Some(size) = SCREENSHOT.get().and_then(|image| png_size(&image.bytes)) {
                cur.screenshot_size = Some(size);
            }
        }
    });
}

fn finish_with_usage(state: &Entity<AppState>, cx: &mut App) {
    state.update(cx, |s, _| {
        // 翻譯服務沒有 token 與費用。
        if let Some(cur) = s.current.as_mut().filter(|s| Translator::from_model(&s.model).is_none()) {
            cur.usage = Some(Usage {
                prompt_tokens: 1288,
                completion_tokens: 214,
                cost: Some(0.0019),
            });
        }
    });
    set_phase(state, Phase::Done, cx);
}

/// 很簡單的偽亂數（模擬網路一段一段到）。
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n.max(1)
    }
}

fn split_at_char(s: &str, n: usize) -> (&str, &str) {
    let i = s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len());
    s.split_at(i)
}

async fn sleep(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// 模擬串流：一次 1–6 個字，偶爾停一下再一口氣來一大段。
async fn stream_text(state: &Entity<AppState>, text: &str, rng: &mut Lcg, cx: &mut AsyncApp, stop_after: Option<usize>) {
    let mut rest = text;
    let mut sent = 0;
    while !rest.is_empty() {
        if stop_after.is_some_and(|n| sent >= n) {
            break;
        }
        let burst = rng.next(10) == 0;
        let n = if burst { 18 + rng.next(24) as usize } else { 1 + rng.next(6) as usize };
        let (chunk, tail) = split_at_char(rest, n);
        rest = tail;
        sent += n;
        let chunk = chunk.to_string();
        if state.update(cx, |s, cx| s.preview_append(&chunk, cx)).is_err() {
            return;
        }
        sleep(cx, if burst { 420 } else { 40 + rng.next(110) }).await;
    }
}

/// 連續翻譯的假台詞：（畫面上的原文, 譯文）。長短不一，看面板的大小怎麼跟著變。
fn lines() -> [(&'static str, &'static str); 6] {
    [
        ("ここから先は、誰も戻ってこなかった。", tr!(
            zh_tw: "從這裡再往前，沒有人回來過。",
            zh_cn: "从这里再往前，没有人回来过。",
            ja: "ここから先は、誰も戻ってこなかった。",
            en: "No one has ever come back from beyond this point.",
        )),
        ("それでも行くのか？", tr!(
            zh_tw: "即使如此你還是要去嗎？",
            zh_cn: "即使如此你还是要去吗？",
            ja: "それでも行くのか？",
            en: "Will you go anyway?",
        )),
        ("……ああ。", tr!(zh_tw: "……嗯。", zh_cn: "……嗯。", ja: "……ああ。", en: "...Yes.")),
        (
            "約束したんだ。灯台の明かりが消える前に、必ず迎えに行くと。\n三年前のあの夜、嵐の中で、たしかにそう言った。",
            tr!(
                zh_tw: "我答應過的。在燈塔的光熄滅之前，一定會去接那個人。三年前的那個夜晚，在暴風雨中，我確實這麼說了。",
                zh_cn: "我答应过的。在灯塔的光熄灭之前，一定会去接那个人。三年前的那个夜晚，在暴风雨中，我确实这么说了。",
                ja: "約束したんだ。灯台の明かりが消える前に、必ず迎えに行くと。三年前のあの夜、嵐の中で、たしかにそう言った。",
                en: "I made a promise. I said I would be there before the lighthouse went dark. Three years ago, that night in the storm, those were my words.",
            ),
        ),
        ("ならば、この地図を持っていけ。", tr!(
            zh_tw: "那麼，把這張地圖帶走吧。",
            zh_cn: "那么，把这张地图带走吧。",
            ja: "ならば、この地図を持っていけ。",
            en: "Then take this map with you.",
        )),
        ("北の岬を越えたら、灯りを頼りに進め。", tr!(
            zh_tw: "越過北方的海岬之後，就跟著燈光前進。",
            zh_cn: "越过北方的海岬之后，就跟着灯光前进。",
            ja: "北の岬を越えたら、灯りを頼りに進め。",
            en: "Once you pass the northern cape, follow the lights.",
        )),
    ]
}

/// 假的翻譯記憶：一般的、填滿上限的、文字很長的、空的。
fn fake_memory() -> Vec<Profile> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let term = |source: &str, target: &str, note: &str, locked: bool| Term {
        source: source.into(),
        target: target.into(),
        note: note.into(),
        locked,
        hits: 3,
        last_seen: now,
    };
    let character = |name: &str, target: &str, tone: &str, locked: bool| Character {
        name: name.into(),
        target: target.into(),
        tone: tone.into(),
        locked,
        last_seen: now,
    };

    let mut lighthouse = Profile::new("Lighthouse.exe");
    lighthouse.title = "灯台の約束".into();
    lighthouse.lines_seen = 214;
    lighthouse.updated_at = now - 60 * 8;
    lighthouse.terms = vec![
        term("灯台", tr!(zh_tw: "燈塔", zh_cn: "灯塔", ja: "灯台", en: "lighthouse"), "", false),
        term(
            "北の岬",
            tr!(zh_tw: "北方海岬", zh_cn: "北方海岬", ja: "北の岬", en: "Northern Cape"),
            tr!(zh_tw: "地名", zh_cn: "地名", ja: "地名", en: "Place name"),
            true,
        ),
        term(
            "潮読み",
            tr!(zh_tw: "讀潮者", zh_cn: "读潮者", ja: "潮読み", en: "Tide Reader"),
            tr!(zh_tw: "職業", zh_cn: "职业", ja: "職業", en: "Occupation"),
            false,
        ),
        term(
            "約束の夜",
            tr!(zh_tw: "約定之夜", zh_cn: "约定之夜", ja: "約束の夜", en: "Night of the Promise"),
            tr!(zh_tw: "三年前的暴風雨", zh_cn: "三年前的暴风雨", ja: "三年前の嵐の夜", en: "The storm three years ago"),
            true,
        ),
        term("羅針盤", tr!(zh_tw: "羅盤", zh_cn: "罗盘", ja: "羅針盤", en: "compass"), "", false),
        term("霧笛", tr!(zh_tw: "霧笛", zh_cn: "雾笛", ja: "霧笛", en: "foghorn"), "", false),
    ];
    lighthouse.characters = vec![
        character(
            "ミオ",
            tr!(zh_tw: "澪", zh_cn: "澪", ja: "ミオ", en: "Mio"),
            tr!(zh_tw: "活潑，常用短句", zh_cn: "活泼，常用短句", ja: "快活で短い言い回し", en: "Cheerful, short sentences"),
            false,
        ),
        character(
            "灯台守",
            tr!(zh_tw: "守燈人", zh_cn: "守灯人", ja: "灯台守", en: "Lighthouse Keeper"),
            tr!(zh_tw: "年長，語氣沉穩", zh_cn: "年长，语气沉稳", ja: "年配で落ち着いた口調", en: "Elderly, calm"),
            true,
        ),
    ];
    lighthouse.summary = tr!(
        zh_tw: "主角受人之託，要在燈塔的光熄滅之前前往北方海岬，尋找三年前在暴風雨中失散的友人。守燈人交給主角一張舊地圖。",
        zh_cn: "主角受人之托，要在灯塔的光熄灭之前前往北方海岬，寻找三年前在暴风雨中失散的友人。守灯人交给主角一张旧地图。",
        ja: "主人公は、灯台の明かりが消える前に北の岬へ向かい、三年前の嵐で離ればなれになった友人を探している。灯台守から古い地図を受け取った。",
        en: "The protagonist is heading for the Northern Cape before the lighthouse goes dark, looking for a friend lost in a storm three years ago. The lighthouse keeper has handed over an old map.",
    )
    .into();

    let mut full = Profile::new("TideChronicle.exe");
    full.title = "潮汐年代記 Chronicle of Tides".into();
    full.lines_seen = 5180;
    full.updated_at = now - 60 * 60 * 5;
    let (places, things) = (["北", "南", "東", "西", "古", "新", "上", "下", "内", "外"], ["港", "灯台", "岬", "砦", "橋", "塔"]);
    full.terms = (0..st_memory::MAX_TERMS)
        .map(|i| {
            let name = format!("{}{}{}", places[i % 10], things[i / 10 % 6], i / 60 + 1);
            let target = tr!(zh_tw: format!("{name}號"), zh_cn: format!("{name}号"), ja: name.clone(), en: format!("Site {}", i + 1));
            term(&name, &target, "", i % 7 == 0)
        })
        .collect();
    full.characters = (0..st_memory::MAX_CHARACTERS)
        .map(|i| character(&format!("船員{}", i + 1), &tr!(zh_tw: format!("船員 {}", i + 1), zh_cn: format!("船员 {}", i + 1), ja: format!("船員{}", i + 1), en: format!("Sailor {}", i + 1)), "", true))
        .collect();

    let mut long = Profile::new("TheVeryLongExecutableNameOfAnotherVisualNovel-Win64-Shipping.exe");
    long.title = "A very long window title that keeps going - Chapter 12: The Night the Lighthouse Went Dark - Deluxe Edition".into();
    long.lines_seen = 1;
    long.updated_at = now - 60 * 60 * 24 * 12;
    long.terms = vec![
        term(
            "The Grand Order of the Lighthouse Keepers of the Northern and Southern Capes",
            tr!(
                zh_tw: "南北兩海岬燈塔守護者大騎士團暨沿岸航路安全維護聯合會總部",
                zh_cn: "南北两海岬灯塔守护者大骑士团暨沿岸航路安全维护联合会总部",
                ja: "南北両岬灯台守護者大騎士団ならびに沿岸航路安全維持連合会本部",
                en: "The Grand Order of the Lighthouse Keepers of the Northern and Southern Capes",
            ),
            tr!(
                zh_tw: "故事中最古老的組織，成員輪流看守兩座燈塔；正式場合使用全名，對話中多簡稱為騎士團。",
                zh_cn: "故事中最古老的组织，成员轮流看守两座灯塔；正式场合使用全名，对话中多简称为骑士团。",
                ja: "物語で最も古い組織。団員が交代で二つの灯台を守る。公式の場では正式名称、会話では騎士団と略す。",
                en: "The oldest organization in the story. Full name on formal occasions, \"the Order\" in conversation.",
            ),
            false,
        ),
        term("Cape", tr!(zh_tw: "海岬", zh_cn: "海岬", ja: "岬", en: "Cape"), "", true),
    ];
    long.summary = "字".repeat(st_memory::MAX_SUMMARY_CHARS);

    let mut empty = Profile::new("notes.exe");
    empty.updated_at = now;
    vec![empty, lighthouse, full, long]
}

/// `--showcase`：拍圖用的翻譯記憶，自編的作品《潮待ち岬の灯台守》。日文介面的原文是英文，其他語言的原文是日文。
fn showcase_memory() -> Profile {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let ja = st_i18n::current() == Lang::Ja;
    // （日文、英文、繁中、簡中）；兩種原文都寫好，其中一邊就是譯文。
    let pick = |(japanese, english, zh_tw, zh_cn): (&str, &str, &str, &str)| -> (String, String) {
        let target = tr!(zh_tw: zh_tw, zh_cn: zh_cn, ja: japanese, en: english);
        (if ja { english } else { japanese }.into(), target.into())
    };
    let place = tr!(zh_tw: "地名", zh_cn: "地名", ja: "地名", en: "Place name");
    let occupation = tr!(zh_tw: "職業", zh_cn: "职业", ja: "職業", en: "Occupation");
    let term = |names: (&str, &str, &str, &str), note: &str, locked: bool| {
        let (source, target) = pick(names);
        Term { source, target, note: note.into(), locked, hits: 3, last_seen: now }
    };
    let character = |names: (&str, &str, &str, &str), tone: &str, locked: bool| {
        let (name, target) = pick(names);
        Character { name, target, tone: tone.into(), locked, last_seen: now }
    };
    let mut profile = Profile::new("Tidewait.exe");
    profile.title = if ja { "The Keeper of Tidewait Cape" } else { "潮待ち岬の灯台守" }.into();
    profile.lines_seen = 386;
    profile.updated_at = now - 60 * 3;
    profile.terms = vec![
        term(("霧笛", "Foghorn", "霧笛", "雾笛"), "", false),
        term(("海図師", "Chartmaker", "海圖師", "海图师"), occupation, false),
        term(("第十二便", "Sailing No. 12", "第十二班船", "第十二班船"), "", false),
        term(
            ("嵐の夜", "Night of the Storm", "暴風雨之夜", "暴风雨之夜"),
            tr!(zh_tw: "三年前的事件", zh_cn: "三年前的事件", ja: "三年前の出来事", en: "Three years ago"),
            true,
        ),
        term(("月の浅瀬", "Moon Shallows", "月之淺灘", "月之浅滩"), place, false),
        term(("渡し守", "Ferryman", "擺渡人", "摆渡人"), occupation, false),
        term(
            ("夜光貝のランプ", "Nightshell Lamp", "夜光貝燈", "夜光贝灯"),
            tr!(zh_tw: "重要道具", zh_cn: "重要道具", ja: "重要アイテム", en: "Key item"),
            true,
        ),
        term(
            ("帰り火", "Homing Light", "歸航之火", "归航之火"),
            tr!(zh_tw: "燈塔的燈光", zh_cn: "灯塔的灯光", ja: "灯台の明かり", en: "The lighthouse beam"),
            false,
        ),
        term(("灯台守", "Lighthouse Keeper", "守燈人", "守灯人"), occupation, true),
        term(("潮待ち岬", "Tidewait Cape", "待潮岬", "待潮岬"), place, true),
    ];
    profile.characters = vec![
        character(
            ("ミオ", "Mio", "澪", "澪"),
            tr!(zh_tw: "活潑，常用短句", zh_cn: "活泼，常用短句", ja: "快活で短い言い回し", en: "Cheerful, short sentences"),
            false,
        ),
        character(
            ("灯台守", "Lighthouse Keeper", "守燈人", "守灯人"),
            tr!(zh_tw: "年長，語氣沉穩", zh_cn: "年长，语气沉稳", ja: "年配で落ち着いた口調", en: "Elderly, calm"),
            true,
        ),
    ];
    profile.summary = tr!(
        zh_tw: "主角為了尋找三年前在暴風雨中失散的友人，來到待潮岬的燈塔。",
        zh_cn: "主角为了寻找三年前在暴风雨中失散的友人，来到待潮岬的灯塔。",
        ja: "主人公は、三年前の嵐で離ればなれになった友人を捜して、潮待ち岬の灯台を訪れた。",
        en: "The protagonist has come to the lighthouse on Tidewait Cape to look for a friend lost in a storm three years ago.",
    )
    .into();
    profile
}

fn paused_reason() -> String {
    st_watch::PauseReason::DesktopLocked.to_string()
}

fn set_watch(state: &Entity<AppState>, display_mode: DisplayMode, lines: u64, paused: bool, cx: &mut App) {
    let (app, project) = state.read(cx).watching().map(|w| (w.app.clone(), w.project.clone())).unwrap_or_default();
    let find_subtitles = finds_subtitles(state, cx);
    let status = WatchStatus {
        shortcut_id: "shortcut-0".into(),
        display_mode,
        monitor: None,
        app,
        project,
        paused: paused.then(paused_reason),
        lines,
        find_subtitles,
    };
    state.update(cx, |s, cx| s.preview_set_watch(Some(status), cx));
}

/// 開始監看時的狀態：`app` 是開始時在前景的應用程式，記憶專案照設定的規則決定（和正式程式一樣）。
fn watch_status(state: &Entity<AppState>, display_mode: DisplayMode, app: Option<String>, cx: &App) -> WatchStatus {
    let app = app.unwrap_or_default();
    let project = state.read(cx).settings.memory_project(&app).map(str::to_string);
    let find_subtitles = finds_subtitles(state, cx);
    WatchStatus {
        shortcut_id: "shortcut-0".into(),
        display_mode,
        monitor: None,
        app,
        project,
        paused: None,
        lines: 0,
        find_subtitles,
    }
}

/// 第 0 個自訂快捷鍵（假裝正在監看的那一個）的「字幕位置」：開始監看時讀一次，和正式程式一樣。
fn finds_subtitles(state: &Entity<AppState>, cx: &App) -> bool {
    state.read(cx).settings.shortcuts.first().is_some_and(|c| c.find_subtitles)
}

/// 連續翻譯的一句：沒有截圖，只有辨識文字。
fn new_line(state: &Entity<AppState>, source: &str, mode: DisplayMode, phase: Phase, text: &str, cx: &mut App) {
    new_session(state, &preset("translate"), phase, text, false, cx);
    state.update(cx, |s, cx| {
        if let Some(cur) = s.current.as_mut() {
            cur.display_mode = mode;
            cur.screenshot_size = None;
        }
        let info = OcrInfo {
            text: source.into(),
            engine: OcrEngine::Windows,
            language: None,
            line_count: source.lines().count(),
            elapsed: Duration::ZERO,
            candidates: Vec::new(),
            chosen: 0,
            choice: None,
        };
        s.preview_set_ocr(Some(info), cx);
    });
}

/// 假裝自動更新：正在用的翻譯記憶多一筆術語（看打開中的明細會不會跟著變、編輯到一半會不會被打斷）。
fn remember_term(state: &Entity<AppState>, count: u64, cx: &mut App) {
    state.update(cx, |s, cx| {
        let Some(mut profile) = s.watching().and_then(|w| w.project.clone()).and_then(|p| s.memory_profile(&p)) else { return };
        let source = format!("霧笛{count}");
        profile.terms.push(Term { target: source.clone(), source, ..Term::default() });
        profile.lines_seen += 1;
        s.save_memory_profile(profile, cx).ok();
    });
}

/// 假裝連續翻譯正在進行（`--watch`）。
fn run_watch(cx: &mut App, state: Entity<AppState>, kind: &str, mode: DisplayMode, app: Option<String>) {
    // 用到哪個應用程式的翻譯記憶：整輪都一樣，之後的 `set_watch` 沿用。
    let status = watch_status(&state, mode, app, cx);
    state.update(cx, |s, cx| s.preview_set_watch(Some(status), cx));
    let [first, second, ..] = lines();
    let line = |state: &Entity<AppState>, (source, text): (&str, &str), phase: Phase, cx: &mut App| {
        let text = if phase == Phase::Done { text } else { "" };
        new_line(state, source, mode, phase, text, cx);
    };
    match kind {
        // 先放一筆舊的：不可以被當成這一輪的句子顯示出來。
        "waiting" => {
            new_session(&state, &preset("translate"), Phase::Done, sample(), true, cx);
            set_watch(&state, mode, 0, false, cx);
        }
        "first" => {
            set_watch(&state, mode, 1, false, cx);
            line(&state, first, Phase::Waiting, cx);
        }
        "active" => {
            set_watch(&state, mode, 1, false, cx);
            line(&state, first, Phase::Done, cx);
        }
        "next" | "failed" => {
            set_watch(&state, mode, 1, false, cx);
            line(&state, first, Phase::Done, cx);
            let failed = kind == "failed";
            cx.spawn(async move |cx: &mut AsyncApp| {
                sleep(cx, 800).await;
                cx.update(|cx| {
                    set_watch(&state, mode, 2, false, cx);
                    let phase = if failed { Phase::Failed(network_error()) } else { Phase::Waiting };
                    new_line(&state, second.0, mode, phase, "", cx);
                })
                .ok();
            })
            .detach();
        }
        "paused" => {
            set_watch(&state, mode, 1, true, cx);
            line(&state, first, Phase::Done, cx);
        }
        _ => {
            set_watch(&state, mode, 0, false, cx);
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut rng = Lcg(11);
                sleep(cx, 2000).await;
                let mut count = 0u64;
                loop {
                    for (i, (source, text)) in lines().into_iter().enumerate() {
                        count += 1;
                        let started = cx.update(|cx| {
                            set_watch(&state, mode, count, false, cx);
                            remember_term(&state, count, cx);
                            new_line(&state, source, mode, Phase::Waiting, "", cx);
                            Translator::from_model(&state.read(cx).settings.model).is_some()
                        });
                        let Ok(whole) = started else { return };
                        sleep(cx, 250 + rng.next(700)).await;
                        if i == 2 && count > 6 {
                            cx.update(|cx| set_phase(&state, Phase::Failed(network_error()), cx)).ok();
                        } else if whole {
                            // 翻譯服務：整句一次到，文字和完成是同一格。
                            cx.update(|cx| {
                                state.update(cx, |s, _| {
                                    if let Some(cur) = s.current.as_mut() {
                                        cur.text = text.into();
                                    }
                                });
                                set_phase(&state, Phase::Done, cx);
                            })
                            .ok();
                        } else {
                            stream_text(&state, text, &mut rng, cx, None).await;
                            cx.update(|cx| set_phase(&state, Phase::Done, cx)).ok();
                        }
                        sleep(cx, 1600).await;
                        if i == 4 {
                            cx.update(|cx| set_watch(&state, mode, count, true, cx)).ok();
                            sleep(cx, 1800).await;
                        }
                    }
                }
            })
            .detach();
        }
    }
}

/// `--follow`：檔案的第一行（要有換行才算寫完）變了就交給 `apply`。
fn follow(cx: &mut App, path: String, mut apply: impl FnMut(&str, &mut App) + 'static) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let mut shown = String::new();
        loop {
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Some((step, _)) = text.split_once('\n')
                && step != shown
            {
                if cx.update(|cx| apply(step, cx)).is_err() {
                    return;
                }
                shown = step.into();
            }
            sleep(cx, 15).await;
        }
    })
    .detach();
}

/// 一步的樣子，用 Tab 分開：
/// - `say 第幾句 waiting|streaming|done 文字`：換句時開新的一筆，不然只換文字與狀態。`mode` 是連續翻譯顯示在哪裡。
/// - `terms N`：翻譯記憶只留最早的 N 個術語。
fn follow_step(state: &Entity<AppState>, mode: Option<DisplayMode>, step: &str, cx: &mut App) {
    match step.split('\t').collect::<Vec<_>>()[..] {
        ["say", line, phase, text] => {
            let line = line.parse::<usize>().unwrap_or(0);
            let phase = match phase {
                "waiting" => Phase::Waiting,
                "streaming" => Phase::Streaming,
                _ => Phase::Done,
            };
            let count = state.read(cx).history.len() + usize::from(state.read(cx).current.is_some());
            if count < line {
                match mode {
                    Some(mode) => {
                        set_watch(state, mode, line as u64, false, cx);
                        new_line(state, "", mode, Phase::Waiting, "", cx);
                    }
                    None => new_session(state, &preset("translate"), Phase::Waiting, "", true, cx),
                }
            }
            state.update(cx, |s, _| {
                if let Some(cur) = s.current.as_mut() {
                    cur.text = text.into();
                }
            });
            set_phase(state, phase, cx);
        }
        ["terms", count] => {
            let mut profile = showcase_memory();
            // 最後一個當作剛剛自動加進來的：還沒有人鎖定。
            if let Some(newest) = profile.terms.last_mut() {
                newest.locked = false;
            }
            profile.terms.truncate(count.parse().unwrap_or(usize::MAX));
            state.update(cx, |s, cx| s.save_memory_profile(profile, cx)).ok();
        }
        _ => eprintln!("--follow 看不懂：{step}"),
    }
}

fn run_scene(cx: &mut App, state: Entity<AppState>, scene: String, engine: OcrEngine, choice: Option<String>) {
    let partial = split_at_char(sample(), 70).0;
    match scene.as_str() {
        "empty" => {}
        "recognizing" => new_session(&state, &preset("translate"), Phase::Recognizing, "", true, cx),
        "ocr" => {
            new_session(&state, &preset("translate"), Phase::Streaming, sample(), true, cx);
            let info = match choice.as_deref() {
                Some(c) => fake_multi_ocr(Some(c)),
                None => fake_ocr(engine),
            };
            state.update(cx, |s, cx| s.preview_set_ocr(Some(info), cx));
            finish_with_usage(&state, cx);
        }
        "choosing" => {
            new_session(&state, &preset("translate"), Phase::Choosing, "", true, cx);
            state.update(cx, |s, cx| s.preview_set_ocr(Some(fake_multi_ocr(None)), cx));
        }
        "capturing" => new_session(&state, &preset("translate"), Phase::Capturing, "", false, cx),
        "waiting" => new_session(&state, &preset("translate"), Phase::Waiting, "", true, cx),
        "thinking" => new_session(&state, &preset("answer"), Phase::Thinking, "", true, cx),
        "streaming" => {
            new_session(&state, &preset("translate"), Phase::Streaming, partial, true, cx);
            // 每隔一段時間再來幾個字，畫面停在「回應中」。
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut rng = Lcg(7);
                loop {
                    sleep(cx, 900).await;
                    let n = 2 + rng.next(4) as usize;
                    let more = tr!(zh_tw: "與周圍環境", zh_cn: "与周围环境", ja: "と周辺の環境", en: " and surroundings");
                    let piece: String = more.chars().take(n).collect();
                    if state.update(cx, |s, cx| s.preview_append(&piece, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        "done" => {
            new_session(&state, &preset("translate"), Phase::Streaming, sample(), true, cx);
            finish_with_usage(&state, cx);
        }
        "caption" => {
            new_session(&state, &preset("translate"), Phase::Streaming, caption(), true, cx);
            finish_with_usage(&state, cx);
        }
        "summary" => {
            new_session(&state, &preset("summarize"), Phase::Streaming, summary(), true, cx);
            finish_with_usage(&state, cx);
        }
        "long" => {
            new_session(&state, &preset("translate"), Phase::Streaming, "", true, cx);
            let long = [sample(), sample(), sample()].join("\n\n");
            cx.spawn(async move |cx: &mut AsyncApp| {
                // 慢慢來（約 16 字／秒），才有時間在串流中往上捲、確認不會被拉回底部。
                let mut rest = long.as_str();
                while !rest.is_empty() {
                    let (chunk, tail) = split_at_char(rest, 2);
                    rest = tail;
                    let chunk = chunk.to_string();
                    if state.update(cx, |s, cx| s.preview_append(&chunk, cx)).is_err() {
                        return;
                    }
                    sleep(cx, 120).await;
                }
                cx.update(|cx| finish_with_usage(&state, cx)).ok();
            })
            .detach();
        }
        "failed" => {
            new_session(&state, &preset("answer"), Phase::Streaming, partial, true, cx);
            set_phase(&state, Phase::Failed(network_error()), cx);
        }
        "cancelled" => {
            new_session(&state, &preset("summarize"), Phase::Streaming, partial, true, cx);
            set_phase(&state, Phase::Cancelled, cx);
        }
        "history" => {
            let ocr = ocr_sample().0.lines().next().unwrap_or_default();
            new_session(&state, &preset("ocr"), Phase::Done, ocr, true, cx);
            let unauthorized = OpenRouterError::Unauthorized.to_string();
            new_session(&state, &preset("answer"), Phase::Failed(unauthorized), "", true, cx);
            new_session(&state, &preset("summarize"), Phase::Done, summary(), true, cx);
            new_session(&state, &preset("translate"), Phase::Streaming, sample(), true, cx);
            finish_with_usage(&state, cx);
        }
        _ => {
            // demo：一直循環。
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut rng = Lcg(42);
                let mut round = 0u32;
                loop {
                    let id = ["translate", "answer", "summarize"][(round % 3) as usize];
                    if cx
                        .update(|cx| new_session(&state, &preset(id), Phase::Capturing, "", false, cx))
                        .is_err()
                    {
                        break;
                    }
                    sleep(cx, 900).await;
                    // 只送文字：擷取完先在本機辨識，再送出。
                    let text_mode = cx
                        .update(|cx| state.read(cx).settings.ocr.send == SendMode::Text)
                        .unwrap_or(false);
                    cx.update(|cx| {
                        state.update(cx, |s, cx| {
                            if let Some(cur) = s.current.as_mut() {
                                cur.screenshot = Some(screenshot());
                                cur.screenshot_size = Some((1920, 1080));
                                cur.phase = if text_mode { Phase::Recognizing } else { Phase::Waiting };
                            }
                            cx.notify();
                        })
                    })
                    .ok();
                    // 同時用所有語言辨識（Windows）：辨識完先讓決策模型挑。
                    let windows_all = text_mode
                        && engine == OcrEngine::Windows
                        && cx.update(|cx| state.read(cx).settings.ocr.windows_all).unwrap_or(false);
                    if text_mode {
                        sleep(cx, if engine == OcrEngine::Paddle { 1200 } else { 500 }).await;
                        cx.update(|cx| {
                            state.update(cx, |s, cx| {
                                let info = if windows_all { fake_multi_ocr(None) } else { fake_ocr(engine) };
                                s.preview_set_ocr(Some(info), cx);
                                if let Some(cur) = s.current.as_mut() {
                                    cur.phase = if windows_all { Phase::Choosing } else { Phase::Waiting };
                                }
                                cx.notify();
                            })
                        })
                        .ok();
                    }
                    if windows_all {
                        sleep(cx, 700).await;
                        cx.update(|cx| {
                            state.update(cx, |s, cx| {
                                s.preview_set_ocr(Some(fake_multi_ocr(Some("model"))), cx);
                                if let Some(cur) = s.current.as_mut() {
                                    cur.phase = Phase::Waiting;
                                }
                                cx.notify();
                            })
                        })
                        .ok();
                    }
                    sleep(cx, 1200).await;
                    if round % 3 == 1 {
                        cx.update(|cx| set_phase(&state, Phase::Thinking, cx)).ok();
                        sleep(cx, 1600).await;
                    }
                    match round % 3 {
                        0 => {
                            stream_text(&state, sample(), &mut rng, cx, None).await;
                            cx.update(|cx| finish_with_usage(&state, cx)).ok();
                        }
                        1 => {
                            stream_text(&state, sample(), &mut rng, cx, Some(60)).await;
                            cx.update(|cx| set_phase(&state, Phase::Failed(network_error()), cx)).ok();
                        }
                        _ => {
                            stream_text(&state, sample(), &mut rng, cx, Some(90)).await;
                            cx.update(|cx| set_phase(&state, Phase::Cancelled, cx)).ok();
                        }
                    }
                    sleep(cx, 3500).await;
                    round += 1;
                }
            })
            .detach();
        }
    }
}
