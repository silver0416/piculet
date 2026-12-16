//! 連續翻譯進行中的畫面，回應視窗與字幕共用：目前的狀態，以及換句時留住上一句。
//!
//! 每一句是一個新的 session，句子換得很快。新的一句還沒有字之前繼續顯示上一句（等久了才變暗），
//! 字一到就整句換掉：沒有空白、沒有骨架，也不重播進場動畫。

use std::time::{Duration, Instant};

use st_config::{DisplayMode, Translator};
use st_i18n::tr;

use super::anim;
use super::words;
use crate::state::{AppState, Phase};

/// 等新的一句等這麼久，上一句才開始變暗：翻譯服務通常更快就回來，畫面就只有字換掉。
const DIM_AFTER: Duration = Duration::from_millis(350);
const DIM_FOR: Duration = Duration::from_millis(200);

/// 這個顯示方式正在進行的連續翻譯。
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    /// 暫停的原因（已是目前介面語言）。
    pub paused: Option<String>,
    /// 翻譯記憶按鈕的提示（[`memory_tooltip`]）；用不到翻譯記憶、不顯示按鈕時是 None。
    pub memory: Option<String>,
    /// 這一輪已經有幾句。0＝還沒有第一句：`AppState::current` 是開始之前的，不能拿來顯示。
    pub lines: u64,
}

impl Live {
    pub fn of(state: &AppState, mode: DisplayMode) -> Option<Self> {
        let watch = state.watching().filter(|w| w.display_mode == mode)?;
        Some(Self { paused: watch.paused.clone(), memory: memory_tooltip(state), lines: watch.lines })
    }
}

/// 這一格要顯示的一句。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub session: u64,
    pub phase: Phase,
    pub text: String,
}

/// 換句時留在畫面上的上一句。
#[derive(Default)]
pub struct Held {
    last: Option<Line>,
    /// 從什麼時候開始等新的一句。
    since: Option<Instant>,
}

impl Held {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// 畫面上的字（留著的上一句，或已經有字的這一句）；沒有字時是 None。
    pub fn shown(&self) -> Option<&str> {
        self.last.as_ref().map(|l| l.text.as_str()).filter(|t| !t.is_empty())
    }

    /// 新的一句還沒有字時回傳上一句與它變暗的程度（0–1）；已經有字（或沒有上一句可以留）就是 None，照常畫新的。
    pub fn resolve(&mut self, session: u64, phase: &Phase, text: &str) -> Option<(Line, f32)> {
        if !(phase.is_busy() && text.is_empty()) {
            self.last = Some(Line { session, phase: phase.clone(), text: text.into() });
            self.since = None;
            return None;
        }
        let last = self.last.clone().filter(|l| l.session != session)?;
        let since = *self.since.get_or_insert_with(Instant::now);
        Some((last, anim::ease(anim::progress(since, DIM_AFTER, DIM_FOR))))
    }
}

// ───────────────────────── 翻譯記憶 ─────────────────────────

/// 正在進行的連續翻譯用得到翻譯記憶：「自動記憶」開著，而且這個快捷鍵現在用的是模型，不是翻譯服務
/// （監看途中也可能換模型，所以看目前的設定）。還沒選記憶專案也算。
pub fn memory_applies(state: &AppState) -> bool {
    let Some(watch) = state.watching() else { return false };
    let settings = &state.settings;
    let model = settings.shortcut(&watch.shortcut_id).and_then(|s| s.model.as_deref()).unwrap_or(&settings.model);
    settings.auto_memory && Translator::from_model(model).is_none()
}

/// 正在進行的連續翻譯用的記憶專案。沒有在用（[`memory_applies`] 不成立，或這個應用程式不使用記憶）就是 None。
pub fn memory_project(state: &AppState) -> Option<&str> {
    state.watching()?.project.as_deref().filter(|_| memory_applies(state))
}

/// 字幕與回應視窗的翻譯記憶按鈕的提示；用不到翻譯記憶時是 None（不顯示按鈕）。
pub fn memory_tooltip(state: &AppState) -> Option<String> {
    memory_applies(state).then(|| memory_label(memory_project(state)))
}

/// 「翻譯記憶：日文遊戲」；沒有選記憶專案時是「翻譯記憶：未選擇」。
pub fn memory_label(project: Option<&str>) -> String {
    /// 字幕可能很窄，太長的名稱會讓提示伸出視窗。
    const MAX_CHARS: usize = 28;
    let name: String = match project {
        Some(project) => match project.char_indices().nth(MAX_CHARS) {
            Some((end, _)) => format!("{}…", &project[..end]),
            None => project.into(),
        },
        None => tr!(zh_tw: "未選擇", zh_cn: "未选择", ja: "未選択", en: "None selected").into(),
    };
    let title = words::memory();
    tr!(
        zh_tw: format!("{title}：{name}"),
        zh_cn: format!("{title}：{name}"),
        ja: format!("{title}：{name}"),
        en: format!("{title}: {name}"),
    )
}

// ───────────────────────── 用詞 ─────────────────────────

/// 「字幕位置」：連續翻譯的字幕是在固定的地方，還是要自己找。
pub fn subtitle_place_title() -> &'static str {
    tr!(zh_tw: "字幕位置", zh_cn: "字幕位置", ja: "字幕の位置", en: "Subtitle location")
}

/// 「固定」或「自動尋找」（[`st_config::Shortcut::find_subtitles`]）。
pub fn subtitle_place_label(find: bool) -> &'static str {
    if find {
        tr!(zh_tw: "自動尋找", zh_cn: "自动查找", ja: "自動検出", en: "Auto-detect")
    } else {
        tr!(zh_tw: "固定", zh_cn: "固定", ja: "固定", en: "Fixed")
    }
}

/// 選了「自動尋找」時的說明。
pub fn find_subtitles_note() -> &'static str {
    tr!(
        zh_tw: "範圍可以圈大一點，甚至整個螢幕。程式會略過固定不動的介面文字與數字，只翻譯新出現的字幕。開始時已經在畫面上的文字不會翻譯。",
        zh_cn: "区域可以圈大一点，甚至整个屏幕。程序会略过固定不动的界面文字与数字，只翻译新出现的字幕。开始时已经在画面上的文字不会翻译。",
        ja: "範囲は大きめに、画面全体でも指定できます。動かないメニューなどの文字や数字は無視し、新しく表示された字幕だけを翻訳します。開始時にすでに表示されている文字は翻訳しません。",
        en: "The region can be larger, even the whole screen. Interface text and numbers that stay put are skipped, and only newly appearing subtitles are translated. Text already on screen when it starts isn't translated.",
    )
}

/// 「字幕位置：固定」（快捷設定裡只顯示、不能改：監看途中改了要下一次開始才生效）。
pub fn subtitle_place_status(find: bool) -> String {
    let (title, value) = (subtitle_place_title(), subtitle_place_label(find));
    tr!(
        zh_tw: format!("{title}：{value}"),
        zh_cn: format!("{title}：{value}"),
        ja: format!("{title}：{value}"),
        en: format!("{title}: {value}"),
    )
}

/// 「連續翻譯」。
pub fn title() -> &'static str {
    tr!(zh_tw: "連續翻譯", zh_cn: "连续翻译", ja: "連続翻訳", en: "Continuous translation")
}

/// 進行中或暫停。
pub fn state_label(paused: bool) -> &'static str {
    if paused {
        tr!(zh_tw: "已暫停", zh_cn: "已暂停", ja: "一時停止中", en: "Paused")
    } else {
        tr!(zh_tw: "連續翻譯中", zh_cn: "连续翻译中", ja: "連続翻訳中", en: "Translating")
    }
}

/// 還沒有第一句。
pub fn waiting_label() -> &'static str {
    tr!(zh_tw: "等待畫面文字", zh_cn: "等待画面文字", ja: "画面の文字を待機中", en: "Waiting for on-screen text")
}

/// 停止鈕的提示。
pub fn stop_label() -> &'static str {
    tr!(zh_tw: "停止連續翻譯", zh_cn: "停止连续翻译", ja: "連続翻訳を停止", en: "Stop continuous translation")
}

#[cfg(test)]
mod tests {
    use super::{Held, Line};
    use crate::state::Phase;

    #[test]
    fn keeps_the_previous_line_until_the_next_one_has_text() {
        let mut held = Held::default();
        assert_eq!(held.resolve(1, &Phase::Waiting, ""), None, "第一句：沒有上一句可以留");
        assert_eq!(held.resolve(1, &Phase::Streaming, "你好"), None);
        assert_eq!(held.resolve(1, &Phase::Done, "你好"), None);
        assert_eq!(held.shown(), Some("你好"));

        let last = Line { session: 1, phase: Phase::Done, text: "你好".into() };
        assert_eq!(held.resolve(2, &Phase::Waiting, ""), Some((last.clone(), 0.0)), "剛開始等：還不變暗");
        // 還在等的那一句又被新的取代：留的仍是看得到字的那一句。
        assert_eq!(held.resolve(3, &Phase::Waiting, "").map(|(line, _)| line), Some(last));
        assert_eq!(held.resolve(3, &Phase::Streaming, "世"), None);
        assert_eq!(held.resolve(4, &Phase::Waiting, "").unwrap().0.text, "世");
    }

    #[test]
    fn a_failed_line_stays_visible_too() {
        let mut held = Held::default();
        let failed = Phase::Failed("x".into());
        assert_eq!(held.resolve(1, &failed, ""), None);
        assert_eq!(held.resolve(2, &Phase::Waiting, "").unwrap().0.phase, failed);
        assert_eq!(held.shown(), None);
        held.clear();
        assert_eq!(held.resolve(2, &Phase::Waiting, ""), None);
    }
}
