//! Run with an unlocked Windows desktop.
//! cargo run -p st-platform --example smoke -- [output.jpg]
//! cargo run -p st-platform --example smoke -- --verify-exclusion
//! cargo run -p st-platform --example smoke -- --verify-service
//! cargo run -p st-platform --example smoke -- --verify-update
//! cargo run -p st-platform --example smoke -- --region
//! Captures are written under target/smoke by default.
//! The automated checks briefly move the pointer to click their own test windows.

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This example requires Windows.");
}

#[cfg(windows)]
mod windows {
    use image::Rgb;
    use st_platform::*;
    use std::io;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmFlush, DwmGetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use windows_sys::w;

    type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
    const TIMEOUT: Duration = Duration::from_secs(2);
    const PNG: CaptureOptions = CaptureOptions {
        max_edge: 0,
        jpeg_quality: 0,
        keep_pixels: false,
    };
    const TEST_CLASS: *const u16 = w!("Piculet.CaptureSmokeWindow");
    const CLICKED: *const u16 = w!("Piculet.CaptureSmokeClicked");

    pub fn run() -> Result {
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let arg = std::env::args_os().nth(1);
        match arg.as_deref().and_then(|arg| arg.to_str()) {
            Some("--verify-exclusion") => verify_exclusion(),
            Some("--verify-service") => verify_service(),
            Some("--verify-update") => verify_update(),
            Some("--region") => region_smoke(),
            Some("--signal") => {
                assert!(
                    acquire_single_instance().is_none(),
                    "child acquired the parent's lock"
                );
                assert!(
                    signal_existing_instance(),
                    "child could not notify the parent"
                );
                Ok(())
            }
            _ => smoke(
                arg.map(PathBuf::from)
                    .unwrap_or_else(|| "target/smoke/piculet-smoke.jpg".into()),
            ),
        }
    }

    fn region_smoke() -> Result {
        let Some(pick) = select_region("拖曳以選取擷取範圍", Some(&PNG))? else {
            println!("Region selection cancelled.");
            return Ok(());
        };
        let shot = pick
            .screenshot
            .ok_or("region picker did not return a screenshot")?;
        let rect = pick.rect;
        let path =
            PathBuf::from("target/smoke").join(format!("region-smoke-{}.png", std::process::id()));
        std::fs::create_dir_all(path.parent().expect("region smoke output directory"))?;
        std::fs::write(&path, shot.bytes)?;
        println!(
            "Region ({}, {}) {} × {}. Saved to {}.",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            path.display()
        );
        Ok(())
    }

    fn smoke(path: PathBuf) -> Result {
        let _instance = acquire_single_instance().ok_or("Piculet is already running")?;
        let (service, events) = SystemService::start("Piculet Smoke")?;
        let started = Instant::now();
        let shot = capture_cursor_monitor(&CaptureOptions {
            max_edge: 1440,
            jpeg_quality: 85,
            keep_pixels: false,
        })?;
        let elapsed = started.elapsed();
        let image = image::load_from_memory_with_format(&shot.bytes, image::ImageFormat::Jpeg)?;
        assert_eq!((image.width(), image.height()), (shot.width, shot.height));
        assert_eq!(shot.mime, "image/jpeg");
        assert_eq!(
            shot.width.max(shot.height),
            1440.min(shot.monitor.bounds.width.max(shot.monitor.bounds.height))
        );
        if let Some(folder) = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&path, &shot.bytes)?;
        println!("Monitor: {:?}", shot.monitor);
        println!(
            "Saved {}x{} JPEG to {} in {:.1?}",
            shot.width,
            shot.height,
            path.display(),
            elapsed
        );

        let key: Hotkey = "Ctrl+Shift+Space".parse()?;
        let custom: Hotkey = "Ctrl+Alt+Shift+F13".parse()?;
        service.set_hotkey(key)?;
        for result in service.set_custom_hotkeys(&[custom]) {
            result?;
        }
        println!("Press {key} or the custom shortcut {custom} in the next 10 seconds.");
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            match wait_event(&events, remaining) {
                Ok(SystemEvent::HotkeyPressed) => {
                    println!("Received HotkeyPressed");
                    return Ok(());
                }
                Ok(SystemEvent::CustomHotkeyPressed(key)) => {
                    assert_eq!(key, custom);
                    println!("Received CustomHotkeyPressed({key})");
                    return Ok(());
                }
                Ok(SystemEvent::Quit) => break,
                Ok(event) => println!("Received {event:?}"),
                Err(error) => return Err(error),
            }
        }
        Err("smoke finished without receiving a shortcut event".into())
    }

    fn verify_service() -> Result {
        let instance = acquire_single_instance().ok_or("Piculet is already running")?;
        let (service, events) = SystemService::start("Piculet Smoke")?;
        service.set_tooltip("Piculet Smoke | Ctrl+Alt+Shift+F8");
        let original: Hotkey = "Ctrl+Alt+Shift+F8".parse()?;
        let replacement: Hotkey = "Ctrl+Alt+Shift+F9".parse()?;
        let region: Hotkey = "Ctrl+Alt+Shift+F7".parse()?;
        let next_region: Hotkey = "Ctrl+Alt+Shift+F10".parse()?;
        service.set_hotkey(original)?;
        service.set_hotkey(original)?;
        service.set_region_hotkey(Some(region))?;
        assert_eq!(
            service.set_region_hotkey(Some(original)),
            Err(PlatformError::HotkeyInUse(original.to_string()))
        );
        assert_eq!(
            service.set_hotkey(region),
            Err(PlatformError::HotkeyInUse(region.to_string()))
        );
        press(&[VK_CONTROL, VK_MENU, VK_SHIFT, VK_F7])?;
        expect_event(&events, SystemEvent::RegionHotkeyPressed)?;
        service.set_region_hotkey(Some(next_region))?;
        drop(ThreadHotkey::register(
            MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            VK_F7,
        )?);
        press(&[VK_CONTROL, VK_MENU, VK_SHIFT, VK_F10])?;
        expect_event(&events, SystemEvent::RegionHotkeyPressed)?;
        service.set_region_hotkey(None)?;
        drop(ThreadHotkey::register(
            MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            VK_F10,
        )?);
        println!("Region hotkey registered, routed, replaced, and cleared independently.");
        {
            let _occupied = ThreadHotkey::register(MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_F9)?;
            assert_eq!(
                service.set_hotkey(replacement),
                Err(PlatformError::HotkeyInUse(replacement.to_string()))
            );
            press(&[VK_CONTROL, VK_MENU, VK_SHIFT, VK_F8])?;
            expect_event(&events, SystemEvent::HotkeyPressed)?;
        }
        service.set_hotkey(replacement)?;
        let old_binding = ThreadHotkey::register(MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_F8)?;
        press(&[VK_CONTROL, VK_MENU, VK_SHIFT, VK_F9])?;
        expect_event(&events, SystemEvent::HotkeyPressed)?;
        service.clear_hotkey();
        drop(ThreadHotkey::register(
            MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            VK_F9,
        )?);
        drop(old_binding);

        assert!(service.set_escape_hotkey(true));
        press(&[VK_ESCAPE])?;
        expect_event(&events, SystemEvent::EscapePressed)?;
        assert!(service.set_escape_hotkey(false));
        drop(ThreadHotkey::register(0, VK_ESCAPE)?);

        let layout = unsafe { GetKeyboardLayout(0) };
        if unsafe {
            VkKeyScanExW(u16::from(b'+'), layout) == 0x01bb
                && VkKeyScanExW(u16::from(b'!'), layout) == 0x0131
        } {
            assert_eq!(
                Hotkey::from_gpui(true, false, false, false, "+"),
                "Ctrl+Shift+Equals".parse().ok()
            );
            assert_eq!(
                Hotkey::from_gpui(true, false, false, false, "!"),
                "Ctrl+Shift+1".parse().ok()
            );
            println!("Recovered Shift from layout-translated GPUI '+' and '!'.");
        }

        verify_tray(&events)?;

        let child = std::process::Command::new(std::env::current_exe()?)
            .arg("--signal")
            .status()?;
        assert!(child.success(), "second process could not signal the first");
        expect_event(&events, SystemEvent::OpenSettings)?;

        service.shutdown();
        service.shutdown();
        assert!(events.is_closed());
        assert!(!signal_existing_instance());
        drop(instance);
        assert!(
            acquire_single_instance().is_some(),
            "named mutex was not released"
        );
        println!(
            "Passed tray callbacks, menu selection and TaskbarCreated recovery, hotkey conflict rollback and replacement, Esc, and cross-process notification."
        );
        Ok(())
    }

    fn verify_update() -> Result {
        let (service, events) = SystemService::start("Piculet Smoke")?;
        service.set_update(Some("1.2.3"));
        service.notify("Update available", "Piculet v1.2.3");
        let mut hwnd = null_mut();
        loop {
            hwnd = unsafe {
                FindWindowExW(null_mut(), hwnd, w!("Piculet.SystemService"), w!("Piculet"))
            };
            if hwnd.is_null() {
                return Err("test service window was not found".into());
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid == std::process::id() {
                break;
            }
        }
        assert_ne!(
            unsafe { PostMessageW(hwnd, WM_APP + 2, 0, NIN_BALLOONUSERCLICK as isize) },
            0
        );
        expect_event(&events, SystemEvent::OpenUpdate)?;
        service.set_update(None);
        service.shutdown();
        println!("Sent the tray update notification and verified its click callback.");
        Ok(())
    }

    fn verify_tray(events: &async_channel::Receiver<SystemEvent>) -> Result {
        const TRAY_CALLBACK: u32 = WM_APP + 2;
        let hwnd = unsafe { FindWindowW(w!("Piculet.SystemService"), w!("Piculet")) };
        assert!(!hwnd.is_null());
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_TIP | NIF_SHOWTIP,
            ..Default::default()
        };
        let tooltip: Vec<_> = "Piculet Smoke".encode_utf16().collect();
        data.szTip[..tooltip.len()].copy_from_slice(&tooltip);
        unsafe {
            assert_ne!(
                Shell_NotifyIconW(NIM_DELETE, &data),
                0,
                "tray icon did not exist"
            );
            assert_eq!(
                Shell_NotifyIconW(NIM_MODIFY, &data),
                0,
                "tray icon was still present"
            );
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            assert_ne!(taskbar_created, 0);
            assert_ne!(
                SendMessageTimeoutW(
                    hwnd,
                    taskbar_created,
                    0,
                    0,
                    SMTO_ABORTIFHUNG,
                    2000,
                    null_mut()
                ),
                0
            );
            assert_ne!(
                Shell_NotifyIconW(NIM_MODIFY, &data),
                0,
                "tray icon was not restored"
            );
            assert_ne!(
                PostMessageW(hwnd, TRAY_CALLBACK, 0, WM_LBUTTONUP as isize),
                0
            );
        }
        expect_event(events, SystemEvent::OpenSettings)?;

        let bounds = cursor_monitor().ok_or("no cursor monitor")?.work_area;
        let x = (bounds.x + 50) as i16 as u16;
        let y = (bounds.y + 50) as i16 as u16;
        let position = usize::from(x) | (usize::from(y) << 16);
        let thread = unsafe { GetWindowThreadProcessId(hwnd, null_mut()) };
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        for (row, expected) in [
            (1, SystemEvent::CaptureNow),
            (3, SystemEvent::OpenSettings),
            (5, SystemEvent::Quit),
        ] {
            assert_ne!(
                unsafe { PostMessageW(hwnd, TRAY_CALLBACK, position, WM_CONTEXTMENU as isize) },
                0
            );
            let deadline = Instant::now() + TIMEOUT;
            loop {
                if unsafe { GetGUIThreadInfo(thread, &mut info) } != 0
                    && info.hwndMenuOwner == hwnd
                    && info.flags & GUI_INMENUMODE != 0
                {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err("tray menu did not open".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            click_menu(thread, row)?;
            expect_event(events, expected)?;
        }
        Ok(())
    }

    fn click_menu(thread: u32, row: i32) -> Result {
        let deadline = Instant::now() + TIMEOUT;
        let point = loop {
            let mut menu = null_mut();
            let mut target = None;
            loop {
                menu = unsafe { FindWindowExW(null_mut(), menu, w!("#32768"), null()) };
                if menu.is_null() {
                    break;
                }
                let mut rect = RECT::default();
                if unsafe { GetWindowThreadProcessId(menu, null_mut()) } != thread
                    || unsafe { IsWindowVisible(menu) } == 0
                    || unsafe { GetWindowRect(menu, &mut rect) } == 0
                {
                    continue;
                }
                let point = POINT {
                    x: rect.left + (rect.right - rect.left) / 2,
                    y: rect.top + (rect.bottom - rect.top) * row / 6,
                };
                if unsafe { WindowFromPoint(point) } == menu {
                    target = Some(point);
                    break;
                }
            }
            if let Some(point) = target {
                break point;
            }
            if Instant::now() >= deadline {
                return Err("tray popup never became clickable".into());
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        click_at(point);
        Ok(())
    }

    fn click_at(point: POINT) {
        let mut saved_cursor = POINT::default();
        assert_ne!(unsafe { GetCursorPos(&mut saved_cursor) }, 0);
        assert_ne!(unsafe { SetCursorPos(point.x, point.y) }, 0);
        let input = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP].map(|dw_flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: dw_flags,
                    ..Default::default()
                },
            },
        });
        let count = unsafe {
            SendInput(
                input.len() as u32,
                input.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        std::thread::sleep(Duration::from_millis(50));
        unsafe { SetCursorPos(saved_cursor.x, saved_cursor.y) };
        assert_eq!(count, input.len() as u32);
    }

    struct ThreadHotkey(i32);

    impl ThreadHotkey {
        fn register(modifiers: u32, key: u16) -> Result<Self> {
            let id = i32::from(key);
            if unsafe { RegisterHotKey(null_mut(), id, modifiers | MOD_NOREPEAT, key.into()) } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            Ok(Self(id))
        }
    }

    impl Drop for ThreadHotkey {
        fn drop(&mut self) {
            unsafe { UnregisterHotKey(null_mut(), self.0) };
        }
    }

    fn press(keys: &[u16]) -> Result {
        let input: Vec<_> = keys
            .iter()
            .map(|&key| (key, 0))
            .chain(keys.iter().rev().map(|&key| (key, KEYEVENTF_KEYUP)))
            .map(|(vk, flags)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            })
            .collect();
        let count = unsafe {
            SendInput(
                input.len() as u32,
                input.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        if count != input.len() as u32 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }

    fn wait_event(
        events: &async_channel::Receiver<SystemEvent>,
        timeout: Duration,
    ) -> Result<SystemEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            match events.try_recv() {
                Ok(event) => return Ok(event),
                Err(async_channel::TryRecvError::Closed) => {
                    return Err("event channel closed".into());
                }
                Err(async_channel::TryRecvError::Empty) if Instant::now() >= deadline => {
                    return Err("timed out waiting for a system event".into());
                }
                Err(async_channel::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(10))
                }
            }
        }
    }

    fn expect_event(
        events: &async_channel::Receiver<SystemEvent>,
        expected: SystemEvent,
    ) -> Result {
        let event = wait_event(events, TIMEOUT).map_err(|err| format!("{expected:?}: {err}"))?;
        assert_eq!(event, expected);
        Ok(())
    }

    fn verify_exclusion() -> Result {
        let monitor = cursor_monitor().ok_or("no cursor monitor")?;
        let base = [18, 197, 89];
        let foreground = [222, 31, 157];
        let location = ScreenRect {
            x: monitor.work_area.x + (monitor.work_area.width / 2) as i32 - 96,
            y: monitor.work_area.y + (monitor.work_area.height / 2) as i32 - 96,
            width: 192,
            height: 192,
        };
        let overlay = ScreenRect {
            x: location.x + 48,
            y: location.y + 48,
            width: 96,
            height: 96,
        };
        let instance = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: TEST_CLASS,
            lpfnWndProc: Some(paint_window),
            ..Default::default()
        };
        assert_ne!(
            unsafe { RegisterClassW(&class) },
            0,
            "could not register test class"
        );
        let underlay = Window::new(location, base, false)?;
        let half = monitor.bounds.width.max(monitor.bounds.height) / 2;
        let start = Instant::now();
        expect_patch(monitor, overlay, base, 0)?;
        println!(
            "Monitor {monitor:?}. Verified initial background in {:.1?}.",
            start.elapsed()
        );
        for layered in [false, true] {
            let window = Window::new(overlay, foreground, layered)?;
            expect_patch(monitor, overlay, foreground, 0)?;
            expect_patch(monitor, overlay, foreground, half)?;
            assert!(
                exclude_from_capture(window.0 as isize),
                "could not set window display affinity"
            );
            expect_patch(monitor, overlay, base, 0)?;
            expect_patch(monitor, overlay, base, half)?;
            assert!(is_window_visible(window.0 as isize));
            println!(
                "Exclusion passed for a {} popup at full and half size. Overlay pixels matched the underlay after applying affinity.",
                if layered { "layered" } else { "plain" }
            );
            window.verify_click_through(layered, overlay, underlay.0);
        }
        let target = MonitorInfo {
            bounds: overlay,
            work_area: overlay,
            scale_factor: monitor.scale_factor,
        };
        let shot = capture_monitor(&target, &PNG)?;
        assert_eq!(shot.monitor, target);
        assert_eq!((shot.width, shot.height), (overlay.width, overlay.height));
        let image =
            image::load_from_memory_with_format(&shot.bytes, image::ImageFormat::Png)?.into_rgb8();
        assert!(image.pixels().all(|pixel| pixel.0 == base));
        let shot = capture_rect(overlay, &PNG)?;
        assert_eq!(shot.monitor, monitor);
        assert_eq!((shot.width, shot.height), (overlay.width, overlay.height));
        assert_eq!(
            image::load_from_memory_with_format(&shot.bytes, image::ImageFormat::Png)?.into_rgb8(),
            image
        );
        println!("Captured the specified physical bounds independently of the cursor monitor.");

        underlay.verify_no_activate(overlay);
        println!(
            "The no-activate window received a real click and preserved the foreground window."
        );
        underlay.verify_borderless();
        hide_window(underlay.0 as isize);
        assert!(!is_window_visible(underlay.0 as isize));
        Ok(())
    }

    fn expect_patch(
        monitor: MonitorInfo,
        patch: ScreenRect,
        expected: [u8; 3],
        max_edge: u32,
    ) -> Result {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            unsafe { DwmFlush() };
            let shot = capture_cursor_monitor(&CaptureOptions { max_edge, ..PNG })?;
            assert_eq!(shot.monitor, monitor, "cursor left the test monitor");
            assert_eq!(shot.mime, "image/png");
            let image = image::load_from_memory_with_format(&shot.bytes, image::ImageFormat::Png)?
                .into_rgb8();
            assert_eq!(image.dimensions(), (shot.width, shot.height));
            if max_edge == 0 {
                assert_eq!(
                    image.dimensions(),
                    (monitor.bounds.width, monitor.bounds.height)
                );
            } else {
                assert_eq!(shot.width.max(shot.height), max_edge);
            }
            let screen_x = (patch.x - monitor.bounds.x) as u32;
            let screen_y = (patch.y - monitor.bounds.y) as u32;
            let scale = |value, output, source| {
                (u64::from(value) * u64::from(output) / u64::from(source)) as u32
            };
            let x = |offset| scale(screen_x + offset, shot.width, monitor.bounds.width);
            let y = |offset| scale(screen_y + offset, shot.height, monitor.bounds.height);
            let mut wrong = 0;
            let mut actual = [0; 3];
            for row in y(8)..y(patch.height - 8) {
                for col in x(8)..x(patch.width - 8) {
                    let pixel = image.get_pixel(col, row);
                    if pixel != &Rgb(expected) {
                        wrong += 1;
                        actual = pixel.0;
                    }
                }
            }
            if wrong == 0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "expected {expected:?}, found {actual:?} at one of {wrong} unexpected pixels"
                )
                .into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    struct Window(HWND);

    impl Window {
        fn new(rect: ScreenRect, rgb: [u8; 3], layered: bool) -> Result<Self> {
            let style = WS_EX_TOOLWINDOW | if layered { WS_EX_LAYERED } else { 0 };
            let color = u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0]);
            let hwnd = unsafe {
                CreateWindowExW(
                    style,
                    TEST_CLASS,
                    w!("Piculet Capture Smoke"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    color as usize as _,
                )
            };
            if hwnd.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let window = Self(hwnd);
            let id = hwnd as isize;
            set_no_activate(id, true);
            set_borderless_popup(id);
            set_window_rect(id, rect);
            set_topmost(id, true);
            if layered && unsafe { SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            show_no_activate(id);
            unsafe { UpdateWindow(hwnd) };
            assert!(is_window_visible(id));
            Ok(window)
        }

        fn verify_click_through(&self, initially_layered: bool, rect: ScreenRect, below: HWND) {
            let style = || unsafe { GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32 };
            let point = POINT {
                x: rect.x + (rect.width / 2) as i32,
                y: rect.y + (rect.height / 2) as i32,
            };
            let hit = || unsafe { WindowFromPoint(point) };
            assert_eq!(hit(), self.0);
            set_click_through(self.0 as isize, true);
            assert_eq!(
                style() & (WS_EX_TRANSPARENT | WS_EX_LAYERED),
                WS_EX_TRANSPARENT | WS_EX_LAYERED
            );
            assert_eq!(hit(), below);
            set_click_through(self.0 as isize, false);
            assert_eq!(
                style() & (WS_EX_TRANSPARENT | WS_EX_LAYERED),
                if initially_layered { WS_EX_LAYERED } else { 0 }
            );
            assert_eq!(hit(), self.0);
        }

        fn verify_no_activate(&self, rect: ScreenRect) {
            let id = self.0 as isize;
            let style = || unsafe { GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32 };
            let original = style();
            assert_ne!(original & WS_EX_NOACTIVATE, 0);
            set_no_activate(id, false);
            assert_eq!(style(), original & !WS_EX_NOACTIVATE);
            set_no_activate(id, true);
            assert_eq!(style(), original);

            let point = POINT {
                x: rect.x + (rect.width / 2) as i32,
                y: rect.y + (rect.height / 2) as i32,
            };
            let foreground = unsafe { GetForegroundWindow() };
            assert_ne!(foreground, self.0);
            assert_eq!(unsafe { WindowFromPoint(point) }, self.0);
            click_at(point);

            let deadline = Instant::now() + TIMEOUT;
            let mut message = MSG::default();
            loop {
                unsafe {
                    while PeekMessageW(&mut message, self.0, 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&message);
                    }
                    if !RemovePropW(self.0, CLICKED).is_null() {
                        break;
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "no-activate window did not receive click"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        }

        fn verify_borderless(&self) {
            let mut corners = 0i32;
            let result = unsafe {
                DwmGetWindowAttribute(
                    self.0,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    std::ptr::from_mut(&mut corners).cast(),
                    size_of::<i32>() as u32,
                )
            };
            if result >= 0 {
                assert_eq!(corners, DWMWCP_DONOTROUND);
                println!("DWM reports popup corner rounding disabled.");
            } else {
                println!("DWM corner preference could not be read (HRESULT {result:#x}).");
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    unsafe extern "system" fn paint_window(
        hwnd: HWND,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        unsafe {
            match msg {
                WM_NCCREATE => {
                    let creation = &*(lparam as *const CREATESTRUCTW);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, creation.lpCreateParams as isize);
                }
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    let color = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32;
                    let brush = CreateSolidBrush(color);
                    let mut client = RECT::default();
                    GetClientRect(hwnd, &mut client);
                    FillRect(dc, &client, brush);
                    DeleteObject(brush);
                    EndPaint(hwnd, &paint);
                    return 0;
                }
                WM_LBUTTONDOWN => {
                    SetPropW(hwnd, CLICKED, 1usize as _);
                    return 0;
                }
                _ => {}
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}
