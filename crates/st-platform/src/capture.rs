use crate::win32::{PhysicalDpi, screen_rect, win32_error};
use crate::{CaptureOptions, MonitorInfo, PlatformError, RegionFrame, ScreenRect, Screenshot};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, RgbImage};
use st_i18n::tr;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{from_mut, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory,
    WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    GetThreadDesktop, GetUserObjectInformationW, UOI_IO,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

pub(crate) fn cursor_monitor() -> Option<MonitorInfo> {
    let _dpi = PhysicalDpi::enter();
    monitor_at_cursor().ok()
}

pub(crate) fn monitor_from_rect(rect: ScreenRect) -> Option<MonitorInfo> {
    let rect = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x.checked_add_unsigned(rect.width)?,
        bottom: rect.y.checked_add_unsigned(rect.height)?,
    };
    let _dpi = PhysicalDpi::enter();
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor).ok()
}

fn monitor_at_cursor() -> Result<MonitorInfo, PlatformError> {
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return Err(capture_error(tr!(
            zh_tw: "無法取得游標位置",
            zh_cn: "无法获取光标位置",
            ja: "マウスの位置を取得できません",
            en: "Could not get the mouse position",
        )));
    }
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor)
}

fn monitor_info(monitor: HMONITOR) -> Result<MonitorInfo, PlatformError> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err(capture_error(tr!(
            zh_tw: "無法取得螢幕資訊",
            zh_cn: "无法获取屏幕信息",
            ja: "画面の情報を取得できません",
            en: "Could not get the screen information",
        )));
    }

    let (mut dpi_x, mut dpi_y) = (96, 96);
    let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    Ok(MonitorInfo {
        bounds: screen_rect(info.rcMonitor),
        work_area: screen_rect(info.rcWork),
        scale_factor: if result >= 0 && dpi_x != 0 {
            dpi_x as f32 / 96.0
        } else {
            1.0
        },
    })
}

pub(crate) fn capture_error(action: &str) -> PlatformError {
    PlatformError::Capture(win32_error(action))
}

pub(crate) fn capture_cursor_monitor(opts: &CaptureOptions) -> Result<Screenshot, PlatformError> {
    let monitor = {
        let _dpi = PhysicalDpi::enter();
        monitor_at_cursor()?
    };
    capture_monitor(&monitor, opts)
}

pub(crate) fn capture_monitor(
    monitor: &MonitorInfo,
    opts: &CaptureOptions,
) -> Result<Screenshot, PlatformError> {
    let _dpi = PhysicalDpi::enter();
    CaptureSurface::desktop(monitor.bounds)?.screenshot(monitor.bounds, *monitor, opts)
}

pub(crate) fn capture_rect(
    rect: ScreenRect,
    opts: &CaptureOptions,
) -> Result<Screenshot, PlatformError> {
    let _dpi = PhysicalDpi::enter();
    let outside = || {
        PlatformError::Capture(
            tr!(
                zh_tw: "指定範圍不在任何螢幕內",
                zh_cn: "指定区域不在任何屏幕内",
                ja: "指定した範囲はどの画面にも含まれていません",
                en: "This area is outside all screens",
            )
            .into(),
        )
    };
    let rect = intersect(rect, virtual_desktop()).ok_or_else(outside)?;
    let monitor = monitor_from_rect(rect).ok_or_else(outside)?;
    CaptureSurface::desktop(rect)?.screenshot(rect, monitor, opts)
}

pub(crate) fn virtual_desktop() -> ScreenRect {
    unsafe {
        ScreenRect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(0) as u32,
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(0) as u32,
        }
    }
}

fn intersect(a: ScreenRect, b: ScreenRect) -> Option<ScreenRect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (i64::from(a.x) + i64::from(a.width)).min(i64::from(b.x) + i64::from(b.width));
    let bottom = (i64::from(a.y) + i64::from(a.height)).min(i64::from(b.y) + i64::from(b.height));
    if right <= i64::from(x) || bottom <= i64::from(y) {
        return None;
    }
    Some(ScreenRect {
        x,
        y,
        width: (right - i64::from(x)) as u32,
        height: (bottom - i64::from(y)) as u32,
    })
}

fn encode_screenshot(
    rgb: RgbImage,
    rect: ScreenRect,
    monitor: MonitorInfo,
    opts: &CaptureOptions,
    pixels: Option<crate::Pixels>,
) -> Result<Screenshot, PlatformError> {
    let (width, height) = rgb.dimensions();
    let mut bytes = Vec::new();
    let mime = if opts.jpeg_quality == 0 {
        PngEncoder::new(&mut bytes)
            .write_image(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)
            .map_err(|err| encoding_error("PNG", err))?;
        "image/png"
    } else {
        JpegEncoder::new_with_quality(&mut bytes, opts.jpeg_quality.min(100))
            .encode(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)
            .map_err(|err| encoding_error("JPEG", err))?;
        "image/jpeg"
    };
    Ok(Screenshot {
        bytes,
        mime,
        width,
        height,
        rect,
        monitor,
        pixels,
    })
}

struct DesktopDc(HDC);

impl DesktopDc {
    fn open() -> Result<Self, PlatformError> {
        let dc = unsafe { GetDC(null_mut()) };
        if dc.is_null() {
            return Err(capture_error(tr!(
                zh_tw: "無法取得桌面裝置內容",
                zh_cn: "无法获取桌面设备上下文",
                ja: "デスクトップのデバイスコンテキストを取得できません",
                en: "Could not get the desktop device context",
            )));
        }
        Ok(Self(dc))
    }
}

pub(crate) struct RawRegionSource {
    requested: ScreenRect,
    cached: Option<(ScreenRect, CaptureSurface, DesktopDc)>,
}

impl RawRegionSource {
    pub(crate) fn new(requested: ScreenRect) -> Self {
        Self {
            requested,
            cached: None,
        }
    }

    pub(crate) fn next(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError> {
        while !cancel.load(Ordering::Relaxed) {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                let result = self.capture();
                if result.is_err() {
                    // Display or desktop changes may invalidate the existing device context.
                    self.cached = None;
                }
                return if cancel.load(Ordering::Relaxed) {
                    Ok(None)
                } else {
                    result.map(Some)
                };
            }
            thread::park_timeout(wait.min(Duration::from_millis(20)));
        }
        Ok(None)
    }

    fn capture(&mut self) -> Result<RegionFrame, PlatformError> {
        check_input_desktop()?;
        let _dpi = PhysicalDpi::enter();
        let rect = intersect(self.requested, virtual_desktop())
            .ok_or(PlatformError::RegionOutsideDesktop)?;
        let bounds = RECT {
            left: rect.x,
            top: rect.y,
            right: rect.x.saturating_add_unsigned(rect.width),
            bottom: rect.y.saturating_add_unsigned(rect.height),
        };
        if unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL) }.is_null() {
            return Err(PlatformError::RegionOutsideDesktop);
        }
        if self
            .cached
            .as_ref()
            .is_none_or(|(cached, _, _)| *cached != rect)
        {
            let desktop = DesktopDc::open()?;
            let surface = CaptureSurface::new(desktop.0, rect.width, rect.height)?;
            self.cached = Some((rect, surface, desktop));
        }
        let (_, surface, desktop) = self.cached.as_ref().expect("capture surface initialized");
        let copied = surface.copy_desktop(desktop, rect);
        // A desktop switch can occur between the first check and BitBlt.
        check_input_desktop()?;
        copied?;
        let captured_at = Instant::now();
        Ok(RegionFrame {
            bgra: surface.read_bgra()?,
            width: rect.width,
            height: rect.height,
            rect,
            captured_at,
        })
    }
}

fn check_input_desktop() -> Result<(), PlatformError> {
    let mut active = 0i32;
    let success = unsafe {
        GetUserObjectInformationW(
            GetThreadDesktop(GetCurrentThreadId()),
            UOI_IO,
            from_mut(&mut active).cast(),
            size_of::<i32>() as u32,
            null_mut(),
        )
    };
    if success != 0 && active != 0 {
        return Ok(());
    }
    if session_locked() {
        return Err(PlatformError::DesktopLocked);
    }
    Err(PlatformError::Capture(
        tr!(
            zh_tw: "目前無法擷取使用者桌面",
            zh_cn: "目前无法截取用户桌面",
            ja: "現在のユーザーデスクトップをキャプチャできません",
            en: "The user desktop is currently unavailable",
        )
        .into(),
    ))
}

fn session_locked() -> bool {
    let mut buffer = null_mut();
    let mut bytes = 0;
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        ) == 0
            || buffer.is_null()
        {
            return false;
        }
        let locked = if bytes as usize >= size_of::<WTSINFOEXW>() {
            let info = &*buffer.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
        } else {
            false
        };
        WTSFreeMemory(buffer.cast());
        locked
    }
}

fn encoding_error(format: &str, error: image::ImageError) -> PlatformError {
    PlatformError::Capture(tr!(
        zh_tw: format!("無法將擷取畫面編碼為 {format}（{error}）"),
        zh_cn: format!("无法将截取的画面编码为 {format}（{error}）"),
        ja: format!("キャプチャした画像を {format} 形式でエンコードできません（{error}）"),
        en: format!("Could not encode the capture as {format} ({error})"),
    ))
}

impl Drop for DesktopDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

pub(crate) struct CaptureSurface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut c_void,
    len: usize,
    width: i32,
    height: i32,
}

fn invalid_size() -> PlatformError {
    PlatformError::Capture(
        tr!(
            zh_tw: "螢幕尺寸無效",
            zh_cn: "屏幕尺寸无效",
            ja: "画面サイズが無効です",
            en: "The screen dimensions are invalid",
        )
        .into(),
    )
}

fn pixel_copy_error() -> PlatformError {
    capture_error(tr!(
        zh_tw: "無法複製螢幕像素",
        zh_cn: "无法复制屏幕像素",
        ja: "画面のピクセルをコピーできません",
        en: "Could not copy the screen pixels",
    ))
}

impl CaptureSurface {
    pub(crate) fn desktop(bounds: ScreenRect) -> Result<Self, PlatformError> {
        let desktop = DesktopDc::open()?;
        let surface = Self::new(desktop.0, bounds.width, bounds.height)?;
        surface.copy_desktop(&desktop, bounds)?;
        Ok(surface)
    }

    fn copy_desktop(&self, desktop: &DesktopDc, bounds: ScreenRect) -> Result<(), PlatformError> {
        unsafe {
            if BitBlt(
                self.dc,
                0,
                0,
                self.width,
                self.height,
                desktop.0,
                bounds.x,
                bounds.y,
                SRCCOPY | CAPTUREBLT,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(pixel_copy_error());
            }
            Ok(())
        }
    }

    fn new(display: HDC, width: u32, height: u32) -> Result<Self, PlatformError> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|len| *len != 0 && *len <= isize::MAX as usize)
            .ok_or_else(invalid_size)?;
        let width = i32::try_from(width).map_err(|_| invalid_size())?;
        let height = i32::try_from(height).map_err(|_| invalid_size())?;
        unsafe {
            let dc = CreateCompatibleDC(display);
            if dc.is_null() {
                return Err(capture_error(tr!(
                    zh_tw: "無法建立記憶體裝置內容",
                    zh_cn: "无法创建内存设备上下文",
                    ja: "メモリデバイスコンテキストを作成できません",
                    en: "Could not create the memory device context",
                )));
            }
            let mut surface = Self {
                dc,
                bitmap: null_mut(),
                previous: null_mut(),
                bits: null_mut(),
                len,
                width,
                height,
            };
            let format = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // A top-down bitmap matches the image encoder's row order.
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            surface.bitmap = CreateDIBSection(
                display,
                &format,
                DIB_RGB_COLORS,
                &mut surface.bits,
                null_mut(),
                0,
            );
            if surface.bitmap.is_null() || surface.bits.is_null() {
                return Err(capture_error(tr!(
                    zh_tw: "無法建立螢幕點陣圖",
                    zh_cn: "无法创建屏幕位图",
                    ja: "画面のビットマップを作成できません",
                    en: "Could not create the screen bitmap",
                )));
            }
            surface.previous = SelectObject(dc, surface.bitmap);
            if surface.previous.is_null() {
                return Err(capture_error(tr!(
                    zh_tw: "無法選取螢幕點陣圖",
                    zh_cn: "无法选中屏幕位图",
                    ja: "画面のビットマップを選択できません",
                    en: "Could not select the screen bitmap",
                )));
            }
            Ok(surface)
        }
    }

    pub(crate) fn blank_copy(&self) -> Result<Self, PlatformError> {
        Self::new(self.dc, self.width as u32, self.height as u32)
    }

    pub(crate) fn dc(&self) -> HDC {
        self.dc
    }

    pub(crate) fn darkened(&self) -> Result<Self, PlatformError> {
        let target = self.blank_copy()?;
        let black = Self::new(self.dc, 1, 1)?;
        unsafe {
            if BitBlt(
                target.dc,
                0,
                0,
                self.width,
                self.height,
                self.dc,
                0,
                0,
                SRCCOPY,
            ) == 0
                || PatBlt(black.dc, 0, 0, 1, 1, BLACKNESS) == 0
                || GdiAlphaBlend(
                    target.dc,
                    0,
                    0,
                    self.width,
                    self.height,
                    black.dc,
                    0,
                    0,
                    1,
                    1,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 128,
                        AlphaFormat: 0,
                    },
                ) == 0
                || GdiFlush() == 0
            {
                return Err(capture_error(tr!(
                    zh_tw: "無法建立範圍選取背景",
                    zh_cn: "无法创建区域选择背景",
                    ja: "範囲選択の背景を作成できません",
                    en: "Could not create the selection background",
                )));
            }
        }
        Ok(target)
    }

    pub(crate) fn crop(&self, local: ScreenRect) -> Result<Self, PlatformError> {
        let target = Self::new(self.dc, local.width, local.height)?;
        let source = self.bytes()?;
        // Each surface owns a distinct top-down DIB. No pending GDI writes target this new DIB.
        let output =
            unsafe { std::slice::from_raw_parts_mut(target.bits.cast::<u8>(), target.len) };
        copy_crop(source, self.width as usize, local, output).ok_or_else(invalid_size)?;
        Ok(target)
    }

    pub(crate) fn screenshot(
        &self,
        rect: ScreenRect,
        monitor: MonitorInfo,
        opts: &CaptureOptions,
    ) -> Result<Screenshot, PlatformError> {
        debug_assert_eq!(
            (rect.width, rect.height),
            (self.width as u32, self.height as u32)
        );
        let rgb = if opts.max_edge != 0 && self.width.max(self.height) as u32 > opts.max_edge {
            // Keep the source alive while read_rgb flushes the queued stretch.
            self.thumbnail(opts.max_edge)?.read_rgb()?
        } else {
            self.read_rgb()?
        };
        let pixels = if opts.keep_pixels {
            Some(crate::Pixels {
                width: self.width as u32,
                height: self.height as u32,
                bgra: self.read_bgra()?,
            })
        } else {
            None
        };
        encode_screenshot(rgb, rect, monitor, opts, pixels)
    }

    fn thumbnail(&self, max_edge: u32) -> Result<Self, PlatformError> {
        let long_edge = self.width.max(self.height) as u64;
        let scale = |edge| {
            let rounded = edge as u64 * u64::from(max_edge) + long_edge / 2;
            ((rounded / long_edge) as u32).max(1)
        };
        let target = Self::new(self.dc, scale(self.width), scale(self.height))?;
        unsafe {
            // Apply GDI's high-quality averaging to the already captured, exclusion-safe bitmap.
            if SetStretchBltMode(target.dc, HALFTONE) == 0
                || SetBrushOrgEx(target.dc, 0, 0, null_mut()) == 0
                || StretchBlt(
                    target.dc,
                    0,
                    0,
                    target.width,
                    target.height,
                    self.dc,
                    0,
                    0,
                    self.width,
                    self.height,
                    SRCCOPY,
                ) == 0
            {
                return Err(capture_error(tr!(
                    zh_tw: "無法縮小螢幕點陣圖",
                    zh_cn: "无法缩小屏幕位图",
                    ja: "画面のビットマップを縮小できません",
                    en: "Could not resize the screen bitmap",
                )));
            }
        }
        Ok(target)
    }

    fn bytes(&self) -> Result<&[u8], PlatformError> {
        if unsafe { GdiFlush() } == 0 {
            return Err(pixel_copy_error());
        }
        Ok(unsafe { std::slice::from_raw_parts(self.bits.cast::<u8>(), self.len) })
    }

    fn read_bgra(&self) -> Result<Vec<u8>, PlatformError> {
        let mut bgra = self.bytes()?.to_vec();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        Ok(bgra)
    }

    fn read_rgb(&self) -> Result<RgbImage, PlatformError> {
        // BI_RGB supplies BGRX bytes. The fourth byte is unspecified, so ignore it.
        let bgrx = self.bytes()?;
        let mut rgb = vec![0; self.len / 4 * 3];
        for (pixel, out) in bgrx
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgb.as_chunks_mut::<3>().0)
        {
            *out = [pixel[2], pixel[1], pixel[0]];
        }
        RgbImage::from_raw(self.width as u32, self.height as u32, rgb).ok_or_else(invalid_size)
    }
}

impl Drop for CaptureSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.dc, self.previous);
            }
            DeleteDC(self.dc);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

// BGRX source and destination are tightly packed, with the top row first.
fn copy_crop(
    source: &[u8],
    source_width: usize,
    rect: ScreenRect,
    output: &mut [u8],
) -> Option<()> {
    let stride = source_width.checked_mul(4)?;
    let x = usize::try_from(rect.x).ok()?.checked_mul(4)?;
    let y = usize::try_from(rect.y).ok()?;
    let row_len = (rect.width as usize).checked_mul(4)?;
    let height = rect.height as usize;
    let right = x.checked_add(row_len)?;
    if stride == 0
        || row_len == 0
        || height == 0
        || right > stride
        || y.checked_add(height)? > source.len() / stride
        || output.len() != row_len.checked_mul(height)?
    {
        return None;
    }
    let rows = source.chunks_exact(stride).skip(y).take(height);
    for (source, dest) in rows.zip(output.chunks_exact_mut(row_len)) {
        dest.copy_from_slice(&source[x..right]);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use st_i18n::{Lang, scoped};

    #[test]
    fn keeps_opaque_pixels_at_the_cropped_size_before_encoding_a_thumbnail() {
        let surface = CaptureSurface::new(null_mut(), 4, 2).unwrap();
        let source: [u8; 32] = [
            1, 2, 3, 0, 4, 5, 6, 80, 7, 8, 9, 127, 10, 11, 12, 200, 13, 14, 15, 1, 16, 17, 18, 2,
            19, 20, 21, 3, 22, 23, 24, 4,
        ];
        // This synthetic DIB has no pending GDI writes.
        unsafe {
            std::ptr::copy_nonoverlapping(source.as_ptr(), surface.bits.cast(), source.len())
        };
        let bounds = ScreenRect {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        };
        let monitor = MonitorInfo {
            bounds,
            work_area: bounds,
            scale_factor: 1.0,
        };
        let crop = surface.crop(bounds).unwrap();
        let opts = CaptureOptions {
            max_edge: 1,
            jpeg_quality: 85,
            keep_pixels: true,
        };
        let rect = ScreenRect {
            x: -317,
            y: 156,
            ..bounds
        };
        let shot = crop.screenshot(rect, monitor, &opts).unwrap();
        assert_eq!(shot.rect, rect);
        let raw = shot.pixels.unwrap();
        assert_eq!((raw.width, raw.height), (shot.rect.width, shot.rect.height));
        assert_eq!(
            raw.bgra,
            [4, 5, 6, 255, 7, 8, 9, 255, 16, 17, 18, 255, 19, 20, 21, 255]
        );
        assert_eq!(shot.mime, "image/jpeg");
        let thumbnail =
            image::load_from_memory_with_format(&shot.bytes, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((thumbnail.width(), thumbnail.height()), (1, 1));

        let regular = crop
            .screenshot(
                rect,
                monitor,
                &CaptureOptions {
                    keep_pixels: false,
                    ..opts
                },
            )
            .unwrap();
        assert!(regular.pixels.is_none());
        assert_eq!(regular.rect, rect);
        assert_eq!(regular.bytes, shot.bytes);
    }

    #[test]
    fn localizes_empty_capture_details_and_display() {
        let rect = ScreenRect {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        };
        let opts = CaptureOptions {
            max_edge: 0,
            jpeg_quality: 0,
            keep_pixels: false,
        };
        for (lang, message) in [
            (Lang::ZhTw, "無法擷取螢幕：指定範圍不在任何螢幕內"),
            (Lang::ZhCn, "无法截取屏幕：指定区域不在任何屏幕内"),
            (
                Lang::Ja,
                "画面をキャプチャできません：指定した範囲はどの画面にも含まれていません",
            ),
            (
                Lang::En,
                "Could not capture the screen: This area is outside all screens",
            ),
        ] {
            scoped(lang, || match capture_rect(rect, &opts) {
                Err(error) => assert_eq!(error.to_string(), message),
                Ok(_) => panic!("Empty rectangle produced a screenshot"),
            });
        }
    }

    #[test]
    fn clips_rectangles_at_the_edges_of_the_virtual_desktop() {
        let desktop = ScreenRect {
            x: -100,
            y: -50,
            width: 400,
            height: 200,
        };
        let input = ScreenRect {
            x: -150,
            y: -10,
            width: 80,
            height: 200,
        };
        assert_eq!(
            intersect(input, desktop),
            Some(ScreenRect {
                x: -100,
                y: -10,
                width: 30,
                height: 160
            })
        );
        assert_eq!(intersect(ScreenRect { x: 300, ..input }, desktop), None);
        assert_eq!(
            intersect(
                ScreenRect {
                    width: 0,
                    ..desktop
                },
                desktop
            ),
            None
        );
        assert_eq!(
            intersect(
                ScreenRect {
                    width: u32::MAX,
                    ..desktop
                },
                desktop
            ),
            Some(desktop)
        );
    }

    #[test]
    fn copies_only_the_selected_rows_and_pixels() {
        let source = (0u8..48).collect::<Vec<_>>();
        let mut out = [0; 16];
        let area = ScreenRect {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        };
        assert_eq!(copy_crop(&source, 4, area, &mut out), Some(()));
        assert_eq!(
            out,
            [
                20, 21, 22, 23, 24, 25, 26, 27, 36, 37, 38, 39, 40, 41, 42, 43
            ]
        );
        assert_eq!(
            copy_crop(&source, 4, ScreenRect { x: -1, ..area }, &mut out),
            None
        );
        assert_eq!(
            copy_crop(&source, 4, ScreenRect { y: 2, ..area }, &mut out),
            None
        );
    }
}
