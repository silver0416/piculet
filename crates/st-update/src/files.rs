use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use st_i18n::tr;

use crate::release::{Api, network, version_parts};
use crate::{Finished, StagedUpdate, UPDATE_MARKER, UPDATED_FROM_ARG, UpdateError, UpdateInfo};

const CHUNK_SIZE: usize = 64 * 1024;
const BUFFERED_CHUNKS: usize = 2;
const CANCEL_POLL: Duration = Duration::from_millis(100);
const PROGRESS_BYTES: u64 = 256 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY_INTERVAL: Duration = Duration::from_millis(100);
const INSTALL_RETRY_TIMEOUT: Duration = Duration::from_secs(2);
const PREFIX: &str = ".Piculet-";
const STAGE_SUFFIX: &str = ".download";
const OLD_SUFFIX: &str = ".old";

static OPERATIONS: Mutex<()> = Mutex::new(());
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

fn io_error(error: io::Error) -> UpdateError {
    UpdateError::Io(error.to_string())
}

fn directory(path: &Path) -> Option<&Path> {
    path.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })
}

fn stage_name(version: &str) -> Option<String> {
    version_parts(version).map(|_| format!("{PREFIX}{version}{STAGE_SUFFIX}"))
}

fn tagged_name(path: &Path, suffix: &str) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.as_encoded_bytes();
        name.starts_with(PREFIX.as_bytes())
            && name.ends_with(suffix.as_bytes())
            && name.len() > PREFIX.len() + suffix.len()
            && !name.contains(&b':')
    })
}

fn unique_path(folder: &Path, suffix: &str) -> PathBuf {
    let ticks = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let nonce = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(
        "{PREFIX}{}-{ticks:x}-{nonce:x}{suffix}",
        std::process::id()
    ))
}

#[cfg(windows)]
use crate::windows::{identity, is_regular, launch};

#[cfg(not(windows))]
fn is_regular(metadata: &Metadata) -> bool {
    metadata.is_file()
}

#[cfg(unix)]
fn identity(file: &File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let info = file.metadata()?;
    Ok((info.dev(), info.ino()))
}

fn move_opened(_file: &File, _from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::rename(_file, to);
    #[cfg(not(windows))]
    {
        match fs::symlink_metadata(to) {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        fs::rename(_from, to)
    }
}

#[cfg(not(windows))]
fn launch(exe: &Path, previous: &Path, folder: &Path) -> io::Result<()> {
    std::process::Command::new(exe)
        .arg(UPDATED_FROM_ARG)
        .arg(previous)
        .current_dir(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

fn same_directory(first: &Path, second: &Path) -> bool {
    let canonical = |path: &Path| directory(path).and_then(|parent| fs::canonicalize(parent).ok());
    canonical(first).is_some_and(|first| canonical(second).as_ref() == Some(&first))
}

fn regular_metadata(path: &Path) -> io::Result<Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    if !is_regular(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file",
        ));
    }
    Ok(metadata)
}

fn open_regular(path: &Path, delete: bool) -> io::Result<File> {
    regular_metadata(path)?;
    #[cfg(windows)]
    let file = crate::windows::options(delete).open(path)?;
    #[cfg(not(windows))]
    let file = {
        let _ = delete;
        File::open(path)?
    };
    if !is_regular(&file.metadata()?) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file",
        ));
    }
    Ok(file)
}

fn probe_write(folder: &Path) -> Result<(), UpdateError> {
    loop {
        let probe = unique_path(folder, ".probe");
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                drop(file);
                return fs::remove_file(probe).map_err(|_| UpdateError::NotWritable);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(UpdateError::NotWritable),
        }
    }
}

fn regular_files(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| regular_metadata(path).is_ok())
}

fn remove_stale_downloads(folder: &Path) {
    for path in regular_files(folder).filter(|path| tagged_name(path, STAGE_SUFFIX)) {
        let _ = fs::remove_file(path);
    }
}

struct IncompleteDownload {
    file: File,
    path: PathBuf,
    complete: bool,
}

impl IncompleteDownload {
    fn create(path: PathBuf) -> io::Result<Self> {
        #[cfg(windows)]
        let file = crate::windows::download_options().open(&path)?;
        #[cfg(not(windows))]
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            file,
            path,
            complete: false,
        })
    }
}

impl Drop for IncompleteDownload {
    fn drop(&mut self) {
        if !self.complete {
            let _ = remove_opened(&self.file, &self.path);
        }
    }
}

struct DownloadStream {
    chunks: mpsc::Receiver<Result<Vec<u8>, UpdateError>>,
    stopped: Arc<AtomicBool>,
}

impl DownloadStream {
    fn start(api: Api, url: String) -> Result<Self, UpdateError> {
        let (send, chunks) = mpsc::sync_channel(BUFFERED_CHUNKS);
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stopped);
        std::thread::Builder::new()
            .name("piculet-update-download".into())
            .spawn(move || {
                let transfer = || -> Result<(), UpdateError> {
                    if worker_stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let mut body = api.asset_body(&url)?;
                    let mut reader = body.as_reader();
                    while !worker_stop.load(Ordering::Relaxed) {
                        let mut chunk = vec![0; CHUNK_SIZE];
                        let len = reader.read(&mut chunk).map_err(network)?;
                        chunk.truncate(len);
                        if send.send(Ok(chunk)).is_err() || len == 0 {
                            break;
                        }
                    }
                    Ok(())
                };
                if let Err(error) = transfer() {
                    let _ = send.send(Err(error));
                }
            })
            .map_err(io_error)?;
        Ok(Self { chunks, stopped })
    }

    fn next(&self, cancel: &AtomicBool) -> Result<Vec<u8>, UpdateError> {
        loop {
            check_cancel(cancel)?;
            let received = self.chunks.recv_timeout(CANCEL_POLL);
            check_cancel(cancel)?;
            match received {
                Ok(chunk) => return chunk,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(network("Download stream ended before completion"));
                }
            }
        }
    }
}

impl Drop for DownloadStream {
    fn drop(&mut self) {
        // Dropping the receiver unblocks a pending send. An in-flight network read can finish
        // without retaining the output file or making the caller wait.
        self.stopped.store(true, Ordering::Relaxed);
    }
}

fn lock_download(cancel: &AtomicBool) -> Result<MutexGuard<'static, ()>, UpdateError> {
    loop {
        check_cancel(cancel)?;
        match OPERATIONS.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(error)) => return Ok(error.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(CANCEL_POLL),
        }
    }
}

pub(crate) fn download(
    api: &Api,
    info: &UpdateInfo,
    exe: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<StagedUpdate, UpdateError> {
    let asset = info
        .asset
        .as_ref()
        .filter(|asset| api.valid_asset(asset))
        .ok_or_else(|| UpdateError::BadResponse("Missing or invalid update asset".into()))?;
    let filename = stage_name(&info.version)
        .ok_or_else(|| UpdateError::BadResponse("Invalid release version".into()))?;
    let folder = directory(exe).ok_or(UpdateError::NotWritable)?;
    let _operation = lock_download(cancel)?;
    probe_write(folder)?;

    let path = folder.join(filename);
    remove_stale_downloads(folder);
    let mut incomplete = IncompleteDownload::create(path).map_err(io_error)?;
    let file = &mut incomplete.file;
    progress(0, asset.size);
    check_cancel(cancel)?;
    let stream = DownloadStream::start(api.clone(), asset.url.clone())?;
    let mut digest = Sha256::new();
    let mut done = 0;
    let mut last_position = 0;
    let mut last_report = Instant::now();
    loop {
        let chunk = stream.next(cancel)?;
        if chunk.is_empty() {
            break;
        }
        done += chunk.len() as u64;
        if done > asset.size {
            return Err(UpdateError::Verification);
        }
        digest.update(&chunk);
        file.write_all(&chunk).map_err(io_error)?;
        if done < asset.size
            && done - last_position >= PROGRESS_BYTES
            && last_report.elapsed() >= PROGRESS_INTERVAL
        {
            progress(done, asset.size);
            last_position = done;
            last_report = Instant::now();
        }
    }
    file.sync_all().map_err(io_error)?;
    let hash = format!("{:x}", digest.finalize());
    if done != asset.size
        || !hash.eq_ignore_ascii_case(&asset.sha256)
        || !is_piculet_pe(file).map_err(io_error)?
    {
        return Err(UpdateError::Verification);
    }
    check_cancel(cancel)?;
    progress(done, asset.size);
    incomplete.complete = true;
    Ok(StagedUpdate {
        version: info.version.clone(),
        path: incomplete.path.clone(),
        sha256: hash,
    })
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), UpdateError> {
    if cancel.load(Ordering::Relaxed) {
        Err(UpdateError::Cancelled)
    } else {
        Ok(())
    }
}

fn contains_marker(file: &mut File) -> io::Result<bool> {
    file.rewind()?;
    // The marker is also read at runtime so release linking retains its bytes.
    let marker = std::hint::black_box(UPDATE_MARKER);
    let mut chunk = vec![0; CHUNK_SIZE + marker.len() - 1];
    let mut overlap = 0;
    loop {
        let read = file.read(&mut chunk[overlap..])?;
        if read == 0 {
            return Ok(false);
        }
        let end = overlap + read;
        if chunk[..end]
            .windows(marker.len())
            .any(|window| window == marker)
        {
            return Ok(true);
        }
        overlap = end.min(marker.len() - 1);
        chunk.copy_within(end - overlap..end, 0);
    }
}

fn is_piculet_pe(file: &mut File) -> io::Result<bool> {
    file.rewind()?;
    let len = file.metadata()?.len();
    let mut dos = [0; 64];
    if len < dos.len() as u64 {
        return Ok(false);
    }
    file.read_exact(&mut dos)?;
    let offset = u64::from(u32::from_le_bytes(dos[60..64].try_into().unwrap()));
    let mut pe = [0; 26]; // signature, COFF header, and the optional header magic.
    if &dos[..2] != b"MZ" || offset < 64 || offset + pe.len() as u64 > len {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut pe)?;
    let sections = u64::from(u16::from_le_bytes([pe[6], pe[7]]));
    let optional_size = u64::from(u16::from_le_bytes([pe[20], pe[21]]));
    let characteristics = u16::from_le_bytes([pe[22], pe[23]]);
    let magic = u16::from_le_bytes([pe[24], pe[25]]);
    if &pe[..4] != b"PE\0\0"
        || sections == 0
        || characteristics & 0x2002 != 0x0002
        || !matches!(magic, 0x10b | 0x20b)
        || optional_size < 2
        || offset + 24 + optional_size + sections * 40 > len
    {
        return Ok(false);
    }
    contains_marker(file)
}

fn sha256(file: &mut File) -> io::Result<String> {
    let mut digest = Sha256::new();
    io::copy(file, &mut digest)?;
    Ok(format!("{:x}", digest.finalize()))
}

fn absolute(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        std::path::absolute(path)
    }
}

fn retry_lock<T>(mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let deadline = Instant::now() + INSTALL_RETRY_TIMEOUT;
    loop {
        match operation() {
            Err(error) if temporary_lock(&error) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(error);
                }
                std::thread::sleep(remaining.min(RETRY_INTERVAL));
                if Instant::now() >= deadline {
                    return Err(error);
                }
            }
            result => return result,
        }
    }
}

fn temporary_lock(error: &io::Error) -> bool {
    #[cfg(windows)]
    return matches!(error.raw_os_error(), Some(5 | 32 | 33)); // Access denied, sharing violation, lock violation.
    #[cfg(not(windows))]
    return error.kind() == io::ErrorKind::PermissionDenied;
}

pub(crate) fn install(staged: &StagedUpdate, exe: &Path) -> Result<(), UpdateError> {
    if stage_name(&staged.version)
        .is_none_or(|name| staged.path.file_name() != Some(OsStr::new(&name)))
        || !same_directory(&staged.path, exe)
        || exe.file_name() == staged.path.file_name()
    {
        return Err(UpdateError::Verification);
    }
    let _operation = OPERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let exe = absolute(exe).map_err(io_error)?;
    let path = absolute(&staged.path).map_err(io_error)?;
    let original = retry_lock(|| open_regular(&exe, true)).map_err(io_error)?;
    let mut file = retry_lock(|| open_regular(&path, true)).map_err(io_error)?;
    if identity(&original).map_err(io_error)? == identity(&file).map_err(io_error)? {
        return Err(UpdateError::Verification);
    }
    if !sha256(&mut file)
        .map_err(io_error)?
        .eq_ignore_ascii_case(&staged.sha256)
        || !is_piculet_pe(&mut file).map_err(io_error)?
    {
        let _ = retry_lock(|| remove_opened(&file, &path));
        return Err(UpdateError::Verification);
    }
    replace_executable(&path, &exe, move_opened, launch, original, file)
}

fn replace_executable(
    staged: &Path,
    exe: &Path,
    mut move_file: impl FnMut(&File, &Path, &Path) -> io::Result<()>,
    mut launch_exe: impl FnMut(&Path, &Path, &Path) -> io::Result<()>,
    original: File,
    verified: File,
) -> Result<(), UpdateError> {
    let folder = directory(exe).ok_or(UpdateError::NotWritable)?;
    let backup = loop {
        let path = unique_path(folder, OLD_SUFFIX);
        match retry_lock(|| move_file(&original, exe, &path)) {
            Ok(()) => break path,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(error)),
        }
    };
    if let Err(error) = retry_lock(|| move_file(&verified, staged, exe)) {
        return Err(match retry_lock(|| move_file(&original, &backup, exe)) {
            Ok(()) => io_error(error),
            Err(restore) => UpdateError::Io(restore_error(error, restore, &backup)),
        });
    }
    // Keep the verified handle open and deny writes and external renames through process creation.
    if let Err(error) = retry_lock(|| launch_exe(exe, &backup, folder)) {
        let displaced = retry_lock(|| move_file(&verified, exe, staged));
        if let Err(ref move_error) = displaced
            && let Err(remove_error) = retry_lock(|| remove_opened(&verified, exe))
        {
            return Err(UpdateError::Launch(restore_error(
                error,
                format!("{move_error}. {remove_error}"),
                &backup,
            )));
        }
        if displaced.is_ok() {
            let _ = retry_lock(|| remove_opened(&verified, staged));
        }
        drop(verified);
        if let Err(restore) = retry_lock(|| move_file(&original, &backup, exe)) {
            return Err(UpdateError::Launch(restore_error(error, restore, &backup)));
        }
        return Err(UpdateError::Launch(error.to_string()));
    }
    Ok(())
}

fn restore_error(
    error: impl std::fmt::Display,
    restore: impl std::fmt::Display,
    backup: &Path,
) -> String {
    let backup = backup.display();
    tr!(
        zh_tw: format!("{error}。無法還原舊版（{restore}）。舊版檔案位於 {backup}"),
        zh_cn: format!("{error}。无法还原旧版（{restore}）。旧版文件位于 {backup}"),
        ja: format!("{error}。以前のバージョンを復元できません（{restore}）。旧ファイル：{backup}"),
        en: format!("{error}. Could not restore the previous version ({restore}). Previous file: {backup}"),
    )
}

pub(crate) fn previous_from_args(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        if arg == UPDATED_FROM_ARG {
            if args
                .peek()
                .is_some_and(|next| !next.is_empty() && !next.as_encoded_bytes().starts_with(b"--"))
            {
                return args.next().map(PathBuf::from);
            }
        } else if let Some(path) = arg.as_encoded_bytes().strip_prefix(b"--updated-from=")
            && !path.is_empty()
        {
            // SAFETY: An ASCII prefix is removed at a character boundary from this OsString.
            return Some(PathBuf::from(unsafe {
                OsStr::from_encoded_bytes_unchecked(path)
            }));
        }
    }
    None
}

fn previous_file(path: &Path, exe: &File, delete: bool) -> io::Result<Option<File>> {
    if !tagged_name(path, OLD_SUFFIX) {
        return Ok(None);
    }
    let mut previous = open_regular(path, delete)?;
    #[cfg(windows)]
    {
        let resolved = crate::windows::final_path(&previous)?;
        if !tagged_name(&resolved, OLD_SUFFIX)
            || resolved.parent() != crate::windows::final_path(exe)?.parent()
        {
            return Ok(None);
        }
    }
    if identity(&previous)? == identity(exe)? || !is_piculet_pe(&mut previous)? {
        return Ok(None);
    }
    Ok(Some(previous))
}

fn remove_opened(_file: &File, _path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::delete(_file);
    #[cfg(not(windows))]
    return fs::remove_file(_path);
}

pub(crate) fn finish(previous: &Path, exe: &Path) -> Option<Finished> {
    if !tagged_name(previous, OLD_SUFFIX) {
        return None;
    }
    #[cfg(windows)]
    if !crate::windows::allows_previous_path(previous, exe) {
        return None;
    }
    let _operation = OPERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !same_directory(previous, exe) {
        return None;
    }
    let folder = directory(exe)?;
    let exe_file = open_regular(exe, false).ok()?;
    let old = previous_file(previous, &exe_file, false).ok()??;
    let old_identity = identity(&old).ok()?;
    drop(old);
    let deadline = Instant::now() + FINISH_TIMEOUT;
    let removed = loop {
        match previous_file(previous, &exe_file, true) {
            Ok(Some(file)) if identity(&file).ok() == Some(old_identity) => {
                if remove_opened(&file, previous).is_ok() {
                    break true;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => break true,
            Ok(_) => break false,
            Err(_) => {}
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break false;
        }
        std::thread::sleep(remaining.min(RETRY_INTERVAL));
    };
    for path in regular_files(folder).filter(|path| tagged_name(path, OLD_SUFFIX)) {
        if path.file_name() != previous.file_name()
            && let Ok(Some(file)) = previous_file(&path, &exe_file, true)
        {
            let _ = remove_opened(&file, &path);
        }
    }
    Some(Finished { removed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UpdateAsset;
    use crate::test_support::{Response, Server, TempDir};

    const SIZE: usize = 1024 * 1024;

    fn pe() -> Vec<u8> {
        let mut image = vec![0; SIZE];
        image[..2].copy_from_slice(b"MZ");
        image[60..64].copy_from_slice(&128u32.to_le_bytes());
        image[128..132].copy_from_slice(b"PE\0\0");
        image[134..136].copy_from_slice(&1u16.to_le_bytes());
        image[148..150].copy_from_slice(&240u16.to_le_bytes());
        image[150..152].copy_from_slice(&2u16.to_le_bytes());
        image[152..154].copy_from_slice(&0x20bu16.to_le_bytes());
        let marker = CHUNK_SIZE - 5; // Exercise an occurrence that crosses the read boundary.
        image[marker..marker + UPDATE_MARKER.len()].copy_from_slice(UPDATE_MARKER);
        image
    }

    fn update(base: &str, hash: &[u8]) -> UpdateInfo {
        UpdateInfo {
            version: "1.2.3".into(),
            page_url: crate::RELEASES_URL.into(),
            asset: Some(UpdateAsset {
                url: format!("{base}/Piculet.exe"),
                size: SIZE as u64,
                sha256: format!("{:x}", Sha256::digest(hash)),
            }),
        }
    }

    #[cfg(windows)]
    fn assert_file_is_protected(path: &Path, destination: &Path) {
        assert!(
            OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(path)
                .is_err()
        );
        assert!(fs::rename(path, destination).is_err());
        assert!(fs::remove_file(path).is_err());
        assert!(path.exists() && !destination.exists());
    }

    #[test]
    fn downloads_verified_pe_and_clears_stale_downloads() {
        let folder = TempDir::new();
        let exe = folder.path().join("Named by the user.exe");
        let old_download = folder.path().join(".Piculet-1.0.download");
        let same_download = folder.path().join(stage_name("1.2.3").unwrap());
        fs::write(&old_download, b"old download").unwrap();
        fs::write(&same_download, b"incomplete download").unwrap();
        let image = pe();
        let server = Server::new(|_| vec![Response::new(200, image.clone()).slow()]);
        let info = update(&server.url, &image);
        let mut progress = Vec::new();
        let staged = download(
            &Api::new(Some(&server.url)),
            &info,
            &exe,
            &AtomicBool::new(false),
            &mut |done, total| {
                #[cfg(windows)]
                if done == 0 {
                    assert_file_is_protected(&same_download, &folder.path().join("replacement"));
                }
                progress.push((done, total));
            },
        )
        .unwrap();

        assert_eq!(staged.path, same_download);
        assert_eq!(staged.sha256, info.asset.unwrap().sha256);
        assert_eq!(fs::read(staged.path).unwrap(), image);
        assert!(!old_download.exists());
        assert_eq!(progress.first(), Some(&(0, SIZE as u64)));
        assert_eq!(progress.last(), Some(&(SIZE as u64, SIZE as u64)));
        assert!(progress.len() > 2);
        assert!(progress.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn rejects_wrong_size_hash_and_non_piculet_files_and_cleans_staging() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let valid = pe();
        let mut longer = valid.clone();
        longer.push(0);
        let mut wrong_hash = valid.clone();
        wrong_hash[500] ^= 1;
        let mut unmarked = valid.clone();
        unmarked[CHUNK_SIZE - 5] ^= 1;
        let mut not_pe = valid.clone();
        not_pe[0] ^= 1;
        for (body, hash) in [
            (&valid[..SIZE - 1], &valid),
            (&longer[..], &valid),
            (&wrong_hash[..], &valid),
            (&unmarked[..], &unmarked),
            (&not_pe[..], &not_pe),
        ] {
            let server = Server::new(|_| vec![Response::new(200, body)]);
            let info = update(&server.url, hash);
            assert_eq!(
                download(
                    &Api::new(Some(&server.url)),
                    &info,
                    &exe,
                    &AtomicBool::new(false),
                    &mut |_, _| ()
                ),
                Err(UpdateError::Verification)
            );
            assert!(
                !folder
                    .path()
                    .join(stage_name(&info.version).unwrap())
                    .exists()
            );
            server.requests();
        }
    }

    #[test]
    fn cancellation_during_transfer_removes_the_incomplete_file() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let image = pe();
        let server = Server::new(|_| vec![Response::new(200, image.clone()).slow()]);
        let cancel = AtomicBool::new(false);
        let info = update(&server.url, &image);
        let mut partial = false;
        let result = download(
            &Api::new(Some(&server.url)),
            &info,
            &exe,
            &cancel,
            &mut |done, total| {
                if done > 0 {
                    assert!(done < total);
                    partial = true;
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(partial);
        assert_eq!(result, Err(UpdateError::Cancelled));
        assert!(
            !folder
                .path()
                .join(stage_name(&info.version).unwrap())
                .exists()
        );
        server.requests();
    }

    #[test]
    fn cancellation_during_a_stalled_read_returns_without_waiting_for_the_server() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let image = pe();
        let (stall_ready, stalled) = mpsc::channel();
        let (unblock, resume) = mpsc::channel();
        let server =
            Server::new(|_| vec![Response::new(200, image.clone()).stall(stall_ready, resume)]);
        let api = Api::new(Some(&server.url));
        let info = update(&server.url, &image);
        let staged = folder.path().join(stage_name(&info.version).unwrap());
        let cancel = AtomicBool::new(false);
        let (complete, result) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let result = download(&api, &info, &exe, &cancel, &mut |_, _| ());
                let _ = complete.send(result);
            });
            stalled.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(staged.exists());
            cancel.store(true, Ordering::Relaxed);
            let timely = result.recv_timeout(Duration::from_secs(1));
            let removed = !staged.exists();
            let _ = unblock.send(());
            assert_eq!(timely, Ok(Err(UpdateError::Cancelled)));
            assert!(removed);
        });
        server.requests();
    }

    #[test]
    fn missing_asset_or_unwritable_folder_fails_before_network_access() {
        let folder = TempDir::new();
        let non_directory = folder.path().join("file");
        fs::write(&non_directory, b"a file").unwrap();
        let api = Api::new(Some("http://127.0.0.1:9"));
        let mut info = update("http://127.0.0.1:9", &pe());
        let cancel = AtomicBool::new(false);
        assert_eq!(
            download(
                &api,
                &info,
                &non_directory.join("Piculet.exe"),
                &cancel,
                &mut |_, _| panic!("started download")
            ),
            Err(UpdateError::NotWritable)
        );
        info.asset = None;
        assert!(matches!(
            download(
                &api,
                &info,
                &folder.path().join("Piculet.exe"),
                &cancel,
                &mut |_, _| panic!("started download")
            ),
            Err(UpdateError::BadResponse(_))
        ));
    }

    #[test]
    fn detects_tampering_between_download_and_install() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let image = pe();
        fs::write(&exe, b"old version").unwrap();
        let path = folder.path().join(stage_name("1.2.3").unwrap());
        fs::write(&path, &image).unwrap();
        let staged = StagedUpdate {
            version: "1.2.3".into(),
            path,
            sha256: "a".repeat(64),
        };
        assert_eq!(install(&staged, &exe), Err(UpdateError::Verification));
        assert!(!staged.path.exists());
        assert_eq!(fs::read(exe).unwrap(), b"old version");
    }

    #[cfg(windows)]
    #[test]
    fn verified_handle_prevents_rename_and_overwrite_until_launch_returns() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let stage = folder.path().join(".Piculet-2.download");
        let displaced = folder.path().join("displaced.exe");
        let image = pe();
        fs::write(&exe, b"old").unwrap();
        fs::write(&stage, &image).unwrap();
        let original = open_regular(&exe, true).unwrap();
        let mut verified = open_regular(&stage, true).unwrap();
        assert_eq!(
            sha256(&mut verified).unwrap(),
            format!("{:x}", Sha256::digest(&image))
        );
        assert!(is_piculet_pe(&mut verified).unwrap());
        let verified_id = identity(&verified).unwrap();
        let result = replace_executable(
            &stage,
            &exe,
            |file, from, to| {
                if from == stage {
                    assert_eq!(identity(file).unwrap(), verified_id);
                    assert_file_is_protected(&stage, &displaced);
                }
                move_opened(file, from, to)
            },
            |path, _, _| {
                assert_file_is_protected(path, &displaced);
                assert_eq!(fs::read(path).unwrap(), image);
                Err(io::Error::other("test launch failure"))
            },
            original,
            verified,
        );
        assert!(matches!(result, Err(UpdateError::Launch(_))));
        assert_eq!(fs::read(exe).unwrap(), b"old");
    }

    #[test]
    fn rolls_back_each_failed_install_step() {
        for failure in [Some(1), Some(2), None, Some(3)] {
            let folder = TempDir::new();
            let exe = folder.path().join("Renamed.exe");
            let stage = folder.path().join(".Piculet-2.download");
            fs::write(&exe, b"old").unwrap();
            fs::write(&stage, b"new").unwrap();
            let mut step = 0;
            let verified = open_regular(&stage, true).unwrap();
            let original = open_regular(&exe, true).unwrap();
            let result = replace_executable(
                &stage,
                &exe,
                |file, from, to| {
                    step += 1;
                    if Some(step) == failure {
                        return Err(io::Error::other("rename failed"));
                    }
                    move_opened(file, from, to)
                },
                |path, backup, dir| {
                    assert_eq!(path, exe);
                    assert_eq!(dir, folder.path());
                    assert_eq!(fs::read(path).unwrap(), b"new");
                    assert_eq!(fs::read(backup).unwrap(), b"old");
                    Err(io::Error::other("launch failed"))
                },
                original,
                verified,
            );
            match failure {
                Some(1 | 2) => assert!(matches!(result, Err(UpdateError::Io(_)))),
                None | Some(3) => {
                    assert!(matches!(result, Err(UpdateError::Launch(_))));
                    assert!(!stage.exists());
                }
                _ => unreachable!(),
            }
            assert_eq!(fs::read(&exe).unwrap(), b"old");
            assert!(!regular_files(folder.path()).any(|path| tagged_name(&path, OLD_SUFFIX)));
        }
    }

    #[test]
    fn reports_backup_path_if_the_original_cannot_be_restored() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let staged = folder.path().join(".Piculet-2.download");
        fs::write(&exe, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        let verified = open_regular(&staged, true).unwrap();
        let original = open_regular(&exe, true).unwrap();
        let result = replace_executable(
            &staged,
            &exe,
            |file, from, to| {
                if from == exe {
                    move_opened(file, from, to)
                } else {
                    Err(io::Error::other("locked"))
                }
            },
            |_, _, _| panic!("launch should not be attempted"),
            original,
            verified,
        );
        let backup = regular_files(folder.path())
            .find(|path| tagged_name(path, OLD_SUFFIX))
            .unwrap();
        assert!(
            matches!(result, Err(UpdateError::Io(message)) if message.contains(&backup.to_string_lossy().into_owned()))
        );
        assert_eq!(fs::read(backup).unwrap(), b"old");
    }

    #[cfg(windows)]
    #[test]
    fn retries_a_real_sharing_conflict_and_stops_on_a_permanent_error() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = TempDir::new();
        let path = folder.path().join(".Piculet-lock.download");
        fs::write(&path, b"update").unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let (first_attempt, release) = mpsc::channel();
        let unlock = std::thread::spawn(move || {
            release.recv_timeout(Duration::from_secs(2)).unwrap();
            std::thread::sleep(Duration::from_millis(250));
            drop(locked);
        });
        let mut attempts = 0;
        let verified = retry_lock(|| {
            attempts += 1;
            let result = open_regular(&path, true);
            if attempts == 1 {
                assert_eq!(result.as_ref().unwrap_err().raw_os_error(), Some(32));
                first_attempt.send(()).unwrap();
            }
            result
        })
        .unwrap();
        assert!(attempts > 1);
        drop(verified);
        unlock.join().unwrap();

        let mut attempts = 0;
        assert!(
            retry_lock(|| {
                attempts += 1;
                Err::<(), _>(io::Error::from_raw_os_error(193))
            })
            .is_err()
        );
        assert_eq!(attempts, 1);
    }

    #[cfg(windows)]
    #[test]
    fn retries_move_launch_and_restore_steps_independently() {
        use std::collections::HashSet;

        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let stage = folder.path().join(".Piculet-2.download");
        fs::write(&exe, b"old").unwrap();
        fs::write(&stage, b"new").unwrap();
        let original = open_regular(&exe, true).unwrap();
        let verified = open_regular(&stage, true).unwrap();
        let mut moves = HashSet::new();
        let mut launches = 0;
        let result = replace_executable(
            &stage,
            &exe,
            |file, from, to| {
                if moves.insert((from.to_owned(), to.to_owned())) {
                    return Err(io::Error::from_raw_os_error(if from == stage {
                        5
                    } else {
                        32
                    }));
                }
                move_opened(file, from, to)
            },
            |_, _, _| {
                launches += 1;
                Err(io::Error::from_raw_os_error(if launches == 1 {
                    33
                } else {
                    193
                }))
            },
            original,
            verified,
        );
        assert!(matches!(result, Err(UpdateError::Launch(_))));
        assert_eq!(launches, 2);
        assert_eq!(moves.len(), 4);
        assert_eq!(fs::read(exe).unwrap(), b"old");
        assert!(!stage.exists());
    }

    #[test]
    fn recognizes_both_update_argument_forms_and_preserves_os_strings() {
        let args = |args: &[&str]| previous_from_args(args.iter().map(OsString::from));
        assert_eq!(
            args(&[
                "Piculet.exe",
                "--background",
                "--updated-from",
                "C:/有 空格.old"
            ]),
            Some("C:/有 空格.old".into())
        );
        assert_eq!(
            args(&["--updated-from=C:/有 空格.old", "--unused"]),
            Some("C:/有 空格.old".into())
        );
        for invalid in [
            vec!["--updated-from"],
            vec!["--updated-from="],
            vec!["--update-from", "x"],
            vec!["--updated-from", "--background"],
        ] {
            assert_eq!(args(&invalid), None);
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::{OsStrExt, OsStringExt};
            let mut wide: Vec<u16> = "--updated-from=".encode_utf16().collect();
            wide.push(0xd800);
            let parsed = previous_from_args([OsString::from_wide(&wide)]).unwrap();
            assert_eq!(
                parsed.as_os_str().encode_wide().collect::<Vec<_>>(),
                [0xd800]
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn finish_rejects_unc_and_device_paths_before_accessing_them() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        fs::write(&exe, pe()).unwrap();
        let started = Instant::now();
        for previous in [
            r"\\piculet-update-no-host.invalid\share\.Piculet-test.old",
            r"//piculet-update-no-host.invalid/share/.Piculet-test.old",
            r"\\?\UNC\piculet-update-no-host.invalid\share\.Piculet-test.old",
            r"\\.\UNC\piculet-update-no-host.invalid\share\.Piculet-test.old",
            r"\??\UNC\piculet-update-no-host.invalid\share\.Piculet-test.old",
            r"\\?\GLOBALROOT\Device\Mup\piculet-update-no-host.invalid\share\.Piculet-test.old",
            r"\\piculet-update-no-host.invalid\share\wrong-name.exe",
        ] {
            assert_eq!(finish(Path::new(previous), &exe), None, "{previous}");
        }
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn rejected_names_include_alternate_data_streams() {
        assert!(!tagged_name(
            Path::new(".Piculet-binary:payload.old"),
            OLD_SUFFIX
        ));
        assert!(!tagged_name(
            Path::new(".Piculet-binary:payload.download"),
            STAGE_SUFFIX
        ));
    }

    #[test]
    fn finish_only_removes_marked_old_regular_files_in_the_same_folder() {
        let here = TempDir::new();
        let elsewhere = TempDir::new();
        let exe = here.path().join("Renamed.exe");
        let old = here.path().join(".Piculet-first.old");
        let leftover = here.path().join(".Piculet-leftover.old");
        let other = elsewhere.path().join(".Piculet-other.old");
        let unmarked = here.path().join(".Piculet-unmarked.old");
        let marker_only = here.path().join(".Piculet-marker-only.old");
        let regular_exe = here.path().join("Other.exe");
        let directory = here.path().join(".Piculet-directory.old");
        let hard_link = here.path().join(".Piculet-exe-alias.old");
        for path in [&exe, &old, &leftover, &other, &regular_exe] {
            fs::write(path, pe()).unwrap();
        }
        fs::write(&unmarked, b"ordinary data").unwrap();
        fs::write(&marker_only, UPDATE_MARKER).unwrap();
        fs::create_dir(&directory).unwrap();
        fs::hard_link(&exe, &hard_link).unwrap();
        for path in [
            &other,
            &unmarked,
            &marker_only,
            &regular_exe,
            &directory,
            &exe,
            &hard_link,
        ] {
            assert_eq!(finish(path, &exe), None, "{}", path.display());
            assert!(path.exists());
        }
        assert_eq!(finish(&old, &exe), Some(Finished { removed: true }));
        assert!(!old.exists() && !leftover.exists());
        for path in [
            &other,
            &unmarked,
            &marker_only,
            &regular_exe,
            &directory,
            &exe,
            &hard_link,
        ] {
            assert!(path.exists());
        }
    }

    #[cfg(windows)]
    #[test]
    fn finish_retries_when_an_open_file_blocks_deletion() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let old = folder.path().join(".Piculet-locked.old");
        fs::write(&exe, pe()).unwrap();
        fs::write(&old, pe()).unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&old)
            .unwrap();
        assert!(open_regular(&old, true).is_err());
        let release_file = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(locked);
        });
        assert_eq!(finish(&old, &exe), Some(Finished { removed: true }));
        release_file.join().unwrap();
        assert!(!old.exists());
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "requires permission to create file symlinks on Windows"
    )]
    fn finish_rejects_a_symlink_to_a_marked_file() {
        let folder = TempDir::new();
        let exe = folder.path().join("Piculet.exe");
        let target = folder.path().join("marked.bin");
        let link = folder.path().join(".Piculet-link.old");
        fs::write(&exe, pe()).unwrap();
        fs::write(&target, pe()).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&target, &link).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(finish(&link, &exe), None);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(target.exists());
    }

    #[cfg(all(windows, not(debug_assertions)))]
    #[test]
    fn optimized_executable_retains_the_update_marker() {
        let exe = std::env::current_exe().unwrap();
        assert!(is_piculet_pe(&mut open_regular(&exe, false).unwrap()).unwrap());
    }
}
