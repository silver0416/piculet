use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::PaddleError;

pub(crate) struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub(crate) const DET_FILE_NAME: &str = "det.onnx";
pub(crate) const REC_FILE_NAME: &str = "rec.onnx";
pub(crate) const REC_YML_FILE_NAME: &str = "rec.yml";

/// PaddlePaddle 官方 Hugging Face ONNX 模型（Apache-2.0），網址釘選 commit SHA：
/// - det: `PaddlePaddle/PP-OCRv5_mobile_det_onnx` @ `e6f4fa85f00e168c862bc462aebca69eef9b3d3d`
/// - rec: `PaddlePaddle/PP-OCRv5_mobile_rec_onnx` @ `ed152b8b495f84de93cda5709d768548a9127622`
pub(crate) const MODEL_FILES: &[ModelFile] = &[
    ModelFile {
        name: DET_FILE_NAME,
        url: "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/e6f4fa85f00e168c862bc462aebca69eef9b3d3d/inference.onnx",
        size: 4_826_518,
        sha256: "a431985659dc921974177a95adcfbb90fd9e51989a5e04d70d0b75f597b6e61d",
    },
    ModelFile {
        name: REC_FILE_NAME,
        url: "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/resolve/ed152b8b495f84de93cda5709d768548a9127622/inference.onnx",
        size: 16_534_782,
        sha256: "da72dc72ca4dc220df0dfde68c1dedc31c58d3e76a25871122e5056227d50092",
    },
    ModelFile {
        name: REC_YML_FILE_NAME,
        url: "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/resolve/ed152b8b495f84de93cda5709d768548a9127622/inference.yml",
        size: 148_345,
        sha256: "5dfeb2777f6d0db8177d8128a8acfcf6e6276dc4ac73ea3bf0dc06d6a5e85d8e",
    },
];

pub(crate) const TOTAL_DOWNLOAD_BYTES: u64 = 4_826_518 + 16_534_782 + 148_345;

const VERIFIED_FILE_NAME: &str = "verified";
const VERIFIED_STAMP: &str = "pp-ocrv5-mobile-v1:e6f4fa85:ed152b8b\n";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const PER_READ_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) fn is_installed(dir: &Path) -> bool {
    let Ok(stamp) = fs::read_to_string(dir.join(VERIFIED_FILE_NAME)) else {
        return false;
    };
    if stamp != VERIFIED_STAMP {
        return false;
    }
    MODEL_FILES.iter().all(|f| {
        fs::metadata(dir.join(f.name))
            .map(|m| m.is_file() && m.len() == f.size)
            .unwrap_or(false)
    })
}

pub(crate) fn remove(dir: &Path) -> Result<(), PaddleError> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(PaddleError::Io(e.to_string())),
    }
}

pub(crate) fn download(
    dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), PaddleError> {
    if cancel.load(Ordering::Acquire) {
        return Err(PaddleError::Cancelled);
    }

    fs::create_dir_all(dir).map_err(|e| PaddleError::Io(e.to_string()))?;
    let verified_path = dir.join(VERIFIED_FILE_NAME);
    let _ = fs::remove_file(&verified_path);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_per_read(Some(PER_READ_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();

    let total = TOTAL_DOWNLOAD_BYTES;
    let mut done_before = 0u64;
    progress(0, total);

    for file in MODEL_FILES {
        if cancel.load(Ordering::Acquire) {
            return Err(PaddleError::Cancelled);
        }

        let final_path = dir.join(file.name);
        if verify_existing_file(&final_path, file.size, file.sha256) {
            done_before += file.size;
            progress(done_before, total);
            continue;
        }

        let response = agent
            .get(file.url)
            .call()
            .map_err(|e| {
                if cancel.load(Ordering::Acquire) {
                    PaddleError::Cancelled
                } else {
                    PaddleError::Network(e.to_string())
                }
            })?;

        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(PaddleError::Network(format!("HTTP {status} ({})", file.name)));
        }

        let mut reader = response.into_body().into_reader();
        download_stream_to_file(
            &mut reader,
            &final_path,
            file.name,
            file.size,
            file.sha256,
            done_before,
            total,
            cancel,
            progress,
        )?;
        done_before += file.size;
    }

    write_verified_marker(&verified_path)?;
    progress(total, total);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn download_stream_to_file<R: Read>(
    reader: &mut R,
    final_path: &Path,
    display_name: &str,
    expected_size: u64,
    expected_sha256: &str,
    done_before: u64,
    total_bytes: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), PaddleError> {
    let mut part_os = final_path.as_os_str().to_os_string();
    part_os.push(".part");
    let part_path = std::path::PathBuf::from(part_os);

    let result = (|| -> Result<(), PaddleError> {
        let mut out = File::create(&part_path).map_err(|e| PaddleError::Io(e.to_string()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 32 * 1024];
        let mut written = 0u64;

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(PaddleError::Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    if cancel.load(Ordering::Acquire) {
                        return Err(PaddleError::Cancelled);
                    }
                    return Err(PaddleError::Network(e.to_string()));
                }
            };
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| PaddleError::Io(e.to_string()))?;
            hasher.update(&buf[..n]);
            written += n as u64;
            progress((done_before + written).min(total_bytes), total_bytes);
        }

        out.sync_all().map_err(|e| PaddleError::Io(e.to_string()))?;
        drop(out);

        let actual_hex = hex_lower(&hasher.finalize());
        if written != expected_size || !actual_hex.eq_ignore_ascii_case(expected_sha256) {
            return Err(PaddleError::Checksum(display_name.to_string()));
        }

        fs::rename(&part_path, final_path).map_err(|e| PaddleError::Io(e.to_string()))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    result
}

pub(crate) fn write_verified_marker(verified_path: &Path) -> Result<(), PaddleError> {
    let mut part_os = verified_path.as_os_str().to_os_string();
    part_os.push(".part");
    let part_path = std::path::PathBuf::from(part_os);
    {
        let mut f = File::create(&part_path).map_err(|e| PaddleError::Io(e.to_string()))?;
        f.write_all(VERIFIED_STAMP.as_bytes())
            .map_err(|e| PaddleError::Io(e.to_string()))?;
        f.sync_all().map_err(|e| PaddleError::Io(e.to_string()))?;
    }
    fs::rename(&part_path, verified_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        PaddleError::Io(e.to_string())
    })
}

fn verify_existing_file(path: &Path, expected_size: u64, expected_sha256: &str) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected_size {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    hex_lower(&hasher.finalize()).eq_ignore_ascii_case(expected_sha256)
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::AtomicU64;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let id = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "st-paddle-test-{}-{id}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn checksum_mismatch_deletes_part_file_and_does_not_create_final() {
        let dir = temp_dir("checksum");
        let final_path = dir.join("det.onnx");
        let part_path = dir.join("det.onnx.part");
        let payload = b"corrupted model bytes";
        let cancel = AtomicBool::new(false);
        let mut updates = Vec::new();

        let err = download_stream_to_file(
            &mut Cursor::new(payload),
            &final_path,
            "det.onnx",
            payload.len() as u64,
            "0000000000000000000000000000000000000000000000000000000000000000",
            0,
            payload.len() as u64,
            &cancel,
            &mut |d, t| updates.push((d, t)),
        )
        .unwrap_err();

        assert_eq!(err, PaddleError::Checksum("det.onnx".to_string()));
        assert!(!final_path.exists());
        assert!(!part_path.exists());
        assert!(!updates.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_stream_verifies_sha256_and_renames_atomically() {
        let dir = temp_dir("valid-stream");
        let final_path = dir.join("sample.bin");
        let payload = b"hello paddle ocr";
        let expected_sha = hex_lower(&Sha256::digest(payload));
        let cancel = AtomicBool::new(false);

        download_stream_to_file(
            &mut Cursor::new(payload),
            &final_path,
            "sample.bin",
            payload.len() as u64,
            &expected_sha,
            0,
            payload.len() as u64,
            &cancel,
            &mut |_, _| {},
        )
        .unwrap();

        assert!(final_path.exists());
        assert!(!dir.join("sample.bin.part").exists());
        assert_eq!(fs::read(&final_path).unwrap(), payload);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_installed_checks_marker_and_exact_file_sizes() {
        let dir = temp_dir("installed");
        assert!(!is_installed(&dir));

        // Create files with exact sizes (sparse/zero-filled) without marker -> still false
        for f in MODEL_FILES {
            let file = File::create(dir.join(f.name)).unwrap();
            file.set_len(f.size).unwrap();
        }
        assert!(!is_installed(&dir));

        // Write verified marker -> true
        write_verified_marker(&dir.join(VERIFIED_FILE_NAME)).unwrap();
        assert!(is_installed(&dir));

        // Truncate one file by 1 byte -> false
        let file = File::options()
            .write(true)
            .open(dir.join(DET_FILE_NAME))
            .unwrap();
        file.set_len(MODEL_FILES[0].size - 1).unwrap();
        drop(file);
        assert!(!is_installed(&dir));

        // remove() deletes directory and succeeds again if already missing
        remove(&dir).unwrap();
        assert!(!dir.exists());
        remove(&dir).unwrap();
    }
}
