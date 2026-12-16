//! 「翻譯記憶」頁：連續翻譯依記憶專案累積的術語、角色與情境摘要。
//!
//! 先是開關與記憶專案清單（自動建立的以執行檔名為名；「新增專案」可以自己取名建立空的，給好幾個應用程式共用）。
//! 每一列下面列出對照到它的應用程式。點一個進去是它的明細，分成三頁：術語、角色、情境摘要。頁名換成專案名稱，
//! 左邊是返回，右邊是清除（原地再問一次）。
//!
//! 術語與角色是同一種表格（原文、譯文、備註）。鎖頭分辨是誰的：鎖上的是使用者新增或改過的，自動更新不會動它；
//! 開著的是自動整理出來的。點鎖頭切換，點其他地方在原地展開編輯。
//!
//! 情境摘要也有鎖頭，意思一樣。
//!
//! 存檔：編輯一筆按「儲存」才存（原文與譯文缺一不可）；改到一半就去做別的事時，能存就存、不能存就放棄。
//! 情境摘要和其他多行輸入一樣停手就存。正在連續翻譯時記憶會自己更新，所以每次都是拿最新的一份來改
//! （[`SettingsView::update_memory`]），不會用畫面上的舊資料蓋過去。寫不進磁碟時改過的內容留在 [`MemoryUi::unsaved`]，
//! 畫面標示尚未儲存並可以重試；之後只要有一次寫成功就一起存下去。

use super::*;
use crate::ui::live;
use gpui_component::input::Position;
use st_config::{Translator, same_name};
use st_memory::{
    Character, MAX_CHARACTERS, MAX_NOTE_CHARS, MAX_SUMMARY_CHARS, MAX_TERM_TEXT_CHARS, MAX_TERMS, Profile, ProfileInfo,
    Term, normalize_key,
};
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

/// 表格一列的高。
const ENTRY_H: f32 = 44.0;
/// 鎖頭那一欄的寬。
const LOCK_W: f32 = 28.0;
/// 編輯時欄位名稱的寬（英文「Translated name」放得下）。
const FIELD_LABEL_W: f32 = 112.0;
/// 情境摘要停手多久才存。
const SUMMARY_SAVE_AFTER: Duration = Duration::from_millis(600);

/// 新增專案的欄位。
#[derive(Debug, Default, PartialEq)]
struct NewProjectForm {
    open: bool,
    /// 從快捷設定的「新增專案…」打開的：建立成功後這個應用程式（快捷設定裡「目前的應用程式」）改用新專案。
    /// 設定頁自己的「新增專案」是 None。
    bind: Option<String>,
}

impl NewProjectForm {
    fn open(&mut self, bind: Option<String>) {
        *self = Self { open: true, bind };
    }

    fn close(&mut self) {
        *self = Self::default();
    }

    /// 建立成功：收起欄位，回傳要改用新專案的應用程式。
    fn created(&mut self) -> Option<String> {
        std::mem::take(self).bind
    }
}

/// 這一頁的狀態。
pub(super) struct MemoryUi {
    pub summary: Entity<InputState>,
    pub search: Entity<InputState>,
    /// 編輯中的原文、譯文、備註。
    pub fields: [Entity<InputState>; 3],
    /// 新增記憶專案的名稱。
    pub new_name: Entity<InputState>,
    /// 新增專案的欄位。
    form: NewProjectForm,
    /// 名稱不能用的原因（按過「建立」才有），和當時的名稱：名稱改了就收起來。
    create_error: Option<(String, String)>,
    /// 剛建立的專案：從 0 長出來。
    added: Option<String>,
    /// 所有記憶專案。要讀磁碟，所以只在打開這一頁、回到清單、開始或停止連續翻譯時更新。
    list: Vec<ProfileInfo>,
    /// 連續翻譯正在用的是哪一個（上一次看到的）。
    live: Option<String>,
    detail: Option<Detail>,
    /// 寫不進磁碟的，一個應用程式最多一份。
    unsaved: Vec<Unsaved>,
    /// 上一次寫不進去時，正在連續翻譯的應用程式（[`SettingsView::recheck_unsaved`]）。
    watched: Option<String>,
    /// 正在問要不要清除。
    confirming: bool,
    next_edit: u64,
    summary_save: Option<Task<()>>,
}

impl MemoryUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let mut input = || cx.new(|cx| InputState::new(window, cx));
        let (search, fields, new_name) = (input(), [input(), input(), input()], input());
        Self {
            summary: cx.new(|cx| InputState::new(window, cx).multi_line(true)),
            search,
            fields,
            new_name,
            form: NewProjectForm::default(),
            create_error: None,
            added: None,

            list: Vec::new(),
            live: None,
            detail: None,
            unsaved: Vec::new(),
            watched: None,
            confirming: false,
            next_edit: 0,
            summary_save: None,
        }
    }

    /// 全部的輸入框。
    pub(super) fn inputs(&self) -> impl Iterator<Item = &Entity<InputState>> {
        [&self.summary, &self.search, &self.new_name].into_iter().chain(&self.fields)
    }

    fn unsaved(&self, app: &str) -> Option<&Unsaved> {
        self.unsaved.iter().find(|u| same_name(&u.profile.app, app))
    }

    fn forget_unsaved(&mut self, app: &str) {
        self.unsaved.retain(|u| !same_name(&u.profile.app, app));
    }
}

/// 改過但寫不進磁碟的一份記憶。
struct Unsaved {
    profile: Profile,
    error: io::Error,
}

/// 打開中的一個應用程式。
struct Detail {
    profile: Profile,
    tab: Tab,
    /// 目前這張表要列的項目（在 `profile` 裡的位置），最近加入的在前。
    rows: Vec<usize>,
    edit: Option<Edit>,
    /// 情境摘要還沒存的內容。
    summary: Option<String>,
}

impl Detail {
    /// 還沒存的情境摘要，整理成存檔的樣子。太長的先不存（畫面上有標示）；`leaving`：要離開了，只留放得下的。
    fn pending_summary(&self, leaving: bool) -> Option<String> {
        let text = tidy(self.summary.as_deref()?);
        (leaving || text.chars().count() <= MAX_SUMMARY_CHARS).then(|| text.chars().take(MAX_SUMMARY_CHARS).collect())
    }

    /// 情境摘要是不是使用者的。改過的存檔時會鎖上，還沒存的也先這樣顯示。
    fn summary_locked(&self) -> bool {
        let edited = || self.summary.as_deref().is_some_and(|text| tidy(text) != self.profile.summary);
        self.profile.summary_locked || edited()
    }
}

/// 展開中的一筆。
struct Edit {
    id: u64,
    /// 編輯的是哪一筆（原文）；None＝新增，或剛刪掉。
    key: Option<String>,
    /// 上面有幾列。
    at: usize,
    /// 按過儲存：空著的必填欄位要標出來。
    tried: bool,
    /// 正在收合；收完由 [`SettingsView::close_edit`] 排的工作拿掉。
    closing: bool,
    opened: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Terms,
    Characters,
    Summary,
}

/// 表格的一列，術語與角色共用。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry<'a> {
    source: &'a str,
    target: &'a str,
    note: &'a str,
    locked: bool,
}

/// 使用者填的三個欄位（前後空白已去掉、連續空白併成一個）。
type Values = [String; 3];

impl Tab {
    const ALL: [Tab; 3] = [Tab::Terms, Tab::Characters, Tab::Summary];

    fn label(self, profile: &Profile) -> String {
        match self {
            Tab::Terms => format!("{} {}", terms_label(), profile.terms.len()),
            Tab::Characters => format!("{} {}", characters_label(), profile.characters.len()),
            Tab::Summary => tr!(zh_tw: "情境摘要", zh_cn: "情境摘要", ja: "要約", en: "Summary").into(),
        }
    }

    /// 三個欄位的名稱。
    fn field_labels(self) -> [&'static str; 3] {
        match self {
            Tab::Characters => [
                tr!(zh_tw: "原名", zh_cn: "原名", ja: "原名", en: "Original name"),
                tr!(zh_tw: "譯名", zh_cn: "译名", ja: "訳名", en: "Translated name"),
                tr!(zh_tw: "語氣", zh_cn: "语气", ja: "口調", en: "Tone"),
            ],
            _ => [
                tr!(zh_tw: "原文", zh_cn: "原文", ja: "原文", en: "Original"),
                tr!(zh_tw: "譯文", zh_cn: "译文", ja: "訳文", en: "Translation"),
                tr!(zh_tw: "備註", zh_cn: "备注", ja: "メモ", en: "Notes"),
            ],
        }
    }

    fn empty_label(self) -> &'static str {
        match self {
            Tab::Characters => {
                tr!(zh_tw: "尚無角色", zh_cn: "尚无角色", ja: "人物はありません", en: "No characters")
            }
            _ => tr!(zh_tw: "尚無術語", zh_cn: "尚无术语", ja: "用語はありません", en: "No terms"),
        }
    }

    fn len(self, p: &Profile) -> usize {
        match self {
            Tab::Terms => p.terms.len(),
            Tab::Characters => p.characters.len(),
            Tab::Summary => 0,
        }
    }

    fn entry(self, p: &Profile, index: usize) -> Option<Entry<'_>> {
        match self {
            Tab::Terms => p.terms.get(index).map(|t| Entry {
                source: &t.source,
                target: &t.target,
                note: &t.note,
                locked: t.locked,
            }),
            Tab::Characters => p.characters.get(index).map(|c| Entry {
                source: &c.name,
                target: &c.target,
                note: &c.tone,
                locked: c.locked,
            }),
            Tab::Summary => None,
        }
    }

    fn entries(self, p: &Profile) -> impl DoubleEndedIterator<Item = (usize, Entry<'_>)> {
        (0..self.len(p)).filter_map(move |i| Some((i, self.entry(p, i)?)))
    }

    fn find(self, p: &Profile, key: &str) -> Option<usize> {
        self.entries(p).find(|(_, e)| e.source == key).map(|(i, _)| i)
    }

    /// 還能不能新增。鎖上的不會被自動淘汰，鎖滿上限就沒有位置了；沒鎖滿時多出來的會擠掉最少用到的自動項目。
    fn has_room(self, p: &Profile) -> bool {
        let locked = self.entries(p).filter(|(_, e)| e.locked).count();
        locked < if self == Tab::Characters { MAX_CHARACTERS } else { MAX_TERMS }
    }

    /// 存下使用者填的內容（`key` 是原本的原文，None＝新增）。使用者寫的一律鎖上。
    fn put(self, p: &mut Profile, key: Option<&str>, [source, target, note]: Values, now: u64) {
        let index = key.and_then(|key| self.find(p, key));
        match self {
            Tab::Terms => {
                let hits = index.map_or(0, |i| p.terms[i].hits);
                let term = Term { source, target, note, locked: true, hits, last_seen: now };
                match index {
                    Some(i) => p.terms[i] = term,
                    None => p.terms.push(term),
                }
            }
            Tab::Characters => {
                let character = Character { name: source, target, tone: note, locked: true, last_seen: now };
                match index {
                    Some(i) => p.characters[i] = character,
                    None => p.characters.push(character),
                }
            }
            Tab::Summary => {}
        }
    }

    fn remove(self, p: &mut Profile, key: &str) {
        match self {
            Tab::Terms => p.terms.retain(|t| t.source != key),
            Tab::Characters => p.characters.retain(|c| c.name != key),
            Tab::Summary => {}
        }
    }

    fn toggle_lock(self, p: &mut Profile, key: &str) {
        let Some(index) = self.find(p, key) else { return };
        let locked = match self {
            Tab::Terms => &mut p.terms[index].locked,
            Tab::Characters => &mut p.characters[index].locked,
            Tab::Summary => return,
        };
        *locked = !*locked;
    }

    /// 要列出哪些：符合搜尋的，最近加入的在前。`keep`（編輯中的那一筆）一定在裡面。
    fn rows(self, p: &Profile, query: &str, keep: Option<&str>) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let matches = |e: &Entry| {
            query.is_empty() || [e.source, e.target, e.note].iter().any(|text| text.to_lowercase().contains(&query))
        };
        self.entries(p).rev().filter(|(_, e)| Some(e.source) == keep || matches(e)).map(|(i, _)| i).collect()
    }

    /// 每個欄位不能存的原因。`tried`：按過儲存了，空著的必填欄位也要說。
    fn problems(self, p: &Profile, key: Option<&str>, values: &Values, tried: bool) -> [Option<String>; 3] {
        // 大小寫、全形半形與空白不同的算同一個：自動更新比對時也是這樣。
        let source = normalize_key(&values[0]);
        let mut problems = [None, None, None];
        for (i, max) in [MAX_TERM_TEXT_CHARS, MAX_TERM_TEXT_CHARS, MAX_NOTE_CHARS].into_iter().enumerate() {
            if values[i].chars().count() > max {
                problems[i] = Some(too_long(max));
            } else if i < 2 && tried && values[i].is_empty() {
                problems[i] = Some(tr!(zh_tw: "必填", zh_cn: "必填", ja: "必須項目です", en: "Required").into());
            }
        }
        let taken = self.entries(p).any(|(_, e)| Some(e.source) != key && normalize_key(e.source) == source);
        if problems[0].is_none() && taken && !source.is_empty() {
            problems[0] = Some(
                tr!(zh_tw: "清單中已有此項目", zh_cn: "列表中已有此项", ja: "すでに登録されています", en: "Already in the list")
                    .into(),
            );
        }
        problems
    }
}

fn terms_label() -> &'static str {
    tr!(zh_tw: "術語", zh_cn: "术语", ja: "用語", en: "Terms")
}

fn characters_label() -> &'static str {
    tr!(zh_tw: "角色", zh_cn: "角色", ja: "人物", en: "Characters")
}

fn clear_label() -> &'static str {
    tr!(zh_tw: "清除", zh_cn: "清除", ja: "消去", en: "Clear")
}

fn too_long(max: usize) -> String {
    tr!(
        zh_tw: format!("最多 {max} 個字元"),
        zh_cn: format!("最多 {max} 个字符"),
        ja: format!("{max} 文字以内で入力してください"),
        en: format!("Up to {max} characters"),
    )
}

/// 全部鎖上、不能再新增。
fn full_label(n: usize) -> String {
    tr!(
        zh_tw: format!("已達 {n} 筆上限"),
        zh_cn: format!("已达 {n} 条上限"),
        ja: format!("上限の {n} 件に達しています"),
        en: format!("Limit of {n} reached"),
    )
}

fn unsaved_label() -> &'static str {
    tr!(zh_tw: "尚未儲存", zh_cn: "尚未保存", ja: "未保存", en: "Not saved")
}

/// 寫不進磁碟的原因。
fn save_error(error: &io::Error) -> String {
    let reason = match error.kind() {
        io::ErrorKind::PermissionDenied => {
            tr!(zh_tw: "沒有寫入權限", zh_cn: "没有写入权限", ja: "書き込み権限がありません", en: "Permission denied").into()
        }
        io::ErrorKind::StorageFull => {
            tr!(zh_tw: "磁碟空間不足", zh_cn: "磁盘空间不足", ja: "ディスクの空き容量が足りません", en: "The disk is full").into()
        }
        _ => error.to_string(),
    };
    tr!(
        zh_tw: format!("變更尚未儲存：{reason}"),
        zh_cn: format!("更改尚未保存：{reason}"),
        ja: format!("変更を保存できませんでした：{reason}"),
        en: format!("Changes not saved: {reason}"),
    )
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// 「3 小時前」。沒有記錄時間就是 None。
fn time_ago(at: u64, now: u64) -> Option<String> {
    if at == 0 {
        return None;
    }
    let minutes = now.saturating_sub(at) / 60;
    let (hours, days) = (minutes / 60, minutes / 60 / 24);
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    Some(match (days, hours, minutes) {
        (0, 0, 0) => tr!(zh_tw: "剛剛", zh_cn: "刚刚", ja: "たった今", en: "Just now").into(),
        (0, 0, n) => tr!(
            zh_tw: format!("{n} 分鐘前"),
            zh_cn: format!("{n} 分钟前"),
            ja: format!("{n} 分前"),
            en: format!("{n} minute{} ago", plural(n)),
        ),
        (0, n, _) => tr!(
            zh_tw: format!("{n} 小時前"),
            zh_cn: format!("{n} 小时前"),
            ja: format!("{n} 時間前"),
            en: format!("{n} hour{} ago", plural(n)),
        ),
        (n, ..) => tr!(
            zh_tw: format!("{n} 天前"),
            zh_cn: format!("{n} 天前"),
            ja: format!("{n} 日前"),
            en: format!("{n} day{} ago", plural(n)),
        ),
    })
}

/// 「8 分鐘前更新」（明細頁名下面，接在翻過幾句後面）。
fn updated_label(ago: String) -> String {
    tr!(
        zh_tw: format!("{ago}更新"),
        zh_cn: format!("{ago}更新"),
        ja: format!("最終更新：{ago}"),
        en: format!("Updated {}", ago.to_lowercase()),
    )
}

/// 翻過幾句（明細頁名下面）。
fn lines_label(n: u64) -> String {
    tr!(
        zh_tw: format!("已翻譯 {n} 句"),
        zh_cn: format!("已翻译 {n} 句"),
        ja: format!("{n} 文を翻訳済み"),
        en: if n == 1 { "1 line translated".into() } else { format!("{n} lines translated") },
    )
}

impl SettingsView {
    // ───────────────────────── 資料 ─────────────────────────

    fn reload_memory_list(&mut self, cx: &App) {
        let mut list = self.state.read(cx).memory_profiles();
        // 寫不進去的，筆數以改過的為準。
        for info in &mut list {
            if let Some(profile) = self.memory.unsaved(&info.app).and_then(|_| self.latest_memory(&info.app, cx)) {
                (info.terms, info.characters) = (profile.terms.len(), profile.characters.len());
            }
        }
        self.memory.list = list;
    }

    /// 最新的一份：正在連續翻譯它時是記憶體裡的，寫不進磁碟時是改過的，其他是磁碟上的。
    fn latest_memory(&self, app: &str, cx: &App) -> Option<Profile> {
        let state = self.state.read(cx);
        let live = watched_app(state).is_some_and(|live| live.eq_ignore_ascii_case(app));
        let unsaved = self.memory.unsaved(app).filter(|_| !live);
        unsaved.map(|u| u.profile.clone()).or_else(|| state.memory_profile(app))
    }

    /// 存檔。寫不進去就留著並標示。
    fn store_memory(&mut self, mut profile: Profile, cx: &mut Context<Self>) {
        profile.enforce_limits();
        self.memory.forget_unsaved(&profile.app);
        if let Err(error) = self.state.update(cx, |s, cx| s.save_memory_profile(profile.clone(), cx)) {
            self.memory.watched = watched_app(self.state.read(cx)).map(str::to_string);
            self.memory.unsaved.push(Unsaved { profile, error });
        }
        cx.notify();
    }

    /// 連續翻譯開始或停止時，重新看寫不進去的那幾份。
    fn recheck_unsaved(&mut self, cx: &mut Context<Self>) {
        let watched = watched_app(self.state.read(cx)).map(str::to_string);
        if self.memory.unsaved.is_empty() || self.memory.watched == watched {
            return;
        }
        let stopped = std::mem::replace(&mut self.memory.watched, watched.clone());
        // 停止時狀態層會再試寫一次：磁碟上的已經不比留著的舊，就是寫成功了。
        if let Some(app) = stopped
            && let Some(kept) = self.memory.unsaved(&app).map(|u| u.profile.updated_at)
            && self.state.read(cx).memory_profile(&app).is_some_and(|saved| saved.updated_at >= kept)
        {
            self.memory.forget_unsaved(&app);
        }
        // 開始時它從磁碟讀到的是舊的：換成改過的。
        if let Some(profile) = watched.and_then(|app| self.memory.unsaved(&app)).map(|u| u.profile.clone()) {
            self.store_memory(profile, cx);
        }
    }

    /// 設定視窗關掉：剛打完還沒存的情境摘要，和寫不進去的，再存一次。
    pub(super) fn finish_memory(&mut self, cx: &mut App) {
        let mut profiles: Vec<Profile> =
            self.memory.unsaved.iter().filter_map(|u| self.latest_memory(&u.profile.app, cx)).collect();
        if let Some(detail) = &self.memory.detail
            && let Some(text) = detail.pending_summary(true).filter(|text| *text != detail.profile.summary)
            && let Some(mut profile) = self.latest_memory(&detail.profile.app, cx)
        {
            profiles.retain(|p| p.app != profile.app);
            set_summary(&mut profile, text);
            profiles.push(profile);
        }
        for profile in profiles {
            // 已經沒有畫面可以說了；狀態層會記錄原因。
            self.state.update(cx, |s, cx| s.save_memory_profile(profile, cx)).ok();
        }
    }

    /// 正在看某個記憶專案的明細。
    pub(super) fn memory_detail_open(&self) -> bool {
        self.memory.detail.is_some()
    }

    /// 打開這一頁（或在這一頁又點了一次導覽）：回到清單。
    pub(super) fn enter_memory(&mut self, cx: &mut Context<Self>) {
        self.leave_memory(cx);
        self.memory.added = None;
        self.memory.live = live::memory_project(self.state.read(cx)).map(str::to_string);
        self.reload_memory_list(cx);
    }

    /// 離開明細（換頁、回清單、打開另一個）：改到一半的先存下來。
    pub(super) fn leave_memory(&mut self, cx: &mut Context<Self>) {
        self.settle_edit(cx);
        self.save_summary(true, cx);
        self.memory.detail = None;
        self.memory.confirming = false;
    }

    /// 打開一個應用程式的記憶。`app` 沒有記憶時停在清單。
    fn open_memory_detail(&mut self, app: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_memory(cx);
        let Some(profile) = self.latest_memory(app, cx) else {
            return self.reload_memory_list(cx);
        };
        let summary = profile.summary.clone();
        self.memory.detail = Some(Detail { profile, tab: Tab::Terms, rows: Vec::new(), edit: None, summary: None });
        self.sync_input(&self.memory.search, String::new(), true, window, cx);
        self.sync_input(&self.memory.summary, summary, true, window, cx);
        self.refresh_rows(cx);
        self.entered = Some(Instant::now());
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.focus);
        cx.notify();
    }

    /// 從連續翻譯的標示過來：切到這一頁並打開 `app`。
    pub(super) fn show_memory(&mut self, app: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        self.set_page(Page::Memory, cx);
        self.open_memory_detail(app, window, cx);
    }

    fn close_memory_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_memory(cx);
        self.entered = Some(Instant::now());
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.focus);
        cx.notify();
    }

    /// 狀態變了：正在連續翻譯的應用程式，記憶會自己更新。
    pub(super) fn sync_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recheck_unsaved(cx);
        if self.page != Page::Memory {
            return;
        }
        let live = live::memory_project(self.state.read(cx)).map(str::to_string);
        if self.memory.live != live {
            self.memory.live = live.clone();
            self.reload_memory_list(cx);
        }
        let Some(detail) = self.memory.detail.as_mut() else { return };
        if live.is_some_and(|app| app.eq_ignore_ascii_case(&detail.profile.app))
            && let Some(fresh) = self.state.read(cx).memory_profile(&detail.profile.app)
            && fresh != detail.profile
        {
            let at = |detail: &Detail| detail.edit.as_ref().map_or(0, |e| e.at);
            let before = at(detail);
            detail.profile = fresh;
            self.refresh_rows(cx);
            // 編輯中上面多了（或少了）幾列：跟著捲，表單留在原來的地方。
            let after = self.memory.detail.as_ref().map_or(before, at);
            if after != before {
                let offset = self.scroll.offset();
                let moved = px((after as f32 - before as f32) * ENTRY_H);
                self.scroll.set_offset(point(offset.x, (offset.y - moved).min(px(0.))));
            }
        }
        let Some(detail) = self.memory.detail.as_ref().filter(|d| d.summary.is_none()) else { return };
        self.sync_input(&self.memory.summary, detail.profile.summary.clone(), false, window, cx);
    }

    /// 重新算要列哪些，編輯中的那一筆跟著移到新的位置。
    fn refresh_rows(&mut self, cx: &App) {
        let query = self.memory.search.read(cx).value();
        let Some(detail) = self.memory.detail.as_mut() else { return };
        let Detail { profile, tab, rows, edit, .. } = detail;
        let key = edit.as_ref().and_then(|e| e.key.as_deref());
        *rows = tab.rows(profile, &query, key);
        if let Some(edit) = edit {
            let found = edit.key.as_deref().and_then(|key| tab.find(profile, key));
            edit.at = match found.and_then(|index| rows.iter().position(|r| *r == index)) {
                Some(at) => at,
                // 新增的在最上面；剛刪掉的留在原來的位置收合。
                None => edit.at.min(rows.len()),
            };
        }
    }

    pub(super) fn search_memory(&mut self, cx: &mut Context<Self>) {
        self.refresh_rows(cx);
        cx.notify();
    }

    /// 修改打開中的記憶並存檔。拿最新的一份來改：連續翻譯進行中，畫面上的可能已經舊了。
    fn update_memory(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Profile)) {
        let Some(detail) = self.memory.detail.as_ref() else { return };
        let shown = detail.profile.clone();
        let app = shown.app.clone();
        let mut profile = self.latest_memory(&app, cx).unwrap_or(shown);
        f(&mut profile);
        profile.updated_at = now();
        self.store_memory(profile, cx);
        // 顯示真的存下來的內容：超過上限時會淘汰最少用到的自動項目。
        if let Some(saved) = self.latest_memory(&app, cx)
            && let Some(detail) = self.memory.detail.as_mut()
        {
            detail.profile = saved;
        }
        self.refresh_rows(cx);
    }

    // ───────────────────────── 情境摘要 ─────────────────────────

    /// 打字：停手一會兒才存。
    pub(super) fn edit_summary(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(detail) = self.memory.detail.as_mut() else { return };
        detail.summary = Some(text);
        self.memory.summary_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SUMMARY_SAVE_AFTER).await;
            this.update(cx, |this, cx| this.save_summary(false, cx)).ok();
        }));
        cx.notify();
    }

    /// 存下還沒存的情境摘要（[`Detail::pending_summary`]）。
    fn save_summary(&mut self, leaving: bool, cx: &mut Context<Self>) {
        self.memory.summary_save = None;
        let Some(detail) = self.memory.detail.as_mut() else { return };
        let Some(text) = detail.pending_summary(leaving) else { return };
        detail.summary = None;
        if detail.profile.summary != text {
            self.update_memory(cx, |p| set_summary(p, text));
        }
    }

    fn toggle_summary_lock(&mut self, cx: &mut Context<Self>) {
        let Some(locked) = self.memory.detail.as_ref().map(Detail::summary_locked) else { return };
        // 剛打的字先存（存了就會鎖上），再換成要的樣子。
        self.save_summary(false, cx);
        self.update_memory(cx, |p| p.summary_locked = !locked);
    }

    /// 情境摘要的輸入框失去焦點：馬上存，並換成整理過的內容。
    pub(super) fn blur_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_summary(false, cx);
        self.sync_memory(window, cx);
    }

    // ───────────────────────── 編輯一筆 ─────────────────────────

    fn field_values(&self, cx: &App) -> Values {
        [0, 1, 2].map(|i| tidy(&self.memory.fields[i].read(cx).value()))
    }

    /// 展開一筆來編輯；`key` 是 None 就是新增。
    fn open_edit(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_edit(cx);
        self.memory.confirming = false;
        self.memory.next_edit += 1;
        let id = self.memory.next_edit;
        let Some(detail) = self.memory.detail.as_mut() else { return };
        let index = key.as_deref().and_then(|key| detail.tab.find(&detail.profile, key));
        let values = match index.and_then(|i| detail.tab.entry(&detail.profile, i)) {
            Some(e) => [e.source, e.target, e.note].map(str::to_string),
            None => Default::default(),
        };
        // 編輯多半是改譯文；新增從原文開始填。游標放在最後面。
        let focus = usize::from(key.is_some());
        let end = values[focus].chars().count() as u32;
        detail.edit = Some(Edit { id, key, at: 0, tried: false, closing: false, opened: Instant::now() });
        for (input, value) in self.memory.fields.iter().zip(values) {
            self.sync_input(input, value, true, window, cx);
        }
        self.refresh_rows(cx);
        self.memory.fields[focus].update(cx, |i, cx| i.set_cursor_position(Position::new(0, end), window, cx));
        cx.notify();
    }

    /// 「儲存」或 Enter。不能存就標出原因並留著。
    pub(super) fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.commit_edit(cx) {
            self.close_edit(window, cx);
        } else if let Some(edit) = self.memory.detail.as_mut().and_then(|d| d.edit.as_mut()) {
            edit.tried = true;
            cx.notify();
        }
    }

    /// 有改過而且能存就存。回傳可不可以收起來了。
    fn commit_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let values = self.field_values(cx);
        let Some(Detail { profile, tab, edit: Some(edit), .. }) = self.memory.detail.as_mut() else { return true };
        if edit.closing {
            return true;
        }
        let (tab, key) = (*tab, edit.key.clone());
        let current = key.as_deref().and_then(|key| tab.entry(profile, tab.find(profile, key)?));
        if current.is_some_and(|e| [e.source, e.target, e.note] == values.each_ref().map(String::as_str)) {
            return true;
        }
        if tab.problems(profile, key.as_deref(), &values, true).iter().any(Option::is_some) {
            return false;
        }
        edit.key = Some(values[0].clone());
        self.update_memory(cx, |p| tab.put(p, key.as_deref(), values, now()));
        true
    }

    /// 改到一半要去做別的事：能存就存，然後直接收起來。
    fn settle_edit(&mut self, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        if self.memory.detail.as_mut().is_some_and(|d| d.edit.take().is_some()) {
            self.refresh_rows(cx);
        }
    }

    /// 收合，收完換回一般的一列。
    fn close_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.memory.detail.as_mut().and_then(|d| d.edit.as_mut()).filter(|e| !e.closing) else { return };
        edit.closing = true;
        let id = edit.id;
        window.focus(&self.focus);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(anim::dur(anim::COLLAPSE)).await;
            this.update(cx, |this, cx| {
                if let Some(detail) = this.memory.detail.as_mut()
                    && detail.edit.as_ref().is_some_and(|e| e.id == id)
                {
                    detail.edit = None;
                    this.refresh_rows(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn delete_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Detail { tab, edit: Some(edit), .. }) = self.memory.detail.as_mut() else { return };
        let tab = *tab;
        if let Some(key) = edit.key.take() {
            self.update_memory(cx, |p| tab.remove(p, &key));
        }
        self.close_edit(window, cx);
    }

    fn toggle_lock(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.memory.detail.as_ref().map(|d| d.tab) else { return };
        self.update_memory(cx, |p| tab.toggle_lock(p, key));
        cx.notify();
    }

    fn clear_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = self.memory.detail.take() else { return };
        self.memory.forget_unsaved(&detail.profile.app);
        self.state.update(cx, |s, cx| s.delete_memory(&detail.profile.app, cx));
        self.close_memory_detail(window, cx);
    }

    /// Esc：先收掉這一頁開著的東西。沒有東西可以收就回傳 false。
    pub(super) fn dismiss_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(detail) = self.memory.detail.as_ref().filter(|_| self.page == Page::Memory) else { return false };
        if self.memory.confirming {
            self.memory.confirming = false;
            cx.notify();
        } else if detail.edit.as_ref().is_some_and(|e| !e.closing) {
            self.close_edit(window, cx);
        } else {
            self.close_memory_detail(window, cx);
        }
        true
    }

    // ───────────────────────── 畫面 ─────────────────────────

    pub(super) fn render_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        if self.memory.detail.is_some() { self.render_detail(window, cx) } else { self.render_apps(window, cx) }
    }

    // ───────────────────────── 新增專案 ─────────────────────────

    /// 打開新增專案的欄位，游標放進名稱。`bind`：快捷設定的「新增專案…」裡「目前的應用程式」，
    /// 建立成功後它改用新專案；設定頁自己的「新增專案」是 None。
    pub(super) fn start_new_project(&mut self, bind: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Memory || self.memory.detail.is_some() {
            self.picker = None;
            self.set_page(Page::Memory, cx);
            self.enter_memory(cx);
        }
        self.memory.form.open(bind);
        self.memory.create_error = None;
        self.sync_input(&self.memory.new_name, String::new(), true, window, cx);
        self.memory.new_name.update(cx, |i, cx| i.focus(window, cx));
        cx.notify();
    }

    fn cancel_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory.form.close();
        self.memory.create_error = None;
        window.focus(&self.focus);
        cx.notify();
    }

    /// 「建立」：存成空的專案，出現在清單裡。名稱不能用時欄位下面說明原因。
    /// 從快捷設定的「新增專案…」進來的，那個應用程式接著改用新專案（使用者就是為了它才新增的）。
    pub(super) fn create_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.memory.form.open {
            return;
        }
        let name = self.memory.new_name.read(cx).value().to_string();
        match self.state.update(cx, |s, cx| s.create_memory_project(&name, cx)) {
            Ok(key) => {
                if let Some(app) = self.memory.form.created() {
                    self.state.update(cx, |s, cx| s.switch_memory_project(&app, Some(&key), cx));
                }
                self.memory.create_error = None;
                self.memory.added = Some(key);
                self.reload_memory_list(cx);
                window.focus(&self.focus);
            }
            Err(e) => self.memory.create_error = Some((name, e.message())),
        }
        cx.notify();
    }

    /// 名稱改了：上一次的錯誤說明收起來。
    pub(super) fn edit_new_name(&mut self, cx: &mut Context<Self>) {
        let name = self.memory.new_name.read(cx).value();
        if self.memory.create_error.as_ref().is_some_and(|(tried, _)| tried.as_str() != name.as_ref()) {
            self.memory.create_error = None;
            cx.notify();
        }
    }

    /// 清單標題列與新增專案的欄位。
    fn render_project_heading(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let creating = self.memory.form.open;
        let add = Btn::new("new-project")
            .small()
            .icon(Icon::Plus)
            .label(words::new_project())
            .disabled(creating)
            .on_click(cx.listener(|this, _, window, cx| this.start_new_project(None, window, cx)));
        let form = Reveal::new("new-project-form", creating).show(window, cx, |window, cx| {
            let field = text_field("new-project-name", &self.memory.new_name, window, cx).flex_1().min_w_0();
            let create = Btn::new("create-project")
                .primary()
                .label(tr!(zh_tw: "建立", zh_cn: "创建", ja: "作成", en: "Create"))
                .on_click(cx.listener(|this, _, window, cx| this.create_project(window, cx)));
            let cancel = Btn::new("cancel-project")
                .label(words::cancel())
                .on_click(cx.listener(|this, _, window, cx| this.cancel_new_project(window, cx)));
            let message = self.memory.create_error.as_ref().map(|(_, message)| message.clone());
            let error = reveal_error("new-project-error", message, window, cx)
                .map(|d| d.pt(px(SPACE_2)).pl(px(SPACE_4)));
            div()
                .flex()
                .flex_col()
                .pb(px(SPACE_3))
                .child(div().flex().items_center().gap(px(SPACE_2)).child(field).child(create).child(cancel))
                .children(error)
                .into_any_element()
        });
        let title = group_title(words::memory_projects()).child(add);
        group(title, false).children(form)
    }

    /// 開關與記憶專案清單。
    fn render_apps(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let settings = &self.state.read(cx).settings;
        let switch = match memory_unused(settings) {
            Some(reason) => settled_value(reason, not_applicable()).into_any_element(),
            None => Switch::new("auto-memory", settings.auto_memory)
                .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    this.set(cx, |st| st.auto_memory = on);
                }))
                .into_any_element(),
        };
        let at = now();
        let added = self.memory.added.clone();
        let apps: Vec<_> = self
            .memory
            .list
            .iter()
            .map(|info| {
                let key = ElementId::Name(format!("memory-row-{}", info.app).into());
                let fresh = added.as_deref().is_some_and(|a| same_name(a, &info.app));
                Reveal::new(key, true).appear(fresh).show(window, cx, |window, cx| {
                    self.render_app(info, at, window, cx).into_any_element()
                })
            })
            .collect();
        let empty = apps.is_empty().then(|| {
            empty_text(tr!(zh_tw: "尚無翻譯記憶", zh_cn: "尚无翻译记忆", ja: "翻訳メモリはありません", en: "No memory yet"))
        });
        PageView::new(
            div()
                .flex()
                .flex_col()
                .child(row(words::auto_memory(), switch))
                .child(self.render_project_heading(window, cx).children(empty).child(
                    div().flex().flex_col().gap(px(SPACE_2)).children(apps.into_iter().flatten()),
                )),
        )
    }

    fn render_app(&self, info: &ProfileInfo, at: u64, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = ElementId::Name(format!("memory-{}", info.app).into());
        let touch = window.with_id(id.clone(), |window| touch("touch", window, cx)).radius(RADIUS_ITEM);
        let hover = touch.hover;
        let item = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(SPACE_4))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(RADIUS_ITEM))
            .border_1()
            .border_color(anim::lerp_color(BORDER, BORDER_STRONG, hover))
            .bg(hover_bg(hover))
            .text_size(px(FS_SM))
            .text_color(TEXT_DIM);
        let unsaved = self.memory.unsaved(&info.app).is_some();
        let app = info.app.clone();
        let counts = format!("{} {} · {} {}", terms_label(), info.terms, characters_label(), info.characters);
        let bound = bound_apps_label(&self.state.read(cx).settings, &info.app);
        touch
            .button(item, cx.listener(move |this, _, window, cx| this.open_memory_detail(&app, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(
                                one_line(info.app.clone())
                                    .min_w_0()
                                    .text_size(px(FS_MD))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(anim::lerp_color(TEXT, TEXT_STRONG, hover)),
                            )
                            .children(self.live_memory_badge(&info.app, cx))
                            .children(unsaved.then(|| badge(unsaved_label(), BadgeKind::Default))),
                    )
                    .children(bound.map(one_line))
                    .children((!info.title.is_empty()).then(|| one_line(info.title.clone()))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_end()
                    .gap(px(2.))
                    .whitespace_nowrap()
                    .child(counts)
                    .children(time_ago(info.updated_at, at).filter(|_| !unsaved)),
            )
            .child(icon(Icon::ChevronRight, 14.0, TEXT_DIM))
    }

    /// 連續翻譯正在用 `app` 的記憶。
    fn live_memory_badge(&self, app: &str, cx: &App) -> Option<Div> {
        let state = self.state.read(cx);
        live::memory_project(state).filter(|live| live.eq_ignore_ascii_case(app))?;
        let paused = state.watching().is_some_and(|w| w.paused.is_some());
        Some(live_badge(live::state_label(paused), paused))
    }

    /// 一個應用程式的明細。
    fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let Some(detail) = self.memory.detail.as_ref() else { return PageView::new(div()) };
        let (profile, tab) = (&detail.profile, detail.tab);

        let unsaved = self.memory.unsaved(&profile.app).map(|u| save_error(&u.error));
        let meta: Vec<String> = [
            Some(profile.title.clone()).filter(|t| !t.is_empty()),
            (profile.lines_seen > 0).then(|| lines_label(profile.lines_seen)),
            time_ago(profile.updated_at, now()).filter(|_| unsaved.is_none()).map(updated_label),
        ]
        .into_iter()
        .flatten()
        .collect();
        let title = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(SPACE_3))
            .child(
                Btn::new("memory-back")
                    .round()
                    .icon(Icon::ArrowLeft)
                    .tooltip(tr!(zh_tw: "返回", zh_cn: "返回", ja: "戻る", en: "Back"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_memory_detail(window, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(
                                one_line(profile.app.clone())
                                    .min_w_0()
                                    .text_size(px(FS_LG))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(TEXT_STRONG),
                            )
                            .children(self.live_memory_badge(&profile.app, cx)),
                    )
                    .children((!meta.is_empty()).then(|| {
                        one_line(meta.join(" · ")).text_size(px(FS_SM)).text_color(TEXT_DIM)
                    })),
            );

        let selected = Tab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
        let view = cx.entity();
        let tabs = Seg::new("memory-tab", Tab::ALL.map(|t| t.label(profile))).selected(selected).on_change(
            move |index, window, cx| {
                view.update(cx, |this, cx| this.set_memory_tab(Tab::ALL[index], window, cx));
            },
        );
        let full = (!tab.has_room(profile)).then(|| full_label(tab.len(profile)));
        let tools = (tab != Tab::Summary).then(|| {
            div()
                .flex()
                .flex_1()
                .min_w(px(190.))
                .items_center()
                .justify_end()
                .gap(px(SPACE_2))
                .child(
                    text_field("memory-search", &self.memory.search, window, cx)
                        .flex_1()
                        .min_w_0()
                        .max_w(px(240.))
                        .child(div().flex_none().child(icon(Icon::Search, 14., TEXT_DIM))),
                )
                .child(
                    Btn::new("memory-add")
                        .icon(Icon::Plus)
                        .label(add_label())
                        .disabled(full.is_some())
                        .map(|b| match full {
                            Some(reason) => b.tooltip(reason),
                            None => b,
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.scroll.set_offset(point(px(0.), px(0.)));
                            this.open_edit(None, window, cx)
                        })),
                )
        });
        let toolbar = div().pt(px(SPACE_1)).flex().flex_wrap().items_center().gap(px(SPACE_3)).child(tabs).children(tools);
        // 寫不進磁碟：固定在上面，不會捲走。
        let notice = reveal_some("memory-unsaved", unsaved, window, cx, |error, _, cx| {
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_3))
                .pt(px(SPACE_3))
                .child(field_error(error).flex_1().min_w_0())
                .child(
                    Btn::new("memory-retry")
                        .small()
                        .icon(Icon::RotateCcw)
                        .label(words::retry())
                        .on_click(cx.listener(|this, _, _, cx| this.update_memory(cx, |_| {}))),
                )
                .into_any_element()
        });
        let fixed = div().flex().flex_col().child(toolbar).children(notice);
        let clear = self.render_clear(cx);
        let body = match tab {
            Tab::Summary => self.render_summary(window, cx),
            _ => self.render_entries(tab, window, cx),
        };
        PageView {
            title: Some(title.into_any_element()),
            action: Some(clear.into_any_element()),
            fixed: Some(fixed.into_any_element()),
            ..PageView::new(body)
        }
    }

    fn set_memory_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_edit(cx);
        self.save_summary(false, cx);
        let Some(detail) = self.memory.detail.as_mut() else { return };
        detail.tab = tab;
        self.sync_input(&self.memory.search, String::new(), true, window, cx);
        self.refresh_rows(cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.focus);
        cx.notify();
    }

    /// 清除整份記憶；按下後原地再問一次。
    fn render_clear(&self, cx: &mut Context<Self>) -> Div {
        let actions = div().flex().flex_none().items_center().gap(px(SPACE_2));
        if !self.memory.confirming {
            return actions.child(Btn::new("memory-clear").icon(Icon::Trash).label(clear_label()).on_click(cx.listener(
                |this, _, _, cx| {
                    this.memory.confirming = true;
                    cx.notify();
                },
            )));
        }
        actions
            .child(div().whitespace_nowrap().text_size(px(FS_SM)).text_color(TEXT).child(tr!(
                zh_tw: "清除全部記憶？",
                zh_cn: "清除全部记忆？",
                ja: "すべて消去しますか？",
                en: "Clear all memory?",
            )))
            .child(Btn::new("memory-clear-cancel").label(words::cancel()).on_click(cx.listener(|this, _, _, cx| {
                this.memory.confirming = false;
                cx.notify();
            })))
            .child(
                Btn::new("memory-clear-confirm")
                    .danger()
                    .icon(Icon::Trash)
                    .label(clear_label())
                    // 和「清除」在同一個位置：連點兩下的第二下不算確認。
                    .on_click(cx.listener(|this, ev: &ClickEvent, window, cx| {
                        if ev.click_count() < 2 {
                            this.clear_memory(window, cx);
                        }
                    })),
            )
    }

    fn render_summary(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let count = tidy(&self.memory.summary.read(cx).value()).chars().count();
        let over = count > MAX_SUMMARY_CHARS;
        let is_locked = |this: &Self| this.memory.detail.as_ref().is_some_and(Detail::summary_locked);
        let (view, locked) = (cx.entity(), is_locked(self));
        let toggle = cx.listener(|this, _, _, cx| this.toggle_summary_lock(cx));
        let lock = lock_button(locked, move |cx| is_locked(view.read(cx)), window, cx, toggle);
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(text_area("memory-summary", &self.memory.summary, 220.0, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_2))
                    .pr(px(SPACE_1))
                    .child(div().flex_1().min_w_0().children(reveal_error(
                        "memory-summary-error",
                        over.then(|| too_long(MAX_SUMMARY_CHARS)),
                        window,
                        cx,
                    )))
                    .child(
                        mono(div())
                            .flex_none()
                            .text_size(px(FS_SM))
                            .text_color(if over { DANGER } else { TEXT_DIM })
                            .child(format!("{count} / {MAX_SUMMARY_CHARS}")),
                    )
                    .child(lock),
            )
    }

    /// 術語或角色的表格。編輯中的那一筆把清單分成上下兩段，中間是表單。
    fn render_entries(&self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(detail) = self.memory.detail.as_ref() else { return div() };
        let total = detail.rows.len();
        let list = |id: &'static str, from: usize, to: usize, cx: &mut Context<Self>| {
            let view = cx.entity();
            (to > from).then(|| {
                LongList::new(id, to - from, ENTRY_H, move |index, window, cx| {
                    view.update(cx, |this, cx| this.render_entry(tab, from + index, window, cx))
                })
            })
        };
        let editing = detail.edit.as_ref().map(|edit| {
            let own = edit.key.as_deref().and_then(|key| tab.find(&detail.profile, key));
            let has_row = own.is_some() && detail.rows.get(edit.at).copied() == own;
            (edit, has_row)
        });
        let (above, below) = match editing {
            Some((edit, has_row)) => (edit.at, edit.at + usize::from(has_row)),
            None => (total, total),
        };
        let form = editing.map(|(edit, has_row)| self.render_form(tab, detail, edit, has_row, window, cx));
        let empty = (total == 0 && form.is_none()).then(|| {
            let searching = !self.memory.search.read(cx).value().trim().is_empty();
            empty_text(if searching {
                tr!(zh_tw: "找不到符合的項目", zh_cn: "未找到匹配的项", ja: "一致する項目がありません", en: "No matches")
            } else {
                tab.empty_label()
            })
        });
        let header = (empty.is_none()).then(|| {
            let [source, target, note] = tab.field_labels();
            entry_columns(source.into(), target.into(), note.into(), div().w(px(LOCK_W)))
                .h(px(28.))
                .text_size(px(FS_XS))
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(TEXT_DIM)
        });
        div()
            .flex()
            .flex_col()
            .children(empty)
            .children(header)
            .children(list("memory-above", 0, above, cx))
            .children(form)
            .children(list("memory-below", below, total, cx))
    }

    fn render_entry(&self, tab: Tab, row: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entry = self.memory.detail.as_ref().and_then(|d| tab.entry(&d.profile, *d.rows.get(row)?));
        let Some(entry) = entry else { return div().into_any_element() };
        let (key, locked) = (entry.source.to_string(), entry.locked);
        let id = ElementId::Name(format!("entry-{key}").into());
        window.with_id(id.clone(), |window| {
            let touch = touch("touch", window, cx).radius(RADIUS_MD);
            let bg = hover_bg(touch.hover);
            let (edit, lock) = (key.clone(), key.clone());
            let toggle = cx.listener(move |this, _, _, cx| this.toggle_lock(&lock, cx));
            // 提示出現的當下才看：可能剛按過。
            let (view, shown) = (cx.entity(), key.clone());
            let is_locked = move |cx: &App| {
                let detail = view.read(cx).memory.detail.as_ref();
                detail.and_then(|d| tab.entry(&d.profile, tab.find(&d.profile, &shown)?)).is_some_and(|e| e.locked)
            };
            let columns = entry_columns(
                entry.source.to_string().into(),
                entry.target.to_string().into(),
                entry.note.to_string().into(),
                lock_button(locked, is_locked, window, cx, toggle),
            );
            // 上面的 `with_id` 只管 `touch` 記的狀態；元素自己也要有不同的 id，否則只有第一列點得到。
            let item = columns.id(id).h(px(ENTRY_H)).border_t_1().border_color(BORDER).bg(bg).text_color(TEXT);
            touch
                .button(item, cx.listener(move |this, _, window, cx| this.open_edit(Some(edit.clone()), window, cx)))
                .into_any_element()
        })
    }

    /// 編輯一筆的表單。`has_row`：它佔了清單的一列，展開與收合都從那一列的高度開始。
    fn render_form(
        &self,
        tab: Tab,
        detail: &Detail,
        edit: &Edit,
        has_row: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let values = self.field_values(cx);
        let problems = tab.problems(&detail.profile, edit.key.as_deref(), &values, edit.tried);
        let is_new = edit.key.is_none();
        let follow = !edit.closing && anim::progress(edit.opened, Duration::ZERO, anim::EXPAND) < 1.0;
        let form = Reveal::new(("memory-form", edit.id as usize), !edit.closing).appear(true).show(window, cx, |window, cx| {
            let fields = tab.field_labels().into_iter().zip(&self.memory.fields).zip(problems).enumerate();
            let fields: Vec<Div> = fields
                .map(|(i, ((label, input), problem))| {
                    let error = reveal_error(("memory-field-error", i), problem, window, cx);
                    div()
                        .flex()
                        .flex_col()
                        .pb(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SPACE_4))
                                .child(row_label(label).flex_none().w(px(FIELD_LABEL_W)))
                                .child(text_field(("memory-field", i), input, window, cx).flex_1().min_w_0()),
                        )
                        .children(error.map(|e| e.pt(px(SPACE_1)).pl(px(FIELD_LABEL_W + SPACE_4 + 15.0))))
                })
                .collect();
            let delete = (!is_new).then(|| {
                Btn::new("memory-delete")
                    .danger()
                    .icon(Icon::Trash)
                    .label(delete_label())
                    .on_click(cx.listener(|this, _, window, cx| this.delete_entry(window, cx)))
            });
            let card = div()
                .flex()
                .flex_col()
                .p(px(14.))
                .rounded(px(RADIUS_ITEM))
                .border_1()
                .border_color(BORDER_STRONG)
                .children(fields)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_2))
                        .pt(px(SPACE_1))
                        .children(delete)
                        .child(div().flex_1())
                        .child(
                            Btn::new("memory-edit-cancel")
                                .label(words::cancel())
                                .on_click(cx.listener(|this, _, window, cx| this.close_edit(window, cx))),
                        )
                        .child(
                            Btn::new("memory-edit-save")
                                .icon(Icon::Check)
                                .label(tr!(zh_tw: "儲存", zh_cn: "保存", ja: "保存", en: "Save"))
                                .on_click(cx.listener(|this, _, window, cx| this.save_edit(window, cx))),
                        ),
                );
            // 上下的間距放在裡面，收合時一起收。
            div().py(px(SPACE_2)).child(card).into_any_element()
        });
        // 靠近底部的一筆展開時，跟著往上捲到整張表單都看得到。
        let scroll = self.scroll.clone();
        let keep_visible = follow.then(|| {
            canvas(
                move |bounds, window, _| {
                    let hidden = bounds.bottom() + px(SPACE_2) - scroll.bounds().bottom();
                    if hidden > px(0.) {
                        let offset = scroll.offset();
                        scroll.set_offset(point(offset.x, offset.y - hidden));
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        div()
            .relative()
            .flex_none()
            .when(has_row, |d| d.min_h(px(ENTRY_H)))
            .children(form)
            .children(keep_visible)
    }

    /// 預覽／自查用：打開 `app` 的記憶，再停在 `step` 指定的樣子：`terms`、`characters`、`summary`、`confirm`（問要不要
    /// 清除）、`add`、`edit[:第幾列]`、`invalid`（重複的原文、沒填譯文）、`search:文字`、`summary-locked`、
    /// `unsaved`（鎖定第 1 列時寫不進磁碟）、`unsaved-summary`、`unsaved-list`、`new-project[:名稱]`（新增專案的欄位；
    /// 有名稱就填入並按「建立」）、`quick-project[:名稱]`（同上，但像從快捷設定的「新增專案…」進來：`app` 改用新專案）。
    /// 正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_memory(&mut self, app: &str, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_page(Page::Memory, cx);
        let (step, text) = step.split_once(':').unwrap_or((step, ""));
        // 新增專案：打開欄位；有名稱就填進去按「建立」。
        if step == "new-project" || step == "quick-project" {
            self.entered = None;
            let bind = (step == "quick-project").then(|| app.to_string());
            self.start_new_project(bind, window, cx);
            if !text.is_empty() {
                self.sync_input(&self.memory.new_name, text.to_string(), true, window, cx);
                self.create_project(window, cx);
            }
            return;
        }
        self.open_memory_detail(app, window, cx);
        self.entered = None;
        let row = |this: &Self, nth: usize| {
            let detail = this.memory.detail.as_ref()?;
            let entry = detail.tab.entry(&detail.profile, *detail.rows.get(nth)?)?;
            Some(entry.source.to_string())
        };
        match step {
            "characters" => self.set_memory_tab(Tab::Characters, window, cx),
            "summary" => self.set_memory_tab(Tab::Summary, window, cx),
            "summary-locked" => {
                self.set_memory_tab(Tab::Summary, window, cx);
                self.toggle_summary_lock(cx);
            }
            "unsaved" | "unsaved-list" | "unsaved-summary" => {
                self.state.update(cx, |s, _| s.preview_fail_next_memory_save());
                if step == "unsaved-summary" {
                    self.set_memory_tab(Tab::Summary, window, cx);
                    self.toggle_summary_lock(cx);
                } else if let Some(key) = row(self, 0) {
                    self.toggle_lock(&key, cx);
                }
                if step == "unsaved-list" {
                    self.close_memory_detail(window, cx);
                    self.entered = None;
                }
            }
            "confirm" => self.memory.confirming = true,
            "add" => self.open_edit(None, window, cx),
            "edit" => {
                let key = row(self, text.parse().unwrap_or(1));
                self.open_edit(key, window, cx);
            }
            // 沒填完就按儲存。
            "invalid" => {
                self.open_edit(None, window, cx);
                let taken = row(self, 0).unwrap_or_default();
                self.sync_input(&self.memory.fields[0], taken, true, window, cx);
                self.save_edit(window, cx);
            }
            "search" => {
                self.sync_input(&self.memory.search, text.to_string(), true, window, cx);
                self.search_memory(cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

/// 對照到這個專案的應用程式（記憶專案清單每一列的第二行）；沒有就是 None。
fn bound_apps_label(settings: &Settings, project: &str) -> Option<String> {
    let apps: Vec<&str> =
        settings.apps_using_project(project).map(|app| if app.is_empty() { words::no_app() } else { app }).collect();
    if apps.is_empty() {
        return None;
    }
    let list = apps.join(tr!(zh_tw: "、", zh_cn: "、", ja: "、", en: ", "));
    Some(tr!(
        zh_tw: format!("應用程式：{list}"),
        zh_cn: format!("应用程序：{list}"),
        ja: format!("アプリ：{list}"),
        en: format!("Apps: {list}"),
    ))
}

/// 正在連續翻譯用的記憶專案。狀態層這時有它的一份在記憶體裡（和現在用的是不是翻譯服務無關）。
fn watched_app(state: &AppState) -> Option<&str> {
    state.watching().and_then(|w| w.project.as_deref())
}

/// 使用者改過的情境摘要：鎖上，自動更新不會換掉。
fn set_summary(p: &mut Profile, text: String) {
    p.summary = text;
    p.summary_locked = true;
}

/// 前後空白去掉、換行與連續空白併成一個空白（記憶存檔時也是這樣整理）。
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn empty_text(text: &'static str) -> Div {
    div().py(px(SPACE_2)).text_size(px(FS_SM)).text_color(TEXT_DIM).child(text)
}

/// 表格的一列：原文、譯文、備註，最右邊是鎖頭。
fn entry_columns(source: SharedString, target: SharedString, note: SharedString, lock: impl IntoElement) -> Div {
    let column = |text: SharedString, width: f32| {
        one_line(text).flex_none().w(relative(width)).pr(px(SPACE_3))
    };
    div()
        .flex()
        .items_center()
        .w_full()
        .text_size(px(FS_SM))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .pl(px(SPACE_2))
                .child(column(source, 0.32).font_weight(WEIGHT_MEDIUM))
                .child(column(target, 0.32))
                .child(column(note, 0.36).text_color(TEXT_DIM)),
        )
        .child(div().flex_none().pr(px(SPACE_1)).child(lock))
}

/// 鎖頭：鎖上的是使用者的（主色），開著的是自動整理的。
fn lock_button(
    locked: bool,
    is_locked: impl Fn(&App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let touch = touch("lock-touch", window, cx);
    let label = move |cx: &App| {
        if is_locked(cx) {
            tr!(zh_tw: "解除鎖定", zh_cn: "解除锁定", ja: "ロックを解除", en: "Unlock")
        } else {
            tr!(zh_tw: "鎖定", zh_cn: "锁定", ja: "ロック", en: "Lock")
        }
    };
    let color = if locked { PRIMARY } else { anim::lerp_color(TEXT_DIM, TEXT, touch.hover) };
    let button = div()
        .id("lock")
        .flex()
        .items_center()
        .justify_center()
        .size(px(LOCK_W))
        .rounded_full()
        .bg(Rgba { a: touch.hover, ..CONTROL_HOVER });
    touch
        .button(button, move |event, window, cx| {
            // 不要連帶展開整列。
            cx.stop_propagation();
            on_click(event, window, cx);
        })
        .tooltip(move |window, cx| tooltip(label(cx))(window, cx))
        .child(icon(if locked { Icon::Lock } else { Icon::LockOpen }, 14.0, color))
        .into_any_element()
}

/// 自動記憶目前不會有作用時，回傳原因（翻譯服務的名稱）：記憶只給連續翻譯的 AI 模型用。
/// 有連續翻譯的快捷鍵時看它們用的模型，一個都沒有時看一般設定的（新增的會跟著它）。
pub(in crate::ui) fn memory_unused(s: &Settings) -> Option<&'static str> {
    let translator = |model: &str| Translator::from_model(model).map(Translator::name);
    let mut watching = s.shortcuts.iter().filter(|c| c.watches()).peekable();
    if watching.peek().is_none() {
        return translator(&s.model);
    }
    let reasons: Option<Vec<_>> = watching.map(|c| translator(shortcut_model(s, c))).collect();
    reasons?.first().copied()
}

#[cfg(test)]
mod tests {
    // 不用 `use super::*`：會把 gpui 的 `test` 巨集帶進來蓋掉標準的 `#[test]`。
    use super::{Detail, NewProjectForm, Tab, Values, memory_unused, save_error, set_summary, tidy, time_ago};
    use st_config::{Settings, Shortcut, ShortcutCapture};
    use st_i18n::Lang;
    use st_memory::{MAX_CHARACTERS, MAX_SUMMARY_CHARS, MAX_TERMS, Profile, Term};
    use std::io;

    fn values(source: &str, target: &str, note: &str) -> Values {
        [source, target, note].map(str::to_string)
    }

    fn profile(terms: &[(&str, &str)]) -> Profile {
        let mut p = Profile::new("game.exe");
        p.terms = terms
            .iter()
            .map(|(source, target)| Term {
                source: source.to_string(),
                target: target.to_string(),
                hits: 5,
                ..Term::default()
            })
            .collect();
        p
    }

    #[test]
    fn what_the_user_writes_is_locked_and_keeps_its_place() {
        let mut p = profile(&[("灯台", "灯塔"), ("霧", "霧")]);
        Tab::Terms.put(&mut p, Some("灯台"), values("灯台", "燈塔", "地名"), 100);
        assert_eq!(p.terms[0].target, "燈塔");
        assert!(p.terms[0].locked && p.terms[0].hits == 5 && p.terms[0].last_seen == 100);
        assert!(!p.terms[1].locked, "沒改的不動");

        Tab::Terms.put(&mut p, None, values("岬", "海岬", ""), 100);
        assert!(p.terms[2].locked);
        assert_eq!(Tab::Terms.rows(&p, "", None), [2, 1, 0], "最近加入的在前");

        Tab::Terms.toggle_lock(&mut p, "灯台");
        assert!(!p.terms[0].locked);
        Tab::Terms.remove(&mut p, "霧");
        assert_eq!(p.terms.len(), 2);

        Tab::Characters.put(&mut p, None, values("ミオ", "澪", "活潑"), 1);
        assert_eq!((p.characters[0].target.as_str(), p.characters[0].tone.as_str()), ("澪", "活潑"));
    }

    #[test]
    fn search_looks_at_every_column_and_keeps_the_open_entry() {
        let mut p = profile(&[("Lighthouse", "燈塔"), ("Fog", "霧"), ("Cape", "海岬")]);
        p.terms[1].note = "天氣".into();
        assert_eq!(Tab::Terms.rows(&p, " lightHOUSE ", None), [0]);
        assert_eq!(Tab::Terms.rows(&p, "天氣", None), [1]);
        assert_eq!(Tab::Terms.rows(&p, "海岬", Some("Fog")), [2, 1]);
        assert!(Tab::Terms.rows(&p, "x", None).is_empty());
    }

    #[test]
    fn invalid_entries_say_why() {
        let p = profile(&[("Light House", "燈塔")]);
        let problems = |key, v: Values, tried| Tab::Terms.problems(&p, key, &v, tried).map(|p| p.is_some());
        assert_eq!(problems(None, values("", "", ""), false), [false; 3], "還沒按儲存：不催");
        assert_eq!(problems(None, values("", "", ""), true), [true, true, false], "備註可以空著");
        assert_eq!(problems(None, values("lighthouse", "a", ""), false), [true, false, false], "已經有了");
        assert_eq!(problems(None, values("ＬＩＧＨＴ　house", "a", ""), false), [true, false, false], "全形");
        assert_eq!(problems(Some("Light House"), values("Lighthouse", "a", ""), true), [false; 3], "就是它自己");
        let (long, longer) = ("字".repeat(81), "字".repeat(121));
        assert_eq!(problems(None, values(&long, &long, &longer), false), [true; 3]);
        assert_eq!(problems(None, values("a", "b", &long), false), [false; 3]);
    }

    #[test]
    fn an_edited_summary_is_the_users() {
        let mut detail = Detail { profile: profile(&[]), tab: Tab::Summary, rows: Vec::new(), edit: None, summary: None };
        detail.profile.summary = "前往海岬".into();
        assert!(detail.pending_summary(true).is_none() && !detail.summary_locked(), "沒動過");
        detail.summary = Some(" 前往海岬\n".into());
        assert!(!detail.summary_locked(), "只差空白不算改過");
        detail.summary = Some("前往 燈塔".into());
        assert!(detail.summary_locked(), "還沒存也先顯示成鎖定");
        let text = detail.pending_summary(false).unwrap();
        set_summary(&mut detail.profile, text);
        assert!(detail.profile.summary_locked && detail.profile.summary == "前往 燈塔");

        detail.summary = Some("字".repeat(MAX_SUMMARY_CHARS + 1));
        assert_eq!(detail.pending_summary(false), None, "太長：先不存");
        assert_eq!(detail.pending_summary(true).unwrap().chars().count(), MAX_SUMMARY_CHARS);
    }

    #[test]
    fn save_errors_name_the_common_causes() {
        let message = |lang, e: io::Error| st_i18n::scoped(lang, || save_error(&e));
        assert_eq!(message(Lang::ZhTw, io::ErrorKind::StorageFull.into()), "變更尚未儲存：磁碟空間不足");
        assert_eq!(message(Lang::En, io::ErrorKind::PermissionDenied.into()), "Changes not saved: Permission denied");
        assert_eq!(message(Lang::En, io::Error::other("offline")), "Changes not saved: offline");
    }

    #[test]
    fn room_counts_only_locked_entries() {
        let mut p = profile(&[]);
        p.terms = (0..MAX_TERMS).map(|i| Term { source: i.to_string(), ..Term::default() }).collect();
        assert!(Tab::Terms.has_room(&p), "自動的會讓位");
        p.terms.iter_mut().for_each(|t| t.locked = true);
        assert!(!Tab::Terms.has_room(&p));
        assert!(Tab::Characters.has_room(&p) && MAX_CHARACTERS > 0);
    }

    #[test]
    fn memory_only_works_with_a_model() {
        let mut s = Settings::default();
        assert_eq!(memory_unused(&s), None);
        s.model = "translate:google".into();
        assert!(memory_unused(&s).is_some(), "沒有連續翻譯的快捷鍵：看一般設定");
        let watch = |model: Option<&str>| Shortcut {
            continuous: true,
            capture: ShortcutCapture::Fixed,
            model: model.map(str::to_string),
            ..Shortcut::default()
        };
        s.shortcuts = vec![watch(None), watch(Some("google/gemini-3.8-flash"))];
        assert_eq!(memory_unused(&s), None, "有一個用模型就有作用");
        s.shortcuts.pop();
        assert!(memory_unused(&s).is_some());
    }

    #[test]
    fn times_and_text_are_readable() {
        let ago = |lang, secs: u64| st_i18n::scoped(lang, || time_ago(1_000_000, 1_000_000 + secs).unwrap());
        assert_eq!(ago(Lang::ZhTw, 5), "剛剛");
        assert_eq!(ago(Lang::ZhTw, 60 * 59), "59 分鐘前");
        assert_eq!(ago(Lang::En, 60 * 60), "1 hour ago");
        assert_eq!(ago(Lang::En, 60 * 60 * 49), "2 days ago");
        assert_eq!(time_ago(0, 100), None);
        assert_eq!(tidy("  a\n b\t\tc "), "a b c");
    }

    #[test]
    fn only_a_project_added_from_quick_settings_switches_the_app() {
        let mut form = NewProjectForm::default();
        // 設定頁自己的「新增專案」：建立後不改用。
        form.open(None);
        assert!(form.open);
        assert_eq!(form.created(), None);
        assert!(!form.open);
        // 快捷設定的「新增專案…」：建立後目前的應用程式改用新專案，只改這一次。
        form.open(Some("Lighthouse.exe".into()));
        assert_eq!(form.created().as_deref(), Some("Lighthouse.exe"));
        assert_eq!(form.created(), None);
        // 從快捷設定打開又取消，之後在設定頁自己按：不改用。
        form.open(Some("Lighthouse.exe".into()));
        form.close();
        form.open(None);
        assert_eq!(form.created(), None);
        // 認不出來的應用程式（空字串）一樣照它改。
        form.open(Some(String::new()));
        assert_eq!(form.created().as_deref(), Some(""));
    }
}
