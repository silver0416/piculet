//! Piculet 的介面語言。
//!
//! - [`Lang`]：支援的四種語言（繁體中文、簡體中文、日文、英文）。
//! - [`current`] / [`set_current`]：整個程式共用的目前語言（預設繁體中文，啟動時由主程式設定）。
//! - [`system_lang`]：依 Windows「慣用語言」清單挑第一個支援的語言。
//! - [`tr!`]：在使用的地方直接寫四種語言，少寫一種就編譯不過。
//!
//! ```
//! use st_i18n::{tr, Lang};
//! let key = "Ctrl+Shift+Space";
//! let text = st_i18n::scoped(Lang::En, || {
//!     tr!(
//!         zh_tw: format!("按 {key} 擷取"),
//!         zh_cn: format!("按 {key} 截取"),
//!         ja: format!("{key} でキャプチャ"),
//!         en: format!("Press {key} to capture"),
//!     )
//! });
//! assert_eq!(text, "Press Ctrl+Shift+Space to capture");
//! ```

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// 介面語言。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    /// 繁體中文（台灣）。
    ZhTw,
    /// 簡體中文（中國大陸）。
    ZhCn,
    /// 日文。
    Ja,
    /// 英文。
    En,
}

impl Lang {
    /// 介面上列出的順序。
    pub const ALL: [Lang; 4] = [Lang::ZhTw, Lang::ZhCn, Lang::Ja, Lang::En];

    /// BCP 47 代碼：`zh-TW`、`zh-CN`、`ja`、`en`。
    pub const fn code(self) -> &'static str {
        match self {
            Lang::ZhTw => "zh-TW",
            Lang::ZhCn => "zh-CN",
            Lang::Ja => "ja",
            Lang::En => "en",
        }
    }

    /// 用該語言自己寫的名稱（語言選單一律這樣顯示，不跟著目前語言翻）。
    pub const fn native_name(self) -> &'static str {
        match self {
            Lang::ZhTw => "繁體中文",
            Lang::ZhCn => "简体中文",
            Lang::Ja => "日本語",
            Lang::En => "English",
        }
    }

    /// 寬鬆解析語言標籤（大小寫、`-`／`_` 都可以）：
    /// `zh-Hant*`、`zh-TW`、`zh-HK`、`zh-MO` → 正體；`zh-Hans*`、`zh-CN`、`zh-SG`、只有 `zh` → 簡體；
    /// `ja*` → 日文；`en*` → 英文；其他回 `None`。
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let lower = tag.trim().to_ascii_lowercase();
        let mut parts = lower.split(['-', '_']).filter(|p| !p.is_empty());
        match parts.next()? {
            "zh" => {
                for part in parts {
                    match part {
                        "hant" | "tw" | "hk" | "mo" => return Some(Lang::ZhTw),
                        "hans" | "cn" | "sg" | "my" => return Some(Lang::ZhCn),
                        _ => {}
                    }
                }
                Some(Lang::ZhCn)
            }
            "ja" => Some(Lang::Ja),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Lang::ZhTw => 0,
            Lang::ZhCn => 1,
            Lang::Ja => 2,
            Lang::En => 3,
        }
    }

    const fn from_u8(v: u8) -> Lang {
        match v {
            1 => Lang::ZhCn,
            2 => Lang::Ja,
            3 => Lang::En,
            _ => Lang::ZhTw,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::ZhTw.to_u8());

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// 目前的介面語言。這條執行緒在 [`scoped`] 裡時回傳 scoped 指定的語言。
pub fn current() -> Lang {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| Lang::from_u8(CURRENT.load(Ordering::Relaxed)))
}

/// 設定整個程式的介面語言（只有主程式在啟動與切換語言時呼叫）。
pub fn set_current(lang: Lang) {
    CURRENT.store(lang.to_u8(), Ordering::Relaxed);
}

/// 只在這條執行緒、這個閉包裡改用 `lang`（測試用，不影響其他執行緒；閉包 panic 也會還原）。
pub fn scoped<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(self.0));
        }
    }
    let _restore = Restore(OVERRIDE.with(|o| o.replace(Some(lang))));
    f()
}

/// 依序找第一個支援的語言標籤。
pub fn first_supported<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<Lang> {
    tags.into_iter().find_map(Lang::from_tag)
}

/// 系統語言：Windows「設定 › 時間與語言 › 慣用語言」清單裡第一個支援的
/// （和市集 App 的規則一樣），沒有的話看 Windows 顯示語言，都不支援就用英文。
pub fn system_lang() -> Lang {
    first_supported(sys::preferred_languages().iter().map(String::as_str))
        .or_else(|| first_supported(sys::ui_languages().iter().map(String::as_str)))
        .unwrap_or(Lang::En)
}

/// 依目前語言（或 `lang;` 指定的語言）挑一個值；四種語言都要寫，順序固定。
///
/// ```
/// use st_i18n::{tr, Lang};
/// let s: &str = tr!(Lang::Ja; zh_tw: "設定", zh_cn: "设置", ja: "設定", en: "Settings");
/// assert_eq!(s, "設定");
/// ```
///
/// 只有選中的那一個運算式會被執行，所以可以放 `format!`。
#[macro_export]
macro_rules! tr {
    ($lang:expr; zh_tw: $zh_tw:expr, zh_cn: $zh_cn:expr, ja: $ja:expr, en: $en:expr $(,)?) => {
        match $lang {
            $crate::Lang::ZhTw => $zh_tw,
            $crate::Lang::ZhCn => $zh_cn,
            $crate::Lang::Ja => $ja,
            $crate::Lang::En => $en,
        }
    };
    (zh_tw: $zh_tw:expr, zh_cn: $zh_cn:expr, ja: $ja:expr, en: $en:expr $(,)?) => {
        $crate::tr!($crate::current(); zh_tw: $zh_tw, zh_cn: $zh_cn, ja: $ja, en: $en)
    };
}

#[cfg(windows)]
mod sys {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_MULTI_SZ, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// 以 NUL 分隔、兩個 NUL 結尾的字串清單。
    fn split_multi_sz(buf: &[u16]) -> Vec<String> {
        buf.split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }

    /// 使用者的慣用語言清單（`HKCU\Control Panel\International\User Profile\Languages`）。
    pub fn preferred_languages() -> Vec<String> {
        let key = wide(r"Control Panel\International\User Profile");
        let value = wide("Languages");
        let mut bytes: u32 = 0;
        // SAFETY: 字串以 NUL 結尾；第一次只問大小，第二次寫進大小足夠的緩衝區。
        unsafe {
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                null_mut(),
                null_mut(),
                &mut bytes,
            );
            if status != ERROR_SUCCESS || bytes == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
            let mut bytes = (buf.len() * 2) as u32;
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            );
            if status != ERROR_SUCCESS {
                return Vec::new();
            }
            buf.truncate((bytes as usize) / 2);
            split_multi_sz(&buf)
        }
    }

    /// Windows 顯示語言（含備援語言）。
    pub fn ui_languages() -> Vec<String> {
        let mut count: u32 = 0;
        let mut len: u32 = 0;
        // SAFETY: 第一次傳 null 只問長度（字元數），第二次寫進長度足夠的緩衝區。
        unsafe {
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, null_mut(), &mut len) == 0 || len == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u16; len as usize];
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len) == 0 {
                return Vec::new();
            }
            split_multi_sz(&buf)
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn preferred_languages() -> Vec<String> {
        Vec::new()
    }

    pub fn ui_languages() -> Vec<String> {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .map(|v| v.split('.').next().unwrap_or_default().to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tags() {
        let cases = [
            ("zh-Hant-TW", Some(Lang::ZhTw)),
            ("zh-TW", Some(Lang::ZhTw)),
            ("zh_hk", Some(Lang::ZhTw)),
            ("zh-MO", Some(Lang::ZhTw)),
            ("zh-Hant", Some(Lang::ZhTw)),
            ("zh-Hans-CN", Some(Lang::ZhCn)),
            ("zh-CN", Some(Lang::ZhCn)),
            ("zh-SG", Some(Lang::ZhCn)),
            ("zh", Some(Lang::ZhCn)),
            ("ja", Some(Lang::Ja)),
            ("ja-JP", Some(Lang::Ja)),
            ("en-US", Some(Lang::En)),
            ("EN", Some(Lang::En)),
            ("ko-KR", None),
            ("", None),
            ("  ", None),
        ];
        for (tag, want) in cases {
            assert_eq!(Lang::from_tag(tag), want, "{tag}");
        }
    }

    #[test]
    fn codes_round_trip() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_tag(lang.code()), Some(lang));
            assert_eq!(Lang::from_u8(lang.to_u8()), lang);
        }
    }

    #[test]
    fn first_supported_skips_unknown() {
        assert_eq!(first_supported(["ko-KR", "fr", "ja", "en-US"]), Some(Lang::Ja));
        assert_eq!(first_supported(["zh-Hant-TW", "ja"]), Some(Lang::ZhTw));
        assert_eq!(first_supported(["ko", "de"]), None);
    }

    #[test]
    fn scoped_overrides_only_inside() {
        let inside = scoped(Lang::Ja, || {
            let nested = scoped(Lang::En, current);
            assert_eq!(nested, Lang::En);
            current()
        });
        assert_eq!(inside, Lang::Ja);
        // 只看這條執行緒的覆寫：全域語言可能正被 set_current_is_global 改著。
        assert_eq!(OVERRIDE.with(Cell::get), None);
    }

    #[test]
    fn scoped_restores_after_panic() {
        let r = std::panic::catch_unwind(|| scoped(Lang::En, || panic!("boom")));
        assert!(r.is_err());
        assert_eq!(OVERRIDE.with(Cell::get), None);
    }

    #[test]
    fn tr_picks_and_formats() {
        let key = "F8";
        for (lang, want) in [
            (Lang::ZhTw, "按 F8"),
            (Lang::ZhCn, "按下 F8"),
            (Lang::Ja, "F8 を押す"),
            (Lang::En, "Press F8"),
        ] {
            let got = scoped(lang, || {
                tr!(
                    zh_tw: format!("按 {key}"),
                    zh_cn: format!("按下 {key}"),
                    ja: format!("{key} を押す"),
                    en: format!("Press {key}"),
                )
            });
            assert_eq!(got, want);
            let explicit: &str = tr!(lang; zh_tw: "a", zh_cn: "b", ja: "c", en: "d");
            assert_eq!(explicit, ["a", "b", "c", "d"][lang.to_u8() as usize]);
        }
    }

    #[test]
    fn set_current_is_global() {
        // 其他測試都用 scoped，這裡改全域不會影響它們。
        let before = Lang::from_u8(CURRENT.load(Ordering::Relaxed));
        set_current(Lang::Ja);
        assert_eq!(std::thread::spawn(current).join().unwrap(), Lang::Ja);
        set_current(before);
    }

    #[cfg(windows)]
    #[test]
    fn reads_system_lists_without_crashing() {
        // 只確認讀得到、不會壞；內容依機器而定（--nocapture 可以看到）。
        eprintln!(
            "preferred={:?} ui={:?} system_lang={:?}",
            sys::preferred_languages(),
            sys::ui_languages(),
            system_lang()
        );
    }
}
