use super::*;
use std::{collections::HashMap, mem::size_of, ptr::null_mut};
use unicode_normalization::UnicodeNormalization;
use windows_sys::{
    Win32::{Foundation::SIZE, Graphics::Gdi::*},
    w,
};

mod find;

const WIDTH: i32 = 1280;
const HEIGHT: i32 = 720;
const STRIP: i32 = 64;
const HOLD: u64 = 4500;
const PERIOD: u64 = HOLD + 800;
const INTRO: u64 = 2000;
const TYPE_STEP: u64 = 60;
const END: u64 = 60_000;
const LINES: [&str; 8] = [
    "今日はいい天気ですね。",
    "この先の橋は壊れているらしい。",
    "村長に話を聞いてみよう。きっと何か知っているはずだ。",
    "準備はできたか？",
    "北の森には古い遺跡が眠っている。",
    "気をつけて。夜になると魔物が出るから、早めに戻ってきてね。",
    "ありがとう、助かったよ。",
    "この鍵はどこで使うのだろう。",
];

struct Scenario {
    name: &'static str,
    shapes: usize,
    rect: ScreenRect,
    relocate: bool,
    inverted: bool,
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> ScreenRect {
    ScreenRect {
        x,
        y,
        width,
        height,
    }
}

fn line_at(index: usize) -> (&'static str, bool) {
    (
        LINES[index % LINES.len()],
        matches!(index % LINES.len(), 2 | 5),
    )
}

fn scene_text(ms: u64) -> Option<(usize, &'static str)> {
    let offset = ms.checked_sub(INTRO)?;
    let index = (offset / PERIOD) as usize;
    let age = offset % PERIOD;
    if age >= HOLD {
        return None;
    }
    let (line, typed) = line_at(index);
    let text = if typed {
        let bytes = line
            .char_indices()
            .nth((age / TYPE_STEP + 1) as usize)
            .map_or(line.len(), |(at, _)| at);
        &line[..bytes]
    } else {
        line
    };
    Some((index, text))
}

struct Shape {
    x: f64,
    y: f64,
    w: i32,
    h: i32,
    dx: f64,
    dy: f64,
    oval: bool,
    color: [u8; 4],
}

const COLORS: [[u8; 4]; 8] = [
    [0xde, 0xf1, 0xf4, 255],
    [0x6a, 0xc4, 0xe9, 255],
    [0xfa, 0xf9, 0xf8, 255],
    [0xe6, 0xca, 0x8e, 255],
    [0x03, 0xb7, 0xff, 255],
    [0x40, 0x5a, 0x3a, 255],
    [0x49, 0x47, 0xbc, 255],
    [255, 255, 255, 255],
];

fn shapes(count: usize) -> Vec<Shape> {
    let mut seed = 7u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        f64::from((seed >> 32) as u32) / 4_294_967_296.0
    };
    (0..count)
        .map(|index| Shape {
            w: 40 + (random() * 181.0) as i32,
            h: 20 + (random() * 141.0) as i32,
            x: random() * f64::from(WIDTH),
            y: random() * f64::from(HEIGHT),
            color: COLORS[(random() * COLORS.len() as f64) as usize],
            dx: random() * 520.0 - 260.0,
            dy: random() * 240.0 - 120.0,
            oval: index % 3 != 0,
        })
        .collect()
}

fn background(scenario: &Scenario, shapes: &[Shape], at: u64) -> Vec<u8> {
    let crop = scenario.rect;
    let base = if scenario.inverted {
        [236, 239, 244, 255]
    } else {
        [0x3a, 0x30, 0x20, 255]
    };
    let mut pixels = base.repeat((crop.width * crop.height) as usize);
    let seconds = at as f64 / 1000.0;
    for shape in shapes {
        let x = (shape.x + shape.dx * seconds + f64::from(shape.w))
            .rem_euclid(f64::from(WIDTH + shape.w)) as i32
            - shape.w;
        let y = (shape.y + shape.dy * seconds + f64::from(shape.h))
            .rem_euclid(f64::from(HEIGHT + shape.h)) as i32
            - shape.h;
        for row in (y - crop.y).max(0)..(y + shape.h - crop.y).min(crop.height as i32) {
            let local_y = row + crop.y - y;
            let radius = if shape.oval {
                (1.0 - (2.0 * f64::from(local_y) / f64::from(shape.h) - 1.0).powi(2)).sqrt()
            } else {
                1.0
            };
            let inset = ((1.0 - radius) * f64::from(shape.w) / 2.0) as i32;
            let color = if scenario.inverted {
                shape.color.map(|channel| 255 - channel / 3)
            } else {
                shape.color
            };
            let start = (x + inset - crop.x).max(0);
            let end = (x + shape.w - inset - crop.x).min(crop.width as i32);
            if start < end {
                let offset = row as usize * crop.width as usize;
                pixels.as_chunks_mut::<4>().0[offset + start as usize..offset + end as usize]
                    .fill([color[0], color[1], color[2], 255]);
            }
        }
    }
    pixels
}

fn blend(input: u8, ink: u8, alpha: u8) -> u8 {
    ((u16::from(input) * u16::from(255 - alpha) + u16::from(ink) * u16::from(alpha) + 127) / 255)
        as u8
}

struct Glyphs {
    fill: Vec<u8>,
    outline: Vec<u8>,
}

fn draw(text: &str) -> Glyphs {
    draw_at_size(text, 40, 3)
}

fn draw_at_size(text: &str, pixels: i32, border: i32) -> Glyphs {
    let wide: Vec<_> = text.encode_utf16().collect();
    let mut memory = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: WIDTH,
            biHeight: -STRIP,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let fill: Vec<u8> = unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut memory, null_mut(), 0);
        let font = CreateFontW(
            -pixels,
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            0,
            0,
            u32::from(ANTIALIASED_QUALITY),
            0,
            w!("Yu Gothic UI"),
        );
        assert!(!dc.is_null() && !bitmap.is_null() && !memory.is_null() && !font.is_null());
        let previous = SelectObject(dc, bitmap);
        let previous_font = SelectObject(dc, font);
        PatBlt(dc, 0, 0, WIDTH, STRIP, BLACKNESS);
        SetTextColor(dc, 0x00ffffff);
        SetBkMode(dc, TRANSPARENT as i32);
        let mut size = SIZE::default();
        assert_ne!(
            GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size),
            0
        );
        assert_ne!(
            TextOutW(
                dc,
                (WIDTH - size.cx) / 2,
                (STRIP - size.cy) / 2,
                wide.as_ptr(),
                wide.len() as i32
            ),
            0
        );
        assert_ne!(GdiFlush(), 0);
        let pixels = std::slice::from_raw_parts(memory.cast::<u8>(), (WIDTH * STRIP * 4) as usize)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect();
        SelectObject(dc, previous_font);
        SelectObject(dc, previous);
        DeleteObject(font);
        DeleteObject(bitmap);
        DeleteDC(dc);
        pixels
    };
    let mut outline = vec![0; fill.len()];
    for y in border..STRIP - border {
        for x in border..WIDTH - border {
            let at = (y * WIDTH + x) as usize;
            if fill[at] == 0 {
                continue;
            }
            for dy in [-border, 0, border] {
                for dx in [-border, 0, border] {
                    if dx != 0 || dy != 0 {
                        let neighbor = ((y + dy) * WIDTH + x + dx) as usize;
                        outline[neighbor] = outline[neighbor].max(fill[at]);
                    }
                }
            }
        }
    }
    Glyphs { fill, outline }
}

struct Replay<'a> {
    scenario: &'a Scenario,
    origin: Instant,
    now: Instant,
    shapes: Vec<Shape>,
    glyphs: &'a mut HashMap<&'static str, Glyphs>,
    done: Option<(Instant, Result<OcrOutput, OcrError>)>,
    engine: Engine,
}

impl Runtime for Replay<'_> {
    fn now(&self) -> Instant {
        self.now
    }

    fn capture(
        &mut self,
        _: Instant,
        _: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError> {
        let at = (self.now - self.origin).as_millis() as u64;
        if at >= END {
            return Ok(None);
        }
        let crop = self.scenario.rect;
        let mut bgra = background(self.scenario, &self.shapes, at);
        if let Some((index, text)) = scene_text(at) {
            let glyphs = self.glyphs.entry(text).or_insert_with(|| draw(text));
            let center = if self.scenario.relocate && index % 2 == 0 {
                110
            } else {
                HEIGHT - 110
            };
            let top = center - STRIP / 2;
            let ink = if self.scenario.inverted { 0 } else { 255 };
            for y in top.max(crop.y)..(top + STRIP).min(crop.y + crop.height as i32) {
                for x in crop.x..crop.x + crop.width as i32 {
                    let glyph = ((y - top) * WIDTH + x) as usize;
                    let fill = glyphs.fill[glyph];
                    let outline = glyphs.outline[glyph];
                    if fill != 0 || outline != 0 {
                        let pixel = ((y - crop.y) as usize * crop.width as usize
                            + (x - crop.x) as usize)
                            * 4;
                        for channel in &mut bgra[pixel..pixel + 3] {
                            *channel = blend(blend(*channel, 255 - ink, outline), ink, fill);
                        }
                    }
                }
            }
        }
        Ok(Some(RegionFrame {
            rect: crop,
            bgra,
            width: crop.width,
            height: crop.height,
            captured_at: self.now,
        }))
    }

    fn poll(&mut self) -> Result<Result<OcrOutput, OcrError>, mpsc::TryRecvError> {
        if self.done.as_ref().is_some_and(|(at, _)| self.now >= *at) {
            Ok(self.done.take().unwrap().1)
        } else {
            Err(mpsc::TryRecvError::Empty)
        }
    }

    fn submit(&mut self, image: BgraImage) -> Result<(), OcrError> {
        let start = Instant::now();
        let result = st_ocr::recognize(image, &self.engine, Arc::new(AtomicBool::new(false)));
        self.done = Some((self.now + start.elapsed(), result));
        Ok(())
    }

    fn wait_until(&mut self, deadline: Instant) {
        self.now = self
            .done
            .as_ref()
            .map_or(deadline, |(at, _)| deadline.min(*at))
            .max(self.now);
    }
}

fn japanese() -> Engine {
    let tag = st_ocr::windows_languages()
        .into_iter()
        .find(|language| language.tag == "ja" || language.tag.starts_with("ja-"))
        .expect("Japanese Windows OCR is required")
        .tag;
    Engine::Windows {
        language: Some(tag),
    }
}

#[test]
#[ignore = "uses the installed Windows Japanese OCR engine with generated BGRA images"]
fn replay_subtitles() {
    let engine = japanese();
    let tight = rect(140, 535, 1000, 150);
    let lower = rect(0, 360, 1280, 360);
    let scenarios = [
        Scenario {
            name: "static/tight",
            shapes: 0,
            rect: tight,
            relocate: false,
            inverted: false,
        },
        Scenario {
            name: "moving/tight",
            shapes: 14,
            rect: tight,
            relocate: false,
            inverted: false,
        },
        Scenario {
            name: "busy/tight",
            shapes: 40,
            rect: tight,
            relocate: false,
            inverted: false,
        },
        Scenario {
            name: "moving/lower",
            shapes: 14,
            rect: lower,
            relocate: false,
            inverted: false,
        },
        Scenario {
            name: "busy/lower",
            shapes: 40,
            rect: lower,
            relocate: false,
            inverted: false,
        },
        Scenario {
            name: "moving/relocate",
            shapes: 14,
            rect: rect(0, 0, 1280, 720),
            relocate: true,
            inverted: false,
        },
        Scenario {
            name: "moving/inverted",
            shapes: 14,
            rect: tight,
            relocate: false,
            inverted: true,
        },
    ];
    let mut glyphs = HashMap::new();
    println!(
        "scenario | actual | new events | exact | exact with punctuation width | median ms | max ms | OCR | unexplained"
    );
    let mut failed = Vec::new();
    for (case, scenario) in scenarios.into_iter().enumerate() {
        let origin = Instant::now();
        let mut runtime = Replay {
            scenario: &scenario,
            origin,
            now: origin,
            shapes: shapes(scenario.shapes),
            glyphs: &mut glyphs,
            done: None,
            engine: engine.clone(),
        };
        let control = Control::default();
        let mut events = Vec::new();
        run(
            &mut runtime,
            Thresholds::default(),
            false,
            &control,
            |now, event| events.push((now, event)),
        );
        let actual = (END - INTRO).div_ceil(PERIOD) as usize;
        let (mut new, mut unexplained) = (0, 0);
        let mut exact = vec![None; actual];
        let mut literal = vec![false; actual];
        for (now, event) in events {
            let utterance = match event {
                WatchEvent::Utterance(utterance) => utterance,
                WatchEvent::Failed(error) => panic!("{}: {error}", scenario.name),
                _ => continue,
            };
            new += usize::from(utterance.revision == 0);
            let capture = (utterance.captured_at - origin).as_millis() as u64;
            let text: String = utterance
                .text
                .nfkc()
                .filter(|c| !c.is_whitespace())
                .collect();
            let Some((index, shown)) = scene_text(capture) else {
                unexplained += 1;
                if unexplained <= 3 {
                    println!(
                        "  {} at {capture} ms outside subtitle: {text}",
                        scenario.name
                    );
                }
                continue;
            };
            if text.chars().eq(line_at(index).0.nfkc()) {
                literal[index] |= utterance
                    .text
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .eq(line_at(index).0.chars());
                let full = INTRO
                    + index as u64 * PERIOD
                    + if line_at(index).1 {
                        (text.chars().count() - 1) as u64 * TYPE_STEP
                    } else {
                        0
                    };
                exact[index]
                    .get_or_insert(((now - origin).as_millis() as u64).saturating_sub(full));
            } else if !text.chars().eq(shown.nfkc()) {
                unexplained += 1;
                if unexplained <= 3 {
                    println!(
                        "  {} at {capture} ms OCR mismatch: {text} (shown: {shown})",
                        scenario.name
                    );
                }
            }
        }
        let mut delays: Vec<_> = exact.into_iter().flatten().collect();
        delays.sort_unstable();
        let median = if delays.is_empty() {
            0
        } else {
            (delays[delays.len() / 2] + delays[(delays.len() - 1) / 2]) / 2
        };
        let max = delays.last().copied().unwrap_or(0);
        println!(
            "{} | {actual} | {new} | {} | {} | {median} | {max} | {} | {unexplained}",
            scenario.name,
            delays.len(),
            literal.into_iter().filter(|&value| value).count(),
            control.ocr_attempts.load(Ordering::Relaxed)
        );
        if case < 5
            && (new.abs_diff(actual) > 1
                || delays.len() * 10 < actual * 9
                || unexplained > 0
                || median > if case == 0 { 600 } else { 900 }
                || max > 2000)
        {
            failed.push(scenario.name);
        }
    }
    assert!(
        failed.is_empty(),
        "acceptance thresholds missed: {failed:?}"
    );
}
