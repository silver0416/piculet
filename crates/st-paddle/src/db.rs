/// DBNet 後處理（純 Rust）：二值化 → 連通區塊 → 分數篩選 → unclip 擴張 → 映射回原圖像素座標。
use std::collections::VecDeque;

/// 官方 PP-OCRv5 `det/inference.yml` 預設參數。
pub(crate) const DB_THRESH: f32 = 0.3;
pub(crate) const DB_BOX_THRESH: f32 = 0.6;
pub(crate) const DB_MAX_CANDIDATES: usize = 1000;
pub(crate) const DB_UNCLIP_RATIO: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DetBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub score: f32,
}

/// 從偵測模型輸出的機率圖 `prob_map`（長度 `map_w * map_h`，值域 0..=1）取出文字框，
/// 並映射回原圖 `(orig_w, orig_h)` 座標。
pub(crate) fn db_postprocess(
    prob_map: &[f32],
    map_w: u32,
    map_h: u32,
    orig_w: u32,
    orig_h: u32,
) -> Vec<DetBox> {
    let mw = map_w as usize;
    let mh = map_h as usize;
    if mw == 0 || mh == 0 || prob_map.len() < mw * mh || orig_w == 0 || orig_h == 0 {
        return Vec::new();
    }

    let mut visited = vec![0u8; mw * mh];
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    let mut candidates: Vec<DetBox> = Vec::new();

    let scale_x = orig_w as f32 / map_w as f32;
    let scale_y = orig_h as f32 / map_h as f32;

    for sy in 0..mh {
        for sx in 0..mw {
            let start_idx = sy * mw + sx;
            if visited[start_idx] != 0 || prob_map[start_idx] <= DB_THRESH {
                continue;
            }

            visited[start_idx] = 1;
            queue.clear();
            queue.push_back((sx, sy));

            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;
            let mut blob_pixels = 0usize;

            while let Some((x, y)) = queue.pop_front() {
                blob_pixels += 1;
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }

                // 4-鄰域連通
                if x > 0 {
                    let ni = y * mw + (x - 1);
                    if visited[ni] == 0 && prob_map[ni] > DB_THRESH {
                        visited[ni] = 1;
                        queue.push_back((x - 1, y));
                    }
                }
                if x + 1 < mw {
                    let ni = y * mw + (x + 1);
                    if visited[ni] == 0 && prob_map[ni] > DB_THRESH {
                        visited[ni] = 1;
                        queue.push_back((x + 1, y));
                    }
                }
                if y > 0 {
                    let ni = (y - 1) * mw + x;
                    if visited[ni] == 0 && prob_map[ni] > DB_THRESH {
                        visited[ni] = 1;
                        queue.push_back((x, y - 1));
                    }
                }
                if y + 1 < mh {
                    let ni = (y + 1) * mw + x;
                    if visited[ni] == 0 && prob_map[ni] > DB_THRESH {
                        visited[ni] = 1;
                        queue.push_back((x, y + 1));
                    }
                }
            }

            let bw = (max_x - min_x + 1) as f32;
            let bh = (max_y - min_y + 1) as f32;
            if bw < 3.0 || bh < 3.0 {
                continue;
            }

            // PaddleOCR box_score_fast：計算外接矩形內機率平均
            let mut score_sum = 0.0f32;
            for py in min_y..=max_y {
                let row = py * mw;
                for px in min_x..=max_x {
                    score_sum += prob_map[row + px];
                }
            }
            let box_area = bw * bh;
            let score = score_sum / box_area;
            if score < DB_BOX_THRESH {
                continue;
            }

            // DB unclip：distance = area * unclip_ratio / perimeter
            // 使用實際前景面積與外接框周長，還原 DB 訓練時縮小的文字核
            let area = (blob_pixels as f32).max(box_area * 0.5);
            let perimeter = 2.0 * (bw + bh);
            let d = (area * DB_UNCLIP_RATIO / perimeter).max(1.0);

            let ux0 = (min_x as f32 - d).max(0.0);
            let uy0 = (min_y as f32 - d).max(0.0);
            let ux1 = (max_x as f32 + 1.0 + d).min(map_w as f32);
            let uy1 = (max_y as f32 + 1.0 + d).min(map_h as f32);

            let ox0 = (ux0 * scale_x).clamp(0.0, orig_w as f32);
            let oy0 = (uy0 * scale_y).clamp(0.0, orig_h as f32);
            let ox1 = (ux1 * scale_x).clamp(0.0, orig_w as f32);
            let oy1 = (uy1 * scale_y).clamp(0.0, orig_h as f32);
            let ow = ox1 - ox0;
            let oh = oy1 - oy0;
            if ow < 3.0 || oh < 3.0 {
                continue;
            }

            candidates.push(DetBox {
                x: ox0,
                y: oy0,
                width: ow,
                height: oh,
                score,
            });
        }
    }

    if candidates.len() > DB_MAX_CANDIDATES {
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
        candidates.truncate(DB_MAX_CANDIDATES);
    }

    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_postprocess_extracts_unclipped_boxes_and_filters_low_score_and_noise() {
        let mw = 64u32;
        let mh = 64u32;
        let mut prob = vec![0.0f32; (mw * mh) as usize];

        // 1) 高分文字塊 (x: 10..30, y: 10..16, score = 0.9)
        for y in 10..16 {
            for x in 10..30 {
                prob[(y * mw + x) as usize] = 0.9;
            }
        }

        // 2) 低分假陽性塊 (x: 10..30, y: 30..36, score = 0.45 < 0.6)
        for y in 30..36 {
            for x in 10..30 {
                prob[(y * mw + x) as usize] = 0.45;
            }
        }

        // 3) 太小的雜訊 (2x2)
        for y in 50..52 {
            for x in 50..52 {
                prob[(y * mw + x) as usize] = 0.99;
            }
        }

        let boxes = db_postprocess(&prob, mw, mh, 128, 128);
        assert_eq!(boxes.len(), 1);
        let b = boxes[0];
        assert!(b.score >= 0.89);
        // 原始塊在 128x128 上是 (20..60, 20..32)，unclip 後應向外擴張
        assert!(b.x < 20.0);
        assert!(b.y < 20.0);
        assert!(b.x + b.width > 60.0);
        assert!(b.y + b.height > 32.0);
    }

    #[test]
    fn db_postprocess_handles_empty_prob_map() {
        let prob = vec![0.0f32; 32 * 32];
        assert!(db_postprocess(&prob, 32, 32, 100, 100).is_empty());
    }
}
