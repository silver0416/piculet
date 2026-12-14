/// PP-OCRv5 偵測與辨識前處理（純 Rust，不依賴 OpenCV）。
///
/// 通道順序與 PaddleOCR `DecodeImage(img_mode: BGR)` 一致：
/// 輸入為 BGRA（每列 `width * 4` 位元組，無 padding），直接取前三個通道 B、G、R。
pub(crate) const DET_MAX_SIDE: u32 = 1600;
pub(crate) const REC_HEIGHT: u32 = 48;
pub(crate) const REC_MAX_WIDTH: u32 = 3200;
pub(crate) const VERTICAL_ASPECT_THRESHOLD: f32 = 1.5;

/// 偵測前處理後的目標尺寸（皆為 32 的倍數，最小 32）。
///
/// 若長邊大於 `max_side`，等比例縮小至 `max_side` 後各自四捨五入到 32 的倍數；
/// 否則維持原比例四捨五入到 32 的倍數。
pub(crate) fn det_resize_dims(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let max_dim = width.max(height).max(1);
    let ratio = if max_dim > max_side {
        max_side as f32 / max_dim as f32
    } else {
        1.0
    };
    let rw = (((width as f32 * ratio) / 32.0).round() as u32 * 32).max(32);
    let rh = (((height as f32 * ratio) / 32.0).round() as u32 * 32).max(32);
    (rw, rh)
}

/// 偵測前處理：雙線性縮放 BGRA 到 `(dst_w, dst_h)` 並以 ImageNet mean/std 正規化為 CHW（BGR 順序）。
pub(crate) fn det_preprocess(
    width: u32,
    height: u32,
    bgra: &[u8],
    max_side: u32,
) -> (u32, u32, Vec<f32>) {
    let (dst_w, dst_h) = det_resize_dims(width, height, max_side);
    let plane = (dst_w as usize) * (dst_h as usize);
    let mut chw = vec![0.0f32; 3 * plane];

    // 官方 inference.yml：scale = 1/255, mean = [0.485, 0.456, 0.406], std = [0.229, 0.224, 0.225]
    // 對應 BGR 順序的通道 0, 1, 2
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    let inv_255_std = [
        1.0 / (255.0 * STD[0]),
        1.0 / (255.0 * STD[1]),
        1.0 / (255.0 * STD[2]),
    ];
    let bias = [-MEAN[0] / STD[0], -MEAN[1] / STD[1], -MEAN[2] / STD[2]];

    let src_w = width as usize;
    let src_h = height as usize;
    let scale_x = width as f32 / dst_w as f32;
    let scale_y = height as f32 / dst_h as f32;

    let (ch0, rest) = chw.split_at_mut(plane);
    let (ch1, ch2) = rest.split_at_mut(plane);

    for dy in 0..dst_h as usize {
        let sy = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = sy - y0 as f32;
        let wy0 = 1.0 - fy;
        let wy1 = fy;
        let row0 = y0 * src_w * 4;
        let row1 = y1 * src_w * 4;
        let dst_row = dy * dst_w as usize;

        for dx in 0..dst_w as usize {
            let sx = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(src_w - 1);
            let fx = sx - x0 as f32;
            let wx0 = 1.0 - fx;
            let wx1 = fx;

            let i00 = row0 + x0 * 4;
            let i01 = row0 + x1 * 4;
            let i10 = row1 + x0 * 4;
            let i11 = row1 + x1 * 4;

            let w00 = wy0 * wx0;
            let w01 = wy0 * wx1;
            let w10 = wy1 * wx0;
            let w11 = wy1 * wx1;

            let b = bgra[i00] as f32 * w00
                + bgra[i01] as f32 * w01
                + bgra[i10] as f32 * w10
                + bgra[i11] as f32 * w11;
            let g = bgra[i00 + 1] as f32 * w00
                + bgra[i01 + 1] as f32 * w01
                + bgra[i10 + 1] as f32 * w10
                + bgra[i11 + 1] as f32 * w11;
            let r = bgra[i00 + 2] as f32 * w00
                + bgra[i01 + 2] as f32 * w01
                + bgra[i10 + 2] as f32 * w10
                + bgra[i11 + 2] as f32 * w11;

            let idx = dst_row + dx;
            ch0[idx] = b * inv_255_std[0] + bias[0];
            ch1[idx] = g * inv_255_std[1] + bias[1];
            ch2[idx] = r * inv_255_std[2] + bias[2];
        }
    }

    (dst_w, dst_h, chw)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CropBox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rotated: bool,
    pub resized_w: u32,
}

/// 依原始外接框計算裁切與辨識寬度；高寬比 >= 1.5 的直排框標記為需要逆時針旋轉 90°。
pub(crate) fn plan_rec_crop(
    orig_w: u32,
    orig_h: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Option<CropBox> {
    let x0 = x.floor().clamp(0.0, orig_w as f32) as u32;
    let y0 = y.floor().clamp(0.0, orig_h as f32) as u32;
    let x1 = (x + w).ceil().clamp(0.0, orig_w as f32) as u32;
    let y1 = (y + h).ceil().clamp(0.0, orig_h as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let cw = x1 - x0;
    let ch = y1 - y0;
    let rotated = (ch as f32 / cw as f32) >= VERTICAL_ASPECT_THRESHOLD;
    let (eff_w, eff_h) = if rotated { (ch, cw) } else { (cw, ch) };
    let resized_w = ((REC_HEIGHT as f32 * eff_w as f32 / eff_h as f32).ceil() as u32)
        .clamp(1, REC_MAX_WIDTH);
    Some(CropBox {
        x: x0,
        y: y0,
        w: cw,
        h: ch,
        rotated,
        resized_w,
    })
}

/// 把一批裁切框寫入 `[batch, 3, 48, batch_w]` CHW 張量（BGR，正規化 `(v/255 - 0.5)/0.5`，右側補 0）。
pub(crate) fn build_rec_batch(
    orig_w: u32,
    bgra: &[u8],
    crops: &[CropBox],
) -> (usize, Vec<f32>) {
    let batch = crops.len();
    let batch_w = crops
        .iter()
        .map(|c| c.resized_w)
        .max()
        .unwrap_or(32)
        .max(32) as usize;
    let h = REC_HEIGHT as usize;
    let plane = h * batch_w;
    let sample_stride = 3 * plane;
    let mut tensor = vec![0.0f32; batch * sample_stride];

    let src_stride = orig_w as usize;
    const SCALE: f32 = 2.0 / 255.0;

    for (b_idx, crop) in crops.iter().enumerate() {
        let dst_sample = &mut tensor[b_idx * sample_stride..(b_idx + 1) * sample_stride];
        let (ch0, rest) = dst_sample.split_at_mut(plane);
        let (ch1, ch2) = rest.split_at_mut(plane);

        let (eff_w, eff_h) = if crop.rotated {
            (crop.h as usize, crop.w as usize)
        } else {
            (crop.w as usize, crop.h as usize)
        };
        let dst_w = crop.resized_w as usize;
        let scale_x = eff_w as f32 / dst_w as f32;
        let scale_y = eff_h as f32 / h as f32;

        // 依 rotated 取出裁切區域內的 (ex, ey) 對應到原圖 bgra 的 byte offset
        let sample_offset = |ex: usize, ey: usize| -> usize {
            let (ox, oy) = if crop.rotated {
                // 逆時針轉 90°：原圖 top (oy = crop.y) 對應到旋轉後左側 (ex = 0)
                let ox = crop.x as usize + (crop.w as usize - 1 - ey);
                let oy = crop.y as usize + ex;
                (ox, oy)
            } else {
                (crop.x as usize + ex, crop.y as usize + ey)
            };
            (oy * src_stride + ox) * 4
        };

        for dy in 0..h {
            let sy = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (eff_h - 1) as f32);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min(eff_h - 1);
            let fy = sy - y0 as f32;
            let wy0 = 1.0 - fy;
            let wy1 = fy;
            let dst_row = dy * batch_w;

            for dx in 0..dst_w {
                let sx = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (eff_w - 1) as f32);
                let x0 = sx.floor() as usize;
                let x1 = (x0 + 1).min(eff_w - 1);
                let fx = sx - x0 as f32;
                let wx0 = 1.0 - fx;
                let wx1 = fx;

                let i00 = sample_offset(x0, y0);
                let i01 = sample_offset(x1, y0);
                let i10 = sample_offset(x0, y1);
                let i11 = sample_offset(x1, y1);

                let w00 = wy0 * wx0;
                let w01 = wy0 * wx1;
                let w10 = wy1 * wx0;
                let w11 = wy1 * wx1;

                let b = bgra[i00] as f32 * w00
                    + bgra[i01] as f32 * w01
                    + bgra[i10] as f32 * w10
                    + bgra[i11] as f32 * w11;
                let g = bgra[i00 + 1] as f32 * w00
                    + bgra[i01 + 1] as f32 * w01
                    + bgra[i10 + 1] as f32 * w10
                    + bgra[i11 + 1] as f32 * w11;
                let r = bgra[i00 + 2] as f32 * w00
                    + bgra[i01 + 2] as f32 * w01
                    + bgra[i10 + 2] as f32 * w10
                    + bgra[i11 + 2] as f32 * w11;

                let idx = dst_row + dx;
                ch0[idx] = b * SCALE - 1.0;
                ch1[idx] = g * SCALE - 1.0;
                ch2[idx] = r * SCALE - 1.0;
            }
        }
    }

    (batch_w, tensor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_resize_dims_rounds_to_multiple_of_32_and_respects_max_side() {
        assert_eq!(det_resize_dims(2560, 1440, DET_MAX_SIDE), (1600, 896));
        assert_eq!(det_resize_dims(1920, 1080, DET_MAX_SIDE), (1600, 896));
        assert_eq!(det_resize_dims(1440, 2560, DET_MAX_SIDE), (896, 1600));
        assert_eq!(det_resize_dims(1280, 720, DET_MAX_SIDE), (1280, 736));
        assert_eq!(det_resize_dims(2560, 1440, 960), (960, 544));
        assert_eq!(det_resize_dims(400, 80, DET_MAX_SIDE), (416, 96));
        assert_eq!(det_resize_dims(10, 10, DET_MAX_SIDE), (32, 32));
        for (w, h) in [(2560, 1440), (1920, 1080), (1366, 768), (500, 123), (12, 999)] {
            let (rw, rh) = det_resize_dims(w, h, DET_MAX_SIDE);
            assert_eq!(rw % 32, 0);
            assert_eq!(rh % 32, 0);
            assert!(rw >= 32 && rh >= 32);
        }
    }

    #[test]
    fn det_preprocess_normalizes_bgr_channels() {
        // 32x32 單色 BGRA (B=0, G=128, R=255, A=255)
        let mut bgra = vec![0u8; 32 * 32 * 4];
        for px in bgra.as_chunks_mut::<4>().0 {
            px[0] = 0;
            px[1] = 128;
            px[2] = 255;
            px[3] = 255;
        }
        let (rw, rh, chw) = det_preprocess(32, 32, &bgra, 960);
        assert_eq!((rw, rh), (32, 32));
        let plane = 32 * 32;
        assert!((chw[0] - (-0.485 / 0.229)).abs() < 1e-4);
        assert!((chw[plane] - (128.0 / 255.0 - 0.456) / 0.224).abs() < 1e-4);
        assert!((chw[2 * plane] - (1.0 - 0.406) / 0.225).abs() < 1e-4);
    }

    #[test]
    fn plan_rec_crop_rotates_vertical_boxes_and_keeps_horizontal() {
        let horiz = plan_rec_crop(1000, 1000, 10.0, 20.0, 200.0, 40.0).unwrap();
        assert!(!horiz.rotated);
        assert_eq!(horiz.resized_w, 240);

        let vert = plan_rec_crop(1000, 1000, 10.0, 20.0, 40.0, 120.0).unwrap();
        assert!(vert.rotated);
        assert_eq!(vert.resized_w, 144);
    }

    #[test]
    fn build_rec_batch_rotates_top_of_vertical_crop_to_left() {
        // 20x60 直排圖：上半部白色 (255)，下半部黑色 (0)
        let w = 20u32;
        let h = 60u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for y in 0..30 {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                bgra[i] = 255;
                bgra[i + 1] = 255;
                bgra[i + 2] = 255;
                bgra[i + 3] = 255;
            }
        }
        let crop = plan_rec_crop(w, h, 0.0, 0.0, w as f32, h as f32).unwrap();
        assert!(crop.rotated);
        let (bw, tensor) = build_rec_batch(w, &bgra, &[crop]);
        assert!(bw >= crop.resized_w as usize);
        // 旋轉後左側應為白 (+1.0)，右側應為黑 (-1.0)
        let left_val = tensor[24 * bw + 2];
        let right_val = tensor[24 * bw + (crop.resized_w as usize - 3)];
        assert!(left_val > 0.9, "left_val={left_val}");
        assert!(right_val < -0.9, "right_val={right_val}");
    }
}
