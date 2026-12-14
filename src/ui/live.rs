//! 連續翻譯進行中的畫面，回應視窗與字幕共用：目前的狀態，以及換句時留住上一句。
//!
//! 每一句是一個新的 session，句子換得很快。新的一句還沒有字之前繼續顯示上一句（等久了才變暗），
//! 字一到就整句換掉：沒有空白、沒有骨架，也不重播進場動畫。

use std::time::{Duration, Instant};

use gpui::{App, Entity, Global};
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
    /// 正在用哪個應用程式的翻譯記憶（[`memory_app`]）。
    pub memory: Option<String>,
    /// 這一輪已經有幾句。0＝還沒有第一句：`AppState::current` 是開始之前的，不能拿來顯示。
    pub lines: u64,
}

impl Live {
    pub fn of(state: &AppState, mode: DisplayMode) -> Option<Self> {
        let watch = state.watching().filter(|w| w.display_mode == mode)?;
        Some(Self { paused: watch.paused.clone(), memory: memory_app(state).map(str::to_string), lines: watch.lines })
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

/// 正在進行的連續翻譯用的是哪個應用程式的翻譯記憶（執行檔名）。沒有在用就是 None：認不出應用程式、記憶關閉，
/// 或這個快捷鍵現在用的是翻譯服務（監看途中也可能換模型，所以看目前的設定）。
pub fn memory_app(state: &AppState) -> Option<&str> {
    let watch = state.watching()?;
    let settings = &state.settings;
    let model = settings.shortcut(&watch.shortcut_id).and_then(|s| s.model.as_deref()).unwrap_or(&settings.model);
    watch.app.as_deref().filter(|_| Translator::from_model(model).is_none())
}

/// 「翻譯記憶：Game.exe」（工具列按鈕的提示）。
pub fn memory_label(app: &str) -> String {
    /// 字幕可能很窄，太長的檔名會讓提示伸出視窗。
    const MAX_CHARS: usize = 28;
    let name: String = match app.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &app[..end]),
        None => app.into(),
    };
    let title = words::memory();
    tr!(
        zh_tw: format!("{title}：{name}"),
        zh_cn: format!("{title}：{name}"),
        ja: format!("{title}：{name}"),
        en: format!("{title}: {name}"),
    )
}

/// 要設定視窗打開哪個應用程式的翻譯記憶；設定視窗拿走之後是 None。
#[derive(Default)]
struct MemoryRequest(Option<String>);

impl Global for MemoryRequest {}

/// 打開設定視窗並切到 `app` 的翻譯記憶。
pub fn open_memory(state: &Entity<AppState>, app: String, cx: &mut App) {
    cx.set_global(MemoryRequest(Some(app)));
    state.update(cx, |s, cx| s.open_settings(cx));
}

/// 取走還沒處理的 [`open_memory`]。
pub fn take_memory_request(cx: &mut App) -> Option<String> {
    cx.try_global::<MemoryRequest>()?.0.as_ref()?;
    cx.global_mut::<MemoryRequest>().0.take()
}

/// 設定視窗已經開過時，用這個得知有新的 [`open_memory`]。
pub fn on_memory_request<V: 'static>(
    window: &gpui::Window,
    cx: &mut gpui::Context<V>,
    f: impl FnMut(&mut V, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) -> gpui::Subscription {
    cx.observe_global_in::<MemoryRequest>(window, f)
}

// ───────────────────────── 用詞 ─────────────────────────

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
