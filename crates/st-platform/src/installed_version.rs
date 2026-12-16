use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::ptr::{from_mut, null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows_sys::Win32::System::Registry::*;

// The AppId in this key must match installer/piculet.iss.
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{A622F197-E8EC-40DA-93C9-58F7E7A573F6}_is1";
const APP_PATH: &str = "Inno Setup: App Path";
const DISPLAY_VERSION: &str = "DisplayVersion";
const BACKSLASH: u16 = b'\\' as u16;

pub(crate) fn sync(version: &str) -> io::Result<()> {
    sync_key(UNINSTALL_KEY, version, || {
        let executable = std::env::current_exe()?;
        executable
            .parent()
            .map(Path::to_owned)
            .ok_or(io::Error::new(
                io::ErrorKind::InvalidData,
                "The executable has no parent directory",
            ))
    })
}

fn sync_key(
    subkey: &str,
    version: &str,
    executable_dir: impl FnOnce() -> io::Result<PathBuf>,
) -> io::Result<()> {
    let Some(key) = Key::open(subkey)? else {
        return Ok(());
    };
    let directory = key.string(APP_PATH)?;
    if !Path::new(&directory).is_absolute()
        || !matches_install_dir(Path::new(&directory), &executable_dir()?)?
        || key.string(DISPLAY_VERSION)? == version
    {
        return Ok(());
    }

    let (major, minor) = version_numbers(version)?;
    let names_and_values = [
        ("MajorVersion", major),
        ("MinorVersion", minor),
        ("VersionMajor", major),
        ("VersionMinor", minor),
    ];
    let mut updates = Vec::new();
    for (name, version) in names_and_values {
        if key.dword(name)?.is_some_and(|value| value != version) {
            updates.push((name, version));
        }
    }
    let writable = key.writable()?;
    for (name, version) in updates {
        writable.write(name, REG_DWORD, &version.to_le_bytes())?;
    }
    // Publish the display version last so a failed DWORD write can be retried at the next start.
    writable.write_string(DISPLAY_VERSION, version)
}

fn version_numbers(version: &str) -> io::Result<(u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next().and_then(|part| part.parse().ok());
    let minor = parts.next().and_then(|part| part.parse().ok());
    major.zip(minor).ok_or(io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid package version",
    ))
}

fn matches_install_dir(installed: &Path, executable: &Path) -> io::Result<bool> {
    if same_windows_dir(installed, executable) {
        return Ok(true);
    }
    // Canonical paths also reconcile 8.3 aliases and directory junctions.
    let installed = match installed.canonicalize() {
        Ok(installed) => installed,
        // The registered folder is gone; this executable cannot reside there.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(same_windows_dir(&installed, &executable.canonicalize()?))
}

fn same_windows_dir(a: &Path, b: &Path) -> bool {
    a.is_absolute() && b.is_absolute() && ordinal_eq(&path_spelling(a), &path_spelling(b))
}

fn path_spelling(path: &Path) -> Vec<u16> {
    let units: Vec<_> = path
        .as_os_str()
        .encode_wide()
        .map(|unit| {
            if unit == u16::from(b'/') {
                BACKSLASH
            } else {
                unit
            }
        })
        .collect();
    let verbatim = [BACKSLASH, BACKSLASH, u16::from(b'?'), BACKSLASH];
    let unc = [u16::from(b'U'), u16::from(b'N'), u16::from(b'C'), BACKSLASH];
    let mut normalized = match units.strip_prefix(&verbatim) {
        Some(tail)
            if tail
                .get(..unc.len())
                .is_some_and(|prefix| ordinal_eq(prefix, &unc)) =>
        {
            [BACKSLASH, BACKSLASH]
                .into_iter()
                .chain(tail[unc.len()..].iter().copied())
                .collect()
        }
        Some(tail) if tail.get(1..3) == Some(&[u16::from(b':'), BACKSLASH]) => tail.to_vec(),
        _ => units,
    };
    normalized.truncate(
        normalized
            .iter()
            .rposition(|&unit| unit != BACKSLASH)
            .map_or(0, |i| i + 1),
    );
    normalized
}

fn ordinal_eq(a: &[u16], b: &[u16]) -> bool {
    let (Ok(a_len), Ok(b_len)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
        return false;
    };
    unsafe { CompareStringOrdinal(a.as_ptr(), a_len, b.as_ptr(), b_len, 1) == CSTR_EQUAL }
}

struct Key(HKEY);

impl Key {
    fn open(subkey: &str) -> io::Result<Option<Self>> {
        let subkey = wide(subkey);
        let mut handle = null_mut();
        match unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut handle,
            )
        } {
            ERROR_SUCCESS => Ok(Some(Self(handle))),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            error => Err(io::Error::from_raw_os_error(error as i32)),
        }
    }

    fn writable(&self) -> io::Result<Self> {
        // Reopen the handle already checked, without resolving the uninstall path a second time.
        let mut handle = null_mut();
        status(unsafe { RegOpenKeyExW(self.0, null(), 0, KEY_SET_VALUE, &mut handle) })?;
        Ok(Self(handle))
    }

    fn string(&self, name: &str) -> io::Result<OsString> {
        let name = wide(name);
        let flags = RRF_RT_REG_SZ | RRF_NOEXPAND;
        let mut bytes = 0;
        status(unsafe {
            RegGetValueW(
                self.0,
                null(),
                name.as_ptr(),
                flags,
                null_mut(),
                null_mut(),
                &mut bytes,
            )
        })?;
        // Leave space for the terminating NUL that RegGetValueW may add.
        let mut data = vec![0u16; bytes.div_ceil(2) as usize + 1];
        bytes = data
            .len()
            .saturating_mul(2)
            .try_into()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        status(unsafe {
            RegGetValueW(
                self.0,
                null(),
                name.as_ptr(),
                flags,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        })?;
        if !bytes.is_multiple_of(2) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let content = data
            .get(..(bytes / 2) as usize)
            .and_then(|data| data.strip_suffix(&[0]))
            .filter(|data| !data.contains(&0))
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(OsString::from_wide(content))
    }

    fn dword(&self, name: &str) -> io::Result<Option<u32>> {
        let name = wide(name);
        let mut value = 0u32;
        let mut bytes = size_of::<u32>() as u32;
        let result = unsafe {
            RegGetValueW(
                self.0,
                null(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                from_mut(&mut value).cast(),
                &mut bytes,
            )
        };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        status(result)?;
        if bytes != size_of::<u32>() as u32 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(value))
    }

    fn write_string(&self, name: &str, value: &str) -> io::Result<()> {
        let data: Vec<_> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
        self.write(name, REG_SZ, &data)
    }

    fn write(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
        let name = wide(name);
        let bytes = data
            .len()
            .try_into()
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        status(unsafe { RegSetValueExW(self.0, name.as_ptr(), 0, kind, data.as_ptr(), bytes) })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn status(result: u32) -> io::Result<()> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_install_paths_by_windows_spelling() {
        let same = |a, b| same_windows_dir(Path::new(a), Path::new(b));
        assert!(same(r"C:\Programs\Piculet", r"c:\programs\PICULET"));
        assert!(same(r"C:\Programs\Piculet\\", "c:/Programs/Piculet/"));
        assert!(same(r"\\?\c:\Programs\Piculet", r"C:\Programs\Piculet\"));
        assert!(same(
            r"\\?\unc\HOST\Share\Piculet\",
            r"\\host\share\piculet"
        ));
        assert!(!same(r"C:\Programs\Piculet", r"C:\Programs\Portable"));
        assert!(!same(r"C:\", "C:"));
        assert!(!same("", r"C:\Programs\Piculet"));
        assert!(!same("", ""));
    }

    #[test]
    fn parses_version_components_for_dword_fields() {
        assert_eq!(version_numbers("12.34.0-beta.1+test").unwrap(), (12, 34));
        assert_eq!(
            version_numbers("1").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            version_numbers("4294967296.1.0").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn synchronizes_only_an_existing_matching_temporary_key() {
        let subkey = format!(r"Software\Piculet-Test-{}", std::process::id());
        let original = r"C:\Programs\Piculet";
        let running = || Ok(PathBuf::from(original));
        sync_key(&subkey, "2.3.4", || panic!("a missing key must be skipped")).unwrap();
        assert!(Key::open(&subkey).unwrap().is_none());

        let path = wide(&subkey);
        let mut handle = null_mut();
        let mut disposition = 0;
        status(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut handle,
                &mut disposition,
            )
        })
        .unwrap();
        let key = Key(handle);
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        // Bind the handle last so it closes before the cleanup guard deletes the key.
        let (cleanup, key) = (Cleanup(path), key);
        key.write_string(DISPLAY_VERSION, "1.0.0").unwrap();
        key.write("MajorVersion", REG_DWORD, &1u32.to_le_bytes())
            .unwrap();
        key.write("VersionMinor", REG_DWORD, &0u32.to_le_bytes())
            .unwrap();

        // An empty path and a different existing folder both leave the entry alone.
        key.write_string(APP_PATH, "").unwrap();
        sync_key(&subkey, "2.3.4", running).unwrap();
        assert_eq!(key.string(DISPLAY_VERSION).unwrap(), "1.0.0");
        let existing = std::env::current_dir().unwrap();
        key.write_string(APP_PATH, existing.to_str().unwrap())
            .unwrap();
        sync_key(&subkey, "2.3.4", || {
            Ok(existing.parent().unwrap().to_owned())
        })
        .unwrap();
        assert_eq!(key.string(DISPLAY_VERSION).unwrap(), "1.0.0");
        let alternate = existing.join(".");
        assert!(!same_windows_dir(&existing, &alternate));
        assert!(matches_install_dir(&existing, &alternate).unwrap());

        key.write_string(APP_PATH, r"\\?\c:\programs\PICULET\")
            .unwrap();
        sync_key(&subkey, "2.3.4", running).unwrap();
        assert_eq!(key.string(DISPLAY_VERSION).unwrap(), "2.3.4");
        assert_eq!(key.dword("MajorVersion").unwrap(), Some(2));
        assert_eq!(key.dword("VersionMinor").unwrap(), Some(3));
        assert_eq!(key.dword("MinorVersion").unwrap(), None);
        assert_eq!(key.dword("VersionMajor").unwrap(), None);

        key.write("MajorVersion", REG_DWORD, &0u32.to_le_bytes())
            .unwrap();
        sync_key(&subkey, "2.3.4", running).unwrap();
        assert_eq!(key.dword("MajorVersion").unwrap(), Some(0));
        key.write_string("MinorVersion", "invalid type").unwrap();
        assert!(sync_key(&subkey, "4.5.6", running).is_err());
        assert_eq!(key.string(DISPLAY_VERSION).unwrap(), "2.3.4");
        assert_eq!(key.dword("MajorVersion").unwrap(), Some(0));

        for name in ["MinorVersion", "VersionMajor"] {
            key.write(name, REG_DWORD, &0u32.to_le_bytes()).unwrap();
        }
        sync_key(&subkey, "4.5.6", running).unwrap();
        assert_eq!(key.string(DISPLAY_VERSION).unwrap(), "4.5.6");
        assert_eq!(key.dword("MajorVersion").unwrap(), Some(4));
        assert_eq!(key.dword("MinorVersion").unwrap(), Some(5));
        assert_eq!(key.dword("VersionMajor").unwrap(), Some(4));
        assert_eq!(key.dword("VersionMinor").unwrap(), Some(5));

        drop(key);
        drop(cleanup);
        assert!(Key::open(&subkey).unwrap().is_none());
    }

    struct Cleanup(Vec<u16>);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let result = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, self.0.as_ptr()) };
            if !std::thread::panicking() {
                status(result).unwrap();
            }
        }
    }
}
