//! 打字機平滑顯露：串流文字不要一收到就整段跳出來。
//!
//! 每一格依「落後多少」決定速度：落後越多顯露越快，最多落後約 0.4 秒；
//! 最新顯露的約 12 個字從 `--c-text-dim` 漸變到 `--c-text`，停下來 240ms 後尾巴也變回正常字色。
//! 文字尾端加一個游標方塊（只在還在回應或還沒顯露完時）。

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{HighlightStyle, Rgba, SharedString, StyledText};

use super::anim;
use super::theme::reduced_motion;

/// 最低顯露速度（字／秒）：模型很慢時也維持穩定的打字感。
const MIN_CPS: f32 = 36.0;
/// 追上目前收到的文字所需的時間：落後 N 字就以 N / LAG_SECS 的速度追。
const LAG_SECS: f32 = 0.32;
/// 漸變尾巴的長度（字）。
const FADE_CHARS: usize = 12;
/// 停止顯露後，尾巴變回正常字色的時間。
const SETTLE: Duration = Duration::from_millis(240);
/// 游標用的字：FIGURE SPACE（不斷行，游標跟著最後一個字）加底色畫成方塊。
pub const CURSOR: &str = "\u{2007}";

pub struct Typewriter {
    session: Option<u64>,
    /// 已顯露的字數（可以有小數，速度才平滑）。
    shown: f32,
    last_tick: Option<Instant>,
    last_advance: Option<Instant>,
}

/// 一格要畫的內容。
pub struct Frame {
    /// 已顯露的位元組長度。
    pub revealed_bytes: usize,
    /// 還沒追上（或尾巴還在漸變）→ 呼叫端要 request_animation_frame。
    pub animating: bool,
    /// 尾巴漸變強度（0 = 全部正常字色）。
    glow: f32,
}

impl Default for Typewriter {
    fn default() -> Self {
        Self::new()
    }
}

impl Typewriter {
    pub fn new() -> Self {
        Self {
            session: None,
            shown: 0.0,
            last_tick: None,
            last_advance: None,
        }
    }

    /// 推進一格。`live` 是這筆是否還在回應（新的一筆從頭開始顯露；切到舊紀錄直接全部顯示）。
    /// 第一次看到時已經有字就先顯露一個字：連續翻譯換句時舊的一句同時換掉，不能有一格是空的。
    pub fn tick(&mut self, session: u64, text: &str, live: bool) -> Frame {
        let total = text.chars().count();
        let now = Instant::now();
        if self.session != Some(session) {
            self.session = Some(session);
            self.shown = if live && !reduced_motion() { (total as f32).min(1.0) } else { total as f32 };
            self.last_tick = Some(now);
            self.last_advance = None;
        }
        if reduced_motion() {
            self.shown = total as f32;
        }
        let dt = self
            .last_tick
            .map(|t| now.saturating_duration_since(t).as_secs_f32())
            .unwrap_or(0.0)
            .min(0.1);
        self.last_tick = Some(now);

        if self.shown > total as f32 {
            // 完成時尾端空白被修掉，或換成較短的文字。
            self.shown = total as f32;
        }
        let lag = total as f32 - self.shown;
        if lag > 0.0 {
            let cps = (lag / LAG_SECS).max(MIN_CPS);
            let before = self.shown.floor();
            self.shown = (self.shown + cps * dt).min(total as f32);
            if self.shown.floor() > before {
                self.last_advance = Some(now);
            }
        }

        let revealed_chars = self.shown.floor() as usize;
        let revealed_bytes = text
            .char_indices()
            .nth(revealed_chars)
            .map(|(i, _)| i)
            .unwrap_or(text.len());
        let glow = match self.last_advance {
            Some(t) => 1.0 - anim::ease(anim::progress(t, Duration::ZERO, SETTLE)),
            None => 0.0,
        };
        Frame {
            revealed_bytes,
            animating: revealed_chars < total || glow > 0.0,
            glow,
        }
    }
}

impl Frame {
    /// 已經全部顯露、不會再動的一格。
    pub fn full(text: &str) -> Self {
        Self { revealed_bytes: text.len(), animating: false, glow: 0.0 }
    }

    /// 是否還沒顯露完。
    pub fn behind(&self, text: &str) -> bool {
        self.revealed_bytes < text.len()
    }

    /// 和 [`Frame::styled`] 同樣的字（含游標佔位）但不上色：文字外框疊在本文底下用，換行才會一致。
    pub fn plain(&self, text: &str, cursor: bool) -> SharedString {
        let shown = &text[..self.revealed_bytes.min(text.len())];
        if cursor { format!("{shown}{CURSOR}").into() } else { SharedString::from(shown.to_string()) }
    }

    /// 組出要畫的文字：已顯露的部分、尾巴漸變色、（選用）游標方塊。
    pub fn styled(&self, text: &str, dim: Rgba, normal: Rgba, cursor: Option<Rgba>) -> StyledText {
        let shown = &text[..self.revealed_bytes.min(text.len())];
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        if self.glow > 0.0 {
            let tail: Vec<(usize, char)> = shown.char_indices().rev().take(FADE_CHARS).collect();
            for (d, (i, ch)) in tail.into_iter().enumerate() {
                if ch.is_whitespace() {
                    continue;
                }
                // d = 0 是最新的字（最暗），越往前越接近正常字色。
                let t = (d as f32 + 0.5) / FADE_CHARS as f32;
                let tail_color = anim::lerp_color(dim, normal, t);
                let color = anim::lerp_color(normal, tail_color, self.glow);
                highlights.push((
                    i..i + ch.len_utf8(),
                    HighlightStyle {
                        color: Some(color.into()),
                        ..Default::default()
                    },
                ));
            }
            highlights.reverse();
        }
        let mut content = shown.to_string();
        if let Some(c) = cursor {
            let start = content.len();
            content.push_str(CURSOR);
            highlights.push((
                start..content.len(),
                HighlightStyle {
                    background_color: Some(c.into()),
                    ..Default::default()
                },
            ));
        }
        StyledText::new(SharedString::from(content)).with_highlights(highlights)
    }
}
