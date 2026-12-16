//! 「覆蓋原文」的工具列：一條小膠囊，和字幕的小工具列同一種樣子。放在擷取範圍右下外側，位置由視窗管理決定。
//!
//! - 還在擷取或辨識：轉圈＋目前的階段＋取消。
//! - 翻譯中：轉圈＋「翻譯中」＋譯好幾塊／共幾塊＋取消。
//! - 完成：顯示原文／顯示譯文、複製、以視窗開啟、關閉。有幾塊沒譯到時，前面多出「N 處未翻譯」與重試。
//! - 失敗或取消：原因、N 處未翻譯、重試（原因是 API 金鑰時換成設定）、以視窗開啟（看完整的原因）、關閉。
//!   譯好的那幾塊留在畫面上。
//! - 連續翻譯的即時蓋字：平常不出現，有一句失敗才出現（沒有重試：下一句會自己送出），下一句成功就收起來。
//!   關閉＝停止連續翻譯，和關掉字幕一樣。
//!
//! 視窗的大小固定（[`OVERLAY_BAR_WIDTH`] × [`OVERLAY_BAR_HEIGHT`]），膠囊靠右下，內容變了往左長，右邊的按鈕不會移動。
//! 膠囊以外是透明的，用 [`OverlayBarEvent::HitRegion`] 讓點擊穿透；滑過時整個視窗都算，按鈕提示（出現在膠囊上方）
//! 才畫得完整。

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::*;
use st_i18n::tr;

use super::components::*;
use super::theme::*;
use super::words;
use crate::state::{AppState, Phase, Session};

/// 膠囊高度：28 的按鈕＋上下 3 的內距＋框線。
pub const OVERLAY_BAR_PILL: f32 = 28.0 + 3.0 * 2.0 + 2.0;
/// 膠囊最寬多少（也是視窗的寬）。失敗的原因太長就截斷。
pub const OVERLAY_BAR_WIDTH: f32 = 560.0;
/// 視窗的高：膠囊，加上方留給按鈕提示的空間。
pub const OVERLAY_BAR_HEIGHT: f32 = OVERLAY_BAR_PILL + 40.0;

const COPIED_FOR: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub enum OverlayBarEvent {
    /// 關閉：收起覆蓋層與工具列。
    Close,
    /// 收起覆蓋層，同一筆改用回應視窗顯示。
    OpenInWindow,
    /// 能點的範圍（視窗內的邏輯像素）與視窗的縮放，變了才送。範圍外點擊穿透。
    HitRegion(Vec<Bounds<Pixels>>, f32),
}

pub struct OverlayBar {
    state: Entity<AppState>,
    /// 收起來時什麼都不畫：視窗隱藏後不會再畫，下次出現才不會閃過上一次的樣子。
    visible: bool,
    copied: Flash,
    hovered: bool,
    /// 膠囊目前的寬（上一格量到的）。
    width: f32,
    region: Option<(Vec<Bounds<Pixels>>, f32)>,
    _subscription: Subscription,
}

impl EventEmitter<OverlayBarEvent> for OverlayBar {}

/// 工具列要呈現的樣子。
#[derive(Clone, Debug, PartialEq)]
struct Status {
    /// 左邊的文字；完成而且全部譯好時沒有。
    label: Option<String>,
    /// 譯好幾塊、共幾塊（翻譯中）。
    progress: Option<(usize, usize)>,
    /// 停下來之後還有幾塊沒譯好。
    missing: usize,
    busy: bool,
    failed: bool,
    /// 失敗的原因是 API 金鑰：要去設定，不是重試。
    key_problem: bool,
    showing_original: bool,
    /// 完成，而且有譯文可以複製、切換。
    translated: bool,
    /// 連續翻譯自動送出的一句。
    live: bool,
}

impl Status {
    fn of(session: &Session) -> Self {
        let overlay = session.overlay.as_ref();
        let (done, total) = overlay.map_or((0, 0), |o| (o.translated(), o.blocks.len()));
        let busy = session.phase.is_busy();
        let label = match &session.phase {
            Phase::Done => None,
            Phase::Failed(reason) => Some(reason.clone()),
            p if busy && total > 0 && !matches!(p, Phase::Capturing | Phase::Recognizing | Phase::Choosing) => {
                Some(tr!(zh_tw: "翻譯中", zh_cn: "翻译中", ja: "翻訳中", en: "Translating").into())
            }
            p => Some(p.label().into()),
        };
        Self {
            label,
            progress: (busy && total > 0).then_some((done, total)),
            missing: if busy { 0 } else { total - done },
            busy,
            failed: matches!(session.phase, Phase::Failed(_)),
            key_problem: matches!(&session.phase, Phase::Failed(reason) if words::mentions_api_key(reason)),
            showing_original: overlay.is_some_and(|o| o.showing_original),
            translated: session.phase == Phase::Done && done > 0,
            live: session.continuous,
        }
    }
}

/// 「3 處未翻譯」。
fn missing_label(n: usize) -> String {
    tr!(
        zh_tw: format!("{n} 處未翻譯"),
        zh_cn: format!("{n} 处未翻译"),
        ja: format!("未翻訳 {n} か所"),
        en: format!("{n} not translated"),
    )
}

impl OverlayBar {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&state, |this, _, cx| {
            if this.visible {
                cx.notify();
            }
        });
        Self {
            state,
            visible: false,
            copied: Flash::default(),
            hovered: false,
            width: 0.0,
            region: None,
            _subscription: subscription,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.hovered = false;
            self.copied = Flash::default();
            cx.notify();
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if !self.state.update(cx, |s, cx| s.copy_current(cx)) {
            return;
        }
        self.copied.trigger();
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(COPIED_FOR).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn report_region(&mut self, window: &Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        let rect = if self.hovered {
            Bounds::new(Point::default(), view)
        } else {
            let pill = size(px(self.width.ceil()), px(OVERLAY_BAR_PILL));
            Bounds::new(point(view.width - pill.width, view.height - pill.height), pill)
        };
        let region = (vec![rect], window.scale_factor());
        if self.region.as_ref() != Some(&region) {
            self.region = Some(region.clone());
            cx.emit(OverlayBarEvent::HitRegion(region.0, region.1));
        }
    }

    fn render_status(&self, status: &Status) -> Option<Div> {
        let label = status.label.clone()?;
        let mark = if status.busy {
            spinner("overlay-busy", 14.0, PRIMARY)
        } else if status.failed {
            icon(Icon::CircleAlert, 14.0, DANGER).into_any_element()
        } else {
            icon(Icon::CircleStop, 14.0, TEXT_DIM).into_any_element()
        };
        // 膠囊整條不換行；這一段要能換行，放不下時才會以「…」結尾。
        let label = one_line(label).whitespace_normal().min_w_0().text_color(if status.failed { DANGER } else { TEXT });
        Some(div().flex().min_w_0().items_center().gap(px(SPACE_2)).child(mark).child(label))
    }

    /// 譯好幾塊：寬度照最後的樣子留，數字變多時膠囊不會一直變寬。
    fn render_progress(&self, (done, total): (usize, usize), window: &Window) -> Div {
        let text = |done: usize| format!("{done} / {total}");
        let width = text_width(window, &text(total), FS_SM, mono_font(WEIGHT_NORMAL)).ceil();
        mono(div()).flex_none().min_w(px(width)).text_color(TEXT_DIM).child(text(done))
    }
}

impl Render for OverlayBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = sans(div()).relative().size_full();
        let status = self.state.read(cx).current.as_ref().map(Status::of).filter(|_| self.visible);
        let Some(status) = status else { return root };
        let copied = self.copied.active(COPIED_FOR);
        if !window.is_window_hovered() {
            // 滑鼠直接離開視窗區域時，GPUI 不會送「離開」給元素。
            self.hovered = false;
        }
        self.report_region(window, cx);

        let state = self.state.clone();
        let act = |f: fn(&mut AppState, &mut Context<AppState>)| {
            let state = state.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, f)
        };
        // 即時蓋字不重試：下一句會自己送出。金鑰的問題照樣能去設定。
        let fixable = !status.live || status.key_problem;
        let retry = ((status.failed || status.missing > 0) && fixable).then(|| {
            if status.key_problem {
                Btn::new("overlay-settings")
                    .small()
                    .icon(Icon::Settings)
                    .label(words::settings())
                    .on_click(act(|s, cx| s.open_settings(cx)))
            } else {
                Btn::new("overlay-retry")
                    .small()
                    .icon(Icon::RefreshCw)
                    .label(words::retry())
                    .on_click(act(|s, cx| s.retry(None, cx)))
            }
        });
        let buttons = if status.busy {
            vec![
                Btn::new("overlay-cancel")
                    .small()
                    .icon(Icon::X)
                    .label(words::cancel())
                    .on_click(act(|s, cx| s.cancel(cx))),
            ]
        } else {
            let toggle = status.translated.then(|| {
                let label = if status.showing_original {
                    tr!(zh_tw: "顯示譯文", zh_cn: "显示译文", ja: "訳文を表示", en: "Show translation")
                } else {
                    tr!(zh_tw: "顯示原文", zh_cn: "显示原文", ja: "原文を表示", en: "Show original")
                };
                Btn::new("overlay-toggle")
                    .small()
                    .icon(if status.showing_original { Icon::Languages } else { Icon::Eye })
                    .label(label)
                    .on_click(act(|s, cx| s.toggle_overlay_original(cx)))
            });
            let copy = status.translated.then(|| {
                Btn::new("overlay-copy")
                    .round()
                    .small()
                    .icon(if copied { Icon::Check } else { Icon::Copy })
                    .tooltip(words::copy())
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx)))
            });
            let open = Btn::new("overlay-open")
                .round()
                .small()
                .icon(Icon::AppWindow)
                .tooltip(words::open_in_window())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OverlayBarEvent::OpenInWindow)));
            let close = Btn::new("overlay-close")
                .round()
                .small()
                .icon(Icon::X)
                .tooltip(words::close())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OverlayBarEvent::Close)));
            retry.into_iter().chain(toggle).chain(copy).chain([open, close]).collect()
        };

        let measured = cx.entity().downgrade();
        let pill = div()
            .id("overlay-bar")
            .absolute()
            .right_0()
            .bottom_0()
            .flex()
            .items_center()
            .gap(px(SPACE_3))
            .max_w_full()
            .h(px(OVERLAY_BAR_PILL))
            .p(px(3.))
            .rounded_full()
            .bg(PANEL)
            .border_1()
            .border_color(BORDER_STRONG)
            .text_size(px(FS_SM))
            .whitespace_nowrap()
            .when(status.label.is_some() || status.missing > 0, |d| d.pl(px(SPACE_3)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                cx.notify();
            }))
            .children(self.render_status(&status))
            .children(status.progress.map(|p| self.render_progress(p, window)))
            .when(status.missing > 0, |d| {
                d.child(div().flex_none().text_color(TEXT_DIM).child(missing_label(status.missing)))
            })
            .child(div().flex().flex_none().items_center().gap(px(2.)).children(buttons))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = f32::from(bounds.size.width);
                        measured
                            .update(cx, |this, cx| {
                                if this.width != width {
                                    this.width = width;
                                    cx.notify();
                                }
                            })
                            .ok();
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                // 絕對定位以邊框內緣為準：往外補一格框線，量到的才是整個膠囊。
                .top(px(-1.))
                .left(px(-1.))
                .right(px(-1.))
                .bottom(px(-1.)),
            );
        root.child(pill)
    }
}

#[cfg(test)]
mod tests {
    use super::missing_label;
    use st_i18n::Lang;

    #[test]
    fn missing_label_counts_in_every_language() {
        let text = |lang| st_i18n::scoped(lang, || missing_label(3));
        assert_eq!(text(Lang::ZhTw), "3 處未翻譯");
        assert_eq!(text(Lang::En), "3 not translated");
    }
}
