use crate::{Hotkey, PlatformError};
use std::fmt;

const F1: u32 = 0x70;
const F24: u32 = 0x87;

// Canonical name first, followed by any accepted aliases and GPUI punctuation.
const NAMED_KEYS: &[(u32, &[&str])] = &[
    (0x08, &["Backspace", "Back"]),
    (0x09, &["Tab"]),
    (0x0d, &["Enter", "Return"]),
    (0x13, &["Pause", "Break"]),
    (0x14, &["CapsLock", "Caps"]),
    (0x1b, &["Escape", "Esc"]),
    (0x20, &["Space", "Spacebar"]),
    (0x21, &["PageUp", "PgUp", "Prior"]),
    (0x22, &["PageDown", "PgDown", "PgDn", "Next"]),
    (0x23, &["End"]),
    (0x24, &["Home"]),
    (0x25, &["Left", "ArrowLeft"]),
    (0x26, &["Up", "ArrowUp"]),
    (0x27, &["Right", "ArrowRight"]),
    (0x28, &["Down", "ArrowDown"]),
    (0x2c, &["PrintScreen", "Print", "PrtSc"]),
    (0x2d, &["Insert", "Ins"]),
    (0x2e, &["Delete", "Del"]),
    (0x90, &["NumLock"]),
    (0x91, &["ScrollLock"]),
    (0xba, &["Semicolon", ";"]),
    (0xbb, &["Equals", "Equal", "Plus", "=", "+"]),
    (0xbc, &["Comma", ","]),
    (0xbd, &["Minus", "Hyphen", "-"]),
    (0xbe, &["Period", "Dot", "."]),
    (0xbf, &["Slash", "ForwardSlash", "/"]),
    (0xc0, &["Backtick", "Grave", "`"]),
    (0xdb, &["LeftBracket", "OpenBracket", "["]),
    (0xdc, &["Backslash", "\\"]),
    (0xdd, &["RightBracket", "CloseBracket", "]"]),
    (0xde, &["Quote", "Apostrophe", "'"]),
];

fn modifier(key: &str) -> Option<u8> {
    [
        &["Ctrl", "Control", "Ctl"][..],
        &["Alt", "Option"],
        &["Shift"],
        &[
            "Win", "Windows", "Super", "Meta", "Cmd", "Command", "Platform",
        ],
    ]
    .iter()
    .position(|aliases| aliases.iter().any(|name| name.eq_ignore_ascii_case(key)))
    .map(|index| 1 << index)
}

fn key_code(key: &str) -> Option<u32> {
    if let [byte] = *key.as_bytes()
        && byte.is_ascii_alphanumeric()
    {
        return Some(u32::from(byte.to_ascii_uppercase()));
    }
    if let Some(number) = key.strip_prefix(['f', 'F'])
        && !number.starts_with('0')
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(number @ 1..=24) = number.parse::<u32>()
    {
        return Some(F1 + number - 1);
    }
    NAMED_KEYS
        .iter()
        .find(|(_, names)| names.iter().any(|name| name.eq_ignore_ascii_case(key)))
        .map(|(vk, _)| *vk)
}

fn named_key(vk: u32) -> Option<&'static str> {
    NAMED_KEYS
        .iter()
        .find(|(code, _)| *code == vk)
        .map(|(_, names)| names[0])
}

fn is_alphanumeric(vk: u32) -> bool {
    u8::try_from(vk).is_ok_and(|key| key.is_ascii_uppercase() || key.is_ascii_digit())
}

pub(crate) fn is_valid(hotkey: Hotkey) -> bool {
    (F1..=F24).contains(&hotkey.vk)
        || ((hotkey.ctrl || hotkey.alt || hotkey.shift || hotkey.win)
            && (is_alphanumeric(hotkey.vk) || named_key(hotkey.vk).is_some()))
}

pub(crate) fn parse(input: &str) -> Result<Hotkey, PlatformError> {
    let invalid = || PlatformError::InvalidHotkey(input.into());
    let mut modifiers = 0;
    let mut vk = None;
    for key in input.split('+').map(str::trim) {
        if let Some(bit) = modifier(key) {
            if modifiers & bit != 0 {
                return Err(invalid());
            }
            modifiers |= bit;
        } else if vk.is_none() {
            vk = Some(key_code(key).ok_or_else(invalid)?);
        } else {
            return Err(invalid());
        }
    }

    let hotkey = Hotkey {
        ctrl: modifiers & 1 != 0,
        alt: modifiers & 2 != 0,
        shift: modifiers & 4 != 0,
        win: modifiers & 8 != 0,
        vk: vk.ok_or_else(invalid)?,
    };
    is_valid(hotkey).then_some(hotkey).ok_or_else(invalid)
}

pub(crate) fn display(hotkey: Hotkey, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for (enabled, prefix) in [
        (hotkey.ctrl, "Ctrl+"),
        (hotkey.alt, "Alt+"),
        (hotkey.shift, "Shift+"),
        (hotkey.win, "Win+"),
    ] {
        if enabled {
            f.write_str(prefix)?;
        }
    }
    match hotkey.vk {
        F1..=F24 => write!(f, "F{}", hotkey.vk - F1 + 1),
        vk if is_alphanumeric(vk) => write!(f, "{}", vk as u8 as char),
        vk => match named_key(vk) {
            Some(name) => f.write_str(name),
            None => write!(f, "VK(0x{vk:X})"),
        },
    }
}

pub(crate) fn from_gpui(
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key: &str,
) -> Option<Hotkey> {
    from_gpui_with_scan(ctrl, alt, shift, win, key, scan_printable_key)
}

fn from_gpui_with_scan(
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key: &str,
    scan: impl FnOnce(u16) -> i16,
) -> Option<Hotkey> {
    let (vk, inferred_shift) = if let Some(vk) = key_code(key)
        && key != "+"
    {
        (vk, false)
    } else {
        // GPUI folds Shift into symbols such as '+' and '!' on Windows.
        // The textual shortcut alias "Plus" can continue to denote VK_OEM_PLUS.
        let mut chars = key.chars();
        let character = chars.next().filter(|ch| !ch.is_control())?;
        if chars.next().is_some() {
            return None;
        }
        let unit = u16::try_from(u32::from(character)).ok()?;
        let result = scan(unit);
        if result == -1 {
            return None;
        }
        let [vk, layout_modifiers] = result.to_le_bytes();
        const SHIFT: u8 = 1;
        const CONTROL: u8 = 2;
        const ALT: u8 = 4;
        let permitted = SHIFT | (u8::from(ctrl) * CONTROL) | (u8::from(alt) * ALT);
        if layout_modifiers & !permitted != 0 {
            return None;
        }
        (u32::from(vk), layout_modifiers & SHIFT != 0)
    };
    let hotkey = Hotkey {
        ctrl,
        alt,
        shift: shift || inferred_shift,
        win,
        vk,
    };
    is_valid(hotkey).then_some(hotkey)
}

fn scan_printable_key(key: u16) -> i16 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, VkKeyScanExW};
        unsafe { VkKeyScanExW(key, GetKeyboardLayout(0)) }
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_and_key_aliases_have_canonical_output() {
        for (input, canonical) in [
            (" Meta + Shift + option + cTl + a ", "Ctrl+Alt+Shift+Win+A"),
            ("Control+return", "Ctrl+Enter"),
            ("cmd+esc", "Win+Escape"),
            ("super+pgup", "Win+PageUp"),
            ("Alt+pgdn", "Alt+PageDown"),
            ("Control+,", "Ctrl+Comma"),
            ("q+Alt", "Alt+Q"),
        ] {
            let hotkey: Hotkey = input.parse().unwrap();
            assert_eq!(hotkey.to_string(), canonical);
            assert_eq!(canonical.parse(), Ok(hotkey));
        }
    }

    #[test]
    fn every_supported_vk_round_trips() {
        for key in ('A'..='Z')
            .chain('0'..='9')
            .map(|key| key.to_string())
            .chain(NAMED_KEYS.iter().map(|(_, names)| names[0].into()))
            .chain((1..=24).map(|number| format!("F{number}")))
        {
            let text = format!("Ctrl+Shift+{key}");
            let hotkey: Hotkey = text.parse().unwrap();
            assert_eq!(hotkey.to_string(), text);
            assert_eq!(hotkey.to_string().parse(), Ok(hotkey));
        }
        for number in 1..=24 {
            let text = format!("F{number}");
            assert_eq!(text.parse::<Hotkey>().unwrap().to_string(), text);
        }
    }

    #[test]
    fn rejects_malformed_or_unsupported_combinations() {
        for input in [
            "",
            "Ctrl",
            "Ctrl+Alt",
            "Ctrl++Q",
            "Ctrl+Q+",
            "+F1",
            "Shift+Ctrl+Ctl+Q",
            "Ctrl+Alt+Q+F1",
            "Ctrl+LOL",
            "A",
            "1",
            "Esc",
            "F0",
            "F25",
            "F01",
            "F+1",
            "Ctrl+α",
        ] {
            assert_eq!(
                input.parse::<Hotkey>(),
                Err(PlatformError::InvalidHotkey(input.into()))
            );
        }
    }

    #[test]
    fn maps_gpui_keys_to_windows_virtual_keys() {
        for (name, vk) in [
            ("a", 0x41),
            ("1", 0x31),
            ("space", 0x20),
            ("enter", 0x0d),
            ("tab", 0x09),
            ("f1", 0x70),
            ("f24", 0x87),
            ("up", 0x26),
            ("down", 0x28),
            ("left", 0x25),
            ("right", 0x27),
            ("home", 0x24),
            ("end", 0x23),
            ("pageup", 0x21),
            ("pagedown", 0x22),
            ("insert", 0x2d),
            ("delete", 0x2e),
            ("backspace", 0x08),
            ("escape", 0x1b),
            ("-", 0xbd),
            ("=", 0xbb),
            ("[", 0xdb),
            ("]", 0xdd),
            (";", 0xba),
            ("'", 0xde),
            (",", 0xbc),
            (".", 0xbe),
            ("/", 0xbf),
            ("\\", 0xdc),
            ("`", 0xc0),
        ] {
            let hotkey = Hotkey::from_gpui(true, false, true, true, name).unwrap();
            assert_eq!(
                hotkey,
                Hotkey {
                    ctrl: true,
                    alt: false,
                    shift: true,
                    win: true,
                    vk
                }
            );
            assert_eq!(hotkey.to_string().parse(), Ok(hotkey));
        }
        for key in ["control", "ctrl", "shift", "alt", "platform", "unknown", ""] {
            assert_eq!(Hotkey::from_gpui(true, true, true, true, key), None);
        }
        assert_eq!(
            Hotkey::from_gpui(false, false, false, false, "escape"),
            None
        );
        assert_eq!(Hotkey::from_gpui(false, false, false, false, "a"), None);
        assert_eq!(
            Hotkey::from_gpui(false, false, false, false, "f8"),
            "F8".parse().ok()
        );
    }

    #[test]
    fn recovers_shift_folded_into_gpui_printable_keys() {
        let us_layout = |key| match u8::try_from(key).ok() {
            Some(b'+') => 0x01bb,
            Some(b'!') => 0x0131,
            _ => -1,
        };
        assert_eq!(
            from_gpui_with_scan(true, false, false, false, "+", us_layout),
            "Ctrl+Shift+Equals".parse().ok()
        );
        assert_eq!(
            from_gpui_with_scan(true, false, false, false, "!", us_layout),
            "Ctrl+Shift+1".parse().ok()
        );
        assert_eq!(
            from_gpui_with_scan(false, true, false, true, "+", us_layout),
            "Alt+Shift+Win+Equals".parse().ok()
        );
        assert_eq!(
            from_gpui_with_scan(true, false, false, false, "!", |_| -1),
            None
        );
        assert_eq!(
            from_gpui_with_scan(true, false, true, false, "=", |_| panic!("known OEM key")),
            "Ctrl+Shift+Equals".parse().ok()
        );
    }
}
