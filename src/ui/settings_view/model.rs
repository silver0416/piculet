//! 「模型」頁：API 金鑰、預設模型（或翻譯服務）、常用模型、推理強度。挑模型的畫面是 [`ModelPicker`]。

use super::*;
use crate::state::KeyCheck;
use crate::ui::model_info;
use st_config::{ReasoningEffort, Translator};
use st_openrouter::{KeyStatus, ModelInfo};

/// 建立 API 金鑰的網頁。
const KEYS_URL: &str = "https://openrouter.ai/keys";
/// 內容比這個窄時常用模型排成一欄。
const FAVORITES_TWO_COLUMNS_W: f32 = 460.0;

/// 金鑰下面那一行。
#[derive(Clone, PartialEq)]
enum KeyLine {
    Valid(KeyStatus),
    Error(String),
}

/// 推理強度裡這個模型不能選的項目（[`ReasoningEffort::ALL`] 的索引）；不知道模型的能力時都能選。
pub(in crate::ui) fn unsupported_efforts(model: Option<&ModelInfo>) -> Vec<usize> {
    let Some(model) = model else { return Vec::new() };
    let supports = |effort: ReasoningEffort| {
        let name = match effort {
            ReasoningEffort::Default => return true,
            ReasoningEffort::Off => return model.reasoning.as_ref().is_some_and(|r| !r.mandatory),
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        model
            .reasoning
            .as_ref()
            .is_some_and(|r| r.supported_efforts.as_ref().is_none_or(|list| list.iter().any(|e| e == name)))
    };
    (0..ReasoningEffort::ALL.len()).filter(|ix| !supports(ReasoningEffort::ALL[*ix])).collect()
}

impl SettingsView {
    pub(super) fn render_model(&self, window: &mut Window, cx: &mut Context<Self>) -> PageView {
        let key = self.render_key(window, cx);
        let default_model = self.render_default_model(window, cx);
        let favorites = self.render_favorites(window, cx);

        let state = self.state.read(cx);
        let effort = state.settings.reasoning_effort;
        let unsupported = unsupported_efforts(model_info::find(state, &state.settings.model));
        // 沒有任何地方用模型：推理強度用不上。
        let unused = Translator::from_model(&state.settings.model).filter(|_| !needs_api_key(&state.settings));
        let st = self.state.clone();
        let effort = Seg::new("reasoning-effort", ReasoningEffort::ALL.map(|e| e.label()))
            .selected(ReasoningEffort::ALL.iter().position(|e| *e == effort).unwrap_or(0))
            .disabled(unsupported)
            .width(320.)
            .on_change(move |ix, _, cx| {
                let effort = ReasoningEffort::ALL[ix];
                st.update(cx, |s, cx| s.update_settings(cx, |st| st.reasoning_effort = effort));
            });
        let effort = match unused {
            Some(translator) => settled_value(translator.name(), not_applicable()).into_any_element(),
            None => effort.into_any_element(),
        };
        PageView::new(div().flex().flex_col().child(key).child(default_model).child(favorites).child(
            div().pt(px(SPACE_5)).child(row(
                tr!(zh_tw: "推理強度", zh_cn: "推理强度", ja: "推論レベル", en: "Reasoning effort"),
                effort,
            )),
        ))
    }

    // ───────────────────────── 金鑰 ─────────────────────────

    fn render_key(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let empty = state.settings.api_key.trim().is_empty();
        let missing = missing_key(&state.settings);
        let check = state.key_check.clone();
        let checking = check == KeyCheck::Checking;
        let line = match check {
            _ if missing => Some(KeyLine::Error(missing_key_label().into())),
            _ if empty => None,
            KeyCheck::Idle | KeyCheck::Checking => None,
            KeyCheck::Valid(status) => Some(KeyLine::Valid(status)),
            KeyCheck::Invalid(message) => Some(KeyLine::Error(message)),
        };
        // 驗證成功的那一刻勾勾彈一下。
        let valid = matches!(line, Some(KeyLine::Valid(_)));
        let pop = since_change("key-valid", valid, anim::PILL_BOUNCE, window, cx);
        let status = reveal_some("key-status", line, window, cx, |line, _, _| {
            let content = match line {
                KeyLine::Error(message) => field_error(message),
                KeyLine::Valid(status) => render_key_status(status, if valid { anim::ease_spring(pop) } else { 1.0 }),
            };
            div().pt(px(10.)).child(content).into_any_element()
        });

        let visible = self.key_visible;
        let title = group_title(tr!(
            zh_tw: "OpenRouter API 金鑰",
            zh_cn: "OpenRouter API 密钥",
            ja: "OpenRouter API キー",
            en: "OpenRouter API key",
        ))
        .when(empty, |d| {
            d.child(
                Btn::new("get-key")
                    .small()
                    .icon(Icon::ExternalLink)
                    .label(tr!(zh_tw: "取得金鑰", zh_cn: "获取密钥", ja: "API キーを取得", en: "Get API key"))
                    .on_click(|_, _, cx| cx.open_url(KEYS_URL)),
            )
        });
        group(title, true)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_2))
                    .child(div().flex_1().min_w_0().child(mono(text_field("api-key", &self.key_input, window, cx))))
                    .child(
                        Btn::new("toggle-key")
                            .round()
                            .icon(if visible { Icon::EyeOff } else { Icon::Eye })
                            .tooltip(if visible {
                                tr!(zh_tw: "隱藏金鑰", zh_cn: "隐藏密钥", ja: "API キーを隠す", en: "Hide key")
                            } else {
                                tr!(zh_tw: "顯示金鑰", zh_cn: "显示密钥", ja: "API キーを表示", en: "Show key")
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.key_visible = !this.key_visible;
                                let masked = !this.key_visible;
                                this.key_input.update(cx, |i, cx| i.set_masked(masked, window, cx));
                                cx.notify();
                            })),
                    )
                    .child(
                        Btn::new("check-key")
                            .label(tr!(zh_tw: "驗證", zh_cn: "验证", ja: "検証", en: "Verify"))
                            .busy(checking)
                            .disabled(empty || checking)
                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.check_key(cx)))),
                    ),
            )
            .children(status)
    }

    // ───────────────────────── 預設模型 ─────────────────────────

    /// 預設模型的卡片：圖示、名稱、id，（清單裡有資料時）上下文、價格、影像輸入；翻譯服務是價格、傳送內容、金鑰。
    /// 整張都能點。
    fn render_default_model(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let id = state.settings.model.trim().to_string();
        let title = model_title(state, &id);
        let translator = Translator::from_model(&id).is_some();
        let show_id = !id.is_empty() && title != id;
        let facts = if translator {
            Some(translator_facts())
        } else {
            model_info::find(state, &id).map(model_facts)
        };
        let problem = if id.is_empty() {
            Some(tr!(
                zh_tw: "未設定模型",
                zh_cn: "未设置模型",
                ja: "モデルが設定されていません",
                en: "No model selected",
            ))
        } else {
            (general_sends_image(&state.settings) && lacks_vision(state, &id)).then(lacks_vision_message)
        };

        let touch = touch("model-card-touch", window, cx).radius(RADIUS_ITEM);
        let facts = reveal_some("model-facts", facts, window, cx, |facts, _, _| {
            div()
                .flex()
                .gap(px(SPACE_4))
                .pt(px(SPACE_3))
                .children(facts.into_iter().map(|(label, value)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(FS_XS)).text_color(TEXT_DIM).child(label))
                        .child(one_line(value).text_size(px(FS_SM)).text_color(TEXT))
                }))
                .into_any_element()
        });
        let heading = div()
            .flex()
            .items_center()
            .gap(px(SPACE_3))
            .child(provider_mark(&id, 40.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(one_line(title).text_size(px(FS_LG)).font_weight(WEIGHT_SEMIBOLD).text_color(TEXT_STRONG))
                    .when(show_id, |d| {
                        let line = if translator {
                            one_line(model_info::translation_service())
                        } else {
                            mono(one_line(id))
                        };
                        d.child(line.text_size(px(FS_XS)).text_color(TEXT_DIM))
                    }),
            )
            .child(
                Btn::new("change-model")
                    .label(tr!(zh_tw: "變更", zh_cn: "更改", ja: "変更", en: "Change"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        // 卡片本身也會開。
                        cx.stop_propagation();
                        this.open_picker(PickTarget::Default, window, cx);
                    })),
            );
        let card = div()
            .id("model-card")
            .p(px(SPACE_4))
            .rounded(px(RADIUS_ITEM))
            .border_1()
            .border_color(anim::lerp_color(BORDER, BORDER_STRONG, touch.hover))
            .active(|s| s.bg(CONTROL));
        let card = touch
            .button(card, cx.listener(|this, _, window, cx| this.open_picker(PickTarget::Default, window, cx)))
            .child(heading)
            .children(facts);
        let error = reveal_some("model-error", problem, window, cx, |text, _, _| {
            div().pt(px(10.)).child(field_error(text)).into_any_element()
        });
        group(group_title(default_model_label()), false).child(card).children(error)
    }

    // ───────────────────────── 常用模型 ─────────────────────────

    fn render_favorites(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let needs_vision = general_sends_image(&state.settings);
        let default = state.settings.model.clone();
        let items: Vec<(String, String, bool)> = state
            .settings
            .favorite_models
            .iter()
            .map(|id| (id.clone(), model_title(state, id), !(needs_vision && lacks_vision(state, id))))
            .collect();
        let width = f32::from(window.viewport_size().width).min(NAV_W + CONTENT_W) - NAV_W - 2.0 * SPACE_5;
        let columns = if width < FAVORITES_TWO_COLUMNS_W { 1.0 } else { 2.0 };

        let grid = Reveal::new("favorites", true).smooth().show(window, cx, |window, cx| {
            if items.is_empty() {
                return div()
                    .py(px(SPACE_2))
                    .text_size(px(FS_SM))
                    .text_color(TEXT_DIM)
                    .child(tr!(
                        zh_tw: "尚無常用模型",
                        zh_cn: "尚无常用模型",
                        ja: "お気に入りのモデルはありません",
                        en: "No favorite models",
                    ))
                    .into_any_element();
            }
            let cells: Vec<Div> = items
                .into_iter()
                .map(|(id, title, enabled)| {
                    let selected = id == default;
                    div()
                        .w(relative(1.0 / columns))
                        .p(px(SPACE_1))
                        .child(self.render_favorite(id, title, selected, enabled, window, cx))
                })
                .collect();
            div().flex().flex_wrap().mx(px(-SPACE_1)).children(cells).into_any_element()
        });
        let edit = Btn::new("edit-favorites")
            .small()
            .label(tr!(zh_tw: "編輯", zh_cn: "编辑", ja: "編集", en: "Edit"))
            .on_click(cx.listener(|this, _, window, cx| this.open_picker(PickTarget::Default, window, cx)));
        let title = tr!(zh_tw: "常用模型", zh_cn: "常用模型", ja: "お気に入りのモデル", en: "Favorite models");
        group(group_title(title).child(edit), false).children(grid)
    }

    /// 一個常用模型：點了設為預設；滑過時右邊出現移除。
    fn render_favorite(
        &self,
        id: String,
        title: String,
        selected: bool,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = ElementId::Name(format!("favorite-{id}").into());
        let leaving = self.removing_favorite.as_deref() == Some(&id);
        let (touch, star, on, shown, dim) = window.with_id(key.clone(), |window| {
            (
                touch("touch", window, cx).radius(RADIUS_ITEM),
                touch("star", window, cx).hover_only(),
                fade("on", selected, window, cx),
                glide("shown", if leaving { 0.0 } else { 1.0 }, anim::POP_FADE, window, cx),
                fade("dim", !enabled, window, cx),
            )
        });
        let hover = touch.hover;
        let cell = div()
            .id(key)
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(48.))
            .pl(px(10.))
            .pr(px(SPACE_2))
            .rounded(px(RADIUS_ITEM))
            .border_1()
            .border_color(anim::lerp_color(anim::lerp_color(BORDER, BORDER_STRONG, hover), PRIMARY, on))
            .bg(hover_bg(hover));
        let cell = if enabled {
            let id = id.clone();
            touch.button(
                cell.active(|s| s.bg(CONTROL_HOVER)),
                cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.set(cx, |st| st.model = id);
                }),
            )
        } else {
            touch.hover_only().wrap(cell.cursor_not_allowed())
        };
        let mark = provider_mark(&id, 28.0);
        let content = anim::lerp(1.0, 0.45, dim);
        let remove = div()
            .id("remove")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_full()
            .cursor_pointer()
            .opacity(hover)
            .bg(Rgba { a: star.hover, ..BORDER_STRONG })
            .tooltip(tooltip(tr!(zh_tw: "移除", zh_cn: "移除", ja: "削除", en: "Remove")))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove_favorite(id.clone(), cx);
            }));
        cell.opacity(shown)
            .child(div().opacity(content).child(mark))
            .child(
                one_line(title)
                    .flex_1()
                    .min_w_0()
                    .opacity(content)
                    .text_size(px(FS_MD))
                    .font_weight(WEIGHT_MEDIUM)
                    .text_color(anim::lerp_color(TEXT, TEXT_STRONG, on)),
            )
            .child(star.wrap(remove).child(icon(Icon::StarFilled, 14.0, ACCENT)))
            .into_any_element()
    }

    /// 從常用移除：淡出完才真的移除。
    fn remove_favorite(&mut self, id: String, cx: &mut Context<Self>) {
        if self.removing_favorite.is_some() {
            return;
        }
        self.removing_favorite = Some(id.clone());
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(anim::dur(anim::POP_FADE)).await;
            state
                .update(cx, |s, cx| {
                    if s.settings.is_favorite_model(&id) {
                        s.toggle_favorite_model(&id, cx);
                    }
                })
                .ok();
            this.update(cx, |this, cx| {
                this.removing_favorite = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

/// 翻譯服務的卡片下面的資料。
fn translator_facts() -> Vec<(SharedString, SharedString)> {
    vec![
        (tr!(zh_tw: "價格", zh_cn: "价格", ja: "価格", en: "Price").into(), model_info::free().into()),
        (send_title().into(), send_mode_label(SendMode::Text).into()),
        (
            tr!(zh_tw: "API 金鑰", zh_cn: "API 密钥", ja: "API キー", en: "API key").into(),
            tr!(zh_tw: "不需要", zh_cn: "不需要", ja: "不要", en: "Not required").into(),
        ),
    ]
}

/// 模型卡片下面的資料：標題與值。
fn model_facts(model: &ModelInfo) -> Vec<(SharedString, SharedString)> {
    let mut facts: Vec<(SharedString, SharedString)> = Vec::new();
    if let Some(tokens) = model.context_length {
        facts.push((
            tr!(zh_tw: "上下文", zh_cn: "上下文", ja: "コンテキスト", en: "Context").into(),
            model_info::context_label(tokens).into(),
        ));
    }
    if model.prompt_price_per_m.is_some() || model.completion_price_per_m.is_some() {
        facts.push((
            tr!(
                zh_tw: "價格（每百萬 Token）",
                zh_cn: "价格（每百万 Token）",
                ja: "価格（100 万トークン）",
                en: "Price (per 1M tokens)",
            )
            .into(),
            model_info::price_pair(model).into(),
        ));
    }
    facts.push((
        tr!(zh_tw: "影像輸入", zh_cn: "图像输入", ja: "画像入力", en: "Image input").into(),
        if model.vision {
            tr!(zh_tw: "支援", zh_cn: "支持", ja: "対応", en: "Supported")
        } else {
            tr!(zh_tw: "不支援", zh_cn: "不支持", ja: "非対応", en: "Not supported")
        }
        .into(),
    ));
    facts
}

/// 金鑰有效時的一行：名稱、剩餘額度、免費方案。`pop`：勾勾的大小比例（彈一下）。
fn render_key_status(status: KeyStatus, pop: f32) -> Div {
    let credit = match status.limit_remaining {
        Some(v) => tr!(
            zh_tw: format!("剩餘額度 ${v:.2}"),
            zh_cn: format!("剩余额度 ${v:.2}"),
            ja: format!("残りクレジット ${v:.2}"),
            en: format!("${v:.2} remaining"),
        ),
        None => tr!(zh_tw: "額度無上限", zh_cn: "额度无上限", ja: "クレジット上限なし", en: "No credit limit").into(),
    };
    let dim = |text: String| div().text_size(px(FS_SM)).text_color(TEXT_DIM).child(text);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(SPACE_2))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .child(icon(Icon::CircleCheck, (15.0 * pop).max(0.0), PRIMARY)),
        )
        .child(div().text_size(px(FS_SM)).text_color(TEXT).child(tr!(
            zh_tw: "金鑰有效",
            zh_cn: "密钥有效",
            ja: "API キーは有効です",
            en: "Key is valid",
        )))
        .children(status.label.map(dim))
        .child(dim(credit))
        .when(status.is_free_tier, |d| {
            d.child(badge(
                tr!(zh_tw: "免費方案", zh_cn: "免费方案", ja: "無料プラン", en: "Free tier"),
                BadgeKind::Quiet,
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::unsupported_efforts;
    use st_openrouter::{ModelInfo, ModelReasoning};

    fn model(reasoning: Option<ModelReasoning>) -> ModelInfo {
        ModelInfo {
            id: "a/b".into(),
            name: "A: B".into(),
            context_length: None,
            created: None,
            prompt_price_per_m: None,
            completion_price_per_m: None,
            reasoning,
            vision: true,
        }
    }

    fn reasoning(mandatory: bool, supported: Option<&[&str]>) -> Option<ModelReasoning> {
        Some(ModelReasoning {
            mandatory,
            supported_efforts: supported.map(|l| l.iter().map(|s| s.to_string()).collect()),
            default_effort: None,
        })
    }

    #[test]
    fn only_efforts_the_model_supports_can_be_chosen() {
        // 順序：預設、關閉、低、中、高。
        assert!(unsupported_efforts(None).is_empty(), "不知道的模型都能選");
        assert_eq!(unsupported_efforts(Some(&model(None))), [1, 2, 3, 4], "不會推理：只剩預設");
        assert!(unsupported_efforts(Some(&model(reasoning(false, None)))).is_empty());
        assert_eq!(unsupported_efforts(Some(&model(reasoning(true, None)))), [1], "不能關閉");
        assert_eq!(unsupported_efforts(Some(&model(reasoning(true, Some(&["low", "high"]))))), [1, 3]);
    }
}
