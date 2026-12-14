use crate::{PlatformError, ScreenRect};
use st_i18n::tr;
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_ERROR, RGN_OR, SetWindowRgn,
};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::Ime::{IACE_DEFAULT, ImmAssociateContextEx};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::HRESULT;
use windows_sys::w;

const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: *const u16 = w!("Piculet");
/// 改名前用過的 Run 值名稱。
const LEGACY_RUN_VALUES: [*const u16; 2] = [w!("PixCue"), w!("screenTrans")];
const ADDED_LAYERED: *const u16 = w!("Piculet.ClickThroughLayered");
const NO_ACTIVATE_SUBCLASS: usize = 1;
const KEEP_HIDDEN_SUBCLASS: usize = 2;

pub(crate) fn win32_error(action: &str) -> String {
    let error = io::Error::last_os_error();
    tr!(
        zh_tw: format!("{action}（{error}）"),
        zh_cn: format!("{action}（{error}）"),
        ja: format!("{action}（{error}）"),
        en: format!("{action} ({error})"),
    )
}

pub(crate) struct PhysicalDpi(DPI_AWARENESS_CONTEXT);

impl PhysicalDpi {
    pub(crate) fn enter() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PhysicalDpi {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

pub(crate) fn screen_rect(rect: RECT) -> ScreenRect {
    ScreenRect {
        x: rect.left,
        y: rect.top,
        width: rect.right.abs_diff(rect.left),
        height: rect.bottom.abs_diff(rect.top),
    }
}

pub(crate) fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    (unsafe { GetPhysicalCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

pub(crate) fn is_primary_button_down() -> bool {
    let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    };
    // The sign bit is the current physical button state.
    unsafe { GetAsyncKeyState(i32::from(button)) < 0 }
}

pub(crate) fn exclude_from_capture(hwnd: HWND) -> bool {
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0 }
}

pub(crate) fn set_topmost(hwnd: HWND, topmost: bool) -> bool {
    let order = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        // SWP_NOOWNERZORDER：執行緒的第一個頂層視窗底下掛著系統的隱藏輸入法視窗（擁有者是它）。
        // 少了這個旗標，第一次呼叫只有那個輸入法視窗變成置頂，函式仍回傳成功。
        SetWindowPos(
            hwnd,
            order,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
        // 以視窗樣式為準：SetWindowPos 成功不代表真的置頂了。
        let now = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
        now == topmost
    }
}

pub(crate) fn window_rect(hwnd: HWND) -> Option<ScreenRect> {
    let _dpi = PhysicalDpi::enter();
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then(|| screen_rect(rect))
}

pub(crate) fn set_ime_enabled(hwnd: HWND, enabled: bool) {
    let flags = if enabled { IACE_DEFAULT } else { 0 };
    unsafe { ImmAssociateContextEx(hwnd, null_mut(), flags) };
}

pub(crate) fn client_rect(hwnd: HWND) -> Option<ScreenRect> {
    let _dpi = PhysicalDpi::enter();
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let mut origin = POINT { x: 0, y: 0 };
    if unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin) } == 0 {
        return None;
    }
    Some(screen_rect(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + rect.right - rect.left,
        bottom: origin.y + rect.bottom - rect.top,
    }))
}

pub(crate) fn has_mouse_capture(hwnd: HWND) -> bool {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture() == hwnd }
}

pub(crate) fn move_window(hwnd: HWND, x: i32, y: i32) {
    let _dpi = PhysicalDpi::enter();
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(crate) fn set_window_rect(hwnd: HWND, rect: ScreenRect) {
    let (Ok(width), Ok(height)) = (i32::try_from(rect.width), i32::try_from(rect.height)) else {
        return;
    };
    let _dpi = PhysicalDpi::enter();
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            rect.x,
            rect.y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(crate) fn set_window_region(hwnd: HWND, rects: &[ScreenRect]) {
    let _dpi = PhysicalDpi::enter();
    let Some((first, rest)) = rects.split_first() else {
        unsafe { SetWindowRgn(hwnd, null_mut(), 1) };
        return;
    };
    let Some(region) = WindowRegion::from_rect(first) else {
        return;
    };
    for rect in rest {
        let Some(part) = WindowRegion::from_rect(rect) else {
            return;
        };
        if unsafe { CombineRgn(region.0, region.0, part.0, RGN_OR) } == RGN_ERROR {
            return;
        }
    }
    if unsafe { SetWindowRgn(hwnd, region.0, 1) } != 0 {
        // User32 owns the region after a successful call.
        std::mem::forget(region);
    }
}

struct WindowRegion(HRGN);

impl WindowRegion {
    fn from_rect(rect: &ScreenRect) -> Option<Self> {
        let right = rect.x.checked_add_unsigned(rect.width)?;
        let bottom = rect.y.checked_add_unsigned(rect.height)?;
        let region = unsafe { CreateRectRgn(rect.x, rect.y, right, bottom) };
        if region.is_null() {
            return None;
        }
        Some(Self(region))
    }
}

impl Drop for WindowRegion {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

pub(crate) fn show_window(hwnd: HWND, visible: bool) {
    unsafe { ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
}

pub(crate) fn show_and_focus(hwnd: HWND) {
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOWNA
            },
        );
        if SetForegroundWindow(hwnd) == 0 {
            FlashWindowEx(&FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_ALL,
                uCount: 3,
                dwTimeout: 0,
            });
        }
    }
}

pub(crate) fn set_no_activate(hwnd: HWND, enabled: bool) {
    let no_activate = WS_EX_NOACTIVATE as isize;
    unsafe {
        if enabled {
            SetWindowSubclass(hwnd, Some(no_activate_proc), NO_ACTIVATE_SUBCLASS, 0);
        } else {
            RemoveWindowSubclass(hwnd, Some(no_activate_proc), NO_ACTIVATE_SUBCLASS);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = if enabled {
            style | no_activate
        } else {
            style & !no_activate
        };
        if style != updated {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
        }
    }
}

unsafe extern "system" fn no_activate_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if message == WM_MOUSEACTIVATE {
            return MA_NOACTIVATE as LRESULT;
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(no_activate_proc), id);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

pub(crate) fn keep_hidden_on_display_change(hwnd: HWND) {
    unsafe {
        SetWindowSubclass(hwnd, Some(keep_hidden_proc), KEEP_HIDDEN_SUBCLASS, 0);
    }
}

/// GPUI 0.2.2 收到 WM_DISPLAYCHANGE、發現視窗原本的螢幕斷線時，會 ShowWindow(SW_SHOWNORMAL)，
/// 連隱藏的視窗也一起叫出來。這裡讓 GPUI 照常處理（它要更新視窗所在的螢幕），處理完再隱藏回去。
unsafe extern "system" fn keep_hidden_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if message == WM_DISPLAYCHANGE && IsWindowVisible(hwnd) == 0 {
            let result = DefSubclassProc(hwnd, message, wparam, lparam);
            if IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
                eprintln!("Piculet: 螢幕變更時隱藏的視窗被叫出來，已重新隱藏（hwnd {hwnd:?}）");
            }
            return result;
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(keep_hidden_proc), id);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

pub(crate) fn set_borderless_popup(hwnd: HWND) -> (HRESULT, HRESULT, HRESULT) {
    let border_color = DWMWA_COLOR_NONE;
    let corner_preference = DWMWCP_DONOTROUND;
    let frame_policy = DWMNCRP_DISABLED;
    unsafe {
        let border = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            std::ptr::from_ref(&border_color).cast(),
            std::mem::size_of_val(&border_color) as u32,
        );
        let corners = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            std::ptr::from_ref(&corner_preference).cast(),
            std::mem::size_of_val(&corner_preference) as u32,
        );
        let frame = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY as u32,
            std::ptr::from_ref(&frame_policy).cast(),
            std::mem::size_of_val(&frame_policy) as u32,
        );
        (border, corners, frame)
    }
}

pub(crate) fn is_window_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 }
}

pub(crate) fn set_click_through(hwnd: HWND, enabled: bool) {
    let layered = WS_EX_LAYERED as isize;
    let transparent = WS_EX_TRANSPARENT as isize;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let added_layered = !GetPropW(hwnd, ADDED_LAYERED).is_null();
        let add_layered = enabled && style & layered == 0;
        let mut updated = if enabled {
            style | transparent | layered
        } else {
            style & !transparent
        };
        if !enabled && added_layered {
            updated &= !layered;
        }
        if updated == style {
            return;
        }
        if add_layered && SetPropW(hwnd, ADDED_LAYERED, 1usize as HANDLE) == 0 {
            return;
        }

        SetLastError(ERROR_SUCCESS);
        let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
        if previous == 0 && GetLastError() != ERROR_SUCCESS {
            if add_layered {
                RemovePropW(hwnd, ADDED_LAYERED);
            }
            return;
        }
        if add_layered && SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
            RemovePropW(hwnd, ADDED_LAYERED);
        } else if !enabled && added_layered {
            RemovePropW(hwnd, ADDED_LAYERED);
        }
    }
}

pub(crate) fn set_autostart(enabled: bool) -> Result<(), PlatformError> {
    let status = if enabled {
        let exe = std::env::current_exe().map_err(|error| {
            PlatformError::Registry(tr!(
                zh_tw: format!("無法取得執行檔路徑（{error}）"),
                zh_cn: format!("无法获取可执行文件路径（{error}）"),
                ja: format!("実行ファイルのパスを取得できません（{error}）"),
                en: format!("Could not get the executable path ({error})"),
            ))
        })?;
        let command: Vec<_> = OsStr::new("\"")
            .encode_wide()
            .chain(exe.as_os_str().encode_wide())
            .chain(OsStr::new("\" --background").encode_wide())
            .chain([0])
            .collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ,
                command.as_ptr().cast(),
                std::mem::size_of_val(command.as_slice()) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) }
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND if !enabled => Ok(()),
        _ => {
            let error = io::Error::from_raw_os_error(status as i32);
            Err(PlatformError::Registry(tr!(
                zh_tw: format!("無法更新登錄值（{error}）"),
                zh_cn: format!("无法更新注册表值（{error}）"),
                ja: format!("レジストリの値を更新できません（{error}）"),
                en: format!("Could not update the registry value ({error})"),
            )))
        }
    }
}

pub(crate) fn is_autostart_enabled() -> bool {
    let mut size = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_ANY,
            null_mut(),
            null_mut(),
            &mut size,
        ) == ERROR_SUCCESS
    }
}

/// 刪掉改名前的 Run 值（"PixCue"、"screenTrans"）。原本有、而且刪掉了任何一個才回 true。
pub(crate) fn remove_legacy_autostart() -> bool {
    let mut removed = false;
    for value in LEGACY_RUN_VALUES {
        let mut size = 0;
        let exists = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, value, RRF_RT_ANY, null_mut(), null_mut(), &mut size) == ERROR_SUCCESS
        };
        removed |= exists && unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, value) } == ERROR_SUCCESS;
    }
    removed
}

pub(crate) fn acquire_single_instance() -> Option<OwnedHandle> {
    // Keeping a handle open is enough to keep the named object alive.
    unsafe {
        let handle = CreateMutexW(null(), 0, w!("Local\\Piculet.singleton"));
        let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
        if handle.is_null() {
            return None;
        }
        let owned = OwnedHandle::from_raw_handle(handle);
        (!already_exists).then_some(owned)
    }
}

pub(crate) fn begin_window_drag(hwnd: HWND) {
    // SC_MOVE | HTCAPTION（0xF012）：以滑鼠拖曳移動。用 PostMessage 而不是 SendMessage，
    // 移動迴圈才不會在 GPUI 還在處理這次按下時就同步跑起來。
    const SC_DRAG_MOVE: usize = (SC_MOVE as usize) | (HTCAPTION as usize);
    unsafe {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
        PostMessageW(hwnd, WM_SYSCOMMAND, SC_DRAG_MOVE, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_NCRENDERING_ENABLED, DwmGetWindowAttribute};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, ReleaseCapture, SendInput,
        SetCapture,
    };

    const CLICK_TEST_CLASS: *const u16 = w!("Piculet.ClickTest");
    const CLICK_COUNT: *const u16 = w!("Piculet.ClickTest.Count");
    const REGION_UNDERLAY: &str = "SCREEN_TRANS_TEST_REGION_UNDERLAY";
    const GRANT_TEST_FOREGROUND: u32 = WM_APP + 13;

    fn hidden_popup() -> HWND {
        let _dpi = PhysicalDpi::enter();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                64,
                64,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        assert!(!hwnd.is_null(), "{}", win32_error("CreateWindowExW"));
        hwnd
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with a normal-integrity foreground window"]
    fn popup_click_preserves_foreground_and_delivers_capture_messages() {
        let _dpi = PhysicalDpi::enter();
        let (x, y) = click_test_origin();
        let normal = ClickTestWindow::new(
            w!("Piculet No-Activate Test"),
            0,
            WS_OVERLAPPEDWINDOW,
            ScreenRect {
                x,
                y,
                width: 320,
                height: 200,
            },
        );
        show_click_test_window(normal.0);
        show_and_focus(normal.0);
        show_click_test_window(normal.0);
        let normal_has_focus = || unsafe { GetForegroundWindow() == normal.0 };
        if !normal_has_focus() {
            click_test_window(
                normal.0,
                POINT {
                    x: x + 60,
                    y: y + 90,
                },
                normal_has_focus,
            );
        }
        assert!(
            normal_has_focus(),
            "normal test window did not become the foreground"
        );

        let popup = ClickTestWindow::new(
            w!("Piculet No-Activate Popup"),
            WS_EX_TOOLWINDOW,
            WS_POPUP,
            ScreenRect {
                x: x + 140,
                y: y + 80,
                width: 128,
                height: 64,
            },
        );
        let mouse_activate = || unsafe {
            SendMessageW(
                popup.0,
                WM_MOUSEACTIVATE,
                popup.0 as WPARAM,
                ((WM_LBUTTONDOWN << 16) | HTCLIENT) as LPARAM,
            )
        };
        assert_eq!(mouse_activate(), MA_ACTIVATE as LRESULT);
        set_no_activate(popup.0, true);
        set_no_activate(popup.0, true);
        assert_eq!(mouse_activate(), MA_NOACTIVATE as LRESULT);
        assert_ne!(
            unsafe { GetWindowLongPtrW(popup.0, GWL_EXSTYLE) } & WS_EX_NOACTIVATE as isize,
            0
        );
        show_click_test_window(popup.0);

        // Keep the original procedure responsible for SetCapture and ReleaseCapture, as in GPUI.
        let popup_events = || unsafe { GetWindowLongPtrW(popup.0, GWLP_USERDATA) };
        click_test_window(
            popup.0,
            POINT {
                x: x + 180,
                y: y + 110,
            },
            || popup_events() & 4 != 0,
        );
        assert_eq!(
            popup_events(),
            1 | 2 | 4,
            "button down, capture and button up must all arrive"
        );
        assert!(!has_mouse_capture(popup.0));
        assert!(normal_has_focus(), "the popup activated on click");

        set_no_activate(popup.0, false);
        set_no_activate(popup.0, false);
        assert_eq!(mouse_activate(), MA_ACTIVATE as LRESULT);
        assert_eq!(
            unsafe { GetWindowLongPtrW(popup.0, GWL_EXSTYLE) } & WS_EX_NOACTIVATE as isize,
            0
        );
    }

    fn click_test_origin() -> (i32, i32) {
        let (x, y) = cursor_position().expect("cursor position");
        let work = crate::monitor_from_rect(ScreenRect {
            x,
            y,
            width: 1,
            height: 1,
        })
        .expect("cursor monitor")
        .work_area;
        (
            work.x + (work.width / 4) as i32,
            work.y + (work.height / 2) as i32,
        )
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with a normal-integrity foreground window"]
    fn window_region_routes_clicks_to_another_process() {
        let _dpi = PhysicalDpi::enter();
        let (x, y) = click_test_origin();
        let name = format!("Piculet Region Underlay {}", std::process::id());
        let title: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "win32::tests::window_region_underlay_child",
            ])
            .env(REGION_UNDERLAY, format!("{x},{y},{name}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("could not start the region underlay process");
        let child = UnderlayProcess(child);
        let deadline = Instant::now() + Duration::from_secs(5);
        let underlay = loop {
            let hwnd = unsafe { FindWindowW(CLICK_TEST_CLASS, title.as_ptr()) };
            if !hwnd.is_null() && is_window_visible(hwnd) {
                break hwnd;
            }
            assert!(
                Instant::now() < deadline,
                "region underlay window did not appear"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut underlay_pid = 0;
        unsafe { GetWindowThreadProcessId(underlay, &mut underlay_pid) };
        assert_eq!(underlay_pid, child.0.id());
        assert_ne!(underlay_pid, std::process::id());
        expect_click(underlay, x + 20, y + 85);
        assert_eq!(unsafe { GetForegroundWindow() }, underlay);
        // Give the test driver permission to raise its overlay over the foreground child.
        let mut granted = 0;
        assert_ne!(
            unsafe {
                SendMessageTimeoutW(
                    underlay,
                    GRANT_TEST_FOREGROUND,
                    std::process::id() as WPARAM,
                    0,
                    SMTO_ABORTIFHUNG,
                    2_000,
                    &mut granted,
                )
            },
            0
        );
        assert_ne!(granted, 0, "underlay did not grant foreground permission");
        // Make the overlay's own process foreground before arranging its topmost window.
        let controller = ClickTestWindow::new(
            w!("Piculet Window Region Controller"),
            0,
            WS_OVERLAPPEDWINDOW,
            ScreenRect {
                x,
                y: y - 190,
                width: 280,
                height: 160,
            },
        );
        show_click_test_window(controller.0);
        show_and_focus(controller.0);
        if unsafe { GetForegroundWindow() } != controller.0 {
            expect_click(controller.0, x + 60, y - 100);
        }
        assert_eq!(unsafe { GetForegroundWindow() }, controller.0);

        let origin = ScreenRect {
            x: x + 20,
            y: y + 20,
            width: 168,
            height: 112,
        };
        // Without a DComp visual this no-redirection window is fully transparent.
        let popup = ClickTestWindow::new(
            w!("Piculet Window Region Popup"),
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            WS_POPUP,
            origin,
        );
        set_no_activate(popup.0, true);
        show_click_test_window(popup.0);
        assert_ne!(
            unsafe { GetWindowLongPtrW(popup.0, GWL_EXSTYLE) } & WS_EX_TOPMOST as isize,
            0
        );
        let (first_x, first_y) = (20, 20);
        let (second_x, second_y) = (130, 35);
        let (gap_x, gap_y) = (72, 70);

        // Before applying a region, the transparent gap still intercepts input.
        expect_click(popup.0, origin.x + gap_x, origin.y + gap_y);
        crate::set_window_region(
            popup.0 as isize,
            &[
                ScreenRect {
                    x: 8,
                    y: 8,
                    width: 44,
                    height: 36,
                },
                ScreenRect {
                    x: 110,
                    y: 16,
                    width: 40,
                    height: 40,
                },
            ],
        );
        expect_click(popup.0, origin.x + first_x, origin.y + first_y);
        expect_click(popup.0, origin.x + second_x, origin.y + second_y);
        expect_click(underlay, origin.x + gap_x, origin.y + gap_y);

        let moved = ScreenRect {
            x: origin.x + 55,
            y: origin.y + 31,
            ..origin
        };
        crate::move_window(popup.0 as isize, moved.x, moved.y);
        assert_eq!(window_rect(popup.0), Some(moved));
        expect_click(underlay, origin.x + first_x, origin.y + first_y);
        expect_click(popup.0, moved.x + first_x, moved.y + first_y);
        expect_click(underlay, moved.x + gap_x, moved.y + gap_y);

        let resized = ScreenRect {
            width: 260,
            height: 150,
            ..moved
        };
        crate::set_window_rect(popup.0 as isize, resized);
        assert_eq!(window_rect(popup.0), Some(resized));
        expect_click(popup.0, resized.x + second_x, resized.y + second_y);
        expect_click(underlay, resized.x + 220, resized.y + 88);

        crate::set_window_region(popup.0 as isize, &[]);
        expect_click(popup.0, resized.x + gap_x, resized.y + gap_y);
        assert_eq!(unsafe { GetForegroundWindow() }, underlay);
    }

    #[test]
    #[ignore = "child process for the window-region desktop test"]
    fn window_region_underlay_child() {
        let Ok(args) = std::env::var(REGION_UNDERLAY) else {
            return;
        };
        let mut args = args.splitn(3, ',');
        let x = args.next().unwrap().parse().expect("underlay x");
        let y = args.next().unwrap().parse().expect("underlay y");
        let title: Vec<u16> = args.next().unwrap().encode_utf16().chain([0]).collect();
        let _dpi = PhysicalDpi::enter();
        let underlay = ClickTestWindow::new(
            title.as_ptr(),
            0,
            WS_OVERLAPPEDWINDOW,
            ScreenRect {
                x,
                y,
                width: 400,
                height: 240,
            },
        );
        show_click_test_window(underlay.0);
        set_topmost(underlay.0, false);
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
            unsafe { DispatchMessageW(&message) };
        }
    }

    struct UnderlayProcess(Child);

    impl Drop for UnderlayProcess {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn expect_click(hwnd: HWND, x: i32, y: i32) {
        let count = || unsafe { GetPropW(hwnd, CLICK_COUNT) as usize };
        let before = count();
        click_test_window(hwnd, POINT { x, y }, || count() > before);
    }

    struct ClickTestWindow(HWND);

    impl ClickTestWindow {
        fn new(title: *const u16, ex_style: u32, style: u32, rect: ScreenRect) -> Self {
            unsafe {
                let instance = GetModuleHandleW(null());
                let class = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: CLICK_TEST_CLASS,
                    lpfnWndProc: Some(click_test_proc),
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    assert_eq!(GetLastError(), ERROR_CLASS_ALREADY_EXISTS);
                }
                let hwnd = CreateWindowExW(
                    ex_style,
                    CLICK_TEST_CLASS,
                    title,
                    style,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    instance,
                    null_mut(),
                );
                assert!(!hwnd.is_null(), "{}", win32_error("CreateWindowExW"));
                let window = Self(hwnd);
                set_window_rect(hwnd, rect);
                window
            }
        }
    }

    impl Drop for ClickTestWindow {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    fn show_click_test_window(hwnd: HWND) {
        // SetWindowPos bypasses the startup show state supplied by the test launcher.
        assert_ne!(
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            },
            0
        );
    }

    fn click_test_window(hwnd: HWND, point: POINT, observed: impl Fn() -> bool) {
        let (saved_x, saved_y) = cursor_position().expect("cursor position");
        let bounds = window_rect(hwnd).expect("test window bounds");
        assert_eq!(
            unsafe { WindowFromPoint(point) },
            hwnd,
            "test window is obscured at ({}, {}), bounds {bounds:?}, visible {}",
            point.x,
            point.y,
            is_window_visible(hwnd),
        );
        assert_ne!(unsafe { SetCursorPos(point.x, point.y) }, 0);
        let buttons = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
            [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP]
        } else {
            [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP]
        };
        let input = buttons.map(|flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
        let sent = unsafe { SendInput(2, input.as_ptr(), size_of::<INPUT>() as i32) };
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut message = MSG::default();
        while sent == 2 && !observed() && Instant::now() < deadline {
            unsafe {
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe { SetCursorPos(saved_x, saved_y) };
        assert_eq!(sent, 2, "SendInput could not click the test window");
        assert!(observed(), "test click did not reach the window");
    }

    unsafe extern "system" fn click_test_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match message {
                GRANT_TEST_FOREGROUND => return AllowSetForegroundWindow(wparam as u32) as LRESULT,
                WM_MOUSEACTIVATE => return MA_ACTIVATE as LRESULT,
                WM_LBUTTONDOWN => {
                    SetCapture(hwnd);
                    SetWindowLongPtrW(
                        hwnd,
                        GWLP_USERDATA,
                        1 | (isize::from(has_mouse_capture(hwnd)) << 1),
                    );
                    return 0;
                }
                WM_LBUTTONUP => {
                    ReleaseCapture();
                    let events = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, events | 4);
                    let count = GetPropW(hwnd, CLICK_COUNT) as usize;
                    SetPropW(hwnd, CLICK_COUNT, count.saturating_add(1) as HANDLE);
                    return 0;
                }
                WM_NCDESTROY => {
                    RemovePropW(hwnd, CLICK_COUNT);
                }
                _ => {}
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn moves_popup_in_physical_pixels_without_activation() {
        let (x, y) = crate::cursor_position().expect("could not read the physical cursor position");
        let monitor = crate::monitor_from_rect(ScreenRect {
            x,
            y,
            width: 1,
            height: 1,
        })
        .expect("could not locate the cursor monitor");
        let initial = ScreenRect {
            x: monitor.work_area.x + 25,
            y: monitor.work_area.y + 25,
            width: 96,
            height: 64,
        };
        let target = ScreenRect {
            x: initial.x + 23,
            y: initial.y + 19,
            ..initial
        };
        let hwnd = hidden_popup();
        let foreground = unsafe { GetForegroundWindow() };
        crate::set_window_rect(hwnd as isize, initial);
        let before = crate::window_rect(hwnd as isize);
        crate::move_window(hwnd as isize, target.x, target.y);
        let after = crate::window_rect(hwnd as isize);
        let foreground_after = unsafe { GetForegroundWindow() };
        unsafe { DestroyWindow(hwnd) };

        assert_eq!(before, Some(initial));
        assert_eq!(after, Some(target));
        assert_eq!(foreground_after, foreground);
        assert_eq!(crate::monitor_from_rect(target), Some(monitor));
        assert_eq!(crate::window_rect(0), None);
    }

    #[test]
    #[ignore = "requires Windows 11 with DWM"]
    fn dwm_accepts_borderless_popup_attributes() {
        unsafe {
            let hwnd = hidden_popup();
            let (border, corners, frame) = set_borderless_popup(hwnd);
            let mut frame_enabled = 1i32;
            let frame_query = DwmGetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_ENABLED as u32,
                std::ptr::from_mut(&mut frame_enabled).cast(),
                std::mem::size_of_val(&frame_enabled) as u32,
            );
            DestroyWindow(hwnd);
            assert!(border >= 0, "DWMWA_BORDER_COLOR failed with {border:#x}");
            assert!(
                corners >= 0,
                "DWMWA_WINDOW_CORNER_PREFERENCE failed with {corners:#x}"
            );
            assert!(
                frame >= 0,
                "DWMWA_NCRENDERING_POLICY failed with {frame:#x}"
            );
            assert!(
                frame_query >= 0,
                "DWMWA_NCRENDERING_ENABLED failed with {frame_query:#x}"
            );
            assert_eq!(frame_enabled, 0);
        }
    }
}
