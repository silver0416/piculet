//! Verifies a complete self-update using a loopback server and a copy of this example.
//! cargo run -p st-update --example update_smoke

#[cfg(all(windows, debug_assertions, not(test)))]
#[path = "../src/test_support.rs"]
mod test_support;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(all(windows, debug_assertions, not(test)))]
    run::verify()?;
    Ok(())
}

#[cfg(all(windows, debug_assertions, not(test)))]
mod run {
    use std::fs;
    use std::path::Path;
    use std::process::Command;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use serde_json::json;
    use sha2::{Digest, Sha256};
    use st_update::{ASSET_NAME, Finished, UPDATE_MARKER};

    use super::test_support::{Response, Server, TempDir};

    type Result = std::result::Result<(), Box<dyn std::error::Error>>;
    const NEW_VERSION: &str = "1.2.3";
    const REPORT: &str = "update-result.txt";
    const USER_FILENAME: &str = "Renamed Piculet 更新.exe";
    const OVERLAY: &[u8] = b"new build of the update test fixture";

    pub fn verify() -> Result {
        let exe = std::env::current_exe()?;
        if let Some(previous) = st_update::previous_from_args(std::env::args_os()) {
            assert!(fs::read(&exe)?.ends_with(OVERLAY));
            assert_eq!(exe.file_name().unwrap(), USER_FILENAME);
            assert_eq!(std::env::current_dir()?, exe.parent().unwrap());
            assert!(previous.exists());
            assert_eq!(
                st_update::finish(&previous, &exe),
                Some(Finished { removed: true })
            );
            assert!(!previous.exists());
            fs::write(REPORT, b"restarted and removed the previous binary")?;
            return Ok(());
        }
        if std::env::args_os().any(|argument| argument == "--test-install") {
            return install(&exe);
        }

        let folder = TempDir::new();
        let target = folder.path().join(USER_FILENAME);
        let mut updated = fs::read(exe)?;
        assert!(
            updated
                .windows(UPDATE_MARKER.len())
                .any(|bytes| bytes == UPDATE_MARKER)
        );
        fs::write(&target, &updated)?;
        if updated.len() < 1024 * 1024 {
            updated.resize(1024 * 1024, 0);
        }
        updated.extend_from_slice(OVERLAY);
        let size = updated.len();
        let hash = format!("{:x}", Sha256::digest(&updated));
        let server = Server::new(|base| {
            let metadata = json!({
                "tag_name": format!("v{NEW_VERSION}"),
                "draft": false,
                "prerelease": false,
                "assets": [{
                    "name": ASSET_NAME,
                    "browser_download_url": format!("{base}/download/{ASSET_NAME}"),
                    "state": "uploaded",
                    "size": size,
                    "digest": format!("sha256:{hash}"),
                }]
            });
            vec![
                Response::new(200, metadata.to_string()),
                Response::new(200, updated),
            ]
        });
        // Give both children isolated data locations and a different initial working directory.
        let status = Command::new(&target)
            .arg("--test-install")
            .env("PICULET_UPDATE_API", &server.url)
            .env("APPDATA", folder.path().join("appdata"))
            .env("LOCALAPPDATA", folder.path().join("localappdata"))
            .status()?;
        assert!(
            status.success(),
            "the running fixture could not install the update"
        );
        let requests = server.requests();
        assert!(requests[0].starts_with("GET /releases/latest "));
        assert!(requests[1].starts_with(&format!("GET /download/{ASSET_NAME} ")));
        let report = folder.path().join(REPORT);
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(result) = fs::read_to_string(&report)
                && result == "restarted and removed the previous binary"
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the relaunched executable did not finish cleanup"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(format!("{:x}", Sha256::digest(fs::read(target)?)), hash);
        assert!(fs::read_dir(folder.path())?.all(|entry| {
            let name = entry.unwrap().file_name();
            !name.to_string_lossy().starts_with(".Piculet-")
        }));
        println!(
            "Loopback update downloaded, replaced a running executable, restarted, and cleaned up."
        );
        Ok(())
    }

    fn install(exe: &Path) -> Result {
        assert!(st_update::enabled());
        let info = st_update::check("0.1.0")?.expect("new fixture version");
        assert_eq!(info.version, NEW_VERSION);
        let mut progress = Vec::new();
        let staged =
            st_update::download(&info, exe, &AtomicBool::new(false), &mut |done, total| {
                progress.push((done, total));
            })?;
        assert_eq!(progress.first().unwrap().0, 0);
        let (done, total) = progress.last().unwrap();
        assert_eq!(done, total);
        st_update::install(&staged, exe)?;
        Ok(())
    }
}
