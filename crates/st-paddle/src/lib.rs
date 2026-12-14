//! 高準確度文字辨識：PaddleOCR PP-OCRv5 mobile（偵測＋辨識，ONNX）在本機推論，以及模型下載。
//!
//! 全部是阻塞 API，由呼叫端（st-ocr 的工作執行緒）在背景跑；不得依賴 tokio 等 async runtime。

mod ctc;
mod db;
mod download;
mod preprocess;

use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use st_i18n::tr;

use crate::ctc::CtcDecoder;
use crate::db::db_postprocess;
use crate::download::{DET_FILE_NAME, REC_FILE_NAME, REC_YML_FILE_NAME, TOTAL_DOWNLOAD_BYTES};
use crate::preprocess::{DET_MAX_SIDE, REC_HEIGHT, build_rec_batch, det_preprocess, plan_rec_crop};

/// 模型放在 `Settings::models_dir()` 底下的這個資料夾。
pub const MODEL_DIR_NAME: &str = "pp-ocrv5-mobile";

/// 要下載的檔案大小總和（位元組），設定頁顯示「約 N MB」用。
pub const DOWNLOAD_BYTES: u64 = TOTAL_DOWNLOAD_BYTES;

/// 一行辨識結果。座標是輸入圖片的像素（文字框的外接矩形）。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// 辨識信心 0–1（CTC 平均機率）。
    pub score: f32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaddleError {
    /// 模型還沒下載或不完整。
    NotInstalled,
    /// 下載時連線失敗或 HTTP 錯誤。
    Network(String),
    /// 下載的檔案 SHA-256 不符（檔案已刪掉）。
    Checksum(String),
    /// 讀寫檔案失敗。
    Io(String),
    /// 載入或執行模型失敗。
    Model(String),
    /// 呼叫端要求停止。
    Cancelled,
}

impl fmt::Display for PaddleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            PaddleError::NotInstalled => tr!(
                zh_tw: "尚未下載 PaddleOCR 模型".to_string(),
                zh_cn: "尚未下载 PaddleOCR 模型".to_string(),
                ja: "PaddleOCR モデルがダウンロードされていません".to_string(),
                en: "PaddleOCR model isn't downloaded".to_string(),
            ),
            PaddleError::Network(m) => tr!(
                zh_tw: format!("模型下載失敗：{m}"),
                zh_cn: format!("模型下载失败：{m}"),
                ja: format!("モデルのダウンロードに失敗しました：{m}"),
                en: format!("Model download failed: {m}"),
            ),
            PaddleError::Checksum(m) => tr!(
                zh_tw: format!("下載的模型檔案損毀：{m}"),
                zh_cn: format!("下载的模型文件已损坏：{m}"),
                ja: format!("ダウンロードしたモデルファイルが壊れています：{m}"),
                en: format!("The downloaded model file is corrupted: {m}"),
            ),
            PaddleError::Io(m) => tr!(
                zh_tw: format!("無法存取模型檔案：{m}"),
                zh_cn: format!("无法访问模型文件：{m}"),
                ja: format!("モデルファイルにアクセスできません：{m}"),
                en: format!("Couldn't access the model files: {m}"),
            ),
            PaddleError::Model(m) => tr!(
                zh_tw: format!("PaddleOCR 辨識失敗：{m}"),
                zh_cn: format!("PaddleOCR 识别失败：{m}"),
                ja: format!("PaddleOCR の認識に失敗しました：{m}"),
                en: format!("PaddleOCR recognition failed: {m}"),
            ),
            PaddleError::Cancelled => tr!(
                zh_tw: "已停止".to_string(),
                zh_cn: "已停止".to_string(),
                ja: "停止しました".to_string(),
                en: "Stopped".to_string(),
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for PaddleError {}

/// `dir`（= `models_dir()/MODEL_DIR_NAME`）裡的模型齊全：每個檔案都在、大小正確，而且下載時驗過 SHA-256。
pub fn is_installed(dir: &Path) -> bool {
    download::is_installed(dir)
}

/// 下載全部模型檔案到 `dir`：先寫暫存檔、驗 SHA-256、再改名；任何一個失敗就刪掉暫存檔並回傳錯誤。
/// 每收到一塊就呼叫 `progress(已下載, 總共)`；`cancel` 變 true 時盡快回傳 `Cancelled`。
pub fn download(
    dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), PaddleError> {
    download::download(dir, cancel, progress)
}

/// 刪掉 `dir` 裡的模型（整個資料夾）。不存在也算成功。
pub fn remove(dir: &Path) -> Result<(), PaddleError> {
    download::remove(dir)
}

const REC_BATCH_SIZE: usize = 2;

/// 載入好的偵測與辨識模型。載入一次約數百毫秒，呼叫端（st-ocr）負責快取與閒置釋放。
pub struct PaddleOcr {
    det: Session,
    rec: Session,
    decoder: CtcDecoder,
}

impl PaddleOcr {
    /// 從 `dir` 載入模型；`threads` 是 ONNX Runtime 的 intra-op 執行緒數。
    pub fn load(dir: &Path, threads: usize) -> Result<Self, PaddleError> {
        if !is_installed(dir) {
            return Err(PaddleError::NotInstalled);
        }
        let threads = threads.max(1);

        let yml_text = fs::read_to_string(dir.join(REC_YML_FILE_NAME))
            .map_err(|e| PaddleError::Io(e.to_string()))?;
        let decoder = CtcDecoder::from_inference_yml(&yml_text)?;

        let det = build_session(&dir.join(DET_FILE_NAME), threads, false)?;
        let rec = build_session(&dir.join(REC_FILE_NAME), threads, true)?;

        Ok(Self { det, rec, decoder })
    }

    /// 辨識一張 BGRA 圖片（每列 `width * 4` 位元組、沒有 padding），回傳每一行文字，順序不拘（由 st-ocr 排版）。
    /// 每處理完一批就檢查 `cancel`。
    pub fn recognize(
        &mut self,
        width: u32,
        height: u32,
        bgra: &[u8],
        cancel: &AtomicBool,
    ) -> Result<Vec<Line>, PaddleError> {
        self.recognize_with_max_side(width, height, bgra, cancel, DET_MAX_SIDE)
    }

    fn recognize_with_max_side(
        &mut self,
        width: u32,
        height: u32,
        bgra: &[u8],
        cancel: &AtomicBool,
        det_max_side: u32,
    ) -> Result<Vec<Line>, PaddleError> {
        if cancel.load(Ordering::Acquire) {
            return Err(PaddleError::Cancelled);
        }
        if width == 0 || height == 0 {
            return Ok(Vec::new());
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| PaddleError::Model("圖片尺寸溢位".to_string()))?;
        if bgra.len() != expected_len {
            return Err(PaddleError::Model(format!(
                "BGRA 緩衝區大小不符（預期 {expected_len}，實際 {}）",
                bgra.len()
            )));
        }

        // 1. 偵測前處理與推論
        let (det_w, det_h, det_input) = det_preprocess(width, height, bgra, det_max_side);
        if cancel.load(Ordering::Acquire) {
            return Err(PaddleError::Cancelled);
        }

        let det_tensor = Tensor::from_array(([1usize, 3, det_h as usize, det_w as usize], det_input))
            .map_err(|e| PaddleError::Model(e.to_string()))?;
        let det_outputs = self
            .det
            .run(ort::inputs![det_tensor])
            .map_err(|e| PaddleError::Model(e.to_string()))?;

        let (prob_shape, prob_data) = det_outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| PaddleError::Model(e.to_string()))?;
        let (map_h, map_w) = match prob_shape.as_ref() {
            [_, _, h, w] => (*h as u32, *w as u32),
            [_, h, w] => (*h as u32, *w as u32),
            _ => {
                return Err(PaddleError::Model(format!(
                    "偵測輸出形狀異常：{prob_shape:?}"
                )));
            }
        };

        let boxes = db_postprocess(prob_data, map_w, map_h, width, height);
        drop(det_outputs);

        if cancel.load(Ordering::Acquire) {
            return Err(PaddleError::Cancelled);
        }
        if boxes.is_empty() {
            return Ok(Vec::new());
        }

        // 2. 規劃裁切框並依 resized_w 排序以減少 batch padding 浪費
        let mut planned: Vec<(db::DetBox, preprocess::CropBox)> = boxes
            .into_iter()
            .filter_map(|b| {
                let crop = plan_rec_crop(width, height, b.x, b.y, b.width, b.height)?;
                Some((b, crop))
            })
            .collect();
        planned.sort_by_key(|(_, c)| c.resized_w);

        let mut lines = Vec::with_capacity(planned.len());

        // 3. 分批辨識
        for chunk in planned.chunks(REC_BATCH_SIZE) {
            if cancel.load(Ordering::Acquire) {
                return Err(PaddleError::Cancelled);
            }
            let crops: Vec<preprocess::CropBox> = chunk.iter().map(|(_, c)| *c).collect();
            let (batch_w, rec_input) = build_rec_batch(width, bgra, &crops);

            let rec_tensor = Tensor::from_array((
                [chunk.len(), 3, REC_HEIGHT as usize, batch_w],
                rec_input,
            ))
            .map_err(|e| PaddleError::Model(e.to_string()))?;
            let rec_outputs = self
                .rec
                .run(ort::inputs![rec_tensor])
                .map_err(|e| PaddleError::Model(e.to_string()))?;

            let (out_shape, out_data) = rec_outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| PaddleError::Model(e.to_string()))?;
            let (batch_n, seq_len, classes) = match out_shape.as_ref() {
                [b, t, c] => (*b as usize, *t as usize, *c as usize),
                _ => {
                    return Err(PaddleError::Model(format!(
                        "辨識輸出形狀異常：{out_shape:?}"
                    )));
                }
            };
            if batch_n != chunk.len() {
                return Err(PaddleError::Model(format!(
                    "辨識輸出批次數不符（預期 {}，實際 {batch_n}）",
                    chunk.len()
                )));
            }

            let seq_stride = seq_len * classes;
            for (i, (det_box, _)) in chunk.iter().enumerate() {
                let slice = &out_data[i * seq_stride..(i + 1) * seq_stride];
                let (text, score) = self.decoder.decode_sequence(slice, seq_len, classes);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    lines.push(Line {
                        text: trimmed.to_string(),
                        score,
                        x: det_box.x,
                        y: det_box.y,
                        width: det_box.width,
                        height: det_box.height,
                    });
                }
            }
        }

        Ok(lines)
    }
}

static ORT_ENV: OnceLock<Environment> = OnceLock::new();

fn ort_env() -> Result<&'static Environment, PaddleError> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }
    let env = ort::init()
        .with_name("st-paddle")
        .with_telemetry(false)
        .build()
        .map_err(|e| PaddleError::Model(e.to_string()))?;
    Ok(ORT_ENV.get_or_init(|| env))
}

fn build_session(model_path: &Path, threads: usize, use_arena: bool) -> Result<Session, PaddleError> {
    let env = ort_env()?;
    Session::builder(env)
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .with_intra_threads(threads)
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .with_inter_threads(1)
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .with_memory_pattern(false)
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(use_arena).build()])
        .map_err(|e| PaddleError::Model(e.to_string()))?
        .commit_from_file(model_path)
        .map_err(|e| PaddleError::Model(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_returns_not_installed_when_dir_empty() {
        let dir = std::env::temp_dir().join(format!(
            "st-paddle-empty-load-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(matches!(PaddleOcr::load(&dir, 2), Err(PaddleError::NotInstalled)));
    }

    #[cfg(windows)]
    fn render_synthetic_bgra(
        width: u32,
        height: u32,
        font_name: &str,
        font_px: i32,
        items: &[(i32, i32, &str)],
    ) -> Vec<u8> {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            CreateFontW, CreateSolidBrush, DIB_RGB_COLORS, DT_LEFT, DT_NOCLIP, DT_SINGLELINE,
            DT_TOP, DeleteDC, DeleteObject, DrawTextW, FillRect, SelectObject, SetBkMode,
            SetTextColor, TRANSPARENT,
        };

        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width as i32;
        // 負高度 = top-down DIB，與 BGRA 緩衝區順序一致
        bmi.bmiHeader.biHeight = -(height as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut core::ffi::c_void = null_mut();
        let hdc = unsafe { CreateCompatibleDC(null_mut()) };
        assert!(!hdc.is_null());
        let hbm = unsafe { CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        assert!(!hbm.is_null() && !bits.is_null());

        let old_bm = unsafe { SelectObject(hdc, hbm) };
        let bg_brush = unsafe { CreateSolidBrush(0x00201C18) }; // 深色背景 (#181C20)
        let full_rect = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        unsafe {
            FillRect(hdc, &full_rect, bg_brush);
            DeleteObject(bg_brush);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, 0x00F4EDE9); // 亮色文字 (#E9EDF4)
        }

        let mut face_wide: Vec<u16> = font_name.encode_utf16().chain(Some(0)).collect();
        let hfont = unsafe {
            CreateFontW(
                -font_px,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5, // CLEARTYPE_QUALITY
                0,
                face_wide.as_mut_ptr(),
            )
        };
        let old_font = unsafe { SelectObject(hdc, hfont) };

        for &(x, y, text) in items {
            let wide: Vec<u16> = text.encode_utf16().collect();
            let mut r = RECT {
                left: x,
                top: y,
                right: width as i32,
                bottom: height as i32,
            };
            unsafe {
                DrawTextW(
                    hdc,
                    wide.as_ptr(),
                    wide.len() as i32,
                    &mut r,
                    DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOCLIP,
                );
            }
        }

        let len = (width as usize) * (height as usize) * 4;
        let mut out = vec![0u8; len];
        unsafe {
            std::ptr::copy_nonoverlapping(bits as *const u8, out.as_mut_ptr(), len);
            SelectObject(hdc, old_font);
            DeleteObject(hfont);
            SelectObject(hdc, old_bm);
            DeleteObject(hbm);
            DeleteDC(hdc);
        }
        // Alpha 一律設為 255
        for px in out.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        let _ = null::<u8>();
        out
    }

    #[cfg(windows)]
    fn process_memory_mb() -> (f64, f64, f64) {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                pmc.cb,
            )
        };
        assert_ne!(ok, 0);
        let ws = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
        let peak_ws = pmc.PeakWorkingSetSize as f64 / (1024.0 * 1024.0);
        let priv_mb = pmc.PrivateUsage as f64 / (1024.0 * 1024.0);
        (ws, peak_ws, priv_mb)
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需下載官方 PP-OCRv5 mobile 模型（約 21 MB），以程式繪製的合成圖做端到端與效能驗證"]
    fn e2e_synthetic_multilang_and_2560x1440_benchmark() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join("st-paddle-e2e-models");
        let cancel = AtomicBool::new(false);

        let t_dl = Instant::now();
        let mut last_progress = (0u64, 0u64);
        download(&dir, &cancel, &mut |done, total| {
            last_progress = (done, total);
        })
        .expect("official model download should succeed");
        eprintln!(
            "[bench] download={:?} progress={}/{} installed={}",
            t_dl.elapsed(),
            last_progress.0,
            last_progress.1,
            is_installed(&dir)
        );
        assert!(is_installed(&dir));
        assert_eq!(last_progress, (DOWNLOAD_BYTES, DOWNLOAD_BYTES));

        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let threads = (cpus / 2).clamp(1, 4);

        let (ws0, peak0, priv0) = process_memory_mb();
        let t_load = Instant::now();
        let mut ocr = PaddleOcr::load(&dir, threads).expect("load should succeed");
        let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
        let (ws1, peak1, priv1) = process_memory_mb();
        eprintln!(
            "[bench] cpus={cpus} threads={threads} load={load_ms:.1}ms mem_before=(ws={ws0:.1}/peak={peak0:.1}/priv={priv0:.1}MB) mem_after_load=(ws={ws1:.1}/peak={peak1:.1}/priv={priv1:.1}MB)"
        );

        // 1) 四語合成圖準確度測試 (1280x720)
        let card = render_synthetic_bgra(
            1280,
            720,
            "Microsoft JhengHei",
            32,
            &[
                (80, 60, "繁體中文測試：本機文字辨識模式正常運作。"),
                (80, 150, "简体中文测试：本地文字识别无需上传截图。"),
                (80, 240, "日本語テスト：ローカル文字認識の動作確認。"),
                (80, 330, "English OCR test: Local PaddleOCR v5 mobile 2026!"),
                (80, 420, "Mixed 混合 12345 + 67890 = 80235"),
            ],
        );
        let t_card = Instant::now();
        let card_lines = ocr.recognize(1280, 720, &card, &cancel).unwrap();
        let card_ms = t_card.elapsed().as_secs_f64() * 1000.0;
        eprintln!("[bench] 1280x720 card ({card_ms:.1}ms, {} lines):", card_lines.len());
        for l in &card_lines {
            eprintln!("  [{:.3}] ({:.0},{:.0} {:.0}x{:.0}) {}", l.score, l.x, l.y, l.width, l.height, l.text);
        }
        let joined: String = card_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("本機文字辨識"), "zh-TW missing in:\n{joined}");
        assert!(joined.contains("本地文字识别"), "zh-CN missing in:\n{joined}");
        assert!(joined.contains("ローカル文字認識"), "ja missing in:\n{joined}");
        assert!(joined.contains("PaddleOCR"), "en missing in:\n{joined}");
        assert!(joined.contains("80235"), "numbers missing in:\n{joined}");

        // 2) 2560x1440 密集雙欄合成畫面效能與記憶體量測（約 30 行文字）
        let mut dense_items: Vec<(i32, i32, &str)> = Vec::new();
        let left_samples = [
            "1. 本機文字辨識模式不會把螢幕截圖傳送到雲端伺服器",
            "2. 系統預設使用 Windows 內建引擎，可選擇下載高準確度模型",
            "3. 單一模型同時支援繁體中文、簡體中文、日文與英文",
            "4. 首次載入需要數百毫秒，閒置兩分鐘後自動釋放記憶體",
            "5. OpenRouter 請求只帶入使用者提示詞與辨識後的純文字",
            "6. 使用者可以在回應視窗檢視與複製本機辨識出的所有文字",
            "7. 本地识别模式支持双栏排版与多区块顺序整理",
            "8. 遇到模糊字体或缩放界面时可改用高精度模式",
            "9. ローカル文字認識ではスクリーンショットを送信しません",
            "10. 認識されたテキストはブロック単位で上から順に整列します",
            "11. PP-OCRv5 mobile combines detection and recognition on CPU",
            "12. Intra-op thread count is capped to keep UI responsive",
            "13. SHA-256 verification ensures model integrity before use",
            "14. Zero external DLLs required via static ONNX Runtime link",
            "15. Total model download size is approximately 21 megabytes",
        ];
        let right_samples = [
            "Right Column Header: Performance & Resource Budget",
            "Latency target for dense 2560x1440 screen: under 1.5 seconds",
            "Peak working set budget during inference: under 400 MB",
            "Idle memory budget after 2-minute unload: near zero overhead",
            "Detection input side is resized to multiples of 32 pixels",
            "DBNet unclipping restores full glyph boundaries accurately",
            "Recognition crops are height 48 and batched by aspect ratio",
            "Vertical text boxes with aspect >= 1.5 rotate 90 degrees",
            "CTC greedy decoding collapses repeats and filters blanks",
            "Model weights are sourced strictly from official PaddlePaddle",
            "License: Apache-2.0 for both det and rec ONNX models",
            "Testing uses synthetic programmatically rendered buffers only",
            "Config file remains backwards compatible with older versions",
            "Tag neutralization escapes closing screen_text markers safely",
            "Summary line 30: All pipeline stages verified successfully",
        ];
        for (i, s) in left_samples.iter().enumerate() {
            dense_items.push((80, 60 + i as i32 * 82, s));
        }
        for (i, s) in right_samples.iter().enumerate() {
            dense_items.push((1360, 60 + i as i32 * 82, s));
        }
        let dense = render_synthetic_bgra(2560, 1440, "Microsoft JhengHei", 24, &dense_items);

        let t1 = Instant::now();
        let dense_lines_1 = ocr.recognize(2560, 1440, &dense, &cancel).unwrap();
        let ms1 = t1.elapsed().as_secs_f64() * 1000.0;
        let (ws2, peak2, priv2) = process_memory_mb();

        let t2 = Instant::now();
        let dense_lines_2 = ocr.recognize(2560, 1440, &dense, &cancel).unwrap();
        let ms2 = t2.elapsed().as_secs_f64() * 1000.0;
        let (ws3, peak3, priv3) = process_memory_mb();

        eprintln!(
            "[bench] 2560x1440 dense (30 lines): run1={ms1:.1}ms ({} lines), run2={ms2:.1}ms ({} lines) mem=(ws={ws2:.1}/peak={peak2:.1}/priv={priv2:.1}MB -> ws={ws3:.1}/peak={peak3:.1}/priv={priv3:.1}MB)",
            dense_lines_1.len(),
            dense_lines_2.len()
        );
        assert!(dense_lines_2.len() >= 25, "expected most lines detected, got {}", dense_lines_2.len());

        // 釋放模型後量記憶體
        drop(ocr);
        drop(dense);
        drop(card);
        let (ws4, peak4, priv4) = process_memory_mb();
        eprintln!("[bench] after drop(ocr): mem=(ws={ws4:.1}/peak={peak4:.1}/priv={priv4:.1}MB)");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "比較偵測長邊限制 960/1600/2560 在 2560x1440 與 1920x1080、12/14/16/20px 四語合成圖的召回率、速度與記憶體"]
    fn bench_det_max_side_small_fonts() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join("st-paddle-e2e-models");
        let cancel = AtomicBool::new(false);
        download(&dir, &cancel, &mut |_, _| {}).expect("download should succeed");

        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let threads = (cpus / 2).clamp(1, 4);

        let max_sides: Vec<u32> = match std::env::var("ST_PADDLE_BENCH_MAX_SIDE") {
            Ok(v) => v
                .split(',')
                .filter_map(|s| s.trim().parse::<u32>().ok())
                .collect(),
            Err(_) => vec![960, 1600, 2560],
        };

        // 每個字級在畫面上放 4 語 × 2 欄 = 8 行；4 個字級共 32 行，或逐字級獨立量測更清楚
        let samples_per_size: &[(&str, &str)] = &[
            ("繁體中文：本機文字辨識模式不送出截圖", "本機文字辨識"),
            ("简体中文：本地识别文字并保留段落顺序", "本地识别文字"),
            ("日本語：ローカル文字認識の精度を確認する", "ローカル文字認識"),
            ("English: Local OCR test with small UI font 1234", "Local OCR"),
            ("繁體介面：設定視窗字級與透明背景選項", "設定視窗"),
            ("简体界面：快捷键框选截取屏幕固定区域", "快捷键"),
            ("日本語UI：字幕の位置と不透明度を調整する", "不透明度"),
            ("Status: Ready 2560x1440 at 100% DPI scaling", "Ready"),
        ];

        for &max_side in &max_sides {
            let mut ocr = PaddleOcr::load(&dir, threads).expect("load should succeed");
            for &(w, h) in &[(1920u32, 1080u32), (2560u32, 1440u32)] {
                let (dw, dh) = preprocess::det_resize_dims(w, h, max_side);
                // 逐字級量測：12, 14, 16, 20 px（每次 8 行，左 4 行 + 右 4 行）
                for &font_px in &[12i32, 14, 16, 20] {
                    let mut items = Vec::new();
                    let col2_x = (w / 2 + 40) as i32;
                    for (i, &(text, _)) in samples_per_size.iter().enumerate() {
                        let (x, row) = if i < 4 { (60, i) } else { (col2_x, i - 4) };
                        items.push((x, 60 + row as i32 * (font_px * 3), text));
                    }
                    let img = render_synthetic_bgra(w, h, "Microsoft JhengHei", font_px, &items);
                    let t = Instant::now();
                    let lines = ocr
                        .recognize_with_max_side(w, h, &img, &cancel, max_side)
                        .unwrap();
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    let valid: Vec<&Line> = lines.iter().filter(|l| l.score >= 0.5).collect();
                    let joined: String = valid
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let hits = samples_per_size
                        .iter()
                        .filter(|&&(_, needle)| joined.contains(needle))
                        .count();
                    let (ws, peak_ws, priv_mb) = process_memory_mb();
                    eprintln!(
                        "[matrix] max_side={max_side:4} res={w}x{h} det={dw}x{dh} font={font_px:2}px => lines={:2} valid={:2} hits={hits}/8 time={ms:6.1}ms mem=(ws={ws:.1}/peak={peak_ws:.1}/priv={priv_mb:.1}MB)",
                        lines.len(),
                        valid.len()
                    );
                }

                // 同時測 2560x1440 / 1920x1080 密集 32 行（14px/16px 混合四語雙欄，模擬真實桌面畫面）
                let mut dense_items = Vec::new();
                let col2_x = (w / 2 + 40) as i32;
                for rep in 0..4usize {
                    for (i, &(text, _)) in samples_per_size.iter().enumerate() {
                        let idx = rep * 8 + i;
                        let (x, row) = if idx < 16 { (60, idx) } else { (col2_x, idx - 16) };
                        dense_items.push((x, 40 + row as i32 * 60, text));
                    }
                }
                let dense_img = render_synthetic_bgra(w, h, "Microsoft JhengHei", 16, &dense_items);
                let t = Instant::now();
                let dense_lines = ocr
                    .recognize_with_max_side(w, h, &dense_img, &cancel, max_side)
                    .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let valid_n = dense_lines.iter().filter(|l| l.score >= 0.5).count();
                let (ws, peak_ws, priv_mb) = process_memory_mb();
                eprintln!(
                    "[dense32] max_side={max_side:4} res={w}x{h} det={dw}x{dh} font=16px => lines={:2} valid={:2}/32 time={ms:6.1}ms mem=(ws={ws:.1}/peak={peak_ws:.1}/priv={priv_mb:.1}MB)",
                    dense_lines.len(),
                    valid_n
                );
            }
            drop(ocr);
        }
    }
}
