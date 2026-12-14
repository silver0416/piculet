use crate::BgraImage;
use std::mem::size_of;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};

pub(crate) const FIXTURES: [(st_i18n::Lang, &str, &str); 4] = [
    (
        st_i18n::Lang::ZhTw,
        "Microsoft JhengHei UI",
        "今天是個晴朗的好日子",
    ),
    (
        st_i18n::Lang::ZhCn,
        "Microsoft YaHei UI",
        "屏幕文字识别测试",
    ),
    (
        st_i18n::Lang::Ja,
        "Yu Gothic UI",
        "画面の文字を読み取ります",
    ),
    (st_i18n::Lang::En, "Segoe UI", "Welcome to the reading test"),
];

pub(crate) fn draw(
    width: u32,
    height: u32,
    font: &str,
    font_pixels: i32,
    text: &str,
    columns: u32,
    rows: u32,
) -> BgraImage {
    let font: Vec<_> = font.encode_utf16().chain([0]).collect();
    let wide: Vec<_> = text.encode_utf16().collect();
    let mut memory = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut memory, null_mut(), 0);
        assert!(!dc.is_null() && !bitmap.is_null() && !memory.is_null());
        let previous = SelectObject(dc, bitmap);
        let font = CreateFontW(
            -font_pixels,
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
            font.as_ptr(),
        );
        assert!(!font.is_null());
        let previous_font = SelectObject(dc, font);
        PatBlt(dc, 0, 0, width as i32, height as i32, WHITENESS);
        SetTextColor(dc, 0);
        SetBkMode(dc, TRANSPARENT as i32);
        for row in 0..rows {
            for column in 0..columns {
                let x = 18 + column * (width / columns);
                let y = 14 + row * (height / rows);
                assert_ne!(
                    TextOutW(dc, x as i32, y as i32, wide.as_ptr(), wide.len() as i32),
                    0
                );
            }
        }
        assert_ne!(GdiFlush(), 0);
        let pixels =
            std::slice::from_raw_parts(memory.cast::<u8>(), (width * height * 4) as usize).to_vec();
        SelectObject(dc, previous_font);
        SelectObject(dc, previous);
        DeleteObject(font);
        DeleteObject(bitmap);
        DeleteDC(dc);
        pixels
    };
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    BgraImage {
        width,
        height,
        data,
    }
}

pub(crate) fn memory_mib() -> (f64, f64, f64) {
    let mut counts = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let measured = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counts).cast(),
            size,
        )
    };
    assert_ne!(measured, 0);
    let mib = |bytes| bytes as f64 / 1_048_576.0;
    (
        mib(counts.WorkingSetSize),
        mib(counts.PeakWorkingSetSize),
        mib(counts.PrivateUsage),
    )
}
