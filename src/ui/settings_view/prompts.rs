//! 「提示詞」頁：左邊清單（選中的就是目前使用的）、右邊編輯，下面是目標語言。

use super::*;
use st_config::Preset;

const LIST_W: f32 = 184.0;

/// 「內容」（提示詞的欄位標題與 placeholder）。
pub(super) fn content_label() -> &'static str {
    tr!(zh_tw: "內容", zh_cn: "内容", ja: "内容", en: "Content")
}

fn target_language_label() -> &'static str {
    tr!(zh_tw: "目標語言", zh_cn: "目标语言", ja: "出力言語", en: "Target language")
}

/// 有地方用翻譯服務，而它不支援目前的目標語言（使用者自己打的文字）。
pub(super) fn target_language_problem(settings: &Settings) -> Option<&'static str> {
    (uses_translator(settings) && !translators_support(&settings.target_language)).then(|| {
        tr!(
            zh_tw: "翻譯服務不支援此目標語言",
            zh_cn: "翻译服务不支持此目标语言",
            ja: "翻訳サービスはこの言語に対応していません",
            en: "Translation services don't support this language",
        )
    })
}

impl SettingsView {
    /// 修改編輯中的提示詞。
    pub(super) fn edit_preset(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Preset)) {
        if let Some(id) = self.editing_preset.clone() {
            self.set(cx, |st| {
                if let Some(preset) = st.presets.iter_mut().find(|p| p.id == id) {
                    f(preset);
                }
            });
        }
    }

    fn add_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.state.update(cx, |s, cx| s.add_custom_preset(cx));
        self.new_preset = Some(id.clone());
        self.set(cx, |st| st.active_preset = id);
        self.sync_inputs(window, cx);
        self.name_input.update(cx, |i, cx| i.focus(window, cx));
    }

    /// 刪除：先在清單裡收掉，收完才真的刪。
    fn remove_preset(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing_preset.is_some() {
            return;
        }
        self.removing_preset = Some(id.clone());
        window.focus(&self.focus);
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(anim::dur(anim::COLLAPSE)).await;
            state
                .update(cx, |s, cx| {
                    s.update_settings(cx, |st| {
                        st.remove_preset(&id);
                    })
                })
                .ok();
            this.update(cx, |this, _| this.removing_preset = None).ok();
        })
        .detach();
        cx.notify();
    }

    /// 在游標的位置插入目標語言的代號 `{lang}`。
    fn insert_target_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.prompt_input.update(cx, |i, cx| {
            i.insert("{lang}", window, cx);
            i.focus(window, cx);
            i.value().to_string()
        });
        self.edit_preset(cx, |p| p.prompt = text);
    }

    pub(super) fn render_prompts(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let settings = &self.state.read(cx).settings;
        let presets = settings.presets.clone();
        let problem = target_language_problem(settings);
        // 清單選中的是「目前使用的提示詞」；一般設定用翻譯服務或覆蓋原文、也沒有快捷鍵跟著它時用不上。
        let unused = general_unused(settings, |c| c.preset.is_none());
        let active_id = self.editing_preset.clone().unwrap_or_default();
        let active = presets.iter().find(|p| p.id == active_id).cloned();
        let list: Vec<Div> = presets
            .iter()
            .filter_map(|p| {
                let key = ElementId::Name(format!("preset-{}", p.id).into());
                let removing = self.removing_preset.as_deref() == Some(&p.id);
                Reveal::new(key, !removing).appear(self.new_preset.as_deref() == Some(&p.id)).show(
                    window,
                    cx,
                    |window, cx| self.render_preset_row(p, p.id == active_id, window, cx),
                )
            })
            .collect();
        let editor = active.map(|p| self.render_preset_editor(&p, window, cx));
        let unused = reveal_some("prompt-unused", unused, window, cx, |reason, _, _| {
            let title = tr!(
                zh_tw: "目前使用的提示詞",
                zh_cn: "当前使用的提示词",
                ja: "使用中のプロンプト",
                en: "Active prompt",
            );
            div().pb(px(SPACE_4)).child(row(title, settled_value(reason, not_applicable()))).into_any_element()
        });
        let add = Btn::new("add-preset")
            .icon(Icon::Plus)
            .label(add_label())
            .on_click(cx.listener(|this, _, window, cx| this.add_preset(window, cx)));

        PageView {
            action: Some(add.into_any_element()),
            ..PageView::new(
                div()
                    .flex()
                    .flex_col()
                    .children(unused)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(SPACE_5))
                            .pb(px(SPACE_5))
                            .child(div().flex().flex_col().flex_none().w(px(LIST_W)).children(list))
                            .children(editor),
                    )
                    .child(row(
                        target_language_label(),
                        div().w(px(CONTROL_W)).child(text_field("lang", &self.lang_input, window, cx)),
                    ))
                    .children(reveal_error("lang-error", problem, window, cx)),
            )
        }
    }

    fn render_preset_row(
        &self,
        preset: &Preset,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = preset.id.clone();
        let (touch, on) = window.with_id(ElementId::Name(format!("preset-{id}").into()), |window| {
            (touch("touch", window, cx).radius(RADIUS_ITEM), fade("on", selected, window, cx))
        });
        let item = div()
            .id(ElementId::Name(format!("preset-{id}").into()))
            .flex()
            .items_center()
            .gap(px(SPACE_2))
            .h(px(40.))
            .px(px(14.))
            .rounded(px(RADIUS_ITEM))
            .bg(anim::lerp_rgba(hover_bg(touch.hover), CONTROL_HOVER, on))
            .active(|s| s.bg(CONTROL_HOVER))
            .text_size(px(FS_MD))
            .font_weight(WEIGHT_MEDIUM)
            .text_color(anim::lerp_color(TEXT, TEXT_STRONG, on));
        let item = touch
            .button(item, cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                this.set(cx, |st| st.active_preset = id);
            }))
            .child(one_line(preset_label(preset)).flex_1().min_w_0())
            .when(preset.builtin, |d| {
                d.child(badge(
                    tr!(zh_tw: "內建", zh_cn: "内置", ja: "組み込み", en: "Built-in"),
                    BadgeKind::Quiet,
                ))
            });
        // 項目間距放在裡面，收合時一起收。
        div().pb(px(2.)).child(item).into_any_element()
    }

    fn render_preset_editor(&self, preset: &Preset, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = preset.id.clone();
        let action = if preset.builtin {
            Btn::new("reset-preset")
                .icon(Icon::RotateCcw)
                .label(tr!(zh_tw: "還原預設內容", zh_cn: "恢复默认内容", ja: "既定の内容に戻す", en: "Restore default"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(cx, |st| {
                        st.reset_preset(&id);
                    })
                }))
        } else {
            Btn::new("delete-preset")
                .danger()
                .icon(Icon::Trash)
                .label(delete_label())
                .on_click(cx.listener(move |this, _, window, cx| this.remove_preset(id.clone(), window, cx)))
        };
        let insert = Btn::new("insert-lang")
            .small()
            .icon(Icon::Languages)
            .label(tr!(
                zh_tw: "插入目標語言",
                zh_cn: "插入目标语言",
                ja: "出力言語を挿入",
                en: "Insert target language",
            ))
            .on_click(cx.listener(|this, _, window, cx| this.insert_target_language(window, cx)));
        let field = |label: Div, control: Stateful<Div>| {
            div().flex().flex_col().gap(px(SPACE_2)).child(label).child(control)
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(SPACE_4))
            .child(field(row_label(name_label()), text_field("preset-name", &self.name_input, window, cx)))
            .child(field(
                div().flex().items_center().child(row_label(content_label()).flex_1()).child(insert),
                text_area("preset-prompt", &self.prompt_input, 200.0, window, cx),
            ))
            .child(div().flex().justify_end().child(action))
    }
}
