# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/).

## [0.1.1] - 2026-12-17

### Added

- **Installer**: `Piculet-Setup.exe` installs Piculet for the current user only, without administrator rights, and adds a Start menu shortcut, an optional desktop shortcut, and an uninstall entry in Windows Settings. Uninstalling asks whether to also delete the settings, translation memory, and downloaded OCR models. The portable `Piculet.exe` is still provided; both editions support in-app updates and share the same settings.
- **Live over-the-original display**: Continuous translation can now draw each translation on top of the line it replaces. The overlay follows the text: it is removed when a new line appears or the text leaves the screen, and drawn again when the new translation arrives.
- **Automatic subtitle detection**: A continuous-translation shortcut can be set to find subtitles by itself inside a large region, even the whole screen. Interface text that stays in place, numbers such as timers and scores, and text that was already on screen when translation started are skipped.
- **Quick settings**: A small always-on-top panel, opened with its own shortcut (`Ctrl+Alt+Shift+Space` by default) or from the tray menu, for changing the model, prompt, display mode, subtitle appearance, and memory project without leaving the game. It never takes focus.
- **Memory projects**: Each translation memory is now a project. The project in use is shown and can be switched at any time, including during continuous translation, and projects can be created by name for applications that cannot be identified or that need more than one memory.

### Changed

- **Continuous translation ignores a moving background**: Only pixels that stay still count as text, so movement behind the subtitles no longer triggers new translations, and the same line read slightly differently is no longer sent again.

---

### 新增

- **安裝版**：`Piculet-Setup.exe` 僅為目前使用者安裝，不需要系統管理員權限，並建立開始功能表捷徑（可選擇建立桌面捷徑）與 Windows 設定中的解除安裝項目；解除安裝時會詢問是否一併刪除設定、翻譯記憶與已下載的 OCR 模型。免安裝版 `Piculet.exe` 照常提供，兩種版本皆支援程式內更新，且設定互通。
- **即時覆蓋原文**：連續翻譯可將每一句譯文直接覆蓋於原文位置。出現新的一句或原文自畫面消失時即移除覆蓋，新的譯文回傳後再行顯示。
- **自動尋找字幕**：連續翻譯的快捷鍵可設定為在大範圍（甚至整個螢幕）內自動尋找字幕，並略過固定不動的介面文字、計時與分數等數字，以及開始翻譯時已顯示於畫面上的文字。
- **快捷設定**：以專屬快捷鍵（預設為 `Ctrl+Alt+Shift+Space`）或系統匣選單開啟的置頂小視窗，可在不離開遊戲的情況下調整模型、提示詞、顯示方式、字幕外觀與記憶專案，且不會搶占焦點。
- **記憶專案**：每一份翻譯記憶現為一個專案，可檢視目前使用的專案並隨時切換（連續翻譯進行中亦可）；無法辨識的應用程式，或同一應用程式需要多份記憶時，可自行命名新增專案。

### 變更

- **連續翻譯不受背景移動影響**：僅將靜止不動的像素視為文字，字幕後方的畫面移動不再觸發重新翻譯；同一句文字的辨識結果略有出入時，亦不再重複送出。

## [0.1.0] - 2026-12-14

First public release.

- **Screen capture and global shortcuts**: Capture the monitor under the cursor, a fixed region, or a region selected on a frozen screen, and create multiple custom shortcuts, each with its own prompt, model, capture area, content, and display mode.
- **OpenRouter models**: Streaming responses, browsing and searching all models by provider, favorite models, reasoning effort, and API key verification.
- **Subtitles and response window**: Subtitles that never take focus, with adjustable position, size, font, outline, and full transparency; a response window with copy, regenerate with another prompt, and session history.
- **Local text recognition (OCR)**: Built-in Windows OCR, including multilingual recognition that picks the best result with a decision model or local rules, and optional PaddleOCR PP-OCRv5 mobile models. Only the recognized text is sent to the model.
- **Free translation services**: Google Translate and Microsoft Translator can be selected in place of an AI model and need no API key. Only the locally recognized text is sent, and Piculet switches to the other service when one is unavailable.
- **Continuous translation**: A custom shortcut with a fixed region can keep watching it and translate each new line as it appears. Text that appears letter by letter is sent once it is complete, a line that reappears reuses its earlier translation, and AI models receive the previous lines as context.
- **Over-the-original display**: Translations are drawn on top of the text they replace, using the background and text colors sampled from the screen, and the overlay closes when the screen underneath changes.
- **Translation memory**: During continuous translation with an AI model, terms, characters, and a summary of the situation are remembered per application and updated by the model. Entries can be reviewed, edited, locked, and cleared in Settings, and single captures also use the remembered terms.
- **Built-in and custom prompts**: Five editable built-in prompts (Translate, Answer, Summarize, Explain, Extract text), `{lang}` substitution, and custom prompts.
- **Interface languages**: English, Traditional Chinese, Simplified Chinese, and Japanese, selected from the system language and switchable at any time.
- **In-app updates**: Periodic checks against GitHub Releases, in-app download with SHA-256 verification, and automatic replacement of the previous version on restart.

---

首次公開發行。

- **螢幕擷取與全域快捷鍵**：支援游標所在螢幕擷取、固定範圍擷取、凍結畫面手動框選擷取，以及多組自訂快捷鍵（每組可獨立指定提示詞、模型、擷取範圍、傳送內容與顯示方式）。
- **OpenRouter 模型整合**：支援串流回應、依供應商瀏覽與搜尋全部模型、自訂常用模型清單、推理強度調整與 API 金鑰額度驗證。
- **置頂字幕與回應視窗**：置頂字幕不搶占焦點，支援拖曳定位、調整面板尺寸、字型與描邊外觀及全透明模式；回應視窗支援複製、切換提示詞重新產生與歷史紀錄。
- **本機文字辨識（OCR）**：內建 Windows OCR（支援多語言同時辨識並由決策模型或本機規則挑選最佳結果），另可按需下載 PaddleOCR PP-OCRv5 mobile 模型，僅將辨識出的純文字送至模型。
- **免費翻譯服務**：模型可改選 Google 翻譯或 Microsoft 翻譯，不需 API 金鑰；僅傳送本機辨識出的文字，所選服務無法使用時自動改用另一項服務。
- **連續翻譯**：指定固定範圍的自訂快捷鍵可持續監看該範圍，台詞一換就自動翻譯；逐字顯示的台詞於顯示完畢後才傳送，同一句再次出現時沿用先前的譯文，使用 AI 模型時會附上前文。
- **覆蓋原文**：將譯文繪製於原文所在位置，採用自畫面取樣的底色與文字顏色，底下的畫面變動時自動關閉。
- **翻譯記憶**：以 AI 模型進行連續翻譯時，依應用程式記住術語、角色與情境摘要並由模型持續更新；可於設定中檢視、編輯、鎖定與清除，單次擷取也會套用記住的術語。
- **內建與自訂提示詞**：提供翻譯、解答、摘要、解釋、擷取文字五組可修改與還原的內建提示詞，支援 `{lang}` 目標語言替換與新增自訂提示詞。
- **多語言介面**：支援繁體中文、简体中文、日本語與 English，依系統語言自動對應並可即時切換。
- **程式內自動更新**：定期檢查 GitHub Releases、支援程式內下載與 SHA-256 驗證，並於重新啟動後自動替換與清理舊版執行檔。
