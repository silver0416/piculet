//! 「覆蓋原文」的覆蓋層：透明視窗，蓋在擷取範圍的正上方，滑鼠完全穿透。每一塊譯好的文字畫一個不透明的色塊
//! （顏色取自原本的畫面）再寫上譯文；還沒譯好的不畫，原文照樣看得到。
//!
//! - 排版在 [`overlay_layout`](super::overlay_layout)。範圍跨好幾個螢幕時每個螢幕一個視窗，各畫自己那一部分（`area`）。
//! - 譯好一塊就直接出現，不做淡入：譯文半透明地疊在原文上，兩邊都看不清楚。
//! - 切到看原文時什麼都不畫，視窗留著，切回來不用等。
//! - 連續翻譯時畫什麼由 [`AppState::shown_overlay`] 決定：字幕換了、消失了就什麼都不畫，視窗留著等下一句。

use std::rc::Rc;

use gpui::*;
use st_platform::ScreenRect;

use super::overlay_layout::{self, Placed};
use super::theme::*;
use crate::state::{AppState, Overlay};

/// 譯文最小縮到多大（邏輯像素）。
const MIN_FONT: f32 = 11.0;
/// 色塊的圓角（實體像素）：小到不會露出原文，在不是純色的背景上比直角自然。
const CORNER: f32 = 3.0;

pub struct OverlayView {
    state: Entity<AppState>,
    /// 這個視窗蓋住的那一部分（實體螢幕像素）與排版用的縮放；None＝收起來了，什麼都不畫。
    area: Option<(ScreenRect, f32)>,
    overlay: Option<Rc<Overlay>>,
    placed: Option<Rc<Vec<Placed>>>,
    _subscription: Subscription,
}

impl OverlayView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&state, |this, _, cx| this.refresh(cx));
        Self { state, area: None, overlay: None, placed: None, _subscription: subscription }
    }

    /// 開始畫目前這一筆。`area` 是這個視窗的範圍；`scale` 各螢幕要給同一個值，跨螢幕的那一塊兩邊才會排得一樣。
    pub fn show(&mut self, area: ScreenRect, scale: f32, cx: &mut Context<Self>) {
        self.area = Some((area, scale));
        self.placed = None;
        self.refresh(cx);
        cx.notify();
    }

    /// 清空。視窗隱藏後不會再畫，先清空下次出現時才不會閃過上一次的譯文。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.area = None;
        self.overlay = None;
        self.placed = None;
        cx.notify();
    }

    /// 內容變了才重畫：等翻譯的期間 `AppState` 會一直通知，整個螢幕大的視窗不要跟著重畫。
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.area.is_none() {
            return;
        }
        let state = self.state.read(cx);
        // 連續翻譯時不一定是目前這一筆的：換了一句就不蓋，補完的新譯文回來前蓋著上一版。
        let now = state.shown_overlay();
        if now == self.overlay.as_deref() {
            return;
        }
        // 只是切換看原文：排好的還能用。
        if now.map(|o| &o.blocks) != self.overlay.as_ref().map(|o| &o.blocks) {
            self.placed = None;
        }
        self.overlay = now.cloned().map(Rc::new);
        cx.notify();
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some((overlay, (area, scale))) = self.overlay.clone().zip(self.area).filter(|(o, _)| !o.showing_original)
        else {
            return div().size_full();
        };
        let placed = self.placed.get_or_insert_with(|| {
            let size = (overlay.rect.width as f32, overlay.rect.height as f32);
            let measure = |text: &str, size: f32, bold: bool| advances(window, text, size, bold);
            Rc::new(overlay_layout::layout(&overlay.blocks, size, MIN_FONT * scale, &measure))
        });
        let placed = placed.clone();
        let offset = ((overlay.rect.x - area.x) as f32, (overlay.rect.y - area.y) as f32);
        div().size_full().child(
            canvas(|_, _, _| (), move |_, _, window, cx| paint(&overlay, &placed, offset, window, cx)).size_full(),
        )
    }
}

fn paint(overlay: &Overlay, placed: &[Placed], (dx, dy): (f32, f32), window: &mut Window, cx: &mut App) {
    let scale = window.scale_factor();
    let at = |x: f32, y: f32| point(px((x + dx) / scale), px((y + dy) / scale));
    for p in placed {
        let block = &overlay.blocks[p.index];
        let cover = Bounds::from_corners(at(p.cover.left, p.cover.top), at(p.cover.right, p.cover.bottom));
        window.paint_quad(fill(cover, solid(block.background)).corner_radii(px(CORNER / scale)));
        for line in &p.lines {
            let shaped = shape(window, &line.text, p.size / scale, block.bold, solid(block.foreground));
            // paint 把字放在行高的正中央：行高就用字本身的高度，基線在上緣往下一個 ascent。
            let height = shaped.ascent + shaped.descent;
            let mut origin = at(line.x, line.baseline);
            origin.y -= shaped.ascent;
            if let Err(e) = shaped.paint(origin, height, window, cx) {
                log::warn!("覆蓋原文：譯文畫不出來：{e}");
            }
        }
    }
}

fn solid([r, g, b]: [u8; 3]) -> Hsla {
    to_hsla(hex(u32::from_be_bytes([0, r, g, b])))
}

fn shape(window: &Window, text: &str, size: f32, bold: bool, color: Hsla) -> ShapedLine {
    let font = sans_font(if bold { WEIGHT_BOLD } else { WEIGHT_NORMAL });
    let run =
        TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &[run], None)
}

/// 每個字元的左緣離開頭多遠，最後再加整段的寬。字寬和字級成正比，所以拿實體像素當邏輯像素量也一樣。
fn advances(window: &Window, text: &str, size: f32, bold: bool) -> Vec<f32> {
    let line = shape(window, text, size, bold, Hsla::default());
    let mut glyphs = line.runs.iter().flat_map(|run| &run.glyphs).map(|g| (g.index, f32::from(g.position.x))).peekable();
    let mut at = 0.0;
    let mut out: Vec<f32> = text
        .char_indices()
        .map(|(index, _)| {
            // 連字的後幾個字元沒有自己的字形：沿用前一個的位置。
            while let Some((_, x)) = glyphs.next_if(|(i, _)| *i <= index) {
                at = x;
            }
            at
        })
        .collect();
    out.push(f32::from(line.width));
    out
}
