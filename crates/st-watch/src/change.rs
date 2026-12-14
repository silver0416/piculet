use crate::detection::{SAMPLE_STEP, TILE_SAMPLES};
use st_platform::{RegionFrame, ScreenRect};

const STEP_DELTA: u8 = 24;

pub(crate) struct ChangeDetector {
    threshold: f32,
    baseline: Option<(ScreenRect, Grid)>,
}

impl ChangeDetector {
    pub(crate) fn new(threshold: f32) -> Self {
        Self {
            threshold,
            baseline: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.baseline = None;
    }

    pub(crate) fn observe(&mut self, frame: &RegionFrame) -> bool {
        let current = Grid::sample(frame);
        if let Some((rect, baseline)) = &self.baseline
            && *rect == frame.rect
        {
            return baseline.changed(&current, self.threshold);
        }
        self.baseline = Some((frame.rect, current));
        false
    }
}

struct Grid {
    columns: usize,
    rows: usize,
    samples: Vec<[u8; 3]>,
}

impl Grid {
    fn sample(frame: &RegionFrame) -> Self {
        // Same grid as dialogue detection, with full color to detect hue changes too.
        let width = frame.width as usize;
        let height = frame.height as usize;
        let columns = width.div_ceil(SAMPLE_STEP);
        let rows = height.div_ceil(SAMPLE_STEP);
        let mut samples = Vec::with_capacity(columns * rows);
        for y in (0..height).step_by(SAMPLE_STEP) {
            for x in (0..width).step_by(SAMPLE_STEP) {
                let pixel = (y * width + x) * 4;
                samples.push(frame.bgra[pixel..pixel + 3].try_into().unwrap());
            }
        }
        Self {
            columns,
            rows,
            samples,
        }
    }

    fn changed(&self, current: &Self, threshold: f32) -> bool {
        let mut changed = 0;
        for y in (0..self.rows).step_by(TILE_SAMPLES) {
            for x in (0..self.columns).step_by(TILE_SAMPLES) {
                let right = (x + TILE_SAMPLES).min(self.columns);
                let bottom = (y + TILE_SAMPLES).min(self.rows);
                let required = ((right - x) * (bottom - y)).min(2);
                let count = (y..bottom)
                    .flat_map(|row| (x..right).map(move |col| row * self.columns + col))
                    .filter(|&i| color_changed(self.samples[i], current.samples[i]))
                    .take(required)
                    .count();
                changed += usize::from(count == required);
            }
        }
        let tiles = self.columns.div_ceil(TILE_SAMPLES) * self.rows.div_ceil(TILE_SAMPLES);
        changed != 0 && changed as f32 / tiles as f32 >= threshold
    }
}

fn color_changed(before: [u8; 3], after: [u8; 3]) -> bool {
    before
        .into_iter()
        .zip(after)
        .any(|(old, new)| old.abs_diff(new) >= STEP_DELTA)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn frame(changed_cells: usize, shift: u8) -> RegionFrame {
        let (width, height) = (160u32, 160u32);
        let bgra = (0..height)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    let tile = (y / 16 * 10 + x / 16) as usize;
                    // Change one channel only; pure luminance comparison could miss hue shifts.
                    [
                        128 + if tile < changed_cells { shift } else { 0 },
                        128,
                        128,
                        255,
                    ]
                })
            })
            .collect();
        RegionFrame {
            bgra,
            width,
            height,
            rect: ScreenRect {
                x: -40,
                y: 30,
                width,
                height,
            },
            captured_at: Instant::now(),
        }
    }

    #[test]
    fn detects_exactly_eight_percent_compared_to_the_original_baseline() {
        let mut detector = ChangeDetector::new(0.08);
        assert!(!detector.observe(&frame(0, 0)));
        assert!(!detector.observe(&frame(7, 45)));
        assert!(detector.observe(&frame(8, 45)));
    }

    #[test]
    fn ignores_small_color_noise_even_when_every_cell_changes() {
        let mut detector = ChangeDetector::new(0.08);
        assert!(!detector.observe(&frame(0, 0)));
        assert!(!detector.observe(&frame(100, STEP_DELTA - 1)));
        assert!(detector.observe(&frame(100, STEP_DELTA)));
    }

    #[test]
    fn resets_after_capture_failure_or_clipped_rect_change() {
        let mut detector = ChangeDetector::new(0.08);
        assert!(!detector.observe(&frame(0, 0)));
        detector.reset();
        assert!(!detector.observe(&frame(100, 90)));
        let mut moved = frame(0, 0);
        moved.rect.x += 2;
        assert!(!detector.observe(&moved));
        assert!(!detector.observe(&moved));
    }

    #[test]
    fn zero_requires_an_actual_change_and_one_requires_every_cell() {
        let mut zero = ChangeDetector::new(0.0);
        let mut one = ChangeDetector::new(1.0);
        let baseline = frame(0, 0);
        assert!(!zero.observe(&baseline));
        assert!(!one.observe(&baseline));
        assert!(!zero.observe(&baseline));
        assert!(zero.observe(&frame(1, 45)));
        assert!(!one.observe(&frame(99, 45)));
        assert!(one.observe(&frame(100, 45)));
    }
}
