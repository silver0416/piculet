use std::ffi::{OsStr, OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{copy_nonoverlapping, null};

use crate::UPDATED_FROM_ARG;

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_DELETE: u32 = 4;
const DELETE: u32 = 0x0001_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_RENAME_INFO: i32 = 3;
const FILE_DISPOSITION_INFO: i32 = 4;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct StartupInfo {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    chars_x: u32,
    chars_y: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved_size: u16,
    reserved_data: *mut u8,
    stdin: Handle,
    stdout: Handle,
    stderr: Handle,
}

#[repr(C)]
#[derive(Default)]
struct ProcessInfo {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct FileInfo {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}

#[repr(C)]
struct RenameInfo {
    flags: u32,
    root_directory: Handle,
    file_name_length: u32,
    file_name: [u16; 1],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup_info: *const StartupInfo,
        process_info: *mut ProcessInfo,
    ) -> i32;
    fn GetFileInformationByHandle(file: Handle, info: *mut FileInfo) -> i32;
    fn GetFinalPathNameByHandleW(file: Handle, path: *mut u16, length: u32, flags: u32) -> u32;
    fn SetFileInformationByHandle(file: Handle, class: i32, data: *const c_void, len: u32) -> i32;
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<_> = text.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"));
    }
    wide.push(0);
    Ok(wide)
}

pub(crate) fn options(delete: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .access_mode(GENERIC_READ | if delete { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ | if delete { 0 } else { FILE_SHARE_DELETE })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options
}

pub(crate) fn download_options() -> OpenOptions {
    let mut options = options(true);
    options
        .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
        .write(true)
        .create_new(true);
    options
}

pub(crate) fn allows_previous_path(previous: &Path, exe: &Path) -> bool {
    fn prefix(path: &Path) -> Option<Prefix<'_>> {
        match path.components().next()? {
            Component::Prefix(prefix) => Some(prefix.kind()),
            _ => None,
        }
    }

    match prefix(previous) {
        Some(Prefix::UNC(..) | Prefix::VerbatimUNC(..)) => {
            matches!(prefix(exe), Some(Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
        }
        Some(Prefix::VerbatimDisk(drive)) => prefix(exe) == Some(Prefix::VerbatimDisk(drive)),
        Some(Prefix::DeviceNS(_) | Prefix::Verbatim(_)) => false,
        _ => {
            // Reject namespace-like spellings even when the path parser cannot extract a prefix.
            let path = previous.as_os_str().as_encoded_bytes();
            let separator = |byte| matches!(byte, b'\\' | b'/');
            !matches!(path, [first, second, ..] if separator(*first) && separator(*second))
                && !matches!(path, [first, b'?', b'?', last, ..] if separator(*first) && separator(*last))
        }
    }
}

pub(crate) fn is_regular(metadata: &std::fs::Metadata) -> bool {
    metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

pub(crate) fn identity(file: &File) -> io::Result<(u32, u32, u32)> {
    let mut info = FileInfo::default();
    // SAFETY: The handle is live and the output has the BY_HANDLE_FILE_INFORMATION layout.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((info.volume, info.index_high, info.index_low))
}

pub(crate) fn final_path(file: &File) -> io::Result<PathBuf> {
    let mut path = vec![0; 260];
    loop {
        // SAFETY: The live handle and the writable UTF-16 buffer have the advertised sizes.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                path.as_mut_ptr(),
                path.len() as u32,
                0,
            )
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < path.len() {
            return Ok(OsString::from_wide(&path[..length]).into());
        }
        path.resize(length + 1, 0);
    }
}

pub(crate) fn delete(file: &File) -> io::Result<()> {
    let delete: u8 = 1; // FILE_DISPOSITION_INFO contains a single BOOLEAN.
    // SAFETY: The live file was opened with DELETE access and the input is valid for this class.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FILE_DISPOSITION_INFO,
            (&raw const delete).cast(),
            1,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn rename(file: &File, to: &Path) -> io::Result<()> {
    let name = wide(to.as_os_str())?;
    let name_offset = offset_of!(RenameInfo, file_name);
    let bytes = (name_offset + name.len() * size_of::<u16>()).max(size_of::<RenameInfo>());
    let len =
        u32::try_from(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    // The native variable-length structure requires pointer alignment.
    let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<RenameInfo>();
    // SAFETY: The aligned, zeroed buffer includes the header and all UTF-16 units.
    // Zero flags request a non-replacing move, and a null root uses the absolute name.
    let renamed = unsafe {
        (*info).file_name_length = ((name.len() - 1) * size_of::<u16>()) as u32;
        copy_nonoverlapping(
            name.as_ptr(),
            buffer.as_mut_ptr().cast::<u8>().add(name_offset).cast(),
            name.len(),
        );
        SetFileInformationByHandle(file.as_raw_handle(), FILE_RENAME_INFO, info.cast(), len)
    };
    if renamed == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn launch(exe: &Path, previous: &Path, directory: &Path) -> io::Result<()> {
    let application = wide(exe.as_os_str())?;
    let directory = wide(directory.as_os_str())?;
    let mut command = OsString::from("\"");
    for (index, path) in [exe, previous].into_iter().enumerate() {
        // Only file paths are quoted. Valid Windows file names contain neither quotes nor a
        // trailing directory separator, so they need no additional escaping.
        if path.as_os_str().as_encoded_bytes().ends_with(b"\\")
            || path.as_os_str().as_encoded_bytes().ends_with(b"/")
            || path
                .as_os_str()
                .encode_wide()
                .any(|unit| unit == u16::from(b'"'))
            || path.file_name().is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid executable path",
            ));
        }
        command.push(path);
        command.push("\"");
        if index == 0 {
            command.push(" ");
            command.push(UPDATED_FROM_ARG);
            command.push(" \"");
        }
    }
    let mut command = wide(&command)?;
    let startup = StartupInfo {
        size: size_of::<StartupInfo>() as u32,
        ..Default::default()
    };
    let mut process = ProcessInfo::default();
    // SAFETY: The inputs remain valid, command is writable, and both structures have the Win32 layout.
    let launched = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            directory.as_ptr(),
            &startup,
            &mut process,
        )
    };
    if launched == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: On success CreateProcessW transfers ownership of both handles.
    unsafe {
        drop(OwnedHandle::from_raw_handle(process.process));
        drop(OwnedHandle::from_raw_handle(process.thread));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_rejects_trailing_separators_before_creating_a_process() {
        for separator in ['\\', '/'] {
            let invalid = format!("Piculet.exe{separator}");
            let invalid = Path::new(&invalid);
            let previous = Path::new(".Piculet-backup.old");
            let exe = Path::new("Piculet.exe");
            let cwd = Path::new(".");
            assert_eq!(
                launch(invalid, previous, cwd).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                launch(exe, invalid, cwd).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn allows_backup_names_on_network_paths_or_mapped_drives() {
        for (exe, previous) in [
            (
                r"\\host\share\Piculet.exe",
                r"\\host\share\.Piculet-backup.old",
            ),
            (
                r"\\?\UNC\host\share\Piculet.exe",
                r"\\?\UNC\host\share\.Piculet-backup.old",
            ),
            (r"Z:\Piculet.exe", r"Z:\.Piculet-backup.old"),
            (r"\\?\C:\Piculet.exe", r"\\?\C:\.Piculet-backup.old"),
        ] {
            assert!(allows_previous_path(Path::new(previous), Path::new(exe)));
        }
        assert!(!allows_previous_path(
            Path::new(r"\\?\D:\.Piculet-backup.old"),
            Path::new(r"C:\Piculet.exe")
        ));
    }
}
