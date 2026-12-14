# Contributing

Thank you for your interest in contributing to Piculet.

## Prerequisites

- Windows 10 (version 2004 or later) or Windows 11 (x64)
- Rust 1.92 or later (edition 2024) with the MSVC toolchain (Windows SDK)

## Building and Testing

```powershell
# Run all unit tests
cargo test --workspace

# Run Clippy lints
cargo clippy --workspace --all-targets

# Build debug binary
cargo build
```

When running the app or UI previews locally, point `APPDATA` and `LOCALAPPDATA` to temporary directories so your real settings and downloaded OCR models remain untouched:

```powershell
$env:APPDATA = "$env:TEMP\piculet-dev-appdata"
$env:LOCALAPPDATA = "$env:TEMP\piculet-dev-localappdata"
cargo run --example ui_preview -- streaming
```

## Guidelines

- **Localization**: Every user-facing string and error message must provide all four locales (`zh_tw`, `zh_cn`, `ja`, `en`) via `st_i18n::tr!`, evaluated at render or display time rather than cached across language changes.
- **UI Copy**: Keep labels and messages formal, concise, and consistent with standard desktop software conventions.
- **Test Isolation**: Tests must never read or write the real `%APPDATA%` or `%LOCALAPPDATA%` directories—always use temporary paths. Mark live network tests with `#[ignore]`.

## Before Opening a Pull Request

Make sure the workspace passes both checks without new warnings:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
```

---

# 參與貢獻

感謝您對 Piculet 的關注與貢獻。

## 開發環境

- Windows 10（2004 以上）或 Windows 11（x64）
- Rust 1.92 以上（edition 2024）與 MSVC 工具鏈（Windows SDK）

## 建置與測試

```powershell
# 執行全部單元測試
cargo test --workspace

# 執行靜態檢查
cargo clippy --workspace --all-targets

# 建置開發版
cargo build
```

若需要直接啟動程式或預覽範例，請將 `APPDATA` 與 `LOCALAPPDATA` 指向暫存資料夾，避免影響本機正式設定與已下載的 OCR 模型：

```powershell
$env:APPDATA = "$env:TEMP\piculet-dev-appdata"
$env:LOCALAPPDATA = "$env:TEMP\piculet-dev-localappdata"
cargo run --example ui_preview -- streaming
```

## 開發規範

- **多語言介面**：所有顯示給使用者的介面文字與錯誤訊息都須透過 `st_i18n::tr!` 同時提供 `zh_tw`、`zh_cn`、`ja`、`en` 四種語言，並於顯示當下取得，避免快取翻譯後的字串。
- **介面用語**：採用正式、簡潔的軟體介面用詞，不加入多餘的說明段落或口語字眼。
- **測試隔離**：單元測試與整合測試不得讀寫使用者的真實 `%APPDATA%` 或 `%LOCALAPPDATA%`，請一律使用暫存目錄；涉及外部 API 的測試應加上 `#[ignore]`。

## 提交 Pull Request 前

請確認以下指令皆通過且沒有新增警告：

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
```
