use crate::AppIdentity;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

static LAST_EXTERNAL: Mutex<Option<(isize, u32)>> = Mutex::new(None);

pub(crate) struct ForegroundHook(HWINEVENTHOOK);

impl ForegroundHook {
    pub(crate) fn start() -> Self {
        // Out-of-context delivery uses the platform service's existing message loop.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        let window = unsafe { GetForegroundWindow() };
        remember_external(window, process_id(window));
        Self(hook)
    }
}

impl Drop for ForegroundHook {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { UnhookWinEvent(self.0) };
        }
    }
}

unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    remember_external(window, process_id(window));
}

fn process_id(window: HWND) -> u32 {
    let mut pid = 0;
    if !window.is_null() {
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
    }
    pid
}

fn remember_external(window: HWND, pid: u32) {
    if pid != 0 && pid != unsafe { GetCurrentProcessId() } {
        *LAST_EXTERNAL.lock().unwrap() = Some((window as isize, pid));
    }
}

pub(crate) fn app() -> Option<AppIdentity> {
    let foreground = unsafe { GetForegroundWindow() };
    let pid = process_id(foreground);
    if pid == 0 {
        return None;
    }
    let (window, pid) = if pid == unsafe { GetCurrentProcessId() } {
        let (window, pid) = (*LAST_EXTERNAL.lock().unwrap())?;
        (window as HWND, pid)
    } else {
        remember_external(foreground, pid);
        (foreground, pid)
    };
    let exe_name = executable_name(pid)?;
    let title = {
        let len = unsafe { GetWindowTextLengthW(window) }.clamp(0, 32_767);
        let mut text = vec![0; len as usize + 1];
        let written = unsafe { GetWindowTextW(window, text.as_mut_ptr(), len + 1) }.max(0);
        String::from_utf16_lossy(&text[..written as usize])
    };
    (process_id(window) == pid).then_some(AppIdentity { exe_name, title })
}

fn executable_name(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut path = vec![0u16; 32_768];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    let name = path
        .get(..len as usize)?
        .rsplit(|&unit| unit == u16::from(b'\\'))
        .next()?;
    (!name.is_empty()).then(|| String::from_utf16_lossy(name))
}
