//! 在自己的測試視窗顯示台詞，或用 --rect x,y,w,h 監看指定的範圍。

#[cfg(not(windows))]
fn main() {
    eprintln!("watch_smoke requires Windows");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows::run()
}

#[cfg(windows)]
mod windows {
    use st_ocr::{Engine, windows_languages};
    use st_platform::ScreenRect;
    use st_watch::{Thresholds, WatchEvent, WatchOptions, WatchStats};
    use std::cell::RefCell;
    use std::error::Error;
    use std::io;
    use std::ptr::null_mut;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use windows_sys::w;

    const RUN_FOR: Duration = Duration::from_secs(12);
    const USAGE: &str = "watch_smoke [--rect x,y,w,h]";

    thread_local! {
        static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    pub(super) fn run() -> Result<(), Box<dyn Error>> {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let supplied = parse_rect()?;
        let fixture = supplied.is_none().then(Fixture::new).transpose()?;
        let rect = fixture
            .as_ref()
            .map(|fixture| fixture.rect)
            .or(supplied)
            .unwrap();

        let installed = windows_languages();
        let language = ["ja", "zh-Hant", "zh-Hans", "en"]
            .into_iter()
            .find_map(|prefix| installed.iter().find(|lang| lang.tag.starts_with(prefix)))
            .or_else(|| installed.first())
            .ok_or(st_ocr::OcrError::NoLanguage)?;
        let lines = if language.tag.starts_with("ja") {
            [
                "橋の向こうで待っていて。",
                "合図が聞こえたら先に進もう。",
                "この先にはまだ誰もいない。",
            ]
        } else if language.tag.starts_with("zh") {
            [
                "請在橋的另一側等我。",
                "聽到信號後就先出發。",
                "前面的街道空無一人。",
            ]
        } else {
            [
                "Wait for me beyond the bridge.",
                "Go ahead when you hear the signal.",
                "The streets ahead are empty.",
            ]
        };

        println!("ROI {rect:?}, Windows OCR {}", language.tag);
        let start = Instant::now();
        let failed = Arc::new(AtomicBool::new(false));
        let watch = st_watch::start(
            WatchOptions {
                rect,
                ocr: Engine::Windows {
                    language: Some(language.tag.clone()),
                },
                thresholds: Thresholds::default(),
                find_subtitles: false,
            },
            {
                let failed = Arc::clone(&failed);
                move |event| match event {
                    WatchEvent::Utterance(line) => println!(
                        "{:>5} ms  utterance {}.{}  {:?}",
                        line.captured_at
                            .saturating_duration_since(start)
                            .as_millis(),
                        line.seq,
                        line.revision,
                        line.text,
                    ),
                    WatchEvent::Cleared { seq } => println!("cleared {seq}"),
                    WatchEvent::Paused(reason) => println!("paused: {reason}"),
                    WatchEvent::Resumed => println!("resumed"),
                    WatchEvent::Failed(error) => {
                        eprintln!("failed: {error}");
                        failed.store(true, Ordering::Release);
                    }
                }
            },
        )?;
        let mut prior_stats = WatchStats::default();
        let mut prior_sample = start;
        let mut prior_cpu = cpu_ticks()?;
        while start.elapsed() < RUN_FOR && !failed.load(Ordering::Acquire) {
            if let Some(fixture) = &fixture {
                fixture.display(script(start.elapsed().as_millis(), lines));
            }
            pump_messages();
            let elapsed = prior_sample.elapsed();
            if elapsed >= Duration::from_secs(1) {
                let now = Instant::now();
                let stats = watch.stats();
                let cpu = cpu_ticks()?;
                let secs = elapsed.as_secs_f64();
                println!(
                    "{:>4.1}s  capture {:>4.1}/s  OCR {:>4.1}/s  process CPU {:>5.2}% of one core",
                    now.duration_since(start).as_secs_f64(),
                    (stats.captured_frames - prior_stats.captured_frames) as f64 / secs,
                    (stats.ocr_attempts - prior_stats.ocr_attempts) as f64 / secs,
                    (cpu - prior_cpu) as f64 / (secs * 100_000.0),
                );
                prior_stats = stats;
                prior_cpu = cpu;
                prior_sample = now;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let stats = watch.stats();
        let stop_started = Instant::now();
        watch.stop();
        println!(
            "total {} captures, {} OCR attempts; stop {:.1} ms",
            stats.captured_frames,
            stats.ocr_attempts,
            stop_started.elapsed().as_secs_f64() * 1000.0,
        );
        if failed.load(Ordering::Acquire) || stats.captured_frames == 0 {
            return Err(io::Error::other("watch_smoke did not complete with frames").into());
        }
        Ok(())
    }

    fn parse_rect() -> Result<Option<ScreenRect>, Box<dyn Error>> {
        let mut args = std::env::args().skip(1);
        let Some(flag) = args.next() else {
            return Ok(None);
        };
        let text = args.next().ok_or(USAGE)?;
        let values: Vec<_> = text.split(',').collect();
        let [x, y, width, height] = values.as_slice() else {
            return Err(USAGE.into());
        };
        if flag != "--rect" || args.next().is_some() {
            return Err(USAGE.into());
        }
        Ok(Some(ScreenRect {
            x: x.parse()?,
            y: y.parse()?,
            width: width.parse()?,
            height: height.parse()?,
        }))
    }

    fn script(at: u128, [first, second, third]: [&str; 3]) -> &str {
        match at {
            0..500 => "",
            500..3100 => prefix(first, 1 + ((at - 500) / 60) as usize),
            3100..4500 => second,
            4500..5600 => "",
            5600..7000 => second,
            7000..8200 => prefix(third, 5),
            8200..10_000 => third,
            _ => "",
        }
    }

    fn prefix(text: &str, chars: usize) -> &str {
        &text[..text
            .char_indices()
            .nth(chars)
            .map_or(text.len(), |(offset, _)| offset)]
    }

    struct Fixture {
        window: HWND,
        rect: ScreenRect,
    }

    impl Fixture {
        fn new() -> io::Result<Self> {
            unsafe {
                let instance = GetModuleHandleW(null_mut());
                let class = w!("PiculetWatchSmokeFixture");
                let def = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(draw),
                    ..Default::default()
                };
                if RegisterClassW(&def) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let screen_width = GetSystemMetrics(SM_CXSCREEN);
                let screen_height = GetSystemMetrics(SM_CYSCREEN);
                let width = screen_width.min(1920);
                let height = screen_height.min(240);
                let rect = ScreenRect {
                    x: (screen_width - width) / 2,
                    y: (screen_height - height) / 2,
                    width: width as u32,
                    height: height as u32,
                };
                let window = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT,
                    class,
                    w!("Piculet Watch Smoke"),
                    WS_POPUP,
                    rect.x,
                    rect.y,
                    width,
                    height,
                    null_mut(),
                    null_mut(),
                    instance,
                    null_mut(),
                );
                if window.is_null() {
                    return Err(io::Error::last_os_error());
                }
                ShowWindow(window, SW_SHOWNOACTIVATE);
                UpdateWindow(window);
                Ok(Self { window, rect })
            }
        }

        fn display(&self, next: &str) {
            let changed = TEXT.with_borrow_mut(|text| {
                if text == next {
                    return false;
                }
                next.clone_into(text);
                true
            });
            if changed {
                unsafe {
                    InvalidateRect(self.window, null_mut(), 0);
                    UpdateWindow(self.window);
                }
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.window) };
        }
    }

    unsafe extern "system" fn draw(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message != WM_PAINT {
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(window, &mut paint);
            let background = CreateSolidBrush(0x00222222);
            FillRect(dc, &paint.rcPaint, background);
            DeleteObject(background);
            let font = CreateFontW(
                -36,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                ANTIALIASED_QUALITY as u32,
                0,
                w!("Yu Gothic UI"),
            );
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00ffffff);
            TEXT.with_borrow(|text| {
                let wide: Vec<_> = text.encode_utf16().collect();
                TextOutW(dc, 36, 92, wide.as_ptr(), wide.len() as i32);
            });
            SelectObject(dc, old);
            DeleteObject(font);
            EndPaint(window, &paint);
        }
        0
    }

    fn pump_messages() {
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    fn cpu_ticks() -> io::Result<u64> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime);
        Ok(ticks(kernel) + ticks(user))
    }
}
