# README 的圖片

`<語言>/*.png` 由 `build.py` 產生，內容全部是 `examples/ui_preview.rs` 的假資料與 `build.py` 自己畫的場景，不含金鑰與桌面畫面。

1. 需求：Windows、Microsoft Edge、Python 3 與 Pillow（`pip install pillow`）。
2. `cargo build --example ui_preview`
3. `python assets/readme/build.py`
   - 只重拍部分語言：`python assets/readme/build.py ja en`
   - 只重拍部分圖片：`python assets/readme/build.py --only continuous overlay`（可與語言並用，語言寫在前面）

| 圖片 | 內容 | 來源 |
|---|---|---|
| `hero.png` | 主視覺 | 文件畫面（`DOCS`）、回應視窗與字幕視窗合成 |
| `models.png` | 選擇模型（含免費翻譯服務） | 設定視窗 |
| `shortcuts.png` | 自訂快捷鍵 | 設定視窗，`--showcase` |
| `response.png` | 回應視窗 | 回應視窗 |
| `continuous.png` | 連續翻譯 | 遊戲場景（`GAME_ART`、`GAMES`）、字幕視窗與「連續翻譯中」標示合成，`--watch active` |
| `overlay.png` | 覆蓋原文 | 公告畫面（`BLOCKS`、`BOARD_TEXT`）蓋上真正的覆蓋層，`--overlay done --overlay-blocks` |
| `memory.png` | 翻譯記憶的術語 | 設定視窗，`--showcase --memory terms`（內容在 `ui_preview.rs` 的 `showcase_memory`） |

日文版的原文用英文，其他語言的原文用日文。遊戲場景、作品名稱與術語都是自編的，更換時也不要使用真實作品。

預覽視窗開在另一個看不見的桌面，不會出現在畫面上，也不搶焦點；腳本並將 `APPDATA`、`LOCALAPPDATA` 指向暫存資料夾；合成用的 Edge 設定檔固定放在 `%TEMP%\piculet-readme-edge`。視窗大小、場景與版面都在 `build.py`。
