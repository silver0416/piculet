//! 記憶檔讀寫：每個應用程式一個安全命名的 JSON 檔，採暫存檔改名寫入與壞檔 `.bak` 隔離。

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::Profile;

/// 單一記憶檔讀取與寫入上限（1 MiB），超過視為壞檔。
pub(crate) const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_STEM_LEN: usize = 48;

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);

/// 供記憶管理清單顯示的精簡摘要。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileInfo {
    pub app: String,
    pub title: String,
    pub terms: usize,
    pub characters: usize,
    pub updated_at: u64,
}

/// 翻譯記憶資料夾存取介面。
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// 開啟指定記憶資料夾（不存在時自動建立）。
    pub fn open(dir: impl AsRef<Path>) -> io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    /// 載入指定應用程式的記憶；不存在時回傳空白記憶，壞檔或超過 1 MiB 時改名為 `.bak` 並回傳空白記憶。
    pub fn load(&self, app: &str) -> Profile {
        let path = self.path_for(app);
        match read_profile_file(&path) {
            ReadOutcome::Missing => Profile::new(app),
            ReadOutcome::Ok(mut profile) => {
                if profile.app.is_empty() {
                    profile.app = Profile::new(app).app;
                }
                profile
            }
            ReadOutcome::Corrupt => {
                backup_corrupt_file(&path);
                Profile::new(app)
            }
        }
    }

    /// 儲存記憶檔：先寫入同資料夾暫存檔再改名覆蓋，避免寫到一半斷電留下半毀 JSON。
    pub fn save(&self, profile: &Profile) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut clean = profile.clone();
        clean.sanitize_and_trim();
        let bytes = serde_json::to_vec_pretty(&clean)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "profile JSON exceeds 1 MiB limit",
            ));
        }

        let target = self.path_for(&clean.app);
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .dir
            .join(format!(".tmp-{}-{seq}.json", std::process::id()));

        let write_result = (|| -> io::Result<()> {
            let mut file = File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }

        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        Ok(())
    }

    /// 列出資料夾內所有合法記憶檔摘要，依 `updated_at` 由新到舊排序。
    pub fn list(&self) -> io::Result<Vec<ProfileInfo>> {
        let mut out = Vec::new();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(err) => return Err(err),
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if !is_profile_json(&path) {
                continue;
            }
            if let ReadOutcome::Ok(profile) = read_profile_file(&path) {
                out.push(ProfileInfo {
                    app: profile.app,
                    title: profile.title,
                    terms: profile.terms.len(),
                    characters: profile.characters.len(),
                    updated_at: profile.updated_at,
                });
            }
        }
        out.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.app.to_ascii_lowercase().cmp(&b.app.to_ascii_lowercase()))
        });
        Ok(out)
    }

    /// 刪除指定應用程式的記憶檔；檔案不存在時視為成功。
    pub fn delete(&self, app: &str) -> io::Result<()> {
        let path = self.path_for(app);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    pub(crate) fn path_for(&self, app: &str) -> PathBuf {
        self.dir.join(safe_file_name(app))
    }
}

enum ReadOutcome {
    Missing,
    Ok(Profile),
    Corrupt,
}

fn read_profile_file(path: &Path) -> ReadOutcome {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return ReadOutcome::Missing,
        Err(_) => return ReadOutcome::Corrupt,
    };
    if let Ok(meta) = file.metadata()
        && meta.len() > MAX_FILE_BYTES as u64
    {
        return ReadOutcome::Corrupt;
    }

    let mut bytes = Vec::new();
    if file
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > MAX_FILE_BYTES
    {
        return ReadOutcome::Corrupt;
    }

    match serde_json::from_slice::<Profile>(&bytes) {
        Ok(mut profile) => {
            profile.sanitize_and_trim();
            ReadOutcome::Ok(profile)
        }
        Err(_) => ReadOutcome::Corrupt,
    }
}

fn backup_corrupt_file(path: &Path) {
    let mut bak: OsString = path.as_os_str().to_os_string();
    bak.push(".bak");
    let bak_path = PathBuf::from(bak);
    // Windows 上 rename 到已存在檔案前先移除舊 .bak，確保第二次壞檔也能覆蓋備份。
    let _ = fs::remove_file(&bak_path);
    let _ = fs::rename(path, &bak_path);
}

fn is_profile_json(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !name.starts_with(".tmp-") && name.ends_with(".json")
}

/// 將執行檔名安全地轉成單一層檔名（不可能逃出記憶資料夾，亦不會撞到 Windows 保留裝置名）。
///
/// 規則：
/// 1. 依 `app.trim().to_ascii_lowercase()` 計算 64-bit FNV-1a 雜湊，確保大小寫不同（如 `Game.exe` 與 `game.exe`）
///    對應同一檔案，且非 ASCII 名稱清洗後仍不會互相撞名。
/// 2. 檔名主體只保留 ASCII 英數與 `-_.`，其餘字元替換為 `_`，並移除連續 `..` 與首尾 `.`。
/// 3. 若主體為空或開頭段屬於 Windows 保留裝置名（`CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`），
///    加上安全前綴 `app_`。
pub(crate) fn safe_file_name(app: &str) -> String {
    let canonical = app.trim().to_ascii_lowercase();
    let hash = fnv1a_64(canonical.as_bytes());

    let mut stem = String::with_capacity(canonical.len().min(MAX_STEM_LEN));
    let mut prev_dot = false;
    for ch in canonical.chars() {
        if stem.len() >= MAX_STEM_LEN {
            break;
        }
        let safe = if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            prev_dot = false;
            ch
        } else if ch == '.' {
            // 禁止連續 `..`，避免任何路徑遍歷片段出現在檔名中。
            if prev_dot {
                '_'
            } else {
                prev_dot = true;
                '.'
            }
        } else {
            prev_dot = false;
            '_'
        };
        stem.push(safe);
    }

    let trimmed = stem.trim_matches('.');
    let mut clean_stem = if trimmed.is_empty() {
        "app".to_string()
    } else {
        trimmed.to_string()
    };

    // Windows 會忽略第一個副檔名檢查保留裝置名，因此檢查第一個 `.` 之前的區段。
    let first_segment = clean_stem.split('.').next().unwrap_or("");
    if is_windows_reserved_name(first_segment) {
        clean_stem = format!("app_{clean_stem}");
    }

    format!("{clean_stem}-{hash:016x}.json")
}

fn is_windows_reserved_name(segment: &str) -> bool {
    matches!(
        segment,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Character, Term};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "piculet-memory-test-{tag}-{}-{n}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn safe_file_name_blocks_traversal_reserved_names_long_names_and_handles_case_and_unicode() {
        let base = Path::new("memory");

        // 路徑遍歷不可逃出 dir，也不含分隔符或 `..`。
        let traversal = safe_file_name(r"..\..\x");
        assert!(!traversal.contains('/'));
        assert!(!traversal.contains('\\'));
        assert!(!traversal.contains(".."));
        assert_eq!(base.join(&traversal).parent(), Some(base));

        // Windows 保留裝置名（含帶副檔名變體）。
        for reserved in ["CON", "con.exe", "PRN", "NUL", "COM1", "LPT9.exe"] {
            let name = safe_file_name(reserved);
            assert!(name.starts_with("app_"), "{reserved} -> {name}");
            assert!(!is_windows_reserved_name(name.split('.').next().unwrap()));
        }

        // 超長名稱會截短並保持固定雜湊尾綴。
        let long_app = "a".repeat(300);
        let long_name = safe_file_name(&long_app);
        assert!(long_name.len() <= MAX_STEM_LEN + 1 + 16 + 5);

        // 非 ASCII 名稱雖然主體都變 `_`，雜湊不同不會撞名。
        let jp_a = safe_file_name("幻想郷A.exe");
        let jp_b = safe_file_name("幻想郷B.exe");
        assert_ne!(jp_a, jp_b);
        assert!(
            jp_a.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        );

        // 大小寫不同的同名必須對應同一檔案。
        assert_eq!(safe_file_name("Game.EXE"), safe_file_name("game.exe"));
        assert_eq!(safe_file_name("  Game.Exe "), safe_file_name("game.exe"));
    }

    #[test]
    fn store_round_trip_list_and_delete() {
        let dir = TempDir::new("roundtrip");
        let store = Store::open(dir.path()).unwrap();

        let mut p1 = Profile::new("Game.exe");
        p1.title = "遊戲一".into();
        p1.summary = "主角剛到達王城。".into();
        p1.updated_at = 200;
        p1.terms.push(Term {
            source: "王城".into(),
            target: "王城".into(),
            note: "地名".into(),
            locked: true,
            hits: 3,
            last_seen: 200,
        });
        store.save(&p1).unwrap();

        let mut p2 = Profile::new("other.exe");
        p2.title = "遊戲二".into();
        p2.updated_at = 100;
        p2.characters.push(Character {
            name: "アリス".into(),
            target: "愛麗絲".into(),
            tone: "禮貌".into(),
            locked: false,
            last_seen: 100,
        });
        store.save(&p2).unwrap();

        // 大小寫不同仍讀回同一份。
        let loaded = store.load("GAME.EXE");
        assert_eq!(loaded, p1);

        let list = store.list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].app, "Game.exe");
        assert_eq!(list[0].terms, 1);
        assert_eq!(list[1].app, "other.exe");
        assert_eq!(list[1].characters, 1);

        store.delete("game.exe").unwrap();
        assert!(store.load("game.exe").terms.is_empty());
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn corrupt_or_oversized_file_is_renamed_to_bak_and_loads_empty() {
        let dir = TempDir::new("corrupt");
        let store = Store::open(dir.path()).unwrap();

        // 1. 壞掉的 JSON。
        let bad_path = store.path_for("broken.exe");
        fs::write(&bad_path, b"{not valid json").unwrap();
        let loaded = store.load("broken.exe");
        assert_eq!(loaded.app, "broken.exe");
        assert!(loaded.terms.is_empty());
        assert!(!bad_path.exists());
        let mut bak = bad_path.as_os_str().to_os_string();
        bak.push(".bak");
        assert!(Path::new(&bak).exists());

        // 2. 超過 1 MiB 的檔案同樣視為壞檔並改名為 .bak。
        let huge_path = store.path_for("huge.exe");
        fs::write(&huge_path, vec![b' '; MAX_FILE_BYTES + 10]).unwrap();
        let loaded_huge = store.load("huge.exe");
        assert_eq!(loaded_huge.app, "huge.exe");
        assert!(!huge_path.exists());
        let mut huge_bak = huge_path.as_os_str().to_os_string();
        huge_bak.push(".bak");
        assert!(Path::new(&huge_bak).exists());
    }
}
