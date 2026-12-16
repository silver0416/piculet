//! 翻譯記憶：每個記憶專案一份的術語、角色與情境摘要。自動建立的專案以執行檔名為鍵，手動建立的以使用者取的名稱為鍵。純資料與計算，不連網；模型請求由呼叫端送。

mod extract;
mod model;
mod recall;
mod store;
mod text;

pub use extract::{
    Changes, ExtractionError, ExtractionRequest, Line, apply_extraction, extraction_request,
};
pub use model::{
    Character, MAX_CHARACTERS, MAX_NOTE_CHARS, MAX_PROJECT_NAME_CHARS, MAX_SUMMARY_CHARS,
    MAX_TERM_TEXT_CHARS, MAX_TERMS, Profile, ProjectNameError, Term, project_name,
};
pub use recall::{
    MAX_RECALL_CHARACTERS, MAX_RECALL_TERM_CHARS, MAX_RECALL_TERMS, recall, recall_terms,
    recall_with_context, touch,
};
pub use store::{ProfileInfo, Store};
pub use text::normalize_key;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use st_i18n::Lang;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "piculet-memory-int-{}-{n}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn project_names_are_tidied_and_limited() {
        assert_eq!(project_name("  日文\n 遊戲\t "), Ok("日文 遊戲".to_string()));
        assert_eq!(project_name(" \u{7}Emu\u{0}lator "), Ok("Emulator".to_string()));
        assert_eq!(project_name("   "), Err(ProjectNameError::Empty));
        assert_eq!(project_name("\u{1}\u{2}"), Err(ProjectNameError::Empty));
        let longest = "長".repeat(MAX_PROJECT_NAME_CHARS);
        assert_eq!(project_name(&format!(" {longest} ")), Ok(longest.clone()));
        assert_eq!(project_name(&format!("{longest}字")), Err(ProjectNameError::TooLong));
        // 整理後的名稱就是存檔用的鍵：存了再讀回來一樣。
        let name = project_name(" 模擬器　共用 ").unwrap();
        assert_eq!(Profile::new(name.clone()).app, name);
    }

    #[test]
    fn a_named_project_saves_lists_and_deletes_like_an_app() {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).unwrap();
        for key in ["日文遊戲", "模擬器 共用", "Game.exe"] {
            let mut profile = Profile::new(key);
            profile.updated_at = 5;
            store.save(&profile).unwrap();
        }
        let mut listed: Vec<String> = store.list().unwrap().into_iter().map(|i| i.app).collect();
        listed.sort();
        assert_eq!(listed, ["Game.exe", "日文遊戲", "模擬器 共用"]);
        assert_eq!(store.load("日文遊戲").app, "日文遊戲");
        store.delete("日文遊戲").unwrap();
        assert_eq!(store.list().unwrap().len(), 2);
        // 不存在的專案載入時是空的。
        assert!(store.load("日文遊戲").terms.is_empty());
    }

    #[test]
    fn end_to_end_extract_save_load_recall_and_touch() {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).unwrap();

        let mut profile = store.load("VNGame.exe");
        profile.title = "視覺小說".into();

        let req = extraction_request(
            &profile,
            &[Line {
                source: "レミリアは紅魔館の主だ。",
                translation: "蕾米莉亞是紅魔館的主人。",
            }],
            "繁體中文",
            Lang::ZhTw,
        );
        assert!(req.system.contains("繁體中文"));
        assert!(req.user.contains("レミリアは紅魔館の主だ。"));

        let reply = r#"```json
        {
          "terms": [{"source": "Scarlet Devil Mansion", "target": "紅魔館", "note": "洋館"}],
          "characters": [{"name": "レミリア", "target": "蕾米莉亞", "tone": "高傲大小姐"}],
          "summary": "一行人抵達紅魔館，準備面見館主蕾米莉亞。"
        }
        ```"#;
        let changes = apply_extraction(&mut profile, reply, 1000).unwrap();
        assert_eq!(changes.terms_added, 1);
        assert_eq!(changes.characters_added, 1);
        assert!(changes.summary_changed);

        store.save(&profile).unwrap();
        let mut reloaded = store.load("vngame.exe");

        let prompt_block = recall(&reloaded, "Welcome to Ｓｃａｒｌｅｔ　Ｄｅｖｉｌ　Ｍａｎｓｉｏｎ，レミリア！").unwrap();
        assert!(prompt_block.contains("SUMMARY: 一行人抵達紅魔館，準備面見館主蕾米莉亞。"));
        assert!(prompt_block.contains("TERM: Scarlet Devil Mansion => 紅魔館 (洋館)"));
        assert!(prompt_block.contains("NAME: レミリア => 蕾米莉亞 (高傲大小姐)"));

        touch(&mut reloaded, "Scarlet Devil Mansion と レミリア", 1050);
        assert_eq!(reloaded.terms[0].hits, 1);
        assert_eq!(reloaded.terms[0].last_seen, 1050);
        assert_eq!(reloaded.characters[0].last_seen, 1050);
    }
}
