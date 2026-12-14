use crate::capture::{CaptureSurface, capture_error, monitor_from_rect, virtual_desktop};
use crate::win32::{PhysicalDpi, cursor_position, exclude_from_capture, set_ime_enabled};
use crate::{CaptureOptions, MonitorInfo, PlatformError, RegionPick, ScreenRect};
use st_i18n::tr;
use std::cell::Cell;
use std::ptr::{from_ref, null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

const PICKER_CLASS: *const u16 = w!("Piculet.RegionPicker");
const OUTLINE_COLOR: COLORREF = 0xf5b84f; // #4FB8F5
const PILL_COLOR: COLORREF = 0x211b17; // #171B21
const TEXT_COLOR: COLORREF = 0xf4f2ee; // #EEF2F4
type Point = (i32, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Pending,
    Cancelled,
    Selected(ScreenRect),
    DrawFailed,
}

#[derive(Clone, Copy)]
struct Drag {
    anchor: Point,
    scale: f32,
}

struct Picker<'a> {
    bounds: ScreenRect,
    frozen: &'a CaptureSurface,
    dimmed: CaptureSurface,
    frame: CaptureSurface,
    outline: GdiObject,
    pill: GdiObject,
    hint: &'a str,
    cursor: Cell<Point>,
    monitor: Cell<Option<MonitorInfo>>,
    drag: Cell<Option<Drag>>,
    outcome: Cell<Outcome>,
    activated: Cell<bool>,
}

pub(crate) fn select_region(
    hint: &str,
    opts: Option<&CaptureOptions>,
) -> Result<Option<RegionPick>, PlatformError> {
    let _dpi = PhysicalDpi::enter();
    let bounds = virtual_desktop();
    let frozen = CaptureSurface::desktop(bounds)?;
    let outcome = {
        let picker = Picker {
            bounds,
            frozen: &frozen,
            dimmed: frozen.darkened()?,
            frame: frozen.blank_copy()?,
            outline: GdiObject::brush(OUTLINE_COLOR)?,
            pill: GdiObject::brush(PILL_COLOR)?,
            hint,
            cursor: Cell::new(cursor_position().unwrap_or((bounds.x, bounds.y))),
            monitor: Cell::new(None),
            drag: Cell::new(None),
            outcome: Cell::new(Outcome::Pending),
            activated: Cell::new(false),
        };
        let window = PickerWindow::open(&picker)?;
        window.pick(&picker)?
    }; // Destroy the HWND before cropping and encoding the frozen frame.

    let rect = match outcome {
        Outcome::Selected(rect) => rect,
        Outcome::DrawFailed => {
            return Err(PlatformError::Capture(
                tr!(
                    zh_tw: "無法繪製範圍選取畫面",
                    zh_cn: "无法绘制区域选择界面",
                    ja: "範囲選択画面を描画できません",
                    en: "Could not draw the region selection overlay",
                )
                .into(),
            ));
        }
        Outcome::Cancelled | Outcome::Pending => return Ok(None),
    };
    let screenshot = if let Some(opts) = opts {
        let monitor = monitor_from_rect(rect).ok_or_else(|| {
            PlatformError::Capture(
                tr!(
                    zh_tw: "無法取得選取範圍的螢幕",
                    zh_cn: "无法获取所选区域所在的屏幕",
                    ja: "選択範囲のある画面を取得できません",
                    en: "Could not find the screen for the selected area",
                )
                .into(),
            )
        })?;
        Some(
            frozen
                .crop(window_local(rect, bounds))?
                .screenshot(rect, monitor, opts)?,
        )
    } else {
        None
    };
    Ok(Some(RegionPick { rect, screenshot }))
}

struct PickerWindow(HWND);

impl PickerWindow {
    fn open(picker: &Picker<'_>) -> Result<Self, PlatformError> {
        let bounds = picker.bounds;
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_CROSS),
                lpszClassName: PICKER_CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(capture_error(tr!(
                    zh_tw: "無法註冊範圍選取視窗",
                    zh_cn: "无法注册区域选择窗口",
                    ja: "範囲選択ウィンドウを登録できません",
                    en: "Could not register the region selection window",
                )));
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PICKER_CLASS,
                tr!(
                    zh_tw: w!("Piculet 範圍擷取"),
                    zh_cn: w!("Piculet 区域截取"),
                    ja: w!("Piculet 範囲キャプチャ"),
                    en: w!("Piculet Region capture"),
                ),
                WS_POPUP,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                null_mut(),
                null_mut(),
                instance,
                from_ref(picker).cast(),
            );
            if hwnd.is_null() {
                return Err(capture_error(tr!(
                    zh_tw: "無法建立範圍選取視窗",
                    zh_cn: "无法创建区域选择窗口",
                    ja: "範囲選択ウィンドウを作成できません",
                    en: "Could not create the region selection window",
                )));
            }
            let window = Self(hwnd);
            set_ime_enabled(hwnd, false);
            if !exclude_from_capture(hwnd)
                || SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    bounds.x,
                    bounds.y,
                    bounds.width as i32,
                    bounds.height as i32,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                ) == 0
            {
                return Err(capture_error(tr!(
                    zh_tw: "無法顯示範圍選取視窗",
                    zh_cn: "无法显示区域选择窗口",
                    ja: "範囲選択ウィンドウを表示できません",
                    en: "Could not show the region selection window",
                )));
            }
            if SetForegroundWindow(hwnd) == 0 && GetForegroundWindow() != hwnd {
                return Err(PlatformError::Capture(
                    tr!(
                        zh_tw: "Windows 無法將範圍選取視窗切到前景",
                        zh_cn: "Windows 无法将区域选择窗口切换到前台",
                        ja: "Windows が範囲選択ウィンドウを前面に表示できません",
                        en: "Windows could not bring the region selection window to the foreground",
                    )
                    .into(),
                ));
            }
            SetFocus(hwnd);
            UpdateWindow(hwnd);
            Ok(window)
        }
    }

    fn pick(&self, picker: &Picker<'_>) -> Result<Outcome, PlatformError> {
        let mut message = MSG::default();
        while picker.outcome.get() == Outcome::Pending {
            let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if result < 0 {
                return Err(capture_error(tr!(
                    zh_tw: "無法讀取範圍選取視窗訊息",
                    zh_cn: "无法读取区域选择窗口消息",
                    ja: "範囲選択ウィンドウのメッセージを読み取れません",
                    en: "Could not read messages for the region selection window",
                )));
            }
            if result == 0 {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        Ok(picker.outcome.get())
    }
}

impl Drop for PickerWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

impl Picker<'_> {
    fn mouse_point(&self, lparam: LPARAM) -> Point {
        // Mouse messages contain signed 16-bit client coordinates.
        let packed = lparam as u32;
        let point = if self.bounds.width > i16::MAX as u32 || self.bounds.height > i16::MAX as u32 {
            cursor_position().unwrap_or(self.cursor.get())
        } else {
            (
                self.bounds.x.saturating_add(i32::from(packed as i16)),
                self.bounds
                    .y
                    .saturating_add(i32::from((packed >> 16) as i16)),
            )
        };
        clamp_point(point, self.bounds)
    }

    fn monitor_at_cursor(&self) -> Option<MonitorInfo> {
        let point = self.cursor.get();
        if let Some(monitor) = self.monitor.get()
            && contains(point, monitor.bounds)
        {
            return Some(monitor);
        }
        let monitor = monitor_from_rect(ScreenRect {
            x: point.0,
            y: point.1,
            width: 1,
            height: 1,
        });
        self.monitor.set(monitor);
        monitor
    }

    fn selected_rect(&self) -> Option<ScreenRect> {
        self.drag
            .get()
            .map(|drag| rect_between(drag.anchor, self.cursor.get()))
    }

    fn finish(&self, hwnd: HWND, outcome: Outcome) {
        if self.outcome.get() == Outcome::Pending {
            self.outcome.set(outcome);
            // A synchronous message can change the outcome while GetMessageW is waiting.
            unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
        }
    }

    fn paint(&self, hwnd: HWND) {
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(hwnd, &mut paint) };
        let success = !dc.is_null() && self.draw_frame(dc);
        unsafe { EndPaint(hwnd, &paint) };
        if !success {
            self.finish(hwnd, Outcome::DrawFailed);
        }
    }

    fn draw_frame(&self, dc: HDC) -> bool {
        let frame = self.frame.dc();
        let width = self.bounds.width as i32;
        let height = self.bounds.height as i32;
        let selected = self
            .selected_rect()
            .filter(|rect| rect.width > 0 && rect.height > 0);
        unsafe {
            if BitBlt(frame, 0, 0, width, height, self.dimmed.dc(), 0, 0, SRCCOPY) == 0 {
                return false;
            }
            if let Some(rect) = selected {
                let local = window_local(rect, self.bounds);
                if BitBlt(
                    frame,
                    local.x,
                    local.y,
                    local.width as i32,
                    local.height as i32,
                    self.frozen.dc(),
                    local.x,
                    local.y,
                    SRCCOPY,
                ) == 0
                {
                    return false;
                }
                let mut outline = native_rect(local);
                FrameRect(frame, &outline, self.outline.0);
                if local.width > 2 && local.height > 2 {
                    outline.left += 1;
                    outline.top += 1;
                    outline.right -= 1;
                    outline.bottom -= 1;
                    FrameRect(frame, &outline, self.outline.0);
                }
            }
            self.draw_labels(selected);
            BitBlt(dc, 0, 0, width, height, frame, 0, 0, SRCCOPY) != 0
        }
    }

    fn draw_labels(&self, selected: Option<ScreenRect>) {
        let monitor = self.monitor_at_cursor();
        let bounds = monitor.map_or(self.bounds, |monitor| monitor.bounds);
        let scale = monitor.map_or(1.0, |monitor| monitor.scale_factor);
        let local = native_rect(window_local(bounds, self.bounds));
        let px = |value| (value as f32 * scale).round() as i32;
        let margin = px(16);
        let height = px(34).min(local.bottom - local.top);
        let max_width = local.right - local.left - 2 * margin;
        if max_width <= 0 || height <= 0 {
            return;
        }
        let dc = self.frame.dc();
        unsafe {
            let font = GdiObject(CreateFontW(
                -px(16),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                0,
                0,
                u32::from(ANTIALIASED_QUALITY),
                0,
                w!("Microsoft JhengHei UI"),
            ));
            let saved = SaveDC(dc);
            if saved == 0 {
                return;
            }
            if !font.0.is_null() {
                SelectObject(dc, font.0);
            }
            SelectObject(dc, self.pill.0);
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, TEXT_COLOR);

            let pill_width = |text: &[u16]| {
                let mut size = SIZE::default();
                GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
                (size.cx + px(24)).clamp(1, max_width)
            };
            let draw = |text: &[u16], x, y, width| {
                let mut bounds = RECT {
                    left: x,
                    top: y,
                    right: x + width,
                    bottom: y + height,
                };
                RoundRect(
                    dc,
                    bounds.left,
                    bounds.top,
                    bounds.right,
                    bounds.bottom,
                    height,
                    height,
                );
                DrawTextW(
                    dc,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut bounds,
                    DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS,
                );
            };
            let top = (local.top + margin).min(local.bottom - height);
            if let Some(rect) = selected {
                let text = format!("{} × {}", rect.width, rect.height)
                    .encode_utf16()
                    .collect::<Vec<_>>();
                let width = pill_width(&text);
                let selection = native_rect(window_local(rect, self.bounds));
                let x = selection
                    .right
                    .clamp(local.left + margin + width, local.right - margin)
                    - width;
                let below = selection.bottom + px(6);
                let y = if below + height <= local.bottom {
                    below
                } else {
                    selection.top - px(6) - height
                };
                draw(&text, x, y.clamp(local.top, local.bottom - height), width);
            }
            let hint = self.hint;
            let hint = tr!(
                zh_tw: format!("{hint}　Esc 取消"),
                zh_cn: format!("{hint}　按 Esc 取消"),
                ja: format!("{hint}　Esc でキャンセル"),
                en: format!("{hint}   Esc to cancel"),
            )
            .encode_utf16()
            .collect::<Vec<_>>();
            let width = pill_width(&hint);
            draw(
                &hint,
                local.left + (local.right - local.left - width) / 2,
                top,
                width,
            );
            RestoreDC(dc, saved);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let picker = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Picker<'_>;
        let Some(picker) = picker.as_ref() else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };
        match message {
            WM_PAINT => picker.paint(hwnd),
            WM_ERASEBKGND => return 1,
            WM_ACTIVATE => {
                if wparam as u16 != WA_INACTIVE as u16 {
                    picker.activated.set(true);
                } else if picker.activated.get() {
                    picker.finish(hwnd, Outcome::Cancelled);
                }
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            WM_CLOSE | WM_DESTROY | WM_DISPLAYCHANGE | WM_RBUTTONDOWN => {
                picker.finish(hwnd, Outcome::Cancelled)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if wparam == usize::from(VK_ESCAPE) => {
                picker.finish(hwnd, Outcome::Cancelled)
            }
            WM_LBUTTONDOWN if picker.drag.get().is_none() => {
                let anchor = picker.mouse_point(lparam);
                picker.cursor.set(anchor);
                let scale = picker
                    .monitor_at_cursor()
                    .map_or(1.0, |monitor| monitor.scale_factor);
                picker.drag.set(Some(Drag { anchor, scale }));
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_MOUSEMOVE => {
                let point = picker.mouse_point(lparam);
                if picker.cursor.replace(point) != point
                    && (picker.drag.get().is_some()
                        || !picker
                            .monitor
                            .get()
                            .is_some_and(|monitor| contains(point, monitor.bounds)))
                {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_LBUTTONUP => {
                if let Some(drag) = picker.drag.take() {
                    picker.cursor.set(picker.mouse_point(lparam));
                    let rect = rect_between(drag.anchor, picker.cursor.get());
                    if !too_small(rect, drag.scale) {
                        picker.finish(hwnd, Outcome::Selected(rect));
                    }
                    ReleaseCapture();
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_CAPTURECHANGED => {
                if picker.drag.take().is_some() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
    0
}

struct GdiObject(HGDIOBJ);

impl GdiObject {
    fn brush(color: COLORREF) -> Result<Self, PlatformError> {
        let brush = unsafe { CreateSolidBrush(color) };
        if brush.is_null() {
            return Err(capture_error(tr!(
                zh_tw: "無法建立範圍選取畫筆",
                zh_cn: "无法创建区域选择画刷",
                ja: "範囲選択の描画用ブラシを作成できません",
                en: "Could not create a brush for the region selection overlay",
            )));
        }
        Ok(Self(brush))
    }
}

impl Drop for GdiObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

fn clamp_point(point: Point, bounds: ScreenRect) -> Point {
    (
        point
            .0
            .clamp(bounds.x, bounds.x.saturating_add_unsigned(bounds.width)),
        point
            .1
            .clamp(bounds.y, bounds.y.saturating_add_unsigned(bounds.height)),
    )
}

fn contains(point: Point, bounds: ScreenRect) -> bool {
    point.0 >= bounds.x
        && point.0 < bounds.x.saturating_add_unsigned(bounds.width)
        && point.1 >= bounds.y
        && point.1 < bounds.y.saturating_add_unsigned(bounds.height)
}

fn rect_between(start: Point, end: Point) -> ScreenRect {
    ScreenRect {
        x: start.0.min(end.0),
        y: start.1.min(end.1),
        width: start.0.abs_diff(end.0),
        height: start.1.abs_diff(end.1),
    }
}

fn too_small(rect: ScreenRect, scale: f32) -> bool {
    (rect.width.min(rect.height) as f32) < 4.0 * scale
}

fn window_local(rect: ScreenRect, bounds: ScreenRect) -> ScreenRect {
    ScreenRect {
        x: rect.x - bounds.x,
        y: rect.y - bounds.y,
        ..rect
    }
}

fn native_rect(rect: ScreenRect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x.saturating_add_unsigned(rect.width),
        bottom: rect.y.saturating_add_unsigned(rect.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_bounds_are_independent_of_direction() {
        let expected = ScreenRect {
            x: -90,
            y: -55,
            width: 170,
            height: 110,
        };
        for (start, end) in [
            ((-90, -55), (80, 55)),
            ((80, -55), (-90, 55)),
            ((-90, 55), (80, -55)),
            ((80, 55), (-90, -55)),
        ] {
            assert_eq!(rect_between(start, end), expected);
        }
    }

    #[test]
    fn clamps_both_edges_of_the_virtual_desktop() {
        let desktop = ScreenRect {
            x: -200,
            y: -100,
            width: 500,
            height: 300,
        };
        assert_eq!(clamp_point((-210, -150), desktop), (-200, -100));
        assert_eq!(clamp_point((310, 240), desktop), (300, 200));
        assert_eq!(clamp_point((5, -24), desktop), (5, -24));
    }

    #[test]
    fn requires_four_logical_pixels_in_each_dimension() {
        assert!(!too_small(rect_between((0, 0), (6, 6)), 1.5));
        assert!(too_small(rect_between((0, 0), (5, 20)), 1.5));
        assert!(too_small(rect_between((0, 0), (20, 5)), 1.5));
        assert!(!too_small(rect_between((0, 0), (4, 4)), 1.0));
        assert!(too_small(rect_between((8, 8), (8, 8)), 1.0));
    }
}
