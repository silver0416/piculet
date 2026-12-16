use st_ocr::{BgraImage, OcrLine};
use std::{collections::VecDeque, sync::Arc, time::Duration};

const WINDOW_FRAMES: usize = 4;
const HISTORY_BYTES: usize = 128 * 1024 * 1024;
const COLOR_RANGE: u8 = 32;

pub(crate) struct History {
    frames: VecDeque<(Duration, Arc<BgraImage>)>,
}

impl History {
    pub(crate) fn new() -> Self {
        Self {
            frames: VecDeque::with_capacity(WINDOW_FRAMES),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
    }

    pub(crate) fn push(&mut self, at: Duration, image: Arc<BgraImage>, settle: Duration) {
        if self
            .frames
            .back()
            .is_some_and(|(_, last)| (last.width, last.height) != (image.width, image.height))
        {
            self.clear();
        }
        let limit = frame_limit(image.data.len());
        while self.frames.len() >= limit {
            self.frames.pop_front();
        }
        self.frames.push_back((at, image));
        // The requested settle window can be shorter than the default four samples.
        while self.frames.len() > 1 && at.saturating_sub(self.frames[1].0) >= settle {
            self.frames.pop_front();
        }
    }

    pub(crate) fn interval(image: &BgraImage, active: Duration, settle: Duration) -> Duration {
        let gaps = frame_limit(image.data.len()).saturating_sub(1) as u32;
        active.max(settle.checked_div(gaps).unwrap_or(active))
    }

    pub(crate) fn ready(&self, settle: Duration, interval: Duration) -> bool {
        let (start, _) = self.frames.front().expect("captured frame");
        let (end, image) = self.frames.back().expect("captured frame");
        // A delayed capture can move the window boundary by part of a sampling interval.
        let gaps = settle.as_nanos().div_ceil(interval.as_nanos().max(1));
        self.frames.len() >= frame_limit(image.data.len()).min(gaps as usize + 1)
            && (end.saturating_sub(*start) >= settle.saturating_sub(interval / 3)
                || frame_limit(image.data.len()) == 1)
    }

    pub(crate) fn view(&self) -> View<'_> {
        let mut frames: [&[u8]; WINDOW_FRAMES] = [&[]; WINDOW_FRAMES];
        for (slot, (_, original)) in frames.iter_mut().zip(&self.frames) {
            *slot = &original.data;
        }
        View {
            frames,
            count: self.frames.len(),
        }
    }

    pub(crate) fn composite(&self) -> (BgraImage, MotionGrid) {
        let (_, original) = self.frames.back().expect("captured frame");
        let mut data = original.data.clone();
        let view = self.view();
        let background = background_color(original);
        let mut motion = MotionGrid::new(original.width as usize, original.height as usize);
        for (index, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (min, max) = view.range(index * 4);
            if !stable(min, max) {
                motion.add(index, original.width as usize);
                if let Some(color) = background {
                    pixel[..3].copy_from_slice(&color);
                } else {
                    let mut sums = [0u16; 3];
                    for frame in view.previous() {
                        for (sum, channel) in sums.iter_mut().zip(&frame[index * 4..][..3]) {
                            *sum += u16::from(*channel);
                        }
                    }
                    for (channel, sum) in pixel.iter_mut().zip(sums) {
                        *channel = ((sum + u16::from(*channel)) / view.count as u16) as u8;
                    }
                }
            }
        }
        (
            BgraImage {
                width: original.width,
                height: original.height,
                data,
            },
            motion,
        )
    }
}

const MOTION_TILE: usize = 8;

pub(crate) struct MotionGrid {
    tiles: Vec<u8>,
    columns: usize,
    rows: usize,
}

impl MotionGrid {
    fn new(width: usize, height: usize) -> Self {
        let columns = width.div_ceil(MOTION_TILE);
        let rows = height.div_ceil(MOTION_TILE);
        Self {
            tiles: vec![0; columns * rows],
            columns,
            rows,
        }
    }

    fn add(&mut self, index: usize, width: usize) {
        let x = index % width / MOTION_TILE;
        let y = index / width / MOTION_TILE;
        self.tiles[y * self.columns + x] += 1;
    }

    /// The largest unstable fraction of any text box, in sixteenths.
    pub(crate) fn density(&self, lines: &[OcrLine]) -> usize {
        lines
            .iter()
            .map(|line| {
                let left = ((line.x - line.height) as usize / MOTION_TILE).min(self.columns);
                let right = ((line.x + line.width + line.height) as usize)
                    .div_ceil(MOTION_TILE)
                    .min(self.columns);
                let top = (line.y as usize / MOTION_TILE).min(self.rows);
                let bottom = ((line.y + line.height) as usize)
                    .div_ceil(MOTION_TILE)
                    .min(self.rows);
                if left >= right || top >= bottom {
                    return 0;
                }
                let mut unstable = 0;
                for row in top..bottom {
                    unstable += self.tiles[row * self.columns + left..row * self.columns + right]
                        .iter()
                        .map(|&tile| usize::from(tile))
                        .sum::<usize>();
                }
                let area = (right - left) * (bottom - top) * MOTION_TILE * MOTION_TILE;
                unstable * 16 / area
            })
            .max()
            .unwrap_or_default()
    }
}

fn luma([blue, green, red]: [u8; 3]) -> u8 {
    ((29 * u16::from(blue) + 150 * u16::from(green) + 77 * u16::from(red)) >> 8) as u8
}

fn background_color(image: &BgraImage) -> Option<[u8; 3]> {
    let (width, height) = (image.width as usize, image.height as usize);
    let mut bins = [(0usize, [0; 3]); 4096];
    let mut count = 0;
    for y in (0..height).step_by(8) {
        for x in (0..width).step_by(8) {
            let at = (y * width + x) * 4;
            let [b, g, r] = image.data[at..][..3] else {
                unreachable!()
            };
            let bin = (usize::from(b >> 4) << 8) | (usize::from(g >> 4) << 4) | usize::from(r >> 4);
            bins[bin].0 += 1;
            bins[bin].1 = [b, g, r];
            count += 1;
        }
    }
    let (mode, color) = bins.into_iter().max_by_key(|(frequency, _)| *frequency)?;
    (mode * 4 >= count).then_some(color)
}

fn frame_limit(bytes: usize) -> usize {
    HISTORY_BYTES
        .checked_div(bytes)
        .unwrap_or(WINDOW_FRAMES)
        .clamp(1, WINDOW_FRAMES)
}

pub(crate) struct View<'a> {
    frames: [&'a [u8]; WINDOW_FRAMES],
    count: usize,
}

impl View<'_> {
    fn previous(&self) -> &[&[u8]] {
        &self.frames[..self.count - 1]
    }

    pub(crate) fn luma(&self, offset: usize) -> (u8, bool) {
        let latest: [u8; 3] = self.frames[self.count - 1][offset..][..3]
            .try_into()
            .unwrap();
        let (min, max) = self.range(offset);
        (luma(latest), stable(min, max))
    }

    fn range(&self, offset: usize) -> ([u8; 3], [u8; 3]) {
        let latest: [u8; 3] = self.frames[self.count - 1][offset..][..3]
            .try_into()
            .unwrap();
        let mut min = latest;
        let mut max = latest;
        for frame in self.previous() {
            let [b, g, r] = frame[offset..][..3] else {
                unreachable!()
            };
            min = [min[0].min(b), min[1].min(g), min[2].min(r)];
            max = [max[0].max(b), max[1].max(g), max[2].max(r)];
        }
        (min, max)
    }
}

fn stable(min: [u8; 3], max: [u8; 3]) -> bool {
    max[0] - min[0] <= COLOR_RANGE
        && max[1] - min[1] <= COLOR_RANGE
        && max[2] - min[2] <= COLOR_RANGE
}

#[derive(Default)]
pub(crate) struct InkSignature {
    lines: Vec<Vec<(usize, usize, u8, u8)>>,
}

impl InkSignature {
    pub(crate) fn from_lines(original: &BgraImage, lines: &[OcrLine]) -> Self {
        Self::with_budget(original, lines, 4096)
    }

    pub(crate) fn with_budget(original: &BgraImage, lines: &[OcrLine], budget: usize) -> Self {
        let width = original.width as usize;
        let mut signatures = Vec::with_capacity(lines.len());
        let per_line = budget / lines.len().max(1);
        for line in lines {
            let mut samples = Vec::new();
            let x0 = line.x.max(0.0) as usize;
            let y0 = line.y.max(0.0) as usize;
            let x1 = ((line.x + line.width) as usize).min(width);
            let y1 = ((line.y + line.height) as usize).min(original.height as usize);
            let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
            let step = (area.saturating_mul(2) / per_line.max(1)).isqrt().max(3);
            'samples: for y in (y0..y1.saturating_sub(2)).step_by(step) {
                for x in (x0..x1.saturating_sub(2)).step_by(step) {
                    let at = y * width + x;
                    let value = image_luma(original, at);
                    for other in [at + 2, at + 2 * width] {
                        let neighbor = image_luma(original, other);
                        if value.abs_diff(neighbor) >= 60 {
                            if samples.len() == per_line {
                                break 'samples;
                            }
                            samples.push((at, other, value, neighbor));
                        }
                    }
                }
            }
            signatures.push(samples);
        }
        Self { lines: signatures }
    }

    pub(crate) fn appears_in(&self, original: &BgraImage) -> bool {
        !self.lines.is_empty()
            && self.lines.iter().all(|samples| {
                let retained = samples
                    .iter()
                    .filter(|&&(a, b, first, second)| {
                        image_luma(original, a).abs_diff(first) <= COLOR_RANGE
                            && image_luma(original, b).abs_diff(second) <= COLOR_RANGE
                    })
                    .count();
                samples.len() >= 12 && retained * 5 >= samples.len() * 3
            })
    }

    /// Same test against a luma-only copy of an earlier frame (see [`luma_plane`]).
    pub(crate) fn appears_in_luma(&self, plane: &[u8]) -> bool {
        !self.lines.is_empty()
            && self.lines.iter().all(|samples| {
                let retained = samples
                    .iter()
                    .filter(|&&(a, b, first, second)| {
                        plane
                            .get(a)
                            .is_some_and(|v| v.abs_diff(first) <= COLOR_RANGE)
                            && plane
                                .get(b)
                                .is_some_and(|v| v.abs_diff(second) <= COLOR_RANGE)
                    })
                    .count();
                samples.len() >= 12 && retained * 5 >= samples.len() * 3
            })
    }
}

/// One byte of luma per pixel: a quarter of the memory of the frame it was taken from.
pub(crate) fn luma_plane(image: &BgraImage) -> Vec<u8> {
    image
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| luma([pixel[0], pixel[1], pixel[2]]))
        .collect()
}

fn image_luma(image: &BgraImage, pixel: usize) -> u8 {
    let [b, g, r] = image.data[pixel * 4..][..3] else {
        unreachable!()
    };
    luma([b, g, r])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporal_composite_replaces_motion_and_preserves_stationary_pixels() {
        let mut history = History::new();
        let window = Duration::from_millis(375);
        let interval = Duration::from_millis(125);
        for index in 0..4 {
            let mut data = [28, 34, 44, 255].repeat(256);
            data[..4].copy_from_slice(&[250, 250, 250, 255]);
            if index != 1 {
                data[4..8].copy_from_slice(&[190, 220, 230, 255]);
            }
            let image = Arc::new(BgraImage {
                width: 16,
                height: 16,
                data,
            });
            history.push(index * interval, Arc::clone(&image), window);
            assert_eq!(history.ready(window, interval), index == 3);
            if index == 3 {
                let (composite, motion) = history.composite();
                assert_eq!(&composite.data[..8], &[250, 250, 250, 255, 28, 34, 44, 255]);
                assert_eq!(&image.data[4..8], &[190, 220, 230, 255]);
                assert_eq!(motion.tiles, vec![1, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn static_history_returns_identical_bgra_and_full_hd_keeps_four_samples() {
        let mut history = History::new();
        let data = vec![20, 25, 30, 255, 230, 250, 240, 255];
        let image = Arc::new(BgraImage {
            width: 2,
            height: 1,
            data,
        });
        for index in 0..4 {
            history.push(
                Duration::from_millis(index * 125),
                Arc::clone(&image),
                Duration::from_millis(375),
            );
        }
        assert_eq!(history.composite().0.data, image.data);
        assert_eq!(frame_limit(1920 * 1080 * 4), 4);
        assert_eq!(frame_limit(3840 * 2160 * 4), 4);
        assert_eq!(frame_limit(7680 * 4320 * 4), 1);
    }
}
