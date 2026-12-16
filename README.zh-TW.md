<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/header-light.svg">
  <img alt="Piculet" src="assets/brand/header-dark.svg" height="72">
</picture>

<p>常駐於系統匣的 Windows 原生螢幕擷取 AI 助理，透過 OpenRouter 模型即時翻譯、解答與摘要畫面內容。</p>

<p>
  <a href="https://github.com/silver0416/piculet/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <a href="LICENSE"><img alt="授權條款" src="https://img.shields.io/github/license/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <img alt="作業系統" src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-2B323D?style=flat-square">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-Edition%202024-2B323D?style=flat-square">
</p>

<p>
  <a href="README.md">English</a> ·
  <strong>繁體中文</strong> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a>
</p>

</div>

<p align="center">
  <img src="assets/readme/zh-TW/demo-capture.gif" alt="框選畫面上的文字，並以置頂字幕顯示譯文" width="760">
</p>

## 下載

**[下載安裝版（Piculet-Setup.exe，Windows x64）](https://github.com/silver0416/piculet/releases/latest/download/Piculet-Setup.exe)**（建議一般使用者選用）

**[下載免安裝版（Piculet.exe，Windows x64）](https://github.com/silver0416/piculet/releases/latest/download/Piculet.exe)**

其他版本與檢核檔案請見 [GitHub Releases](https://github.com/silver0416/piculet/releases/latest)。

- **安裝版**（建議）：僅為目前使用者安裝，不需要系統管理員權限；會建立開始功能表捷徑，並可選擇建立桌面捷徑；可於 Windows「**設定 → 應用程式**」解除安裝。
- **免安裝版**：單一執行檔，置於任何可寫入的資料夾（例如 `D:\Tools\Piculet\`）即可直接執行；請勿放於需要系統管理員權限的資料夾（如 `Program Files`），以免無法使用程式內更新。
- **更新與設定**：兩種版本皆支援程式內更新，且設定互通。
- **系統需求**：Windows 10（2004 以上）或 Windows 11，64 位元（x64）。
- **SmartScreen 提示**：安裝檔與執行檔目前皆沒有程式碼簽章，首次開啟時 Windows SmartScreen 可能會顯示警告；點選「**更多資訊**」→「**仍要執行**」即可繼續。
- **核對檔案雜湊**：可於 Releases 頁面下載 `SHA256SUMS.txt`，並在 PowerShell 執行以下指令比對輸出值（檔名請換成您下載的檔案）：
  ```powershell
  Get-FileHash .\Piculet-Setup.exe -Algorithm SHA256
  ```
- **移除方式**：
  - **安裝版**：於 Windows「**設定 → 應用程式**」解除安裝 Piculet；過程中會詢問是否一併刪除設定、翻譯記憶與已下載的 OCR 模型。
  - **免安裝版**：先於「設定 → 一般」關閉「開機時自動啟動」，自系統匣右鍵選單選擇「結束」，再刪除 `Piculet.exe`、設定資料夾 `%APPDATA%\Piculet` 與模型資料夾 `%LOCALAPPDATA%\Piculet`（若曾下載 PaddleOCR 模型）。

## 特色功能

### 擷取與回應

按下快捷鍵並框選畫面上的文字，譯文便會逐字顯示於置頂字幕，且不會搶走應用程式或遊戲的焦點。內容較長時可改用回應視窗閱讀，並可複製、更換提示詞重新產生，或查看先前的結果。

<p align="center">
  <img src="assets/readme/zh-TW/response.png" alt="回應視窗畫面" width="560"><br>
  <sub>回應視窗</sub>
</p>

### 連續翻譯

只要劃定一次對話框的範圍、按一次快捷鍵，之後每換一句台詞，字幕便會自動更新為新的譯文，直到您停止為止。

<p align="center">
  <img src="assets/readme/zh-TW/demo-continuous.gif" alt="台詞逐句更換時，置頂字幕自動更新譯文" width="760">
</p>

### 覆蓋原文

選單、公告與物品清單的譯文直接顯示於原文所在位置，並採用與畫面相符的底色與文字顏色。您可以隨時切換回原文；畫面變動時，譯文會自動關閉。

<p align="center">
  <img src="assets/readme/zh-TW/demo-overlay.gif" alt="譯文覆蓋於原文位置，畫面變動後自動關閉" width="760">
</p>

### 翻譯記憶

以 AI 模型進行連續翻譯時，Piculet 會記住各個應用程式或遊戲中名稱與術語的譯法，第二章提到的地名，到了第七章仍是同一個譯名。所有項目皆可檢視、編輯與鎖定。

<p align="center">
  <img src="assets/readme/zh-TW/demo-memory.gif" alt="地名加入翻譯記憶後，於後續章節沿用相同譯名" width="760">
</p>

<p align="center">
  <img src="assets/readme/zh-TW/memory.png" alt="翻譯記憶畫面" width="560"><br>
  <sub>翻譯記憶的術語清單</sub>
</p>

### 其他功能

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/readme/zh-TW/models.png" alt="選擇模型畫面"><br>
      <strong>不需 API 金鑰即可翻譯</strong><br>
      選擇 Google 翻譯或 Microsoft 翻譯即可免費使用；加入 API 金鑰後，可使用 OpenRouter 的所有模型。
    </td>
    <td width="50%" valign="top">
      <img src="assets/readme/zh-TW/shortcuts.png" alt="自訂快捷鍵畫面"><br>
      <strong>為每種用途設定快捷鍵</strong><br>
      每組快捷鍵皆可指定專屬的提示詞、模型、擷取範圍與顯示方式，例如一組翻譯遊戲字幕，另一組摘要文件。
    </td>
  </tr>
</table>

## 功能

- **彈性螢幕擷取**：支援游標所在螢幕擷取、凍結畫面手動框選，以及固定範圍擷取，且 Piculet 自身視窗不會出現在截圖中。
- **自訂快捷鍵設定集**：可新增多組全域快捷鍵，各自獨立綁定提示詞、模型、擷取範圍、傳送內容與顯示方式，執行時不影響一般設定。
- **OpenRouter 模型瀏覽**：依供應商分類瀏覽並搜尋全部模型，顯示上下文長度與價格，支援自訂常用模型清單與推理強度調整。
- **本機文字辨識（OCR）**：內建 Windows OCR（支援多語言同時辨識並以決策模型或本機規則擇優），另可按需下載 PaddleOCR 模型，僅傳送純文字。
- **免費翻譯服務**：模型可改選 Google 翻譯或 Microsoft 翻譯，不需 API 金鑰即可翻譯辨識出的文字。
- **連續翻譯**：持續監看固定範圍，台詞一換就自動翻譯，適用於視覺小說等逐句顯示的遊戲。
- **覆蓋原文**：將譯文直接繪製於原文所在位置，並採用自畫面取樣的底色與文字顏色。
- **翻譯記憶**：依應用程式記住術語、角色與目前情境，使譯名前後一致；所有項目皆可檢視、編輯與鎖定。
- **置頂字幕與回應視窗**：置頂字幕不搶占焦點、可拖曳與調整大小並自訂外觀；回應視窗支援串流檢視、複製、重新產生與歷史紀錄。
- **內建與自訂提示詞**：提供翻譯、解答、摘要、解釋、擷取文字五組可編輯與還原的內建提示詞，並支援 `{lang}` 目標語言替換。
- **多語言與程式內更新**：支援繁體中文、简体中文、日本語與 English 即時切換，內建更新檢查、SHA-256 驗證與重啟自動替換。

## 開始使用

1. 前往 [OpenRouter](https://openrouter.ai/keys) 取得 API 金鑰。
2. 執行 `Piculet.exe`（首次啟動會自動開啟設定視窗），於「模型」頁貼上 API 金鑰並點選「驗證」。
3. 關閉設定視窗使程式留駐於系統匣，按下快捷鍵即可擷取畫面並取得回應。

模型選擇「Google 翻譯」或「Microsoft 翻譯」時不需 API 金鑰；這兩項服務僅翻譯本機辨識出的文字。

### 預設快捷鍵

| 快捷鍵 | 範圍 | 功能 |
| --- | --- | --- |
| `Ctrl+Shift+Space` | 全域 | 螢幕擷取（游標所在螢幕或固定範圍） |
| `Ctrl+Alt+Space` | 全域 | 範圍擷取（畫面凍結後拖曳選取；`Esc` 或右鍵取消） |
| `Esc` | 字幕／視窗顯示時 | 關閉置頂字幕或隱藏視窗 |
| `Ctrl+C` | 回應視窗 | 複製回應內容 |
| `Ctrl+R` | 回應視窗 | 以同一張截圖重新產生 |
| `Ctrl+.` | 回應視窗 | 停止目前串流回應 |

系統匣圖示的右鍵選單亦提供「立即擷取」、「開啟設定」與「結束」（若有新版時會於最上方顯示「更新至 v…」）。連續翻譯進行中時，選單會另外顯示「停止連續翻譯」。

## 隱私與費用

Piculet 不包含任何遙測、分析或當機回報機制，僅在以下情況建立網路連線：

| 目的地 | 觸發時機 | 傳送內容 |
| --- | --- | --- |
| **OpenRouter** (`openrouter.ai`) | 觸發擷取與產生回應 | 傳送內容為「螢幕截圖」時送出截圖與提示詞；選擇「文字辨識（OCR）」時僅送出本機辨識出的純文字與提示詞，**截圖不離開電腦**。請求由 OpenRouter 轉交至所選模型的供應商。 |
| **OpenRouter Decisions API** | 開啟 Windows 多語言辨識且結果不一致時 | 僅送出各語言辨識出的純文字候選版本（不送出截圖），由決策模型挑選最佳結果。 |
| **OpenRouter**（連續翻譯與翻譯記憶） | 以 AI 模型進行連續翻譯期間 | 每一句新台詞以本機辨識出的文字傳送，並附上同一輪先前最多 16 句的原文與譯文，以及該應用程式翻譯記憶中相關的項目。每翻譯 8 句會另外傳送一次請求，內容為最近的台詞與目前的記憶，供模型更新記憶。每小時最多傳送 600 次。 |
| **Google 翻譯** (`translate.googleapis.com`、`clients5.google.com`) 與 **Microsoft 翻譯** (`edge.microsoft.com`、`www.bing.com`) | 模型選擇翻譯服務並觸發擷取時 | 僅傳送本機辨識出的文字與目標語言（不傳送截圖，也不需 API 金鑰）。使用的是這些服務的公開網頁端點而非正式 API，可能受到次數限制或無預警變更；所選服務無法使用時，Piculet 會改用另一項服務重試。 |
| **OpenRouter 公開端點** | 啟動、開啟模型清單或點擊「驗證」 | 查詢公開模型清單（不帶金鑰與使用者資料）；點擊「驗證」時帶入 API 金鑰查詢帳戶額度。 |
| **GitHub** (`api.github.com` / `github.com`) | 自動或手動檢查更新、下載更新 | 僅查詢最新版本資訊（`User-Agent: Piculet/<版本>`，不含識別資訊），可於「設定 → 一般 → 版本與更新」關閉自動檢查；僅於使用者點擊「下載更新」時下載執行檔。 |
| **Hugging Face** (`huggingface.co`) | 使用者於「擷取」頁手動下載 PaddleOCR 模型 | 僅下載三個釘選版本的 PP-OCRv5 mobile 模型檔（約 21 MB）並以 SHA-256 驗證。 |

- **本機檔案**：設定存於 `%APPDATA%\Piculet\settings.json`，**OpenRouter API 金鑰以明文儲存於該檔案中**，請勿將此檔案分享給他人或提交至版本控制。回應歷史紀錄僅保留於記憶體中，結束程式後不會寫入磁碟。翻譯記憶依應用程式存於 `%APPDATA%\Piculet\memory`（執行檔名稱、最近的視窗標題、術語、角色與情境摘要），在您於「設定 → 翻譯記憶」清除前會持續保留。
- **使用費用**：Piculet 為免費開源軟體；模型推論與決策模型請求的費用由 OpenRouter 依實際用量直接向您的帳戶收取。Google 翻譯與 Microsoft 翻譯不收費。啟用翻譯記憶時，連續翻譯每 8 句會多一次模型請求。

## 設定說明

<details>
<summary>展開檢視全部設定頁與選項說明</summary>

### 一般

- **介面語言**：支援繁體中文、简体中文、日本語與 English，預設為「系統預設」（依 Windows 慣用語言採用第一個支援的語言，皆不支援時使用英文）。未修改的內建提示詞會隨介面語言切換，目標語言維持不變。
- **開機時自動啟動**：開機時以 `--background` 參數啟動並常駐於系統匣，不主動開啟設定視窗。
- **版本與更新**：支援自動檢查更新（啟動後與每日一次，可於開關停用）、程式內下載並顯示進度、核對 SHA-256 與執行檔標記，以及「重新啟動並更新」自動替換執行檔並刪除舊版；更新不會影響 `%APPDATA%\Piculet` 與 `%LOCALAPPDATA%\Piculet`。

### 模型

- **預設模型**：所有未單獨指定模型的擷取皆使用此模型，初始值為 `google/gemini-3.8-flash`。
- **常用模型**：透過星號加入或移除常用模型，於設定頁可直接點選切換。
- **選擇模型**：列出 OpenRouter 全部模型，可依供應商分類瀏覽、以名稱或 ID 搜尋，並檢視上下文長度與每百萬 Token 價格；亦支援輸入清單以外的完整模型 ID。
- **推理強度**：設定支援推理之模型的思考深度；若模型不允許完全關閉推理，「關閉」會改採該模型支援的最低等級。
- **翻譯服務**：「Google 翻譯」與「Microsoft 翻譯」列於模型選擇清單中，不需 API 金鑰。兩者一律使用本機辨識出的文字，且僅翻譯為目標語言；提示詞、前文與翻譯記憶皆不適用。

### 提示詞

內建提示詞可自由修改或一鍵還原，亦可新增與刪除自訂提示詞。內容中的 `{lang}` 會自動替換為「目標語言」。

| 提示詞 | 用途 |
| --- | --- |
| 翻譯 | 將畫面上的文字翻譯為目標語言，僅輸出譯文 |
| 解答 | 直接提供題目答案，並以最多三句說明理由 |
| 摘要 | 整理為三至五個重點 |
| 解釋 | 以簡明文字說明畫面內容 |
| 擷取文字 | 逐字輸出畫面中的所有文字 |

### 擷取

- **螢幕截圖**：將影像傳送給支援影像輸入的模型，可調整最大邊長、影像格式（JPEG／PNG）與 JPEG 品質。
- **文字辨識（OCR）**：於本機抽取文字後僅傳送純文字，可使用純文字模型，但圖表、照片與視覺排版不會傳送。
  - **Windows 內建**（預設）：免下載，單次辨識一種語言（可於設定頁安裝未安裝的 Windows 語言包）。開啟「多語言辨識」後會並行以所有已安裝語言辨識，結果不一致時交由決策模型（預設 `typesafe/jev-1.14`，僅收輸入費用）挑選；逾時 8 秒、發生錯誤、拒答或留白停用時自動改用本機規則。
  - **PaddleOCR**：單一模型同時辨識繁體中文、簡體中文、日文與英文。按「下載」後存於 `%LOCALAPPDATA%\Piculet\models`（約 21 MB）；首次使用需載入模型，閒置兩分鐘後自動釋放記憶體。

### 快捷鍵

- **螢幕擷取**：可選擇「游標所在螢幕」或「固定範圍」。使用固定範圍時可按「選取／重新選取」劃定區域，或開啟「下次執行時重新選取」（觸發一次後自動關閉）。
- **範圍擷取**：畫面凍結後拖曳選取任意區域，放開即傳送。
- **自訂快捷鍵**：每組可獨立設定名稱、按鍵組合、提示詞、模型、擷取範圍（游標所在螢幕、手動選取或專屬固定範圍）、傳送內容與顯示方式；未指定項目皆跟隨一般設定。
- **連續翻譯**：適用於擷取專屬固定範圍的自訂快捷鍵。按下快捷鍵開始監看該範圍，再按一次停止（亦可由系統匣選單停止，或關閉置頂字幕）。逐字顯示的台詞會等到顯示完畢才傳送；同一句再次出現時沿用先前的譯文；觸發其他擷取時會自動停止監看。

### 顯示與字幕

- **回應視窗**：支援調整背景不透明度（20%–100%）、複製、切換提示詞重新產生與檢視歷史紀錄。
- **置頂字幕**：不搶占焦點，可設定自動隱藏秒數（或停用）、位置、字型、字型大小、字重、文字顏色、文字外框、面板邊框、背景不透明度（0%–100%）與顯示完成圖示。背景不透明度為 0% 時，游標移入或拖曳期間會暫時顯示黃色外框以利定位；支援拖曳移動、拖曳邊角調整尺寸與滾輪捲動。
- **覆蓋原文**：於本機辨識文字後，將各區塊的譯文覆蓋於原位置，並採用自畫面取樣的底色與文字顏色。此顯示方式固定進行翻譯（不使用所選提示詞），可切換「顯示原文」與「顯示譯文」，底下的畫面變動時會自動關閉。搭配連續翻譯時改以置頂字幕顯示。

### 翻譯記憶

- **自動記憶**（預設開啟）：以 AI 模型進行連續翻譯時，Piculet 會為開始當下位於前景的應用程式（以執行檔名稱辨別）保存一份記憶，內容包含固定譯法的術語、角色的譯名與說話語氣，以及目前情境的簡短摘要。每一句僅附上與其相關的項目，並於每翻譯 8 句後請模型更新記憶。
- **檢視與編輯**：可瀏覽已有記憶的應用程式，搜尋、新增、編輯或刪除術語與角色，修改情境摘要，或清除某個應用程式的記憶。您新增或修改過的項目會被鎖定，自動更新不會變更已鎖定的項目；解除鎖定即可交還自動更新。
- **其他擷取**：單次擷取與覆蓋原文也會附上文字中出現的術語與角色（不含情境摘要）。使用翻譯服務時不會使用記憶。

</details>

## 從原始碼建置

需要 Windows 10/11（x64）、Rust 1.92 以上（edition 2024）與 Windows SDK（MSVC 工具鏈）。

```powershell
cargo build --release
.\target\release\piculet.exe
```

以上建置的執行檔需要 [Visual C++ 可轉散發套件](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)。發行版本使用下列指令建置，不需要該套件：

```powershell
cargo build --release --config .cargo/portable.toml --target x86_64-pc-windows-msvc
```

### 開發與測試指令

```powershell
# 執行全部單元測試
cargo test --workspace

# 執行靜態檢查
cargo clippy --workspace --all-targets

# 以假資料預覽介面（demo|empty|waiting|thinking|streaming|done|failed|history）
cargo run --example ui_preview -- streaming

# 以假資料預覽「選擇模型」畫面
cargo run --example picker_preview -- --many

# 平台煙霧測試（截圖、快捷鍵、系統匣）
cargo run -p st-platform --example smoke
```

<details>
<summary>環境變數與專案結構</summary>

### 環境變數

| 環境變數 | 作用 |
| --- | --- |
| `PICULET_API_BASE` | 覆寫 OpenRouter API 位址（例如指向本機模擬伺服器進行測試） |
| `PICULET_UPDATE_API` | 僅開發版有效：覆寫更新檢查 API 位址以進行端到端更新測試 |
| `PICULET_TRANSLATE_API` | 僅開發版有效：覆寫翻譯服務的端點位址（例如本機模擬伺服器） |
| `PICULET_ALLOW_CAPTURE=1` | 停用視窗防擷取保護（用於擷取 App 本身畫面） |
| `PICULET_REDUCED_MOTION=1` | 強制停用動畫（預設跟隨 Windows 系統設定） |
| `PICULET_SLOW_MOTION` | 僅開發版有效：將動畫放慢指定倍率（1–100）以利檢視影格 |
| `RUST_LOG` | 開發版主控台記錄層級，預設為 `warn` |
| `APPDATA` | 設定檔資料夾根目錄，測試時可導向暫存資料夾 |
| `LOCALAPPDATA` | PaddleOCR 模型資料夾根目錄，測試時可導向暫存資料夾 |

### 專案結構

| 路徑 | 說明 |
| --- | --- |
| `src/main.rs` | 程式進入點、單一實例管理與系統事件分派 |
| `src/state.rs` | 應用程式狀態與擷取、傳送、串流流程 |
| `src/watch.rs` | 連續翻譯：監看、送出節奏、前文與翻譯記憶更新 |
| `src/overlay.rs` | 覆蓋原文：逐區塊的翻譯請求與畫面變動時自動關閉 |
| `src/update.rs` | 程式內自動更新狀態機與排程 |
| `src/windows.rs` | 設定視窗、回應視窗與置頂字幕的建立與定位 |
| `src/ui/` | GPUI 介面、主題樣式、元件、動畫與供應商圖示 |
| `crates/st-config` | 設定資料模型、內建提示詞與 `settings.json` 讀寫 |
| `crates/st-i18n` | 介面語言管理、系統語系偵測與 `tr!` 巨集 |
| `crates/st-ocr` | 本機文字辨識：Windows OCR、引擎調度、閒置釋放與排版 |
| `crates/st-paddle` | PaddleOCR PP-OCRv5 mobile（靜態連結 ONNX Runtime）推論與下載 |
| `crates/st-openrouter` | OpenRouter 串流與 Decisions API 用戶端 |
| `crates/st-platform` | Windows 平台層：截圖、框選、全域快捷鍵、系統匣與開機啟動 |
| `crates/st-update` | GitHub Releases 檢查、SHA-256 驗證與執行檔自我替換 |
| `crates/st-translate` | Google 翻譯與 Microsoft 翻譯用戶端，含端點備援 |
| `crates/st-watch` | 範圍監看：畫面變動偵測、等待文字顯示完畢與台詞事件 |
| `crates/st-overlay` | 覆蓋原文的文字區塊排版與顏色取樣 |
| `crates/st-memory` | 依應用程式保存的翻譯記憶：儲存、取用與模型更新 |

</details>

## 參與貢獻

歡迎回報問題或提交 Pull Request。建置方式、多語言規範與測試注意事項請參閱 [CONTRIBUTING.md](CONTRIBUTING.md)；安全性問題請依 [SECURITY.md](SECURITY.md) 私下通報。

## 授權與第三方內容

Piculet 以 [Apache License 2.0](LICENSE) 授權（著作權聲明與摘要見 [NOTICE](NOTICE)）。

- **Rust 相依套件與靜態連結函式庫**：各發行版本皆隨附完整清單 `THIRD-PARTY-LICENSES.html`（含靜態連結的 [Microsoft ONNX Runtime](https://github.com/microsoft/onnxruntime)，MIT 授權）；亦可於本機使用 `cargo about generate about.hbs` 產生。
- **介面圖示**：`assets/icons/` 來自 [Lucide](https://lucide.dev)（ISC 授權）與部分源自 Feather 的圖示（MIT 授權），詳見 [assets/icons/LICENSE](assets/icons/LICENSE)。
- **供應商圖示**：`assets/providers/` 來自 [LobeHub Icons](https://github.com/lobehub/lobe-icons)（MIT 授權），詳見 [assets/providers/LICENSE](assets/providers/LICENSE)；各標誌之商標分屬其原公司所有。
- **PaddleOCR 模型**：PP-OCRv5 mobile 模型（[PaddlePaddle](https://huggingface.co/PaddlePaddle)，Apache-2.0 授權）不隨程式散布，僅於使用者選擇下載時自 Hugging Face 取得。
