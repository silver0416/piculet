//! 「字幕」頁：上面固定一塊即時預覽，下面是位置與大小、文字、文字外框、面板。

use super::*;
use st_config::{
    MAX_SUBTITLE_BORDER_WIDTH, MAX_SUBTITLE_OUTLINE_WIDTH, MIN_SUBTITLE_BACKGROUND_OPACITY, SubtitlePosition,
    SubtitleSettings,
};

/// 顏色的快選色票：預設文字色、白、黑、黃、主色、綠、粉、預設邊框色。
const SWATCHES: [&str; 8] = ["#E9EDF4", "#FFFFFF", "#000000", "#FFD54A", "#4FB8F5", "#7EE2A8", "#FF8FA3", "#2B323D"];
/// 字型選單的清單最高多少。
const FONT_LIST_H: f32 = 272.0;

/// 預覽的範例文字。
fn preview_text() -> &'static str {
    tr!(zh_tw: "字幕預覽 Aa 123", zh_cn: "字幕预览 Aa 123", ja: "字幕プレビュー Aa 123", en: "Subtitle preview Aa 123")
}

fn color_label() -> &'static str {
    tr!(zh_tw: "顏色", zh_cn: "颜色", ja: "色", en: "Color")
}

fn reset_label() -> &'static str {
    tr!(zh_tw: "重設", zh_cn: "重置", ja: "リセット", en: "Reset")
}

/// 字重的名稱。
fn weight_label(weight: u16) -> &'static str {
    match weight {
        0..=150 => tr!(zh_tw: "極細", zh_cn: "极细", ja: "極細", en: "Thin"),
        151..=250 => tr!(zh_tw: "特細", zh_cn: "特细", ja: "特細", en: "Extra light"),
        251..=350 => tr!(zh_tw: "細", zh_cn: "细", ja: "細", en: "Light"),
        351..=450 => tr!(zh_tw: "標準", zh_cn: "标准", ja: "標準", en: "Regular"),
        451..=550 => tr!(zh_tw: "中等", zh_cn: "中等", ja: "中", en: "Medium"),
        551..=650 => tr!(zh_tw: "半粗", zh_cn: "半粗", ja: "中太", en: "Semibold"),
        651..=750 => tr!(zh_tw: "粗", zh_cn: "粗", ja: "太", en: "Bold"),
        751..=850 => tr!(zh_tw: "特粗", zh_cn: "特粗", ja: "極太", en: "Extra bold"),
        _ => tr!(zh_tw: "極粗", zh_cn: "极粗", ja: "超極太", en: "Black"),
    }
}

/// 外框、邊框的寬度；0 是「無」。
fn width_label(v: f32) -> String {
    if v <= 0.0 {
        tr!(zh_tw: "無", zh_cn: "无", ja: "なし", en: "None").into()
    } else if v.fract() == 0.0 {
        format!("{v:.0}px")
    } else {
        format!("{v:.1}px")
    }
}

/// 字型的名稱；空的是「預設（Segoe UI）」。
fn font_label(family: &str) -> SharedString {
    match family.trim() {
        "" => default_label(FONT_SANS).into(),
        name => name.to_string().into(),
    }
}

/// 系統字型清單：排序、去重，拿掉直排用的 `@` 字型與 GPUI 內部的 `.` 名稱。
fn load_fonts(window: &Window) -> Rc<Vec<SharedString>> {
    let mut names = window.text_system().all_font_names();
    names.retain(|n| !n.trim().is_empty() && !n.starts_with('@') && !n.starts_with('.'));
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    Rc::new(names.into_iter().map(SharedString::from).collect())
}

/// 範圍內的有限值（設定檔可能是手改的）。
fn finite(v: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() { v.clamp(min, max) } else { max }
}

impl SettingsView {
    pub(super) fn render_subtitle(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let sub = self.state.read(cx).settings.subtitle.clone();
        let placement = self.render_placement(&sub);
        let text = self.render_text_style(&sub, window, cx);
        let outline_w = finite(sub.outline_width, 0.0, MAX_SUBTITLE_OUTLINE_WIDTH);
        let border_w = finite(sub.border_width, 0.0, MAX_SUBTITLE_BORDER_WIDTH);

        let outline_color = Reveal::new("outline-color-row", outline_w > 0.0).show(window, cx, |window, cx| {
            let field = self.color_field(
                "outline-color",
                &self.outline_color_input,
                &sub.outline_color,
                |st| &mut st.subtitle.outline_color,
                window,
                cx,
            );
            row(color_label(), field).into_any_element()
        });
        let outline = group(
            group_title(tr!(zh_tw: "文字外框", zh_cn: "文字描边", ja: "文字の縁取り", en: "Text outline")),
            false,
        )
        .child(row(
            tr!(zh_tw: "寬度", zh_cn: "宽度", ja: "幅", en: "Width"),
            self.stepper(
                "outline-width",
                width_label(outline_w),
                outline_w > 0.0,
                outline_w < MAX_SUBTITLE_OUTLINE_WIDTH,
                |st, dir| {
                    let v = ((st.subtitle.outline_width * 2.0).round() + dir as f32) / 2.0;
                    st.subtitle.outline_width = v.clamp(0.0, MAX_SUBTITLE_OUTLINE_WIDTH);
                },
            ),
        ))
        .children(outline_color);

        let border_color = Reveal::new("border-color-row", border_w > 0.0).show(window, cx, |window, cx| {
            let field = self.color_field(
                "border-color",
                &self.border_color_input,
                &sub.border_color,
                |st| &mut st.subtitle.border_color,
                window,
                cx,
            );
            row(tr!(zh_tw: "邊框顏色", zh_cn: "边框颜色", ja: "枠線の色", en: "Border color"), field)
                .into_any_element()
        });
        let st = self.state.clone();
        let panel = group(group_title(tr!(zh_tw: "面板", zh_cn: "面板", ja: "パネル", en: "Panel")), false)
            .child(row(
                background_opacity_label(),
                opacity_stepper(
                    "subtitle-opacity",
                    &self.state,
                    sub.background_opacity,
                    MIN_SUBTITLE_BACKGROUND_OPACITY,
                    |st| &mut st.subtitle.background_opacity,
                ),
            ))
            .child(row(
                tr!(zh_tw: "邊框寬度", zh_cn: "边框宽度", ja: "枠線の幅", en: "Border width"),
                self.stepper(
                    "border-width",
                    width_label(border_w),
                    border_w > 0.0,
                    border_w < MAX_SUBTITLE_BORDER_WIDTH,
                    |st, dir| {
                        let v = st.subtitle.border_width.round() + dir as f32;
                        st.subtitle.border_width = v.clamp(0.0, MAX_SUBTITLE_BORDER_WIDTH);
                    },
                ),
            ))
            .children(border_color)
            .child(row(
                tr!(
                    zh_tw: "顯示完成圖示",
                    zh_cn: "显示完成图标",
                    ja: "完了アイコンを表示",
                    en: "Show completion icon",
                ),
                Switch::new("done-icon", sub.show_done_icon).on_toggle(move |on, _, cx| {
                    let on = *on;
                    st.update(cx, |s, cx| s.update_settings(cx, |st| st.subtitle.show_done_icon = on));
                }),
            ));

        PageView {
            fixed: Some(render_preview(&sub, window, cx)),
            ..PageView::new(div().flex().flex_col().child(placement).child(text).child(outline).child(panel))
        }
    }

    /// 步進器：`step` 收到設定與方向（−1／+1）。
    fn stepper(
        &self,
        id: &'static str,
        value: String,
        can_dec: bool,
        can_inc: bool,
        step: fn(&mut Settings, i32),
    ) -> Stepper {
        let state = self.state.clone();
        Stepper::new(id, value, can_dec, can_inc)
            .on_step(move |dir, _, cx| state.update(cx, |s, cx| s.update_settings(cx, |st| step(st, dir))))
    }

    // ───────────────────────── 位置與大小 ─────────────────────────

    fn render_placement(&self, sub: &SubtitleSettings) -> Div {
        let reset = |id: &'static str, f: fn(&mut Settings)| {
            let state = self.state.clone();
            Btn::new(id).round().icon(Icon::RotateCcw).tooltip(reset_label()).on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.update_settings(cx, f));
            })
        };
        let value = |text: SharedString| {
            div().text_size(px(FS_SM)).text_color(TEXT_DIM).whitespace_nowrap().child(text)
        };
        let custom = sub.custom_anchor.is_some();
        let st = self.state.clone();
        // 拖到自訂位置時上／下都不算選中，點哪個都會改回預設位置。
        let position = Seg::new(
            "subtitle-pos",
            [
                tr!(zh_tw: "上方", zh_cn: "上方", ja: "上", en: "Top"),
                tr!(zh_tw: "下方", zh_cn: "下方", ja: "下", en: "Bottom"),
            ],
        )
        .selected_opt((!custom).then_some(usize::from(sub.position == SubtitlePosition::Bottom)))
        .width(168.)
        .on_change(move |ix, _, cx| {
            st.update(cx, |s, cx| {
                s.update_settings(cx, |st| {
                    st.subtitle.position = if ix == 0 { SubtitlePosition::Top } else { SubtitlePosition::Bottom };
                    st.subtitle.custom_anchor = None;
                })
            });
        });
        let max_width = finite(sub.max_width.round(), 480.0, 1920.0);
        let fixed = sub.panel_size.is_some();
        let auto_hide = sub.auto_hide_secs;

        group(
            group_title(tr!(
                zh_tw: "位置與大小",
                zh_cn: "位置与大小",
                ja: "位置とサイズ",
                en: "Position and size",
            )),
            true,
        )
        .child(row(
            tr!(zh_tw: "位置", zh_cn: "位置", ja: "位置", en: "Position"),
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_3))
                .when(custom, |d| {
                    d.child(value(tr!(zh_tw: "自訂", zh_cn: "自定义", ja: "カスタム", en: "Custom").into()))
                })
                .child(position),
        ))
        .child(row(
            tr!(zh_tw: "大小", zh_cn: "大小", ja: "サイズ", en: "Size"),
            div().flex().items_center().gap(px(SPACE_3)).map(|d| match sub.panel_size {
                Some(s) => d
                    .child(mono(value(format!("{:.0} × {:.0}", s.width, s.height).into())))
                    .child(reset("reset-size", |st| st.subtitle.panel_size = None)),
                None => d.child(value(tr!(zh_tw: "自動", zh_cn: "自动", ja: "自動", en: "Auto").into())),
            }),
        ))
        .child(row(
            tr!(zh_tw: "最大寬度", zh_cn: "最大宽度", ja: "最大幅", en: "Max width"),
            // 固定大小時最大寬度沒有作用。
            self.stepper(
                "max-width",
                format!("{max_width:.0}px"),
                !fixed && max_width > 480.0,
                !fixed && max_width < 1920.0,
                |st, dir| {
                    let v = st.subtitle.max_width.round() + dir as f32 * 80.0;
                    st.subtitle.max_width = v.clamp(480.0, 1920.0);
                },
            ),
        ))
        .child(row(
            tr!(zh_tw: "自動隱藏", zh_cn: "自动隐藏", ja: "自動で隠す", en: "Auto-hide"),
            self.stepper(
                "auto-hide",
                if auto_hide == 0 {
                    off_label().into()
                } else {
                    tr!(
                        zh_tw: format!("{auto_hide} 秒"),
                        zh_cn: format!("{auto_hide} 秒"),
                        ja: format!("{auto_hide} 秒"),
                        en: format!("{auto_hide} s"),
                    )
                },
                auto_hide > 0,
                auto_hide < 60,
                |st, dir| {
                    let v = st.subtitle.auto_hide_secs as i64 + dir as i64;
                    st.subtitle.auto_hide_secs = v.clamp(0, 60) as u32;
                },
            ),
        ))
    }

    // ───────────────────────── 文字 ─────────────────────────

    fn render_text_style(&self, sub: &SubtitleSettings, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let font_size = finite(sub.font_size.round(), 14.0, 36.0);
        let weight = sub.font_weight.clamp(100, 900);
        let font = self.dropdown(
            MenuId::Font,
            Select::new("subtitle-font", font_label(&sub.font_family)),
            |this, window, cx| this.open_font_menu(window, cx),
            |window, cx| self.render_font_menu(sub.font_family.trim(), window, cx),
            window,
            cx,
        );
        let color = self.color_field(
            "text-color",
            &self.text_color_input,
            &sub.text_color,
            |st| &mut st.subtitle.text_color,
            window,
            cx,
        );
        group(group_title(tr!(zh_tw: "文字", zh_cn: "文字", ja: "文字", en: "Text")), false)
            .child(row(tr!(zh_tw: "字型", zh_cn: "字体", ja: "フォント", en: "Font"), font))
            .child(row(
                tr!(zh_tw: "字型大小", zh_cn: "字号", ja: "文字サイズ", en: "Font size"),
                self.stepper(
                    "font-size",
                    format!("{font_size:.0}px"),
                    font_size > 14.0,
                    font_size < 36.0,
                    |st, dir| {
                        let v = st.subtitle.font_size.round() + dir as f32 * 2.0;
                        st.subtitle.font_size = v.clamp(14.0, 36.0);
                    },
                ),
            ))
            .child(row(
                tr!(zh_tw: "字重", zh_cn: "字重", ja: "太さ", en: "Weight"),
                self.stepper(
                    "font-weight",
                    format!("{weight} {}", weight_label(weight)),
                    weight > 100,
                    weight < 900,
                    |st, dir| {
                        let w = st.subtitle.font_weight as i32 / 100 + dir;
                        st.subtitle.font_weight = (w.clamp(1, 9) * 100) as u16;
                    },
                ),
            ))
            .child(row(color_label(), color))
    }

    /// 搜尋得到的字型；沒有搜尋時最前面多一個空字串（預設字型）。
    fn font_matches(&self, cx: &App) -> Vec<SharedString> {
        let query = self.font_search.read(cx).value().trim().to_lowercase();
        let fonts = self.fonts.as_deref().into_iter().flatten();
        let default = query.is_empty().then(SharedString::default);
        default.into_iter().chain(fonts.filter(|f| f.to_lowercase().contains(&query)).cloned()).collect()
    }

    fn open_font_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.is_none() {
            self.fonts = Some(load_fonts(window));
        }
        self.font_search.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        let current = self.state.read(cx).settings.subtitle.font_family.trim().to_string();
        let index = self.font_matches(cx).iter().position(|f| f.as_ref() == current).unwrap_or(0);
        self.font_scroll = UniformListScrollHandle::new();
        self.font_scroll.scroll_to_item(index, ScrollStrategy::Center);
        self.open_menu(MenuId::Font, cx);
    }

    /// 字型選單：上面搜尋，下面每一列右邊用那個字型畫字樣。字型可能有幾百個，只畫看得到的。
    fn render_font_menu(&self, current: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let matches = Rc::new(self.font_matches(cx));
        let count = matches.len();
        let current = current.to_string();
        let row_h = menu::ITEM_H + menu::ITEM_GAP;
        let list = uniform_list(
            "font-list",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|ix| {
                        let family = matches[ix].clone();
                        let item = MenuItem {
                            label: font_label(&family),
                            selected: family.as_ref() == current,
                            mark: Some(
                                with_family(div(), &family)
                                    .flex_none()
                                    .text_color(TEXT_DIM)
                                    .child(tr!(zh_tw: "字 Aa", zh_cn: "字 Aa", ja: "あ Aa", en: "Aa"))
                                    .into_any_element(),
                            ),
                            on_pick: Some(Box::new(cx.listener(move |this, _, window, cx| {
                                this.close_menu(window, cx);
                                let family = family.to_string();
                                this.set(cx, |st| st.subtitle.font_family = family);
                            }))),
                        };
                        div()
                            .pb(px(menu::ITEM_GAP))
                            .child(menu::menu_row(("font", ix), item, window, cx))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.font_scroll.clone())
        .h(px((count as f32 * row_h).min(FONT_LIST_H)));
        div()
            .flex()
            .flex_col()
            .gap(px(menu::PAD))
            .p(px(menu::PAD))
            .child(
                text_field("font-search", &self.font_search, window, cx).child(icon(Icon::Search, 14.0, TEXT_DIM)),
            )
            .child(list)
            .when(count == 0, |d| {
                d.child(div().px(px(SPACE_3)).pb(px(SPACE_2)).text_size(px(FS_SM)).text_color(TEXT_DIM).child(tr!(
                    zh_tw: "無符合的字型",
                    zh_cn: "无符合的字体",
                    ja: "一致するフォントはありません",
                    en: "No matching fonts",
                )))
            })
            .into_any_element()
    }

    /// 顏色：快選色票＋hex 輸入。點色票立刻存；輸入框打到合法的顏色才存（見 [`Self::edit_color`]）。
    fn color_field(
        &self,
        id: &'static str,
        input: &Entity<InputState>,
        value: &str,
        field: ColorField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = parse_hex_color(value);
        let mut swatches = Vec::with_capacity(SWATCHES.len());
        for (i, hex) in SWATCHES.into_iter().enumerate() {
            let selected = current.is_some() && parse_hex_color(hex) == current;
            let touch = touch(ElementId::Name(format!("{id}-{i}-touch").into()), window, cx);
            let on = fade(ElementId::Name(format!("{id}-{i}-on").into()), selected, window, cx);
            let ring = anim::lerp_color(anim::lerp_color(BORDER_STRONG, TEXT_DIM, touch.hover), PRIMARY, on);
            // 外圈和色塊之間留一圈底色，選中時在任何顏色上都看得出來。
            let swatch = div().id((id, i)).size(px(22.)).flex_none().p(px(3.)).rounded_full().border_1().border_color(ring);
            swatches.push(
                touch
                    .button(swatch, cx.listener(move |this, _, _, cx| this.set(cx, |st| *field(st) = hex.to_string())))
                    .child(div().size_full().rounded_full().bg(hex_color(hex, TEXT))),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(SPACE_3))
            .child(div().flex().items_center().gap(px(4.)).children(swatches))
            .child(div().w(px(112.)).child(mono(text_field(id, input, window, cx))))
    }
}

/// 即時預覽：範例文字套用目前的字型、字級、字重、顏色、外框、面板底色、不透明度與邊框，數值改變時平順跟上。
/// 面板後面畫幾條色帶當「後面的畫面」，調低不透明度時看得出透過去。
fn render_preview(sub: &SubtitleSettings, window: &mut Window, cx: &mut App) -> AnyElement {
    let mut glided = |key: &'static str, v: f32| glide(key, v, anim::ENTER, window, cx);
    let fs = glided("pv-size", finite(sub.font_size, 14.0, 36.0));
    let opacity = glided("pv-opacity", finite(sub.background_opacity, MIN_SUBTITLE_BACKGROUND_OPACITY, 1.0));
    let border_w = glided("pv-border", finite(sub.border_width, 0.0, MAX_SUBTITLE_BORDER_WIDTH));
    let outline_w = glided("pv-outline", finite(sub.outline_width, 0.0, MAX_SUBTITLE_OUTLINE_WIDTH));
    let done = glided("pv-done", if sub.show_done_icon { 1.0 } else { 0.0 });
    let text_color = glide_color("pv-text", hex_color(&sub.text_color, TEXT), window, cx);
    let border_color = glide_color("pv-border-color", hex_color(&sub.border_color, BORDER), window, cx);
    let outline_color = glide_color("pv-outline-color", hex_color(&sub.outline_color, hex(0x000000)), window, cx);
    let lh = fs * 1.5;
    let mark = (fs * 0.9).clamp(14.0, 28.0);
    let weight = FontWeight(f32::from(sub.font_weight.clamp(100, 900)));
    let stripe = |top: f32, color: Rgba| {
        div().absolute().left_0().right_0().top(relative(top)).h(px(8.)).bg(color)
    };
    let panel = div()
        .relative()
        .flex()
        .items_start()
        .gap(px(12.))
        .max_w_full()
        .px(px(24.))
        .py(px(14.))
        .rounded(px(RADIUS_DIALOG))
        .bg(panel_bg(opacity))
        .when(border_w > 0.0, |d| d.border(px(border_w)).border_color(border_color))
        .text_size(px(fs))
        .line_height(px(lh))
        .child(
            // 範例是「完成」狀態：關掉完成圖示時和字幕一樣留空位。
            div().flex_none().flex().items_center().w(px(mark)).h(px(lh)).child(
                div().opacity(done).child(icon(Icon::CircleCheck, mark, PRIMARY)),
            ),
        )
        .child(with_family(div(), &sub.font_family).min_w_0().font_weight(weight).child(outlined(
            preview_text().into(),
            div().text_color(text_color).child(preview_text()),
            outline_w,
            outline_color,
        )));
    div()
        .relative()
        .flex()
        .justify_center()
        .p(px(SPACE_4))
        .rounded(px(RADIUS_ITEM))
        .bg(BG)
        .border_1()
        .border_color(BORDER)
        .overflow_hidden()
        .child(stripe(0.2, PRIMARY))
        .child(stripe(0.5, TEXT_DIM))
        .child(stripe(0.8, BORDER_STRONG))
        .child(panel)
        .into_any_element()
}
