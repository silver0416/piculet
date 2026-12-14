//! 下拉選單：同時只開一個。按鈕是 [`Select`]，選單從按鈕下緣出來；關閉時淡出，收完才不畫。

use super::*;

/// 選單每一項的高、項目間距、內距，與選單最高多少（超過就捲動）。
pub(super) const ITEM_H: f32 = 32.0;
pub(super) const ITEM_GAP: f32 = 2.0;
pub(super) const PAD: f32 = 6.0;
pub(super) const MAX_H: f32 = 340.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuId {
    Language,
    OcrLanguage,
    Font,
    Shortcut(shortcuts::Field),
}

pub(super) struct Menu {
    id: MenuId,
    at: Instant,
    /// 開始關閉的時間：淡出完才真的拿掉。
    closing: Option<Instant>,
}

pub(super) type PickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 選單的一項。
pub(super) struct MenuItem {
    pub label: SharedString,
    pub selected: bool,
    /// 右邊的記號（例如「未安裝」）；選中的打勾另外畫。
    pub mark: Option<AnyElement>,
    /// None：不能選。
    pub on_pick: Option<PickHandler>,
}

impl SettingsView {
    pub(super) fn menu_open(&self, id: MenuId) -> bool {
        self.menu.as_ref().is_some_and(|m| m.id == id && m.closing.is_none())
    }

    pub(super) fn any_menu_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.closing.is_none())
    }

    pub(super) fn open_menu(&mut self, id: MenuId, cx: &mut Context<Self>) {
        self.menu = Some(Menu { id, at: Instant::now(), closing: None });
        cx.notify();
    }

    /// 開始淡出。字型選單裡有搜尋框，焦點還給視窗。
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.as_mut().filter(|m| m.closing.is_none()) {
            menu.closing = Some(Instant::now());
            if menu.id == MenuId::Font {
                window.focus(&self.focus);
            }
            cx.notify();
        }
    }

    /// 每次 render 先處理：淡出完的選單拿掉。
    pub(super) fn tick_menu(&mut self) {
        let closing = self.menu.as_ref().and_then(|m| m.closing);
        if closing.is_some_and(|at| anim::progress(at, Duration::ZERO, anim::POP_FADE) >= 1.0) {
            self.menu = None;
        }
    }

    /// 選單的按鈕與（開著時）選單。`open`：按鈕打開選單時做的事（[`Self::open_menu`] 加上捲到目前的項目）。
    pub(super) fn dropdown(
        &self,
        id: MenuId,
        button: Select,
        open: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        body: impl FnOnce(&mut Window, &mut Context<Self>) -> AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = cx.entity();
        let button = button
            .open(self.menu_open(id))
            // 按在按鈕上時，選單外的 mouse down 會先把選單關掉：記住這一下是「關」，放開時不要又打開。
            .on_press(move |cx| {
                view.update(cx, |this, _| this.menu_pressed = this.menu.as_ref().is_some_and(|m| m.id == id))
            })
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let closed_by_press = std::mem::take(&mut this.menu_pressed) && !ev.is_keyboard();
                if this.menu_open(id) {
                    this.close_menu(window, cx);
                } else if !closed_by_press {
                    open(this, window, cx);
                }
            }));
        let pop = self.menu.as_ref().filter(|m| m.id == id).map(|menu| {
            // 淡入 140ms＋由上方 4px 移到定位 180ms（和回應視窗的選單一樣）；關閉只淡出。
            let moved = anim::progress(menu.at, Duration::ZERO, anim::POP_MOVE);
            let mut fade = anim::ease_out(anim::progress(menu.at, Duration::ZERO, anim::POP_FADE));
            if let Some(at) = menu.closing {
                fade *= 1.0 - anim::ease_out(anim::progress(at, Duration::ZERO, anim::POP_FADE));
            }
            if moved < 1.0 || menu.closing.is_some() {
                window.request_animation_frame();
            }
            let panel = div()
                .id("menu-pop")
                .occlude()
                .mt(px(6. - 4. * (1.0 - anim::ease_out(moved))))
                .w(px(CONTROL_W))
                .rounded(px(RADIUS_POP))
                .border_1()
                .border_color(BORDER)
                .bg(PANEL)
                .shadow(shadow_pop())
                .opacity(fade)
                .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_menu(window, cx)))
                .child(body(window, cx));
            div().absolute().bottom_0().right_0().child(deferred(
                anchored().anchor(Corner::TopRight).snap_to_window_with_margin(px(8.)).child(panel),
            ))
        });
        div().relative().flex_none().child(button).children(pop)
    }

    /// 一般選單的內容：一項一列。
    pub(super) fn menu_list(&self, items: Vec<MenuItem>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> =
            items.into_iter().enumerate().map(|(i, item)| menu_row(("menu-item", i), item, window, cx)).collect();
        div()
            .id("menu-list")
            .track_scroll(&self.menu_scroll)
            .overflow_y_scroll()
            .max_h(px(MAX_H))
            .flex()
            .flex_col()
            .gap(px(ITEM_GAP))
            .p(px(PAD))
            .children(rows)
            .into_any_element()
    }

    /// 打開選單前把第 `index` 項捲到中間（超出範圍 GPUI 會夾住；scroll_to_item 在清單第一次畫出來之前沒有作用）。
    pub(super) fn scroll_menu_to(&self, index: usize) {
        let top = index as f32 * (ITEM_H + ITEM_GAP) - (MAX_H - ITEM_H) / 2.0;
        self.menu_scroll.set_offset(point(px(0.), px(-top.max(0.0))));
    }
}

/// 選單的一列：滑過出底色，選中的打勾，不能選的變暗。
pub(super) fn menu_row(id: impl Into<ElementId>, item: MenuItem, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = id.into();
    let touch = window.with_id(id.clone(), |window| touch("touch", window, cx));
    let el = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(SPACE_2))
        .h(px(ITEM_H))
        .px(px(SPACE_3))
        .rounded_full()
        .text_size(px(FS_SM))
        .text_color(if item.selected { TEXT_STRONG } else { TEXT })
        .when(item.selected, |d| d.font_weight(WEIGHT_SEMIBOLD));
    let el = match item.on_pick {
        Some(pick) => {
            let bg = hover_bg(touch.hover);
            touch.button(el.bg(bg).active(|s| s.bg(CONTROL_HOVER)), pick)
        }
        None => el.opacity(0.5).cursor_not_allowed(),
    };
    el.child(one_line(item.label).flex_1().min_w_0())
        .children(item.mark)
        .when(item.selected, |d| d.child(icon(Icon::Check, 14.0, PRIMARY)))
        .into_any_element()
}
