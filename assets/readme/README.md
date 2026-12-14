# README 的圖片與動畫

`<語言>/*.png`、`<語言>/*.gif` 由 `build.py` 產生，內容全部是 `examples/ui_preview.rs` 的假資料與這裡自己畫的場景，不含金鑰與桌面畫面。

1. 需求：Windows、Microsoft Edge、Python 3 與 Pillow（`pip install pillow`）。動畫不需要其他套件。
2. `cargo build --example ui_preview`
3. `python assets/readme/build.py`
   - 只重拍部分語言：`python assets/readme/build.py ja en`
   - 只重拍部分圖片或動畫：`python assets/readme/build.py --only memory demo-memory`（可與語言並用，語言寫在前面）

程式分成三個檔案：`build.py`（圖片與命令列）、`demos.py`（動畫）、`common.py`（擷取視窗、影像處理、場景與文字，兩邊共用）。

## 圖片

| 圖片 | 內容 | 來源 |
|---|---|---|
| `hero.png` | 主視覺（README 目前沒有引用，留作社群預覽圖） | 文件畫面（`DOCS`）、回應視窗與字幕視窗合成 |
| `models.png` | 選擇模型（含免費翻譯服務） | 設定視窗 |
| `shortcuts.png` | 自訂快捷鍵 | 設定視窗，`--showcase` |
| `response.png` | 回應視窗 | 回應視窗 |
| `memory.png` | 翻譯記憶的術語 | 設定視窗，`--showcase --memory terms`（內容在 `ui_preview.rs` 的 `showcase_memory`） |

## 動畫

| 動畫 | 內容 | 文字與場景（`demos.py`） |
|---|---|---|
| `demo-capture.gif` | 按快捷鍵、框選一段文字、譯文逐字出現在字幕 | `DOCS`、`CAPTION`、`PICK_HINT` |
| `demo-continuous.gif` | 按一次快捷鍵，字幕跟著三句台詞更新 | `GAME_ART`、`LINES` |
| `demo-overlay.gif` | 譯文一塊一塊蓋在原文上，換頁後覆蓋消失 | `PLACES`、`BOARD_TEXT`、`MAP_TEXT` |
| `demo-memory.gif` | 地名加進翻譯記憶，後面的章節沿用同一個譯名 | `TERM`、`GAME_ART`、`DAWN_ART` |

動畫不是即時錄影。`ui_preview --follow <檔案>` 停在檔案寫的那一步，`demos.py` 一步拍一張程式真正的視窗，再照時間表一格一格合成，
所以每次產生的結果都一樣。各段多長寫在 `demo_*` 函式的格數裡，一格 80 毫秒（`TICK`）。
滑鼠游標、框選畫面、按鍵與黃色的標示框是 `demos.py` 畫的；框選畫面的文字、顏色照 `crates/st-platform/src/region.rs` 與 `src/state.rs`，那邊改了這裡也要改。

- 大小是 1140×840，README 以 760 的寬度顯示。一支不要超過 1.5 MB：檔案提交後會永遠留在歷史裡。
- 每支動畫共用一份調色盤（255 色加透明）、不遞色，前後兩格只存有變的地方。

## 注意事項

日文版的原文用英文，其他語言的原文用日文。遊戲場景、作品名稱、角色與術語都是自編的，更換時也不要使用真實作品。

預覽視窗開在另一個看不見的桌面，不會出現在畫面上，也不搶焦點；腳本並將 `APPDATA`、`LOCALAPPDATA` 指向暫存資料夾；合成用的 Edge 設定檔固定放在 `%TEMP%\piculet-readme-edge`。視窗大小、場景與版面都在上述三個檔案裡。
