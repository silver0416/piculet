use crate::hotkey;
use crate::win32::{PhysicalDpi, win32_error};
use crate::{Hotkey, PlatformError, SystemEvent};
use st_i18n::tr;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::mem::size_of;
use std::ops::RangeInclusive;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

const TIMEOUT: Duration = Duration::from_secs(2);
const WINDOW_CLASS: *const u16 = w!("Piculet.SystemService");
const OPEN_SETTINGS: *const u16 = w!("Piculet.OpenSettings.31F62E13");
const RUN_COMMAND: u32 = WM_APP + 1;
const TRAY_CALLBACK: u32 = WM_APP + 2;
const TRAY_RETRY_TIMER: usize = 1;
const TRAY_RETRY_MS: u32 = 2_000;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const HOTKEY_IDS: [i32; 2] = [1, 2];
const ESCAPE_ID: i32 = 3;
const REGION_HOTKEY_IDS: [i32; 2] = [4, 5];
const QUICK_HOTKEY_IDS: [i32; 2] = [6, 7];
const CUSTOM_HOTKEY_IDS: RangeInclusive<i32> = 8..=0xbfff;
const MENU_CAPTURE: u32 = 1;
const MENU_SETTINGS: u32 = 2;
const MENU_QUIT: u32 = 3;
const MENU_UPDATE: u32 = 4;
const MENU_STOP_WATCH: u32 = 5;
const MENU_QUICK_SETTINGS: u32 = 6;

type HotkeyResult = Result<(), PlatformError>;
type Reply<T> = mpsc::Sender<Result<T, PlatformError>>;

enum Action {
    SetHotkey(Option<Hotkey>),
    SetRegionHotkey(Option<Hotkey>),
    SetQuickHotkey(Option<Hotkey>),
    SetEscape(bool),
    Tooltip(String),
    SetUpdate(Option<String>),
    SetWatching(bool),
    Notify { title: String, body: String },
}

enum Command {
    Run(Action, Reply<()>),
    SetCustomHotkeys(Vec<Hotkey>, Reply<Vec<HotkeyResult>>),
    Shutdown(Reply<()>),
}

struct Request {
    command: Command,
    deadline: Instant,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Request>,
    closing: bool,
}

pub(crate) struct Service {
    hwnd: isize,
    queue: Arc<Mutex<Queue>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Service {
    pub(crate) fn start(
        tooltip: &str,
    ) -> Result<(Self, async_channel::Receiver<SystemEvent>), PlatformError> {
        let (events, receiver) = async_channel::unbounded();
        let (ready, started) = mpsc::channel();
        let queue = Arc::new(Mutex::new(Queue::default()));
        let worker_queue = Arc::clone(&queue);
        let tooltip = tooltip.to_owned();
        let thread = thread::Builder::new()
            .name("Piculet-system".into())
            .spawn(move || run_service(worker_queue, events, &tooltip, ready))
            .map_err(|err| {
                PlatformError::Other(tr!(
                    zh_tw: format!("無法啟動背景服務（{err}）"),
                    zh_cn: format!("无法启动后台服务（{err}）"),
                    ja: format!("バックグラウンドサービスを起動できません（{err}）"),
                    en: format!("Could not start the background service ({err})"),
                ))
            })?;
        let hwnd = started
            .recv_timeout(TIMEOUT)
            .map_err(service_reply_error)??;
        Ok((
            Self {
                hwnd,
                queue,
                thread: Mutex::new(Some(thread)),
            },
            receiver,
        ))
    }

    pub(crate) fn set_hotkey(&self, hotkey: Hotkey) -> Result<(), PlatformError> {
        if !hotkey::is_valid(hotkey) {
            return Err(PlatformError::InvalidHotkey(hotkey.to_string()));
        }
        self.call(Action::SetHotkey(Some(hotkey)))
    }

    pub(crate) fn clear_hotkey(&self) {
        let _ = self.call(Action::SetHotkey(None));
    }

    pub(crate) fn set_region_hotkey(&self, hotkey: Option<Hotkey>) -> Result<(), PlatformError> {
        if let Some(key) = hotkey
            && !hotkey::is_valid(key)
        {
            return Err(PlatformError::HotkeyInUse(key.to_string()));
        }
        self.call(Action::SetRegionHotkey(hotkey))
    }

    pub(crate) fn set_quick_hotkey(&self, hotkey: Option<Hotkey>) -> Result<(), PlatformError> {
        if let Some(key) = hotkey
            && !hotkey::is_valid(key)
        {
            return Err(PlatformError::InvalidHotkey(key.to_string()));
        }
        self.call(Action::SetQuickHotkey(hotkey))
    }

    pub(crate) fn set_custom_hotkeys(&self, hotkeys: &[Hotkey]) -> Vec<HotkeyResult> {
        self.request(|reply| Command::SetCustomHotkeys(hotkeys.to_vec(), reply))
            .unwrap_or_else(|error| vec![Err(error); hotkeys.len()])
    }

    pub(crate) fn set_escape_hotkey(&self, enabled: bool) -> bool {
        self.call(Action::SetEscape(enabled)).is_ok()
    }

    pub(crate) fn set_tooltip(&self, tooltip: &str) {
        let _ = self.call(Action::Tooltip(tooltip.into()));
    }

    pub(crate) fn set_update(&self, version: Option<&str>) {
        let _ = self.call(Action::SetUpdate(version.map(str::to_owned)));
    }

    pub(crate) fn set_watching(&self, watching: bool) {
        let _ = self.call(Action::SetWatching(watching));
    }

    pub(crate) fn notify(&self, title: &str, body: &str) {
        let _ = self.call(Action::Notify {
            title: title.into(),
            body: body.into(),
        });
    }

    pub(crate) fn shutdown(&self) {
        let stopped = self.request(Command::Shutdown).is_ok();
        let mut thread = self.thread.lock().unwrap();
        if (stopped || thread.as_ref().is_some_and(JoinHandle::is_finished))
            && let Some(thread) = thread.take()
        {
            let _ = thread.join();
        }
    }

    fn call(&self, action: Action) -> Result<(), PlatformError> {
        self.request(|reply| Command::Run(action, reply))
    }

    fn request<T>(
        &self,
        make_command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, PlatformError> {
        let (reply, answer) = mpsc::channel();
        let command = make_command(reply);
        let deadline = Instant::now() + TIMEOUT;
        let shutdown = matches!(command, Command::Shutdown(_));
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.closing {
                return Err(PlatformError::Other(
                    tr!(
                        zh_tw: "背景服務已結束或正在結束",
                        zh_cn: "后台服务已结束或正在退出",
                        ja: "バックグラウンドサービスは終了済みか、終了中です",
                        en: "The background service has stopped or is shutting down",
                    )
                    .into(),
                ));
            }
            queue.pending.push_back(Request { command, deadline });
            if unsafe { PostMessageW(self.hwnd as HWND, RUN_COMMAND, 0, 0) } == 0 {
                queue.pending.pop_back();
                return Err(PlatformError::Other(win32_error(tr!(
                    zh_tw: "無法通知背景服務",
                    zh_cn: "无法通知后台服务",
                    ja: "バックグラウンドサービスに通知できません",
                    en: "Could not notify the background service",
                ))));
            }
            queue.closing = shutdown;
        }
        answer
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(service_reply_error)?
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn service_reply_error(error: mpsc::RecvTimeoutError) -> PlatformError {
    PlatformError::Other(
        match error {
            mpsc::RecvTimeoutError::Timeout => tr!(
                zh_tw: "背景服務未在兩秒內回覆",
                zh_cn: "后台服务未在两秒内响应",
                ja: "バックグラウンドサービスから 2 秒以内に応答がありませんでした",
                en: "The background service did not respond within two seconds",
            ),
            mpsc::RecvTimeoutError::Disconnected => tr!(
                zh_tw: "背景服務已結束",
                zh_cn: "后台服务已结束",
                ja: "バックグラウンドサービスは終了しました",
                en: "The background service has stopped",
            ),
        }
        .into(),
    )
}

struct State {
    queue: Arc<Mutex<Queue>>,
    events: async_channel::Sender<SystemEvent>,
    tray: Tray,
    taskbar_created: u32,
    open_settings: u32,
    hotkey: RegisteredHotkey,
    region_hotkey: RegisteredHotkey,
    quick_hotkey: RegisteredHotkey,
    custom_hotkeys: RefCell<CustomHotkeys>,
    escape: Cell<bool>,
    quit_requested: Cell<bool>,
    stopping: Cell<bool>,
    shutdown_reply: RefCell<Option<Reply<()>>>,
}

fn modifiers(hotkey: Hotkey) -> u32 {
    (u32::from(hotkey.ctrl) * MOD_CONTROL)
        | (u32::from(hotkey.alt) * MOD_ALT)
        | (u32::from(hotkey.shift) * MOD_SHIFT)
        | (u32::from(hotkey.win) * MOD_WIN)
}

fn message_hotkey(lparam: LPARAM) -> Hotkey {
    let params = lparam as u32;
    Hotkey {
        ctrl: params & MOD_CONTROL != 0,
        alt: params & MOD_ALT != 0,
        shift: params & MOD_SHIFT != 0,
        win: params & MOD_WIN != 0,
        vk: (params >> 16) & 0xffff,
    }
}

fn register_hotkey(hwnd: HWND, id: i32, key: Hotkey) -> bool {
    unsafe { RegisterHotKey(hwnd, id, modifiers(key) | MOD_NOREPEAT, key.vk) != 0 }
}

struct RegisteredHotkey {
    ids: [i32; 2],
    active: Cell<Option<(i32, Hotkey)>>,
    next_id: Cell<i32>,
}

impl RegisteredHotkey {
    fn new(ids: [i32; 2]) -> Self {
        Self {
            ids,
            active: Cell::new(None),
            next_id: Cell::new(ids[0]),
        }
    }

    fn key(&self) -> Option<Hotkey> {
        self.active.get().map(|(_, key)| key)
    }

    fn replace(&self, hwnd: HWND, key: Option<Hotkey>) -> Result<(), PlatformError> {
        let old = self.active.get();
        if key == self.key() {
            return Ok(());
        }
        let Some(hotkey) = key else {
            if let Some((id, _)) = old
                && unsafe { UnregisterHotKey(hwnd, id) } == 0
            {
                return Err(PlatformError::Other(win32_error(tr!(
                    zh_tw: "無法取消快捷鍵",
                    zh_cn: "无法取消快捷键",
                    ja: "ショートカットキーの登録を解除できません",
                    en: "Could not unregister the shortcut",
                ))));
            }
            self.active.set(None);
            return Ok(());
        };
        let id = self.next_id.get();
        // Register with a spare ID before touching the active binding.
        if !register_hotkey(hwnd, id, hotkey) {
            return Err(PlatformError::HotkeyInUse(hotkey.to_string()));
        }
        if let Some((old_id, _)) = old
            && unsafe { UnregisterHotKey(hwnd, old_id) } == 0
        {
            let error = win32_error(tr!(
                zh_tw: "無法取消舊的快捷鍵",
                zh_cn: "无法取消原有快捷键",
                ja: "以前のショートカットキーの登録を解除できません",
                en: "Could not unregister the previous shortcut",
            ));
            unsafe { UnregisterHotKey(hwnd, id) };
            return Err(PlatformError::Other(error));
        }
        self.active.set(Some((id, hotkey)));
        self.next_id.set(if id == self.ids[0] {
            self.ids[1]
        } else {
            self.ids[0]
        });
        Ok(())
    }

    fn matches(&self, wparam: WPARAM, lparam: LPARAM) -> bool {
        // A queued message can outlive its registration when an ID is reused.
        self.active
            .get()
            .is_some_and(|(id, key)| wparam == id as usize && key == message_hotkey(lparam))
    }
}

struct CustomRegistration {
    id: i32,
    enabled: bool,
}

struct CustomHotkeys {
    bindings: HashMap<Hotkey, CustomRegistration>,
    freed_ids: Vec<i32>,
    fresh_ids: RangeInclusive<i32>,
}

impl CustomHotkeys {
    fn new() -> Self {
        Self {
            bindings: HashMap::new(),
            freed_ids: Vec::new(),
            fresh_ids: CUSTOM_HOTKEY_IDS,
        }
    }

    fn replace(
        &mut self,
        hotkeys: &[Hotkey],
        builtins: [Option<Hotkey>; 3],
        mut register: impl FnMut(i32, Hotkey) -> bool,
        mut unregister: impl FnMut(i32) -> bool,
    ) -> Vec<HotkeyResult> {
        let mut requested: HashSet<_> = hotkeys.iter().copied().collect();
        self.bindings.retain(|key, registration| {
            if requested.contains(key) {
                return true;
            }
            if unregister(registration.id) {
                self.freed_ids.push(registration.id);
                return false;
            }
            // Keep the ID reserved and retry the unregister on the next update.
            registration.enabled = false;
            true
        });

        hotkeys
            .iter()
            .map(|&key| {
                if !hotkey::is_valid(key) {
                    return Err(PlatformError::InvalidHotkey(key.to_string()));
                }
                let in_use = || PlatformError::HotkeyInUse(key.to_string());
                if !requested.remove(&key) || builtins.contains(&Some(key)) {
                    return Err(in_use());
                }
                if let Some(registration) = self.bindings.get_mut(&key) {
                    registration.enabled = true;
                    return Ok(());
                }
                let id = self
                    .freed_ids
                    .pop()
                    .or_else(|| self.fresh_ids.next())
                    .ok_or_else(in_use)?;
                if !register(id, key) {
                    self.freed_ids.push(id);
                    return Err(in_use());
                }
                self.bindings
                    .insert(key, CustomRegistration { id, enabled: true });
                Ok(())
            })
            .collect()
    }

    fn pressed(&self, wparam: WPARAM, lparam: LPARAM) -> Option<Hotkey> {
        // Look up by the full combination as well as checking the ID.
        let key = message_hotkey(lparam);
        let registration = self.bindings.get(&key)?;
        (registration.enabled && registration.id as usize == wparam).then_some(key)
    }
}

impl State {
    fn builtin_hotkeys(&self) -> [&RegisteredHotkey; 3] {
        [&self.hotkey, &self.region_hotkey, &self.quick_hotkey]
    }

    /// 換掉三個內建快捷鍵之一。和另外兩個、或任一個自訂快捷鍵相同時不註冊。
    fn replace_hotkey(
        &self,
        hwnd: HWND,
        binding: &RegisteredHotkey,
        key: Option<Hotkey>,
    ) -> Result<(), PlatformError> {
        if let Some(key) = key {
            let taken_by_builtin = self
                .builtin_hotkeys()
                .into_iter()
                .any(|other| !std::ptr::eq(other, binding) && other.key() == Some(key));
            if taken_by_builtin || self.custom_hotkeys.borrow().bindings.contains_key(&key) {
                return Err(PlatformError::HotkeyInUse(key.to_string()));
            }
        }
        binding.replace(hwnd, key)
    }

    fn replace_custom_hotkeys(&self, hwnd: HWND, hotkeys: &[Hotkey]) -> Vec<HotkeyResult> {
        self.custom_hotkeys.borrow_mut().replace(
            hotkeys,
            self.builtin_hotkeys().map(RegisteredHotkey::key),
            |id, key| register_hotkey(hwnd, id, key),
            |id| unsafe { UnregisterHotKey(hwnd, id) != 0 },
        )
    }

    fn set_escape(&self, hwnd: HWND, enable: bool) -> Result<(), PlatformError> {
        if enable == self.escape.get() {
            return Ok(());
        }
        if enable {
            if unsafe { RegisterHotKey(hwnd, ESCAPE_ID, MOD_NOREPEAT, VK_ESCAPE.into()) } == 0 {
                return Err(PlatformError::HotkeyInUse("Escape".into()));
            }
        } else if unsafe { UnregisterHotKey(hwnd, ESCAPE_ID) } == 0 {
            return Err(PlatformError::Other(win32_error(tr!(
                zh_tw: "無法取消 Esc 快捷鍵",
                zh_cn: "无法取消 Esc 快捷键",
                ja: "Esc のショートカットキーの登録を解除できません",
                en: "Could not unregister the Esc shortcut",
            ))));
        }
        self.escape.set(enable);
        Ok(())
    }

    fn run_command(&self, hwnd: HWND) {
        let request = self.queue.lock().unwrap().pending.pop_front();
        let Some(Request { command, deadline }) = request else {
            return;
        };
        let check_deadline = || {
            if Instant::now() >= deadline {
                Err(service_reply_error(mpsc::RecvTimeoutError::Timeout))
            } else {
                Ok(())
            }
        };
        match command {
            Command::Run(action, reply) => {
                let _ = reply.send(check_deadline().and_then(|()| self.run_action(hwnd, action)));
            }
            Command::SetCustomHotkeys(hotkeys, reply) => {
                let _ = reply
                    .send(check_deadline().map(|()| self.replace_custom_hotkeys(hwnd, &hotkeys)));
            }
            Command::Shutdown(reply) => {
                self.shutdown_reply.replace(Some(reply));
                self.stopping.set(true);
                unsafe { EndMenu() };
            }
        }
    }

    fn run_action(&self, hwnd: HWND, action: Action) -> Result<(), PlatformError> {
        match action {
            Action::SetHotkey(key) => self.replace_hotkey(hwnd, &self.hotkey, key),
            Action::SetRegionHotkey(key) => self.replace_hotkey(hwnd, &self.region_hotkey, key),
            Action::SetQuickHotkey(key) => self.replace_hotkey(hwnd, &self.quick_hotkey, key),
            Action::SetEscape(enabled) => self.set_escape(hwnd, enabled),
            Action::Tooltip(text) => self.tray.set_tooltip(hwnd, &text),
            Action::SetUpdate(version) => {
                self.tray.update_version.replace(version);
                Ok(())
            }
            Action::SetWatching(watching) => {
                self.tray.watching.set(watching);
                Ok(())
            }
            Action::Notify { title, body } => {
                self.tray.notify(hwnd, &title, &body);
                Ok(())
            }
        }
    }

    fn send(&self, event: SystemEvent) {
        if self.quit_requested.get() {
            return;
        }
        if event == SystemEvent::Quit {
            self.quit_requested.set(true);
            // An external close request may arrive while the tray menu owns a message loop.
            unsafe { EndMenu() };
        }
        let _ = self.events.try_send(event);
    }
}

fn shutdown_message(msg: u32, wparam: WPARAM) -> Option<(LRESULT, Option<SystemEvent>)> {
    match msg {
        WM_CLOSE => Some((0, Some(SystemEvent::Quit))),
        WM_QUERYENDSESSION => Some((1, None)),
        WM_ENDSESSION => Some((0, (wparam != 0).then_some(SystemEvent::Quit))),
        _ => None,
    }
}

fn run_service(
    queue: Arc<Mutex<Queue>>,
    events: async_channel::Sender<SystemEvent>,
    tooltip: &str,
    ready: mpsc::Sender<Result<isize, PlatformError>>,
) {
    let _dpi = PhysicalDpi::enter();
    let result = create_service(Arc::clone(&queue), events, tooltip);
    if let Ok((state, hwnd)) = result {
        let _foreground = crate::foreground::ForegroundHook::start();
        if ready.send(Ok(hwnd as isize)).is_ok() {
            state.tray.try_add(hwnd);
            let mut msg = MSG::default();
            while !state.stopping.get() && unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        state.events.close();
        let _ = state.hotkey.replace(hwnd, None);
        let _ = state.region_hotkey.replace(hwnd, None);
        let _ = state.quick_hotkey.replace(hwnd, None);
        state.replace_custom_hotkeys(hwnd, &[]);
        let _ = state.set_escape(hwnd, false);
        state.tray.remove(hwnd);
        unsafe { DestroyWindow(hwnd) };
        if let Some(reply) = state.shutdown_reply.take() {
            let _ = reply.send(Ok(()));
        }
    } else if let Err(error) = result {
        let _ = ready.send(Err(error));
    }
    let mut queue = queue.lock().unwrap();
    queue.closing = true;
    queue.pending.clear();
}

fn create_service(
    queue: Arc<Mutex<Queue>>,
    events: async_channel::Sender<SystemEvent>,
    tooltip: &str,
) -> Result<(Rc<State>, HWND), PlatformError> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(PlatformError::Other(win32_error(tr!(
                zh_tw: "無法註冊背景服務視窗",
                zh_cn: "无法注册后台服务窗口",
                ja: "バックグラウンドサービスのウィンドウを登録できません",
                en: "Could not register the background service window",
            ))));
        }
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let open_settings = RegisterWindowMessageW(OPEN_SETTINGS);
        if taskbar_created == 0 || open_settings == 0 {
            return Err(PlatformError::Other(win32_error(tr!(
                zh_tw: "無法註冊背景服務訊息",
                zh_cn: "无法注册后台服务消息",
                ja: "バックグラウンドサービスのメッセージを登録できません",
                en: "Could not register the background service messages",
            ))));
        }
        let state = Rc::new(State {
            queue,
            events,
            tray: Tray::new(instance, tooltip)?,
            taskbar_created,
            open_settings,
            hotkey: RegisteredHotkey::new(HOTKEY_IDS),
            region_hotkey: RegisteredHotkey::new(REGION_HOTKEY_IDS),
            quick_hotkey: RegisteredHotkey::new(QUICK_HOTKEY_IDS),
            custom_hotkeys: RefCell::new(CustomHotkeys::new()),
            escape: Cell::new(false),
            quit_requested: Cell::new(false),
            stopping: Cell::new(false),
            shutdown_reply: RefCell::new(None),
        });
        // A hidden top-level window receives Explorer's TaskbarCreated broadcast.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            WINDOW_CLASS,
            w!("Piculet"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            Rc::as_ptr(&state).cast(),
        );
        if hwnd.is_null() {
            return Err(PlatformError::Other(win32_error(tr!(
                zh_tw: "無法建立背景服務視窗",
                zh_cn: "无法创建后台服务窗口",
                ja: "バックグラウンドサービスのウィンドウを作成できません",
                en: "Could not create the background service window",
            ))));
        }
        Ok((state, hwnd))
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        let Some(state) = state.as_ref() else {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        };
        if let Some((response, event)) = shutdown_message(msg, wparam) {
            if let Some(event) = event {
                state.send(event);
            }
            // Keep the service window alive until the app sends Command::Shutdown.
            return response;
        }
        match msg {
            RUN_COMMAND => state.run_command(hwnd),
            WM_HOTKEY if wparam == ESCAPE_ID as usize && state.escape.get() => {
                state.send(SystemEvent::EscapePressed);
            }
            WM_HOTKEY if state.hotkey.matches(wparam, lparam) => {
                state.send(SystemEvent::HotkeyPressed)
            }
            WM_HOTKEY if state.region_hotkey.matches(wparam, lparam) => {
                state.send(SystemEvent::RegionHotkeyPressed)
            }
            WM_HOTKEY if state.quick_hotkey.matches(wparam, lparam) => {
                state.send(SystemEvent::QuickSettingsHotkeyPressed)
            }
            WM_HOTKEY => {
                let Some(key) = state.custom_hotkeys.borrow().pressed(wparam, lparam) else {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                };
                state.send(SystemEvent::CustomHotkeyPressed(key));
            }
            TRAY_CALLBACK => {
                let notification = (lparam as u32) & 0xffff;
                match notification {
                    NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        state.send(SystemEvent::OpenSettings);
                    }
                    NIN_BALLOONUSERCLICK => state.send(SystemEvent::OpenUpdate),
                    WM_CONTEXTMENU => {
                        let x = (wparam as u16) as i16 as i32;
                        let y = ((wparam >> 16) as u16) as i16 as i32;
                        let version = state.tray.update_version.borrow().clone();
                        let watching = state.tray.watching.get();
                        if let Some(event) = tray_menu(hwnd, x, y, version.as_deref(), watching) {
                            state.send(event);
                        }
                    }
                    _ => {}
                }
            }
            WM_DESTROY => {
                state.stopping.set(true);
                PostQuitMessage(0);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_TIMER if wparam == TRAY_RETRY_TIMER => {
                if state.tray.status.get() == TrayStatus::Retrying {
                    state.tray.try_add(hwnd);
                }
            }
            msg if msg == state.taskbar_created => {
                state.tray.try_add(hwnd);
            }
            msg if msg == state.open_settings => state.send(SystemEvent::OpenSettings),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
        0
    }
}

struct Tray {
    small: Icon,
    large: Icon,
    tooltip: Cell<[u16; 128]>,
    status: Cell<TrayStatus>,
    update_version: RefCell<Option<String>>,
    watching: Cell<bool>,
    notification: RefCell<Option<TrayNotification>>,
}

struct TrayNotification {
    title: [u16; 64],
    body: [u16; 256],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrayStatus {
    Absent,
    Retrying,
    Present,
}

impl Tray {
    fn new(instance: HINSTANCE, text: &str) -> Result<Self, PlatformError> {
        Ok(Self {
            small: Icon::new(instance, 16)?,
            large: Icon::new(instance, 32)?,
            tooltip: Cell::new(wide_label(text)),
            status: Cell::new(TrayStatus::Absent),
            update_version: RefCell::new(None),
            watching: Cell::new(false),
            notification: RefCell::new(None),
        })
    }

    fn data(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn try_add(&self, hwnd: HWND) {
        if self.add(hwnd) {
            self.stop_retry(hwnd);
            self.status.set(TrayStatus::Present);
            self.flush_notification(hwnd);
        } else if self.status.get() != TrayStatus::Retrying {
            let timer = unsafe { SetTimer(hwnd, TRAY_RETRY_TIMER, TRAY_RETRY_MS, None) };
            self.status.set(if timer != 0 {
                TrayStatus::Retrying
            } else {
                TrayStatus::Absent
            });
        }
    }

    fn stop_retry(&self, hwnd: HWND) {
        if self.status.get() == TrayStatus::Retrying {
            unsafe { KillTimer(hwnd, TRAY_RETRY_TIMER) };
        }
    }

    fn add(&self, hwnd: HWND) -> bool {
        #[cfg(test)]
        if tests::skip_tray_add() {
            return false;
        }
        let mut data = self.data(hwnd);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = TRAY_CALLBACK;
        data.szTip = self.tooltip.get();
        unsafe {
            let taskbar = FindWindowW(w!("Shell_TrayWnd"), null());
            let dpi = GetDpiForWindow(taskbar);
            data.hIcon = if dpi != 0 && GetSystemMetricsForDpi(SM_CXSMICON, dpi) > 16 {
                self.large.0
            } else {
                self.small.0
            };
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 && Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                return false;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            if Shell_NotifyIconW(NIM_SETVERSION, &data) == 0 {
                Shell_NotifyIconW(NIM_DELETE, &data);
                return false;
            }
        }
        true
    }

    fn set_tooltip(&self, hwnd: HWND, text: &str) -> Result<(), PlatformError> {
        let text = wide_label(text);
        self.tooltip.set(text);
        if self.status.get() != TrayStatus::Present {
            return Ok(());
        }
        let mut data = self.data(hwnd);
        data.uFlags = NIF_TIP | NIF_SHOWTIP;
        data.szTip = text;
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
            return Err(PlatformError::Tray(
                tr!(
                    zh_tw: "無法更新系統匣提示文字",
                    zh_cn: "无法更新系统托盘提示文本",
                    ja: "通知領域のツールチップを更新できません",
                    en: "Could not update the system tray tooltip",
                )
                .into(),
            ));
        }
        Ok(())
    }

    fn notify(&self, hwnd: HWND, title: &str, body: &str) {
        self.notification.replace(Some(TrayNotification {
            title: wide_label(title),
            body: wide_label(body),
        }));
        self.flush_notification(hwnd);
    }

    fn flush_notification(&self, hwnd: HWND) {
        self.deliver_notification(|notification| {
            let mut data = self.data(hwnd);
            data.uFlags = NIF_INFO;
            data.szInfoTitle = notification.title;
            data.szInfo = notification.body;
            data.hBalloonIcon = self.large.0;
            data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_RESPECT_QUIET_TIME | NIIF_NOSOUND;
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
        });
    }

    fn deliver_notification(&self, deliver: impl FnOnce(&TrayNotification) -> bool) {
        if self.status.get() == TrayStatus::Present
            && let Some(notification) = self.notification.take()
            && !deliver(&notification)
        {
            self.notification.replace(Some(notification));
        }
    }

    fn remove(&self, hwnd: HWND) {
        self.stop_retry(hwnd);
        if self.status.replace(TrayStatus::Absent) == TrayStatus::Present {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data(hwnd)) };
        }
    }
}

fn wide_label<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut end = 0;
    for character in text.chars() {
        let len = character.len_utf16();
        if character == '\0' || end + len >= buffer.len() {
            break;
        }
        character.encode_utf16(&mut buffer[end..end + len]);
        end += len;
    }
    buffer
}

struct Icon(HICON);

impl Icon {
    fn new(instance: HINSTANCE, size: usize) -> Result<Self, PlatformError> {
        let stride = size.div_ceil(16) * 2;
        let mut mask = vec![0u8; size * stride];
        let mut color = vec![[0u8; 4]; size * size];
        let unit = size / 16;
        let bottom = 16 - 1;
        for row in 0..size {
            for col in 0..size {
                let (x, y) = (col / unit, row / unit);
                let (edge_x, edge_y) = (x.min(bottom - x), y.min(bottom - y));
                if edge_x + edge_y < 2 {
                    mask[row * stride + col / 8] |= 0x80 >> (col % 8);
                } else {
                    let finder = (3..=12).contains(&x)
                        && (4..=11).contains(&y)
                        && (x <= 5 || x >= 10)
                        && (y <= 5 || y >= 10);
                    let center = (7..=8).contains(&x) && (7..=8).contains(&y);
                    color[row * size + col] = if finder || center {
                        [0xf5, 0xb8, 0x4f, 0xff]
                    } else {
                        [0x11, 0x0d, 0x0b, 0xff]
                    };
                }
            }
        }
        let icon = unsafe {
            CreateIcon(
                instance,
                size as i32,
                size as i32,
                1,
                32,
                mask.as_ptr(),
                color.as_ptr().cast(),
            )
        };
        if icon.is_null() {
            return Err(PlatformError::Tray(win32_error(tr!(
                zh_tw: "無法建立系統匣圖示",
                zh_cn: "无法创建系统托盘图标",
                ja: "通知領域のアイコンを作成できません",
                en: "Could not create the system tray icon",
            ))));
        }
        Ok(Self(icon))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

fn create_tray_menu(version: Option<&str>, watching: bool) -> HMENU {
    unsafe {
        let menu = CreatePopupMenu();
        if !menu.is_null() {
            if let Some(version) = version {
                let label = tr!(
                    zh_tw: format!("更新至 v{version}"),
                    zh_cn: format!("更新至 v{version}"),
                    ja: format!("v{version} に更新"),
                    en: format!("Update to v{version}"),
                );
                let label: Vec<_> = label.encode_utf16().chain(Some(0)).collect();
                AppendMenuW(menu, MF_STRING, MENU_UPDATE as usize, label.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            if watching {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    MENU_STOP_WATCH as usize,
                    tr!(
                        zh_tw: w!("停止連續翻譯"),
                        zh_cn: w!("停止连续翻译"),
                        ja: w!("連続翻訳を停止"),
                        en: w!("Stop continuous translation"),
                    ),
                );
            }
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_CAPTURE as usize,
                tr!(
                    zh_tw: w!("立即擷取"),
                    zh_cn: w!("立即截取"),
                    ja: w!("今すぐキャプチャ"),
                    en: w!("Capture now"),
                ),
            );
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_QUICK_SETTINGS as usize,
                tr!(
                    zh_tw: w!("快捷設定"),
                    zh_cn: w!("快捷设置"),
                    ja: w!("クイック設定"),
                    en: w!("Quick settings"),
                ),
            );
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_SETTINGS as usize,
                tr!(
                    zh_tw: w!("開啟設定"),
                    zh_cn: w!("打开设置"),
                    ja: w!("設定を開く"),
                    en: w!("Open settings"),
                ),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_QUIT as usize,
                tr!(
                    zh_tw: w!("結束"),
                    zh_cn: w!("退出"),
                    ja: w!("終了"),
                    en: w!("Quit"),
                ),
            );
        }
        menu
    }
}

fn tray_menu(hwnd: HWND, x: i32, y: i32, version: Option<&str>, watching: bool) -> Option<SystemEvent> {
    let menu = create_tray_menu(version, watching);
    if menu.is_null() {
        return None;
    }
    unsafe {
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            x,
            y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match selected as u32 {
            MENU_UPDATE => Some(SystemEvent::OpenUpdate),
            MENU_STOP_WATCH => Some(SystemEvent::StopWatch),
            MENU_CAPTURE => Some(SystemEvent::CaptureNow),
            MENU_QUICK_SETTINGS => Some(SystemEvent::OpenQuickSettings),
            MENU_SETTINGS => Some(SystemEvent::OpenSettings),
            MENU_QUIT => Some(SystemEvent::Quit),
            _ => {
                let data = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    ..Default::default()
                };
                Shell_NotifyIconW(NIM_SETFOCUS, &data);
                None
            }
        }
    }
}

pub(crate) fn signal_existing_instance() -> bool {
    let message = unsafe { RegisterWindowMessageW(OPEN_SETTINGS) };
    if message == 0 {
        return false;
    }
    let deadline = Instant::now() + TIMEOUT;
    loop {
        unsafe {
            let hwnd = FindWindowW(WINDOW_CLASS, w!("Piculet"));
            if !hwnd.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                if SendNotifyMessageW(hwnd, message, 0, 0) != 0 {
                    return true;
                }
                if io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                    return false;
                }
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        // The first process may still be creating its service window.
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use st_i18n::{Lang, scoped};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TRAY_ADD_FAILURES: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn skip_tray_add() -> bool {
        TRAY_ADD_FAILURES
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                count.checked_sub(1)
            })
            .is_ok()
    }

    #[test]
    fn shutdown_messages_use_the_existing_quit_event() {
        assert_eq!(
            shutdown_message(WM_CLOSE, 0),
            Some((0, Some(SystemEvent::Quit)))
        );
        assert_eq!(shutdown_message(WM_QUERYENDSESSION, 0), Some((1, None)));
        assert_eq!(shutdown_message(WM_ENDSESSION, 0), Some((0, None)));
        assert_eq!(
            shutdown_message(WM_ENDSESSION, 1),
            Some((0, Some(SystemEvent::Quit)))
        );
        assert_eq!(shutdown_message(WM_DESTROY, 0), None);
    }

    #[test]
    fn rebuilds_tray_menu_in_current_language() {
        for (lang, labels) in [
            (Lang::ZhTw, ["立即擷取", "快捷設定", "開啟設定", "結束"]),
            (Lang::ZhCn, ["立即截取", "快捷设置", "打开设置", "退出"]),
            (Lang::Ja, ["今すぐキャプチャ", "クイック設定", "設定を開く", "終了"]),
            (Lang::En, ["Capture now", "Quick settings", "Open settings", "Quit"]),
        ] {
            scoped(lang, || unsafe {
                let menu = create_tray_menu(None, false);
                assert!(!menu.is_null());
                // 「快捷設定」在「開啟設定」正上面。
                assert_eq!(GetMenuItemID(menu, 1), MENU_QUICK_SETTINGS);
                assert_eq!(GetMenuItemID(menu, 2), MENU_SETTINGS);
                let labels_in_menu = [MENU_CAPTURE, MENU_QUICK_SETTINGS, MENU_SETTINGS, MENU_QUIT].map(|id| {
                    let mut text = [0; 32];
                    let length = GetMenuStringW(
                        menu,
                        id,
                        text.as_mut_ptr(),
                        text.len() as i32,
                        MF_BYCOMMAND,
                    );
                    String::from_utf16_lossy(&text[..length as usize])
                });
                DestroyMenu(menu);
                assert_eq!(labels_in_menu, labels);
            });
        }
    }

    #[test]
    fn offers_to_stop_continuous_translation_only_while_watching() {
        for (lang, label) in [
            (Lang::ZhTw, "停止連續翻譯"),
            (Lang::ZhCn, "停止连续翻译"),
            (Lang::Ja, "連続翻訳を停止"),
            (Lang::En, "Stop continuous translation"),
        ] {
            scoped(lang, || unsafe {
                let idle = create_tray_menu(None, false);
                let watching = create_tray_menu(None, true);
                assert_eq!(GetMenuItemCount(watching), GetMenuItemCount(idle) + 1);
                assert_eq!(GetMenuItemID(watching, 0), MENU_STOP_WATCH);
                assert_eq!(GetMenuItemID(idle, 0), MENU_CAPTURE);
                let mut text = [0; 64];
                let length =
                    GetMenuStringW(watching, 0, text.as_mut_ptr(), text.len() as i32, MF_BYPOSITION);
                assert_eq!(String::from_utf16_lossy(&text[..length as usize]), label);
                // 有更新時，更新仍在最上面。
                let both = create_tray_menu(Some("1.2.3"), true);
                assert_eq!(GetMenuItemID(both, 0), MENU_UPDATE);
                assert_eq!(GetMenuItemID(both, 2), MENU_STOP_WATCH);
                for menu in [idle, watching, both] {
                    DestroyMenu(menu);
                }
            });
        }
    }

    #[test]
    fn puts_the_localized_update_first_only_when_available() {
        for (lang, label) in [
            (Lang::ZhTw, "更新至 v1.2.3"),
            (Lang::ZhCn, "更新至 v1.2.3"),
            (Lang::Ja, "v1.2.3 に更新"),
            (Lang::En, "Update to v1.2.3"),
        ] {
            scoped(lang, || unsafe {
                let menu = create_tray_menu(Some("1.2.3"), false);
                assert!(!menu.is_null());
                assert_eq!(GetMenuItemCount(menu), 7);
                assert_eq!(GetMenuItemID(menu, 0), MENU_UPDATE);
                assert_ne!(GetMenuState(menu, 1, MF_BYPOSITION) & MF_SEPARATOR, 0);
                assert_eq!(GetMenuItemID(menu, 2), MENU_CAPTURE);
                let mut text = [0; 64];
                let length =
                    GetMenuStringW(menu, 0, text.as_mut_ptr(), text.len() as i32, MF_BYPOSITION);
                assert_eq!(String::from_utf16_lossy(&text[..length as usize]), label);
                DestroyMenu(menu);

                let menu = create_tray_menu(None, false);
                assert_eq!(GetMenuItemCount(menu), 5);
                assert_eq!(GetMenuItemID(menu, 0), MENU_CAPTURE);
                DestroyMenu(menu);
            });
        }
    }

    #[test]
    fn defers_tray_notification_and_truncates_without_splitting_utf16() {
        let tray = Tray::new(unsafe { GetModuleHandleW(null()) }, "Piculet").unwrap();
        let title = format!("{}𐀀", "A".repeat(62));
        let body = format!("{}𐀀X", "B".repeat(253));
        tray.notify(null_mut(), &title, &body);
        tray.deliver_notification(|_| panic!("icon is not present"));
        tray.status.set(TrayStatus::Present);
        tray.deliver_notification(|_| false);
        tray.deliver_notification(|notice| {
            assert_eq!(&notice.title[62..], &[0, 0]);
            assert_eq!(
                String::from_utf16(&notice.title[..62]).unwrap(),
                "A".repeat(62)
            );
            assert_eq!(notice.body[255], 0);
            assert_eq!(
                String::from_utf16(&notice.body[..255]).unwrap(),
                format!("{}𐀀", "B".repeat(253))
            );
            true
        });
        tray.deliver_notification(|_| panic!("notification was already delivered"));
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with Explorer running"]
    fn tray_update_notification_routes_click() {
        let (service, events) = Service::start("Piculet Update Test").unwrap();
        let hwnd = service.hwnd as HWND;
        service.set_update(Some("1.2.3"));
        service.notify("Update available", "Piculet v1.2.3");

        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        assert_ne!(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }, 0);
        assert_ne!(
            unsafe { PostMessageW(hwnd, TRAY_CALLBACK, 0, NIN_BALLOONUSERCLICK as isize) },
            0
        );
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Ok(event) = events.try_recv() {
                assert_eq!(event, SystemEvent::OpenUpdate);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "update notification click was not delivered"
            );
            thread::sleep(Duration::from_millis(10));
        }
        service.set_update(None);
        service.shutdown();
    }

    fn hotkey_params(key: Hotkey) -> LPARAM {
        ((key.vk << 16) | modifiers(key)) as LPARAM
    }

    #[test]
    fn custom_hotkey_failed_removal_suppresses_events_and_retries() {
        let mut custom = CustomHotkeys::new();
        let [old, added] =
            ["Ctrl+Alt+Shift+F19", "Ctrl+Alt+Shift+F20"].map(|key| key.parse::<Hotkey>().unwrap());
        let no_builtins = [None, None, None];
        let old_id = *CUSTOM_HOTKEY_IDS.start();
        let added_id = old_id + 1;
        assert_eq!(
            custom.replace(
                &[old],
                no_builtins,
                |id, key| (id, key) == (old_id, old),
                |_| panic!("nothing to unregister"),
            ),
            [Ok(())],
        );
        assert_eq!(
            custom.replace(
                &[added],
                no_builtins,
                |id, key| (id, key) == (added_id, added),
                |id| {
                    assert_eq!(id, old_id);
                    false
                },
            ),
            [Ok(())],
        );
        assert_eq!(custom.bindings[&old].id, old_id);
        assert_eq!(custom.pressed(old_id as usize, hotkey_params(old)), None);
        assert_eq!(
            custom.pressed(added_id as usize, hotkey_params(added)),
            Some(added),
        );

        assert_eq!(
            custom.replace(
                &[old, added],
                no_builtins,
                |_, _| panic!("both keys are still registered"),
                |_| panic!("both keys were requested"),
            ),
            [Ok(()), Ok(())],
        );
        assert_eq!(
            custom.pressed(old_id as usize, hotkey_params(old)),
            Some(old),
        );

        let mut removals = Vec::new();
        assert!(
            custom
                .replace(
                    &[],
                    no_builtins,
                    |_, _| panic!("no keys were requested"),
                    |id| {
                        removals.push(id);
                        true
                    },
                )
                .is_empty()
        );
        removals.sort_unstable();
        assert_eq!(removals, [old_id, added_id]);
        assert!(custom.bindings.is_empty());
    }

    #[test]
    fn custom_hotkeys_never_take_a_builtin_hotkey() {
        let mut custom = CustomHotkeys::new();
        let [main, region, quick, free] =
            ["Ctrl+Shift+Space", "Ctrl+Alt+Space", "Ctrl+Alt+Shift+Space", "Ctrl+Alt+Shift+F19"]
                .map(|key| key.parse::<Hotkey>().unwrap());
        let in_use = |key: Hotkey| Err(PlatformError::HotkeyInUse(key.to_string()));
        let mut registered = Vec::new();
        let results = custom.replace(
            &[quick, free, main, region],
            [Some(main), Some(region), Some(quick)],
            |_, key| {
                registered.push(key);
                true
            },
            |_| panic!("nothing to unregister"),
        );
        assert_eq!(results, [in_use(quick), Ok(()), in_use(main), in_use(region)]);
        assert_eq!(registered, [free]);
        // 「快捷設定」的鍵沒有設定時，同一個組合可以給自訂快捷鍵用。
        let results = custom.replace(&[free, quick], [Some(main), Some(region), None], |_, _| true, |_| true);
        assert_eq!(results, [Ok(()), Ok(())]);
        // 內建的 ID 和自訂的不重疊。
        for id in HOTKEY_IDS.into_iter().chain(REGION_HOTKEY_IDS).chain(QUICK_HOTKEY_IDS).chain([ESCAPE_ID]) {
            assert!(!CUSTOM_HOTKEY_IDS.contains(&id), "{id}");
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn custom_hotkeys_replace_and_dispatch() {
        let [main, region, removed, retained, added, occupied] = [
            "Ctrl+Alt+Shift+F13",
            "Ctrl+Alt+Shift+F14",
            "Ctrl+Alt+Shift+F15",
            "Ctrl+Alt+Shift+F16",
            "Ctrl+Alt+Shift+F17",
            "Ctrl+Alt+Shift+F18",
        ]
        .map(|key| key.parse::<Hotkey>().unwrap());
        let invalid = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk: u32::from(b'A'),
        };
        let in_use = |key: Hotkey| Err(PlatformError::HotkeyInUse(key.to_string()));
        let (service, events) = crate::SystemService::start("Piculet Custom Hotkey Test").unwrap();
        let (other, _other_events) = Service::start("Piculet Hotkey Conflict Test").unwrap();
        service.set_hotkey(main).unwrap();
        service.set_region_hotkey(Some(region)).unwrap();
        other.set_hotkey(occupied).unwrap();
        assert_eq!(
            service
                .set_custom_hotkeys(&[removed, main, invalid, occupied, retained, region, removed]),
            [
                Ok(()),
                in_use(main),
                Err(PlatformError::InvalidHotkey(invalid.to_string())),
                in_use(occupied),
                Ok(()),
                in_use(region),
                in_use(removed),
            ],
        );
        assert_eq!(service.set_hotkey(removed), in_use(removed));
        assert_eq!(service.set_region_hotkey(Some(retained)), in_use(retained));

        let hwnd = service.inner.hwnd as HWND;
        let post_hotkey = |id, key| {
            assert_ne!(
                unsafe { PostMessageW(hwnd, WM_HOTKEY, id, hotkey_params(key)) },
                0
            );
        };
        let expect_event = |expected| {
            let deadline = Instant::now() + TIMEOUT;
            loop {
                if let Ok(event) = events.try_recv() {
                    assert_eq!(event, expected);
                    break;
                }
                assert!(Instant::now() < deadline, "missing event {expected:?}");
                thread::sleep(Duration::from_millis(10));
            }
        };
        let first_id = *CUSTOM_HOTKEY_IDS.start() as usize;
        let retained_id = first_id + 1;
        post_hotkey(first_id, removed);
        post_hotkey(HOTKEY_IDS[0] as usize, main);
        post_hotkey(REGION_HOTKEY_IDS[0] as usize, region);
        expect_event(SystemEvent::CustomHotkeyPressed(removed));
        expect_event(SystemEvent::HotkeyPressed);
        expect_event(SystemEvent::RegionHotkeyPressed);

        assert_eq!(
            service.set_custom_hotkeys(&[retained, added]),
            [Ok(()), Ok(())]
        );
        post_hotkey(first_id, removed);
        post_hotkey(
            first_id,
            Hotkey {
                alt: false,
                ..added
            },
        );
        post_hotkey(first_id, retained);
        post_hotkey(first_id, added);
        post_hotkey(retained_id, retained);
        expect_event(SystemEvent::CustomHotkeyPressed(added));
        expect_event(SystemEvent::CustomHotkeyPressed(retained));
        other.set_region_hotkey(Some(removed)).unwrap();

        let (reply, answer) = mpsc::channel();
        service
            .inner
            .queue
            .lock()
            .unwrap()
            .pending
            .push_back(Request {
                command: Command::SetCustomHotkeys(Vec::new(), reply),
                deadline: Instant::now(),
            });
        assert_ne!(unsafe { PostMessageW(hwnd, RUN_COMMAND, 0, 0) }, 0);
        assert!(matches!(
            answer.recv_timeout(TIMEOUT),
            Ok(Err(PlatformError::Other(_)))
        ));
        post_hotkey(retained_id, retained);
        expect_event(SystemEvent::CustomHotkeyPressed(retained));

        assert!(service.set_custom_hotkeys(&[]).is_empty());
        post_hotkey(first_id, added);
        post_hotkey(retained_id, retained);
        post_hotkey(HOTKEY_IDS[0] as usize, main);
        expect_event(SystemEvent::HotkeyPressed);
        other.set_hotkey(added).unwrap();
        other.set_region_hotkey(Some(retained)).unwrap();

        assert_eq!(service.set_custom_hotkeys(&[removed]), [Ok(())]);
        service.shutdown();
        assert!(events.is_closed());
        other.set_hotkey(removed).unwrap();
        let results = service.set_custom_hotkeys(&[removed, invalid]);
        assert!(
            matches!(results.as_slice(), [Err(error @ PlatformError::Other(_)), Err(same)] if error == same)
        );
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with Explorer running"]
    fn tray_retries_without_interrupting_hotkeys() {
        let _instance = crate::acquire_single_instance().expect("Piculet is already running");
        TRAY_ADD_FAILURES.store(2, Ordering::Relaxed);
        let (service, events) = Service::start("Piculet Tray Retry Test").unwrap();
        let key: Hotkey = "Ctrl+Alt+Shift+F10".parse().unwrap();
        service.set_hotkey(key).unwrap();
        assert!(
            service
                .call(Action::Tooltip("Updated while tray is missing".into()))
                .is_ok()
        );

        let hwnd = service.hwnd as HWND;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let icon_exists = || unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) != 0 };
        assert!(!icon_exists(), "tray should still be missing");
        let params = ((key.vk << 16) | modifiers(key)) as isize;
        assert_ne!(
            unsafe { PostMessageW(hwnd, WM_HOTKEY, HOTKEY_IDS[0] as usize, params) },
            0
        );
        let event_deadline = Instant::now() + TIMEOUT;
        loop {
            if let Ok(event) = events.try_recv() {
                assert_eq!(event, SystemEvent::HotkeyPressed);
                break;
            }
            assert!(Instant::now() < event_deadline, "hotkey was not delivered");
            thread::sleep(Duration::from_millis(10));
        }

        let tray_deadline = Instant::now() + Duration::from_secs(6);
        while !icon_exists() {
            assert!(
                Instant::now() < tray_deadline,
                "tray retry timer did not restore the icon"
            );
            thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(TRAY_ADD_FAILURES.load(Ordering::Relaxed), 0);

        // A queued WM_TIMER can survive KillTimer. It must not cause another registration.
        TRAY_ADD_FAILURES.store(1, Ordering::Relaxed);
        assert_ne!(
            unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_TIMER,
                    TRAY_RETRY_TIMER,
                    0,
                    SMTO_ABORTIFHUNG,
                    2000,
                    null_mut(),
                )
            },
            0
        );
        assert_eq!(TRAY_ADD_FAILURES.swap(0, Ordering::Relaxed), 1);
        service.shutdown();
        assert!(!icon_exists(), "shutdown left the tray icon behind");
    }
}
