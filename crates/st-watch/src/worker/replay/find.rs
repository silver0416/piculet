use super::*;
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

const NOTIFICATION: &str = "薬草を手に入れた";
const HUD: [(&str, i32, i32); 3] = [
    ("HP 120/120", 105, 55),
    ("北の森で村長を探す", 1090, 55),
    ("Ａ 決定　Ｂ 戻る", 1140, 680),
];

struct Cue {
    start: u64,
    hold: u64,
    text: &'static str,
    typing: bool,
    top: bool,
}

impl Cue {
    fn full_at(&self) -> u64 {
        self.start
            + if self.typing {
                (self.text.chars().count() as u64 - 1) * TYPE_STEP
            } else {
                0
            }
    }

    fn at(&self, time: u64) -> Option<&str> {
        let elapsed = time.checked_sub(self.start)?;
        if elapsed >= self.hold {
            return None;
        }
        let bytes = if self.typing {
            self.text
                .char_indices()
                .nth((elapsed / TYPE_STEP + 1) as usize)
                .map_or(self.text.len(), |(byte, _)| byte)
        } else {
            self.text.len()
        };
        Some(&self.text[..bytes])
    }
}

fn moving_dialogue() -> Vec<Cue> {
    (0..12)
        .map(|index| {
            let (text, typing) = line_at(index);
            Cue {
                start: index as u64 * PERIOD + if index >= 7 { 2400 } else { 0 },
                hold: HOLD,
                text,
                typing,
                top: matches!(index, 3 | 6 | 9),
            }
        })
        .collect()
}

fn long_dialogue() -> Vec<Cue> {
    [(0, HOLD), (5300, HOLD), (10_600, 40_000), (51_400, HOLD)]
        .into_iter()
        .enumerate()
        .map(|(index, (start, hold))| Cue {
            start,
            hold,
            text: LINES[index],
            typing: false,
            top: false,
        })
        .collect()
}

const OVERLAP: [(u64, u64); 2] = [(17_300, 19_300), (43_900, 45_900)];
const ALONE: (u64, u64) = (36_700, 38_700);

struct HudReplay {
    start: Instant,
    now: Instant,
    engine: Engine,
    shapes: Vec<Shape>,
    glyphs: HashMap<(String, i32), Glyphs>,
    cues: Vec<Cue>,
    notifications: bool,
    end: u64,
    scale: u32,
    pending: Option<(Instant, Result<OcrOutput, OcrError>)>,
    last_submit: Option<Instant>,
    ocr_times: Vec<Duration>,
    render_cpu: Duration,
}

impl HudReplay {
    fn new(cues: Vec<Cue>, notifications: bool, end: u64, scale: u32, engine: Engine) -> Self {
        let start = Instant::now();
        Self {
            start,
            now: start,
            engine,
            shapes: shapes(14),
            glyphs: HashMap::new(),
            cues,
            notifications,
            end,
            scale,
            pending: None,
            last_submit: None,
            ocr_times: Vec::new(),
            render_cpu: Duration::ZERO,
        }
    }

    fn render(&mut self, at: u64) -> BgraImage {
        let scene = Scenario {
            name: "HUD",
            shapes: self.shapes.len(),
            rect: rect(0, 0, WIDTH as u32, HEIGHT as u32),
            relocate: false,
            inverted: false,
        };
        let mut data = background(&scene, &self.shapes, at);
        for (text, x, y) in HUD {
            paint(&mut data, &mut self.glyphs, text, x, y, 24);
        }
        let seconds = 225 - at / 1000;
        let timer = format!("{:02}:{:02}", seconds / 60, seconds % 60);
        paint(&mut data, &mut self.glyphs, &timer, WIDTH / 2, 50, 26);
        if let Some((cue, text)) = self
            .cues
            .iter()
            .find_map(|cue| cue.at(at).map(|text| (cue, text)))
        {
            let y = if cue.top { 160 } else { HEIGHT - 110 };
            paint(&mut data, &mut self.glyphs, text, WIDTH / 2, y, 40);
        }
        if self.notifications
            && OVERLAP
                .into_iter()
                .chain([ALONE])
                .any(|(a, b)| (a..b).contains(&at))
        {
            paint(&mut data, &mut self.glyphs, NOTIFICATION, 1080, 335, 24);
        }
        if self.scale > 1 {
            data = magnify(&data, self.scale as usize);
        }
        BgraImage {
            data,
            width: WIDTH as u32 * self.scale,
            height: HEIGHT as u32 * self.scale,
        }
    }
}

impl Runtime for HudReplay {
    fn now(&self) -> Instant {
        self.now
    }

    fn capture(
        &mut self,
        _: Instant,
        _: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError> {
        let at = (self.now - self.start).as_millis() as u64;
        if at >= self.end {
            return Ok(None);
        }
        let cpu = process_cpu();
        let image = self.render(at);
        self.render_cpu += process_cpu() - cpu;
        Ok(Some(RegionFrame {
            rect: rect(0, 0, image.width, image.height),
            bgra: image.data,
            width: image.width,
            height: image.height,
            captured_at: self.now,
        }))
    }

    fn poll(&mut self) -> Result<Result<OcrOutput, OcrError>, mpsc::TryRecvError> {
        if self
            .pending
            .as_ref()
            .is_some_and(|(ready, _)| *ready <= self.now)
        {
            Ok(self.pending.take().unwrap().1)
        } else {
            Err(mpsc::TryRecvError::Empty)
        }
    }

    fn submit(&mut self, image: BgraImage) -> Result<(), OcrError> {
        if let Some(last) = self.last_submit.replace(self.now) {
            assert!(self.now - last >= MIN_READ_INTERVAL);
        }
        let start = Instant::now();
        let result = st_ocr::recognize(image, &self.engine, Arc::new(AtomicBool::new(false)));
        let elapsed = start.elapsed();
        self.ocr_times.push(elapsed);
        self.pending = Some((self.now + elapsed, result));
        Ok(())
    }

    fn wait_until(&mut self, deadline: Instant) {
        self.now = self
            .pending
            .as_ref()
            .map_or(deadline, |(ready, _)| deadline.min(*ready))
            .max(self.now);
    }
}

fn magnify(source: &[u8], scale: usize) -> Vec<u8> {
    let mut output = Vec::with_capacity(source.len() * scale * scale);
    let width = WIDTH as usize * 4;
    let mut row = Vec::with_capacity(width * scale);
    for source in source.chunks_exact(width) {
        row.clear();
        for pixel in source.as_chunks::<4>().0 {
            for _ in 0..scale {
                row.extend_from_slice(pixel);
            }
        }
        for _ in 0..scale {
            output.extend_from_slice(&row);
        }
    }
    output
}

fn paint(
    pixels: &mut [u8],
    glyphs: &mut HashMap<(String, i32), Glyphs>,
    text: &str,
    cx: i32,
    cy: i32,
    size: i32,
) {
    let glyph = glyphs
        .entry((text.to_owned(), size))
        .or_insert_with(|| draw_at_size(text, size, if size >= 40 { 3 } else { 2 }));
    let top = cy - STRIP / 2;
    let left = cx - WIDTH / 2;
    for y in top.max(0)..(top + STRIP).min(HEIGHT) {
        for x in left.max(0)..(left + WIDTH).min(WIDTH) {
            let source = ((y - top) * WIDTH + x - left) as usize;
            let (ink, outline) = (glyph.fill[source], glyph.outline[source]);
            if ink != 0 || outline != 0 {
                let at = ((y * WIDTH + x) * 4) as usize;
                for channel in &mut pixels[at..at + 3] {
                    *channel = blend(blend(*channel, 0, outline), 255, ink);
                }
            }
        }
    }
}

fn process_cpu() -> Duration {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    assert_ne!(
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        },
        0
    );
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn transcription(text: &str) -> String {
    text.nfkc().filter(|c| !c.is_whitespace()).collect()
}

struct Delivered {
    sent: Duration,
    captured: Duration,
    text: String,
    lines: Vec<st_ocr::OcrLine>,
    seq: u64,
    revision: u32,
}

fn play(runtime: &mut HudReplay) -> (Vec<Delivered>, Duration) {
    let control = Control::default();
    let start = runtime.start;
    let mut events = Vec::new();
    let cpu = process_cpu();
    run(
        runtime,
        Thresholds::default(),
        true,
        &control,
        |now, event| match event {
            WatchEvent::Utterance(utterance) => events.push(Delivered {
                sent: now - start,
                captured: utterance.captured_at - start,
                text: utterance.text,
                lines: utterance.lines,
                seq: utterance.seq,
                revision: utterance.revision,
            }),
            WatchEvent::Failed(error) => panic!("{error}"),
            _ => {}
        },
    );
    (
        events,
        (process_cpu() - cpu).saturating_sub(runtime.render_cpu),
    )
}

fn median(times: &mut [u64]) -> u64 {
    times.sort_unstable();
    if times.is_empty() {
        0
    } else {
        (times[(times.len() - 1) / 2] + times[times.len() / 2]) / 2
    }
}

fn assess(name: &str, runtime: &mut HudReplay) -> bool {
    let (events, _) = play(runtime);
    let expected = runtime
        .cues
        .iter()
        .filter(|cue| cue.start != 0 && cue.full_at() < runtime.end)
        .count();
    let mut exact = vec![None; runtime.cues.len()];
    let (mut sequences, mut interface, mut alone, mut overlap, mut startup) = (0usize, 0, 0, 0, 0);
    for utterance in events {
        let at = utterance.captured.as_millis() as u64;
        let text = transcription(&utterance.text);
        if text.contains(NOTIFICATION) {
            if runtime.cues.iter().any(|cue| cue.at(at).is_some()) {
                overlap += 1;
            } else {
                alone += 1;
            }
            continue;
        }
        if HUD
            .iter()
            .any(|(label, _, _)| text.contains(&transcription(label)))
            || utterance
                .lines
                .iter()
                .any(|line| line.y < 80.0 || line.y > 650.0)
        {
            interface += 1;
        }
        sequences += usize::from(utterance.revision == 0);
        startup += usize::from(runtime.cues[0].at(at).is_some());
        if let Some((index, cue)) = runtime
            .cues
            .iter()
            .enumerate()
            .find(|(_, cue)| cue.start > 0 && cue.at(at).is_some())
            && text == transcription(cue.text)
        {
            exact[index]
                .get_or_insert((utterance.sent.as_millis() as u64).saturating_sub(cue.full_at()));
        } else {
            println!(
                "  {name} OCR at {at} ms seq {} revision {}: {text}",
                utterance.seq, utterance.revision
            );
        }
    }
    let mut delays: Vec<_> = exact.into_iter().flatten().collect();
    let p50 = median(&mut delays);
    let max = delays.last().copied().unwrap_or_default();
    println!(
        "{name} | {expected} | {sequences} | {} | {p50} | {max} | {} | {interface} | {alone} | {overlap} | {startup}",
        delays.len(),
        runtime.ocr_times.len()
    );
    sequences.abs_diff(expected) <= 1
        && delays.len() * 10 >= expected * 9
        && p50 <= 1000
        && interface == 0
        && overlap == 0
        && startup == 0
}

#[test]
#[ignore = "uses Windows Japanese OCR on generated full-screen game frames"]
fn replay_find_subtitles() {
    println!(
        "scene | expected | new | exact | median ms | max ms | OCR | HUD/timer | item alone | item over subtitle | startup"
    );
    let mut animated = HudReplay::new(moving_dialogue(), true, END, 1, japanese());
    let mut long = HudReplay::new(long_dialogue(), false, 57_000, 1, japanese());
    let animated_passed = assess("full frame / moving", &mut animated);
    let long_passed = assess("full frame / 40 s hold", &mut long);
    assert!(
        animated_passed && long_passed,
        "wide replay acceptance thresholds missed"
    );
}

#[test]
#[ignore = "benchmarks the Windows OCR engine and optional locally installed Paddle models"]
fn replay_find_cost() {
    for scale in [2, 3] {
        let span = 15_000;
        let mut runtime = HudReplay::new(moving_dialogue(), true, span, scale, japanese());
        let (_, cpu) = play(&mut runtime);
        let mut times: Vec<_> = runtime
            .ocr_times
            .iter()
            .map(|time| time.as_millis() as u64)
            .collect();
        assert!(!times.is_empty());
        let p50 = median(&mut times);
        let (width, height) = (WIDTH as u32 * scale, HEIGHT as u32 * scale);
        println!(
            "Windows {width}x{height}: OCR {} times, median {p50} ms, max {} ms, pipeline CPU {:.3} s / {span} ms ({:.1}% of one logical core)",
            times.len(),
            times.last().unwrap(),
            cpu.as_secs_f64(),
            cpu.as_secs_f64() * 100_000.0 / span as f64
        );
        if let Some(path) = std::env::var_os("ST_WATCH_PADDLE_MODELS") {
            let engine = Engine::Paddle {
                models_dir: path.into(),
            };
            let input = runtime.render(17_750);
            let mut times = Vec::new();
            for _ in 0..6 {
                let image = input.clone();
                let before = Instant::now();
                let output = st_ocr::recognize(image, &engine, Arc::new(AtomicBool::new(false)))
                    .expect("Paddle OCR");
                times.push(before.elapsed().as_millis() as u64);
                assert!(!output.lines.is_empty());
            }
            let first = times.remove(0);
            let p50 = median(&mut times);
            println!(
                "Paddle {width}x{height}: first {first} ms, 5 subsequent runs median {p50} ms, max {} ms",
                times.last().unwrap()
            );
        }
    }
}
