## 變更摘要 / Summary

<!-- 簡述本次修改的內容與原因 / Briefly describe what changed and why. -->

## 關聯議題 / Related Issues

<!-- 例如 Closes #123 / e.g., Closes #123 -->

## 驗證方式 / Verification

<!-- 列出執行的測試、Clippy 或手動驗證步驟 / List tests, clippy checks, or manual verification steps run. -->

- [ ] `cargo test --workspace` 通過 / passes
- [ ] `cargo clippy --workspace --all-targets` 無新增警告 / no new warnings

## 檢查清單 / Checklist

- [ ] 若有新增或修改使用者可見文字，已透過 `st_i18n::tr!` 補齊四種語言（zh-TW / zh-CN / ja / en） / User-facing text updated in all 4 locales via `st_i18n::tr!`
- [ ] 測試不讀寫真實 `%APPDATA%` 或 `%LOCALAPPDATA%` / Tests do not touch real `%APPDATA%` or `%LOCALAPPDATA%`
- [ ] 未包含 API 金鑰或個人設定檔 / No API keys or personal config files included
