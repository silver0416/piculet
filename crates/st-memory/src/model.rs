//! 翻譯記憶資料模型、欄位上限與淘汰規則。

use serde::{Deserialize, Serialize};

use crate::text::sanitize_field;

/// 單一應用程式最多保留的術語數。
pub const MAX_TERMS: usize = 300;
/// 單一應用程式最多保留的角色數。
pub const MAX_CHARACTERS: usize = 60;
/// `source`、`target`、`name` 欄位上限（字元數）。
pub const MAX_TERM_TEXT_CHARS: usize = 80;
/// `note`、`tone` 欄位上限（字元數）。
pub const MAX_NOTE_CHARS: usize = 120;
/// `summary` 欄位上限（字元數）。
pub const MAX_SUMMARY_CHARS: usize = 600;
/// 視窗標題清洗後的長度上限。
pub(crate) const MAX_TITLE_CHARS: usize = 200;

/// 手動建立的記憶專案，名稱最多幾個字。
pub const MAX_PROJECT_NAME_CHARS: usize = 48;

/// 記憶專案的名稱不能用的原因（和現有專案重複由呼叫端比對）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectNameError {
    /// 整理後沒有字。
    Empty,
    /// 超過 [`MAX_PROJECT_NAME_CHARS`] 個字。
    TooLong,
}

/// 使用者取的記憶專案名稱整理成專案的鍵（[`Profile::app`]）：去掉頭尾空白、換行與連續空白併成一個、拿掉控制字元，
/// 和存檔時的整理一樣，所以存下去的鍵就是這個名稱。整理後是空的或超過 [`MAX_PROJECT_NAME_CHARS`] 個字就不能用。
pub fn project_name(raw: &str) -> Result<String, ProjectNameError> {
    let name = sanitize_field(raw, MAX_PROJECT_NAME_CHARS + 1);
    if name.is_empty() {
        Err(ProjectNameError::Empty)
    } else if name.chars().count() > MAX_PROJECT_NAME_CHARS {
        Err(ProjectNameError::TooLong)
    } else {
        Ok(name)
    }
}

/// 單一應用程式的跨次啟動翻譯記憶。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// 執行檔名，例如 `"game.exe"`（比對不分大小寫）。
    pub app: String,
    /// 最近一次看到的視窗標題，只供畫面顯示。
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub terms: Vec<Term>,
    #[serde(default)]
    pub characters: Vec<Character>,
    /// 目前的情境摘要（目標語言），最多約 600 字。
    #[serde(default)]
    pub summary: String,
    /// 摘要是使用者改過的：自動更新不會換掉它。
    #[serde(default)]
    pub summary_locked: bool,
    /// 累計處理過幾句。
    #[serde(default)]
    pub lines_seen: u64,
    /// 最後更新時間（Unix 秒）。
    #[serde(default)]
    pub updated_at: u64,
}

impl Profile {
    /// 把術語與角色收回上限以內（使用者一次新增很多筆之後呼叫）。已上鎖的不會被淘汰。
    pub fn enforce_limits(&mut self) {
        enforce_term_limit(&mut self.terms);
        enforce_character_limit(&mut self.characters);
    }
}

/// 單一專有名詞／術語對照。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub note: String,
    /// `true` 代表使用者手動新增或修改過，自動更新不可改動或刪除。
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub hits: u32,
    #[serde(default)]
    pub last_seen: u64,
}

/// 單一角色譯名與語氣紀錄。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub tone: String,
    /// `true` 代表使用者手動新增或修改過，自動更新不可改動或刪除。
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub last_seen: u64,
}

impl Profile {
    /// 建立對應指定執行檔名的空白記憶。
    pub fn new(app: impl Into<String>) -> Self {
        Self {
            app: sanitize_field(&app.into(), MAX_TITLE_CHARS),
            ..Self::default()
        }
    }

    /// 清洗所有字串欄位並套用條目上限，確保從磁碟讀回或合併後的資料都符合安全邊界。
    pub(crate) fn sanitize_and_trim(&mut self) {
        self.app = sanitize_field(&self.app, MAX_TITLE_CHARS);
        self.title = sanitize_field(&self.title, MAX_TITLE_CHARS);
        self.summary = sanitize_field(&self.summary, MAX_SUMMARY_CHARS);

        for term in &mut self.terms {
            term.source = sanitize_field(&term.source, MAX_TERM_TEXT_CHARS);
            term.target = sanitize_field(&term.target, MAX_TERM_TEXT_CHARS);
            term.note = sanitize_field(&term.note, MAX_NOTE_CHARS);
        }
        self.terms
            .retain(|t| !t.source.is_empty() && !t.target.is_empty());

        for character in &mut self.characters {
            character.name = sanitize_field(&character.name, MAX_TERM_TEXT_CHARS);
            character.target = sanitize_field(&character.target, MAX_TERM_TEXT_CHARS);
            character.tone = sanitize_field(&character.tone, MAX_NOTE_CHARS);
        }
        self.characters
            .retain(|c| !c.name.is_empty() && !c.target.is_empty());

        enforce_term_limit(&mut self.terms);
        enforce_character_limit(&mut self.characters);
    }
}

/// 術語超過 [`MAX_TERMS`] 時，優先淘汰沒上鎖、`hits` 少、`last_seen` 舊的項目；已上鎖者絕不刪除。
pub(crate) fn enforce_term_limit(terms: &mut Vec<Term>) {
    if terms.len() <= MAX_TERMS {
        return;
    }
    let excess = terms.len() - MAX_TERMS;
    let mut unlocked: Vec<(usize, u32, u64)> = terms
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.locked)
        .map(|(idx, t)| (idx, t.hits, t.last_seen))
        .collect();
    // 優先丟 hits 最少；hits 相同時丟 last_seen 最舊；再相同丟最早加入者。
    unlocked.sort_by_key(|&(idx, hits, last_seen)| (hits, last_seen, idx));

    let drop_count = excess.min(unlocked.len());
    let mut drop_flags = vec![false; terms.len()];
    for &(idx, _, _) in unlocked.iter().take(drop_count) {
        drop_flags[idx] = true;
    }
    let mut keep_idx = 0usize;
    terms.retain(|_| {
        let keep = !drop_flags[keep_idx];
        keep_idx += 1;
        keep
    });
}

/// 角色超過 [`MAX_CHARACTERS`] 時，優先淘汰沒上鎖、`last_seen` 舊的項目；已上鎖者絕不刪除。
pub(crate) fn enforce_character_limit(characters: &mut Vec<Character>) {
    if characters.len() <= MAX_CHARACTERS {
        return;
    }
    let excess = characters.len() - MAX_CHARACTERS;
    let mut unlocked: Vec<(usize, u64)> = characters
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.locked)
        .map(|(idx, c)| (idx, c.last_seen))
        .collect();
    unlocked.sort_by_key(|&(idx, last_seen)| (last_seen, idx));

    let drop_count = excess.min(unlocked.len());
    let mut drop_flags = vec![false; characters.len()];
    for &(idx, _) in unlocked.iter().take(drop_count) {
        drop_flags[idx] = true;
    }
    let mut keep_idx = 0usize;
    characters.retain(|_| {
        let keep = !drop_flags[keep_idx];
        keep_idx += 1;
        keep
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_eviction_preserves_locked_and_drops_lowest_hits_then_oldest() {
        let mut terms = Vec::new();
        // 放入一筆 hits=0、last_seen=0 但已上鎖的術語，必須存活。
        terms.push(Term {
            source: "locked-term".into(),
            target: "上鎖詞".into(),
            note: String::new(),
            locked: true,
            hits: 0,
            last_seen: 0,
        });
        // 放入 300 筆未上鎖術語。
        for i in 0..MAX_TERMS {
            terms.push(Term {
                source: format!("term-{i}"),
                target: format!("譯-{i}"),
                note: String::new(),
                locked: false,
                hits: if i == 5 || i == 6 { 0 } else { 10 },
                last_seen: if i == 5 { 50 } else if i == 6 { 100 } else { 10 },
            });
        }
        // 額外一筆 hits=1, last_seen=1，總數 302 -> 要丟 2 筆（term-5 與 term-6）。
        terms.push(Term {
            source: "term-extra".into(),
            target: "譯-額外".into(),
            note: String::new(),
            locked: false,
            hits: 1,
            last_seen: 1,
        });

        enforce_term_limit(&mut terms);
        assert_eq!(terms.len(), MAX_TERMS);
        assert!(terms.iter().any(|t| t.source == "locked-term"));
        assert!(!terms.iter().any(|t| t.source == "term-5"));
        assert!(!terms.iter().any(|t| t.source == "term-6"));
        assert!(terms.iter().any(|t| t.source == "term-extra"));
    }

    #[test]
    fn character_eviction_preserves_locked_and_drops_oldest_last_seen() {
        let mut characters = Vec::new();
        characters.push(Character {
            name: "locked-hero".into(),
            target: "主角".into(),
            tone: String::new(),
            locked: true,
            last_seen: 0,
        });
        for i in 0..MAX_CHARACTERS {
            characters.push(Character {
                name: format!("char-{i}"),
                target: format!("角-{i}"),
                tone: String::new(),
                locked: false,
                last_seen: (i as u64) + 10,
            });
        }

        enforce_character_limit(&mut characters);
        assert_eq!(characters.len(), MAX_CHARACTERS);
        assert!(characters.iter().any(|c| c.name == "locked-hero"));
        assert!(!characters.iter().any(|c| c.name == "char-0"));
        assert!(characters.iter().any(|c| c.name == "char-1"));
    }
}
