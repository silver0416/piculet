//! 「快捷鍵」頁的「自訂快捷鍵」：每個一列（名稱、設定集摘要、錄製鈕），點開編輯設定集，同時只展開一個。
//!
//! 提示詞、擷取範圍、傳送內容、顯示方式用選單，選項是 [`Choice`]：按鈕上的字、選單裡的字和收合時的摘要都從同一個
//! [`Choice::label`] 來。模型在「選擇模型」畫面挑。翻譯服務與覆蓋原文用不到提示詞、只送文字，連續翻譯也只送文字，
//! 那幾列改成 [`settled_value`]，寫出實際的值與原因。連續翻譯也能用覆蓋原文（即時蓋字）。
//! 開著連續翻譯時，下面多一列「字幕位置」（固定／自動尋找）。
//!
//! 連續翻譯進行中的那一個：名稱旁有標示，錄製鈕左邊多一顆停止；用到翻譯記憶時，下面一行是哪個應用程式的，
//! 按了就打開它的記憶。
//!
//! 動畫：整列與編輯區各是一個 [`Reveal`]（新增時整列長出來，刪除時整列收掉再移除）；剛展開的那一列由 [`Follow`]
//! 一邊展開一邊捲到看得見的位置。

use super::hotkey::FixedRegionRows;
use super::*;
use st_config::{ShortcutCapture, Translator};
use std::cell::Cell;

/// 用選單挑的欄位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Preset,
    Capture,
    Send,
    Display,
}

/// 選單的一個選項。`None`＝沒有指定，跟著一般設定。
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Preset(Option<String>),
    Capture(ShortcutCapture),
    Send(Option<SendMode>),
    Display(Option<DisplayMode>),
}

impl Field {
    fn title(self) -> &'static str {
        match self {
            Field::Preset => tr!(zh_tw: "提示詞", zh_cn: "提示词", ja: "プロンプト", en: "Prompt"),
            Field::Capture => capture_area_title(),
            Field::Send => send_title(),
            Field::Display => display_mode_title(),
        }
    }

    fn choices(self, settings: &Settings) -> Vec<Choice> {
        match self {
            Field::Preset => std::iter::once(None)
                .chain(settings.presets.iter().map(|p| Some(p.id.clone())))
                .map(Choice::Preset)
                .collect(),
            Field::Capture => {
                [ShortcutCapture::Screen, ShortcutCapture::Select, ShortcutCapture::Fixed].map(Choice::Capture).to_vec()
            }
            Field::Send => [None, Some(SendMode::Image), Some(SendMode::Text)].map(Choice::Send).to_vec(),
            Field::Display => {
                [None, Some(DisplayMode::Window), Some(DisplayMode::Subtitle), Some(DisplayMode::Overlay)]
                    .map(Choice::Display)
                    .to_vec()
            }
        }
    }

    /// 這個快捷鍵目前的選項。指到不存在的提示詞時和實際擷取一樣算沒有指定。
    fn current(self, shortcut: &Shortcut, settings: &Settings) -> Choice {
        match self {
            Field::Preset => Choice::Preset(
                shortcut.preset.clone().filter(|id| settings.presets.iter().any(|p| p.id == *id)),
            ),
            Field::Capture => Choice::Capture(shortcut.capture),
            Field::Send => Choice::Send(shortcut.send),
            Field::Display => Choice::Display(shortcut.display.map(|_| shortcut_display(settings, shortcut))),
        }
    }
}

impl Choice {
    /// `shortcut`：這是哪一個快捷鍵的選項（「預設」實際是什麼，和它有沒有開連續翻譯有關）。
    fn label(&self, shortcut: &Shortcut, settings: &Settings) -> String {
        match self {
            Choice::Preset(id) => match id.as_ref().and_then(|id| settings.presets.iter().find(|p| p.id == *id)) {
                Some(p) => preset_label(p),
                None => default_label(&preset_label(settings.active_preset())),
            },
            Choice::Capture(ShortcutCapture::Screen) => screen_area_label().into(),
            Choice::Capture(ShortcutCapture::Select) => {
                tr!(zh_tw: "手動選取", zh_cn: "手动选择", ja: "手動選択", en: "Manual selection").into()
            }
            Choice::Capture(ShortcutCapture::Fixed) => fixed_area_label().into(),
            Choice::Send(Some(mode)) => send_mode_label(*mode).into(),
            Choice::Send(None) => default_label(send_mode_label(settings.ocr.send)),
            Choice::Display(Some(mode)) => display_mode_label(*mode).into(),
            Choice::Display(None) => {
                let follows = Shortcut { display: None, ..shortcut.clone() };
                default_label(display_mode_label(shortcut_display(settings, &follows)))
            }
        }
    }

    fn apply(self, shortcut: &mut Shortcut) {
        match self {
            Choice::Preset(id) => shortcut.preset = id,
            Choice::Capture(capture) => shortcut.capture = capture,
            Choice::Send(send) => shortcut.send = send,
            Choice::Display(display) => shortcut.display = display,
        }
    }
}

/// 摘要裡的提示詞最多幾個字：名稱再長，後面的擷取範圍等也要看得到。
const SUMMARY_PROMPT_MAX: usize = 32;

/// 收合時的設定集摘要：提示詞、指定的模型、擷取範圍（還沒有範圍、下次重新選取的會註明）、連續翻譯，
/// 以及有指定才列出的傳送內容與顯示方式。`model`：指定的模型的名稱。
/// 用翻譯服務或覆蓋原文的沒有提示詞，開頭是服務名稱或「覆蓋原文」；只能送文字的不列傳送內容。
fn summary(shortcut: &Shortcut, settings: &Settings, model: Option<String>) -> String {
    let label = |field: Field| field.current(shortcut, settings).label(shortcut, settings);
    let mut parts = Vec::new();
    let overlay = shortcut_display(settings, shortcut) == DisplayMode::Overlay;
    if overlay {
        parts.push(label(Field::Display));
    }
    match Translator::from_model(shortcut_model(settings, shortcut)) {
        Some(translator) if shortcut.model.is_some() => parts.push(translator.name().to_string()),
        Some(translator) => parts.push(default_label(translator.name())),
        None if overlay => parts.extend(model),
        None => {
            let mut prompt = label(Field::Preset);
            if let Some((end, _)) = prompt.char_indices().nth(SUMMARY_PROMPT_MAX) {
                prompt.truncate(end);
                prompt.push('…');
            }
            parts.push(prompt);
            parts.extend(model);
        }
    }
    parts.push(if !shortcut.picks_region_next() {
        label(Field::Capture)
    } else if shortcut.fixed_region.is_none() {
        tr!(
            zh_tw: "固定範圍（未設定）",
            zh_cn: "固定区域（未设置）",
            ja: "固定範囲（未設定）",
            en: "Fixed region (not set)",
        )
        .into()
    } else {
        tr!(
            zh_tw: "固定範圍（重新選取）",
            zh_cn: "固定区域（重新选择）",
            ja: "固定範囲（再選択）",
            en: "Fixed region (reselect)",
        )
        .into()
    });
    if shortcut.watches() {
        parts.push(live::title().into());
    }
    if shortcut.send.is_some() && text_only(settings, shortcut).is_none() {
        parts.push(label(Field::Send));
    }
    if shortcut.display.is_some() && !overlay {
        parts.push(label(Field::Display));
    }
    parts.join(" · ")
}

/// 「自訂快捷鍵」的畫面狀態。
#[derive(Default)]
pub(super) struct ShortcutsUi {
    /// 展開中的快捷鍵（同時只有一個）。
    open: Option<String>,
    /// 正在替哪個快捷鍵選取固定範圍。只在 `state.selecting_region` 時有意義；None＝螢幕擷取的固定範圍。
    pub picking: Option<String>,
    /// 剛新增的：從 0 長出來。
    added: Option<String>,
    /// 正在收掉的，收完才真的刪除。
    removing: Option<String>,
    follow: Option<Follow>,
    /// [`Follow`] 跟的那一列上一格的位置。
    place: Rc<Cell<Option<Place>>>,
}

impl ShortcutsUi {
    /// 離開這一頁：不再捲動，回來時也不要重播新增的動畫。
    pub(super) fn settle(&mut self) {
        self.added = None;
        self.follow = None;
    }
}

/// 剛展開的那一列捲到看得見的位置，和展開同一條曲線。
struct Follow {
    id: String,
    /// 開始時這一列上緣在可見範圍裡的位置。
    from: Option<f32>,
}

/// 畫面上一格量到的一列。
#[derive(Clone, Copy)]
struct Place {
    /// 上緣在內容裡的位置。
    top: f32,
    /// 當時上面各列編輯區的高度總和。
    above: f32,
    /// 編輯區以外的高。
    rest: f32,
}

/// 一列目前與展開後的高度。
struct ItemSize {
    editor: f32,
    editor_target: f32,
    /// 展開的進度（0–1，曲線已套用）。
    progress: f32,
}

/// 這一列最後該停在可見範圍的哪裡（上緣）。`from`：現在的位置，看得見就不動；`top`：最後在內容裡的位置。
fn settled_top(from: f32, top: f32, height: f32, view: f32) -> f32 {
    let margin = SPACE_3;
    let mut at = from.min(top);
    if at + height > view - margin {
        at = view - margin - height;
    }
    // 比可見範圍還高時以上緣為準。內容頂端以上沒有東西可以捲。
    at.max(margin).min(top)
}

impl SettingsView {
    /// 展開中的快捷鍵和設定同步：名稱輸入框跟著設定，已經刪掉的就收起來。`switched`：剛換成展開這一個。
    pub(super) fn sync_shortcut(&mut self, switched: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.shortcuts.open.as_deref() else { return };
        match self.state.read(cx).settings.shortcut(id).map(|s| s.name.clone()) {
            Some(name) => self.sync_input(&self.shortcut_name_input, name, switched, window, cx),
            None => {
                self.shortcuts.open = None;
                self.menu = None;
            }
        }
    }

    pub(super) fn rename_shortcut(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(id) = self.shortcuts.open.clone() {
            self.state.update(cx, |s, cx| s.update_shortcut(&id, cx, |c| c.name = name));
        }
    }

    fn open_shortcut(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        // 名稱輸入框是共用的：還在打字就換一個展開時，先把焦點拿開，才不會把字打進別的快捷鍵。
        window.focus(&self.focus);
        self.shortcuts.open = Some(id.clone());
        self.shortcuts.follow = Some(Follow { id, from: None });
        self.shortcuts.place.set(None);
        self.sync_shortcut(true, window, cx);
        // 模型名稱與辨識引擎的狀態要用到。
        self.load_models(cx);
        self.state.update(cx, |s, cx| s.refresh_ocr_languages(cx));
        cx.notify();
    }

    fn toggle_shortcut(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts.open.as_deref() == Some(id) {
            self.shortcuts.open = None;
            self.shortcuts.follow = None;
            self.menu = None;
            window.focus(&self.focus);
            cx.notify();
        } else {
            self.open_shortcut(id.to_string(), window, cx);
        }
    }

    fn add_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.state.update(cx, |s, cx| s.add_shortcut(cx));
        self.shortcuts.added = Some(id.clone());
        self.open_shortcut(id, window, cx);
        self.shortcut_name_input.update(cx, |i, cx| i.focus(window, cx));
    }

    /// 刪除：先收掉那一列，收完才真的刪。
    fn remove_shortcut(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts.removing.is_some() {
            return;
        }
        self.shortcuts.removing = Some(id.clone());
        self.shortcuts.follow = None;
        window.focus(&self.focus);
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(anim::dur(anim::COLLAPSE)).await;
            state.update(cx, |s, cx| s.remove_shortcut(&id, cx)).ok();
            this.update(cx, |this, _| {
                this.shortcuts.removing = None;
                this.hotkey_msgs.remove(&HotkeyTarget::Shortcut(id));
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// 替這個快捷鍵選取固定範圍：選完主程式會存起來，取消就維持原狀。
    fn pick_shortcut_region(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.state.read(cx).selecting_region {
            return;
        }
        self.shortcuts.picking = Some(id.to_string());
        self.state.update(cx, |s, cx| s.pick_shortcut_region(id, cx));
        // 沒有真的開始選：不要留到下一次替別的範圍選取時。
        if !self.state.read(cx).selecting_region {
            self.shortcuts.picking = None;
        }
    }

    /// 打開欄位的選單並捲到目前的選項（提示詞可能有十幾個）。
    fn open_field_menu(&mut self, field: Field, cx: &mut Context<Self>) {
        let settings = &self.state.read(cx).settings;
        let Some(shortcut) = self.shortcuts.open.as_deref().and_then(|id| settings.shortcut(id)) else { return };
        let current = field.current(shortcut, settings);
        self.scroll_menu_to(field.choices(settings).iter().position(|c| *c == current).unwrap_or(0));
        self.open_menu(MenuId::Shortcut(field), cx);
    }

    // ───────────────────────── 畫面 ─────────────────────────

    pub(super) fn render_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = self.state.read(cx).settings.clone();
        let followed = self.shortcuts.follow.as_ref().map(|f| f.id.clone());
        let (mut above, mut above_target) = (0.0, 0.0);
        let mut followed_size = None;
        let mut items = Vec::with_capacity(settings.shortcuts.len());
        for shortcut in &settings.shortcuts {
            let follow = followed.as_deref() == Some(&shortcut.id);
            let (item, size) = window.with_id(ElementId::Name(shortcut.id.clone().into()), |window| {
                self.render_shortcut(shortcut, &settings, follow.then_some(above), window, cx)
            });
            items.extend(item);
            if follow {
                followed_size = Some((above, above_target, size));
            } else {
                above += size.editor;
                above_target += size.editor_target;
            }
        }
        self.follow_shortcut(followed_size, window);

        let empty = Reveal::new("no-shortcuts", settings.shortcuts.is_empty()).show(window, cx, |_, _| {
            div()
                .py(px(SPACE_2))
                .text_size(px(FS_SM))
                .text_color(TEXT_DIM)
                .child(tr!(
                    zh_tw: "尚無自訂快捷鍵",
                    zh_cn: "尚无自定义快捷键",
                    ja: "カスタムショートカットはありません",
                    en: "No custom shortcuts",
                ))
                .into_any_element()
        });
        let title = group_title(tr!(
            zh_tw: "自訂快捷鍵",
            zh_cn: "自定义快捷键",
            ja: "カスタムショートカット",
            en: "Custom shortcuts",
        ))
        .child(
            Btn::new("add-shortcut")
                .small()
                .icon(Icon::Plus)
                .label(add_label())
                .on_click(cx.listener(|this, _, window, cx| this.add_shortcut(window, cx))),
        );
        group(title, false).children(empty).children(items)
    }

    /// 展開時把那一列帶到看得見的位置：上面的列同時在收，所以用「這一列在可見範圍的位置」內插，再換算成捲動位置。
    fn follow_shortcut(&mut self, size: Option<(f32, f32, ItemSize)>, window: &mut Window) {
        let Some(follow) = self.shortcuts.follow.as_mut() else { return };
        let Some((above, above_target, size)) = size else {
            self.shortcuts.follow = None;
            return;
        };
        window.request_animation_frame();
        let Some(place) = self.shortcuts.place.get() else { return };
        let offset = self.scroll.offset();
        let view = f32::from(self.scroll.bounds().size.height);
        let from = *follow.from.get_or_insert(place.top + f32::from(offset.y));
        let top = place.top - place.above + above;
        let to = settled_top(
            from,
            place.top - place.above + above_target,
            place.rest + size.editor_target,
            view,
        );
        let y = (anim::lerp(from, to, size.progress) - top).min(0.0);
        self.scroll.set_offset(point(offset.x, px(y)));
        if size.progress >= 1.0 {
            self.shortcuts.follow = None;
        }
    }

    /// 一個自訂快捷鍵：標題列（點左邊展開／收合，右邊是錄製鈕）、錯誤、設定集。
    /// `follow`：要量這一列的位置（[`Follow`]），值是上面各列編輯區目前的高度總和。
    fn render_shortcut(
        &self,
        shortcut: &Shortcut,
        settings: &Settings,
        follow: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Div>, ItemSize) {
        let id = shortcut.id.as_str();
        let removing = self.shortcuts.removing.as_deref() == Some(id);
        let added = self.shortcuts.added.as_deref() == Some(id);
        let mut size = ItemSize { editor: 0.0, editor_target: 0.0, progress: 0.0 };
        let item = Reveal::new("item", !removing).appear(added).measure(window, cx, |window, cx| {
            let open = self.shortcuts.open.as_deref() == Some(id);
            let editor = Reveal::new("editor", open).measure(window, cx, |window, cx| {
                self.render_shortcut_editor(shortcut, settings, open, window, cx).into_any_element()
            });
            size.editor = editor.height;
            size.editor_target = editor.target;
            size.progress = if editor.target > 0.0 { editor.height / editor.target } else { 0.0 };
            self.render_shortcut_item(shortcut, settings, open, editor.element, follow.map(|a| (a, editor.height)), window, cx)
                .into_any_element()
        });
        if item.height < item.target {
            size.progress = size.progress.min(item.height / item.target);
        }
        (item.element, size)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shortcut_item(
        &self,
        shortcut: &Shortcut,
        settings: &Settings,
        open: bool,
        editor: Option<Div>,
        follow: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = shortcut.id.clone();
        let target = HotkeyTarget::Shortcut(id.clone());
        let model = shortcut.model.as_ref().map(|m| model_title(self.state.read(cx), m));
        let error = self.hotkey_error(&target, cx);
        // 正在監看的是不是這一個；值是有沒有暫停。
        let watching = self.state.read(cx).watching().filter(|w| w.shortcut_id == id).map(|w| w.paused.is_some());
        let memory = watching.and_then(|_| live::memory_project(self.state.read(cx))).map(str::to_string);
        let recorder = self.hotkey_recorder(target, window, cx);
        let touch = touch("heading-touch", window, cx).radius(RADIUS_MD);
        let on = fade("open", open, window, cx);
        let arrow = chevron("arrow", open, 14.0, window, cx);

        let heading = div()
            .id("heading")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .text_color(anim::lerp_color(TEXT, TEXT_STRONG, touch.hover.max(on)));
        let heading = touch
            .button(heading, cx.listener(move |this, _, window, cx| this.toggle_shortcut(&id, window, cx)))
            .child(arrow)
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
                                one_line(shortcut.display_name().to_string())
                                    .min_w_0()
                                    .text_size(px(FS_MD))
                                    .font_weight(WEIGHT_SEMIBOLD),
                            )
                            .children(watching.map(|paused| live_badge(live::state_label(paused), paused))),
                    )
                    .child(
                        one_line(summary(shortcut, settings, model)).text_size(px(FS_SM)).text_color(TEXT_DIM),
                    ),
            );
        let stop = watching.map(|_| {
            Btn::new("stop-watch")
                .icon(Icon::Square)
                .label(words::stop())
                .tooltip(live::stop_label())
                .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.stop_watch(cx))))
        });
        // 錯誤與翻譯記憶對齊名稱（內距 14＋箭頭 14＋間距 10）。
        let error = reveal_error("error", error, window, cx).map(|d| d.pl(px(38.)).pr(px(14.)));
        let memory = reveal_some("memory", memory, window, cx, |app, _, cx| {
            let target = app.clone();
            let open = Btn::new("open-memory")
                .small()
                .icon(Page::Memory.icon())
                .label(app)
                .tooltip(words::memory())
                .on_click(cx.listener(move |this, _, window, cx| this.show_memory(&target, window, cx)));
            div().flex().pb(px(10.)).child(open).into_any_element()
        })
        .map(|d| d.pl(px(38.)).pr(px(14.)));
        let place = follow.map(|(above, editor)| {
            let (cell, scroll) = (self.shortcuts.place.clone(), self.scroll.clone());
            canvas(
                move |bounds, _, _| {
                    let top = bounds.top() - scroll.bounds().top() - scroll.offset().y;
                    let rest = f32::from(bounds.size.height) - editor;
                    cell.set(Some(Place { top: f32::from(top), above, rest }));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let card = div()
            .id(ElementId::Name(format!("shortcut-{}", shortcut.id).into()))
            .relative()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_ITEM))
            .border_1()
            .border_color(anim::lerp_color(BORDER, BORDER_STRONG, on))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_3))
                    .px(px(14.))
                    .py(px(10.))
                    .child(heading)
                    .children(stop)
                    .child(recorder),
            )
            .children(memory)
            .children(error)
            .children(editor)
            .children(place);
        // 項目間距放在裡面，收合時一起收。
        div().pb(px(SPACE_2)).child(card)
    }

    /// 設定集。`live`：展開中的這一個；收合中的不接輸入框與選單（名稱輸入框是共用的）。
    fn render_shortcut_editor(
        &self,
        shortcut: &Shortcut,
        settings: &Settings,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = shortcut.id.clone();
        let state = self.state.read(cx);
        let selecting = state.selecting_region;
        let picking = selecting && self.shortcuts.picking.as_ref() == Some(&id);
        let send = shortcut_sends(settings, shortcut);
        let engine_problem = capture::engine_problem(state).filter(|_| send == SendMode::Text);
        let model = shortcut.model.as_ref().unwrap_or(&settings.model).clone();
        let model_name = model_title(state, &model);
        let model_problem = (shortcut.model.is_some() && send == SendMode::Image && lacks_vision(state, &model))
            .then(lacks_vision_message);

        let name: AnyElement = if live {
            text_field("shortcut-name", &self.shortcut_name_input, window, cx).into_any_element()
        } else {
            static_field(shortcut.name.clone()).into_any_element()
        };
        let mut field = |field: Field| {
            row(field.title(), self.render_field(field, shortcut, settings, live, window, cx))
        };
        let preset = match prompt_unused(settings, shortcut) {
            Some(reason) => row(Field::Preset.title(), settled_value(reason, not_applicable())),
            None => field(Field::Preset),
        };
        let send = match text_only(settings, shortcut) {
            Some(reason) => row(Field::Send.title(), settled_value(reason, send_mode_label(SendMode::Text))),
            None => field(Field::Send),
        };
        let (capture, display) = (field(Field::Capture), field(Field::Display));
        let model = Select::new(
            "shortcut-model",
            if shortcut.model.is_some() { model_name } else { default_label(&model_name) },
        )
        .leading(provider_glyph(&model, 15.0))
        .screen()
        .on_click(cx.listener({
            let id = id.clone();
            move |this, _, window, cx| this.open_picker(PickTarget::Shortcut(id.clone()), window, cx)
        }));

        let fixed = shortcut.capture == ShortcutCapture::Fixed;
        let fixed_rows = Reveal::new("fixed-region", fixed).show(window, cx, |window, cx| {
            // 只有連續翻譯會用到翻譯記憶。開關是共用的，在它自己的那一頁。覆蓋原文（即時蓋字）一樣帶記憶，
            // 只有翻譯服務用不上。
            let memory = Reveal::new("memory-row", shortcut.watches()).show(window, cx, |_, cx| {
                let translator = Translator::from_model(shortcut_model(settings, shortcut)).map(Translator::name);
                let control = match translator {
                    Some(reason) => settled_value(reason, not_applicable()).into_any_element(),
                    None => {
                        let value = if settings.auto_memory { on_label() } else { off_label() };
                        Select::new("shortcut-memory", value)
                            .screen()
                            .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Memory, cx)))
                            .into_any_element()
                    }
                };
                row(words::memory(), control).into_any_element()
            });
            let (pick, repick, watch, place) = (id.clone(), id.clone(), id.clone(), id.clone());
            // 覆蓋原文也能連續翻譯：字幕換了，蓋在上面的譯文跟著換。
            let continuous = Switch::new("shortcut-continuous", shortcut.continuous).on_toggle(cx.listener(
                move |this, on: &bool, _, cx| {
                    let on = *on;
                    this.state.update(cx, |s, cx| s.update_shortcut(&watch, cx, |c| c.continuous = on));
                },
            ));
            // 字幕位置：只有連續翻譯用得到。監看途中改了，下一次開始才生效。
            let find = shortcut.find_subtitles;
            let st = self.state.clone();
            let subtitle_place = Reveal::new("subtitle-place-row", shortcut.watches()).show(window, cx, |window, cx| {
                // 兩個選項的 Seg 和字幕的「位置」同寬。
                let seg = Seg::new("shortcut-subtitle-place", [false, true].map(live::subtitle_place_label))
                    .selected(usize::from(find))
                    .width(168.)
                    .on_change(move |ix, _, cx| {
                        st.update(cx, |s, cx| s.update_shortcut(&place, cx, |c| c.find_subtitles = ix == 1));
                    });
                let note = Reveal::new("find-subtitles-note", find).show(window, cx, |_, _| {
                    div()
                        .pb(px(10.))
                        .text_size(px(FS_SM))
                        .line_height(relative(LH_NORMAL))
                        .text_color(TEXT_DIM)
                        .child(live::find_subtitles_note())
                        .into_any_element()
                });
                div().flex().flex_col().child(row(live::subtitle_place_title(), seg)).children(note).into_any_element()
            });
            FixedRegionRows {
                id: "shortcut-region",
                region: shortcut.fixed_region,
                repick: shortcut.fixed_region_repick,
                picking,
                selecting,
            }
            .render(
                cx.listener(move |this, _, _, cx| this.pick_shortcut_region(&pick, cx)),
                cx.listener(move |this, on: &bool, _, cx| {
                    let on = *on;
                    this.state.update(cx, |s, cx| s.update_shortcut(&repick, cx, |c| c.fixed_region_repick = on));
                }),
            )
            .child(row(live::title(), continuous))
            .children(subtitle_place)
            .children(memory)
            .into_any_element()
        });
        let engine_problem = reveal_some("engine-problem", engine_problem, window, cx, |problem, _, cx| {
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_3))
                .pb(px(10.))
                .child(field_error(problem).flex_1().min_w_0())
                .child(
                    Btn::new("open-capture-page")
                        .small()
                        .icon(Page::Capture.icon())
                        .label(text_recognition_title())
                        .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Capture, cx))),
                )
                .into_any_element()
        });
        let clear = self.clear_hotkey_button(
            "clear-shortcut-hotkey",
            tr!(zh_tw: "清除快捷鍵", zh_cn: "清除快捷键", ja: "ショートカットをクリア", en: "Clear shortcut"),
            HotkeyTarget::Shortcut(id.clone()),
            shortcut.hotkey.trim().is_empty(),
            cx,
        );
        let delete = Btn::new("delete-shortcut")
            .danger()
            .icon(Icon::Trash)
            .label(delete_label())
            .on_click(cx.listener(move |this, _, window, cx| this.remove_shortcut(id.clone(), window, cx)));

        div()
            .flex()
            .flex_col()
            .px(px(14.))
            .pb(px(14.))
            .child(row(name_label(), div().w(px(CONTROL_W)).child(name)))
            .child(preset)
            .child(row(tr!(zh_tw: "模型", zh_cn: "模型", ja: "モデル", en: "Model"), model))
            .children(reveal_error("model-problem", model_problem, window, cx))
            .child(capture)
            .children(fixed_rows)
            .child(send)
            .children(engine_problem)
            .child(display)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(SPACE_2))
                    .pt(px(14.))
                    .border_t_1()
                    .border_color(BORDER)
                    .child(clear)
                    .child(delete),
            )
    }

    /// 一個欄位的選單按鈕，開著時下面是選單。
    fn render_field(
        &self,
        field: Field,
        shortcut: &Shortcut,
        settings: &Settings,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = field.current(shortcut, settings);
        let button = Select::new(("shortcut-field", field as usize), current.label(shortcut, settings));
        if !live {
            return div().child(button);
        }
        self.dropdown(
            MenuId::Shortcut(field),
            button,
            move |this, _, cx| this.open_field_menu(field, cx),
            |window, cx| {
                let items = field
                    .choices(settings)
                    .into_iter()
                    .map(|choice| MenuItem {
                        label: choice.label(shortcut, settings).into(),
                        selected: choice == current,
                        mark: None,
                        on_pick: Some(Box::new(cx.listener({
                            let id = shortcut.id.clone();
                            move |this, _, window, cx| {
                                this.close_menu(window, cx);
                                let choice = choice.clone();
                                this.state.update(cx, |s, cx| s.update_shortcut(&id, cx, |c| choice.apply(c)));
                            }
                        }))),
                    })
                    .collect();
                self.menu_list(items, window, cx)
            },
            window,
            cx,
        )
    }

    /// 預覽／自查用：展開第 `index` 個自訂快捷鍵，再停在 `then` 指定的樣子：
    /// `record`（錄製中）、`picking`（正在選取它的固定範圍）、`preset`／`capture`／`send`／`display`（開著那個選單）。
    /// 正式流程不要呼叫。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_shortcut(&mut self, index: usize, then: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.state.read(cx).settings.shortcuts.get(index).map(|s| s.id.clone()) else { return };
        self.open_shortcut(id.clone(), window, cx);
        let field = match then {
            "record" => return self.start_recording(HotkeyTarget::Shortcut(id), window, cx),
            "picking" => {
                self.shortcuts.picking = Some(id);
                return;
            }
            "preset" => Field::Preset,
            "capture" => Field::Capture,
            "send" => Field::Send,
            "display" => Field::Display,
            _ => return,
        };
        self.open_field_menu(field, cx);
    }
}

/// 收合中的編輯區的名稱：長得和輸入框一樣的靜態文字。
fn static_field(text: String) -> Div {
    let empty = text.trim().is_empty();
    div()
        .flex()
        .items_center()
        .h(px(INPUT_H))
        .px(px(15.))
        .rounded_full()
        .bg(CONTROL)
        .text_size(px(FS_SM))
        .text_color(if empty { TEXT_DIM } else { TEXT })
        .child(one_line(if empty { Shortcut::default().display_name().to_string() } else { text }))
}

#[cfg(test)]
mod tests {
    // 不用 `use super::*`：會把 gpui 的 `test` 巨集帶進來蓋掉標準的 `#[test]`。
    use super::{Choice, Field, settled_top, summary};
    use st_config::{CaptureRect, DisplayMode, SendMode, Settings, Shortcut, ShortcutCapture, Translator};
    use st_i18n::Lang;

    const REGION: CaptureRect = CaptureRect { x: 0, y: 0, width: 800, height: 600 };

    /// 內建提示詞、目前選「翻譯」。
    fn settings(lang: Lang) -> Settings {
        st_i18n::scoped(lang, Settings::default)
    }

    #[test]
    fn summary_lists_prompt_and_capture_and_only_chosen_overrides() {
        let s = settings(Lang::ZhTw);
        let mut c = Shortcut::default();
        assert_eq!(summary(&c, &s, None), "預設（翻譯） · 游標所在螢幕");

        c.preset = Some("summarize".into());
        c.capture = ShortcutCapture::Select;
        assert_eq!(summary(&c, &s, None), "摘要 · 手動選取");

        c.capture = ShortcutCapture::Fixed;
        c.fixed_region = Some(REGION);
        c.send = Some(SendMode::Text);
        c.display = Some(DisplayMode::Subtitle);
        assert_eq!(
            summary(&c, &s, Some("Gemini 3.8 Flash".into())),
            "摘要 · Gemini 3.8 Flash · 固定範圍 · 文字辨識（OCR） · 置頂字幕"
        );

        // 指定成和一般設定一樣的也要列出來：之後改了一般設定，它不會跟著變。
        c.send = Some(s.ocr.send);
        c.display = None;
        assert_eq!(summary(&c, &s, None), "摘要 · 固定範圍 · 螢幕截圖");
    }

    #[test]
    fn summary_marks_fixed_regions_that_will_be_selected_first() {
        let s = settings(Lang::ZhTw);
        let mut c =
            Shortcut { preset: Some("summarize".into()), capture: ShortcutCapture::Fixed, ..Shortcut::default() };
        assert_eq!(summary(&c, &s, None), "摘要 · 固定範圍（未設定）");
        c.fixed_region = Some(REGION);
        assert_eq!(summary(&c, &s, None), "摘要 · 固定範圍");
        c.fixed_region_repick = true;
        assert_eq!(summary(&c, &s, None), "摘要 · 固定範圍（重新選取）");
        assert_eq!(
            st_i18n::scoped(Lang::En, || summary(&c, &settings(Lang::En), None)),
            "Summarize · Fixed region (reselect)"
        );
        // 別的擷取方式不受這個開關影響。
        c.capture = ShortcutCapture::Screen;
        assert_eq!(summary(&c, &s, None), "摘要 · 游標所在螢幕");
    }

    #[test]
    fn summary_of_translators_and_continuous_translation() {
        st_i18n::scoped(Lang::ZhTw, || {
            let mut s = settings(Lang::ZhTw);
            let mut c = Shortcut {
                capture: ShortcutCapture::Fixed,
                fixed_region: Some(REGION),
                send: Some(SendMode::Text),
                continuous: true,
                ..Shortcut::default()
            };
            // 連續翻譯只能送文字：不用再列傳送內容。
            assert_eq!(summary(&c, &s, None), "預設（翻譯） · 固定範圍 · 連續翻譯");
            // 翻譯服務用不到提示詞。
            s.model = Translator::Google.id().into();
            c.preset = Some("summarize".into());
            assert_eq!(summary(&c, &s, None), "預設（Google 翻譯） · 固定範圍 · 連續翻譯");
            c.model = Some(Translator::Microsoft.id().into());
            c.capture = ShortcutCapture::Select;
            assert_eq!(summary(&c, &s, Some("Microsoft 翻譯".into())), "Microsoft 翻譯 · 手動選取");
        });
    }

    #[test]
    fn summary_of_overlay_starts_with_what_it_does() {
        st_i18n::scoped(Lang::ZhTw, || {
            let mut s = settings(Lang::ZhTw);
            let mut c = Shortcut {
                preset: Some("summarize".into()),
                capture: ShortcutCapture::Fixed,
                fixed_region: Some(REGION),
                send: Some(SendMode::Image),
                display: Some(DisplayMode::Overlay),
                ..Shortcut::default()
            };
            // 提示詞與傳送內容都用不上：不列。
            assert_eq!(summary(&c, &s, None), "覆蓋原文 · 固定範圍");
            c.model = Some("google/gemini-3.8-flash".into());
            assert_eq!(summary(&c, &s, Some("Gemini 3.8 Flash".into())), "覆蓋原文 · Gemini 3.8 Flash · 固定範圍");
            c.model = Some(Translator::Google.id().into());
            c.display = None;
            s.display_mode = DisplayMode::Overlay;
            assert_eq!(summary(&c, &s, Some("Google 翻譯".into())), "預設（覆蓋原文） · Google 翻譯 · 固定範圍");
            // 連續翻譯也能用覆蓋原文（即時蓋字）。
            c.continuous = true;
            assert_eq!(
                summary(&c, &s, Some("Google 翻譯".into())),
                "預設（覆蓋原文） · Google 翻譯 · 固定範圍 · 連續翻譯"
            );
            assert_eq!(Choice::Display(None).label(&c, &s), "預設（覆蓋原文）");
            assert!(Field::Display.choices(&s).contains(&Choice::Display(Some(DisplayMode::Overlay))));
        });
    }

    #[test]
    fn summary_follows_the_interface_language() {
        let c = Shortcut { send: Some(SendMode::Text), ..Shortcut::default() };
        let text = |lang| {
            let s = settings(lang);
            st_i18n::scoped(lang, || summary(&c, &s, None))
        };
        assert_eq!(text(Lang::En), "Default (Translate) · Screen with cursor · Text recognition (OCR)");
        assert_eq!(text(Lang::Ja), "既定（翻訳） · カーソルのある画面 · 文字認識（OCR）");
        assert_eq!(text(Lang::ZhCn), "默认（翻译） · 光标所在屏幕 · 文字识别（OCR）");
    }

    #[test]
    fn missing_or_unnamed_prompts_still_have_a_label() {
        let mut s = settings(Lang::ZhTw);
        let gone = Shortcut { preset: Some("gone".into()), ..Shortcut::default() };
        assert_eq!(Field::Preset.current(&gone, &s), Choice::Preset(None));
        assert_eq!(summary(&gone, &s, None), "預設（翻譯） · 游標所在螢幕");

        let id = s.add_custom_preset();
        s.presets.iter_mut().find(|p| p.id == id).unwrap().name = "  ".into();
        let mut custom = Shortcut { preset: Some(id.clone()), ..Shortcut::default() };
        assert_eq!(summary(&custom, &s, None), "（未命名） · 游標所在螢幕");

        // 名稱太長只縮短提示詞，後面的照樣列出。
        s.presets.iter_mut().find(|p| p.id == id).unwrap().name = "長".repeat(40);
        custom.capture = ShortcutCapture::Select;
        assert_eq!(summary(&custom, &s, None), format!("{}… · 手動選取", "長".repeat(32)));
    }

    #[test]
    fn unset_choices_show_the_current_setting() {
        let mut s = settings(Lang::ZhTw);
        s.ocr.send = SendMode::Text;
        s.display_mode = DisplayMode::Window;
        let c = Shortcut::default();
        assert_eq!(Choice::Send(None).label(&c, &s), "預設（文字辨識（OCR））");
        assert_eq!(Choice::Display(None).label(&c, &s), "預設（回應視窗）");
    }

    #[test]
    fn every_choice_can_be_selected_back() {
        let s = settings(Lang::ZhTw);
        assert_eq!(Field::Preset.choices(&s).len(), s.presets.len() + 1);
        for field in [Field::Preset, Field::Capture, Field::Send, Field::Display] {
            for choice in field.choices(&s) {
                let mut c = Shortcut::default();
                choice.clone().apply(&mut c);
                assert_eq!(field.current(&c, &s), choice);
            }
        }
    }

    #[test]
    fn expanded_item_settles_inside_the_view() {
        // 可見範圍 400 高，邊距 12。
        assert_eq!(settled_top(50.0, 300.0, 200.0, 400.0), 50.0, "放得下就不動");
        assert_eq!(settled_top(300.0, 500.0, 200.0, 400.0), 188.0, "下面超出：往上捲到剛好看得見");
        assert_eq!(settled_top(300.0, 500.0, 600.0, 400.0), 12.0, "比可見範圍高：上緣留在最上面");
        assert_eq!(settled_top(-80.0, 500.0, 200.0, 400.0), 12.0, "上緣被捲掉：帶回來");
        assert_eq!(settled_top(300.0, 40.0, 100.0, 400.0), 40.0, "上面收掉後內容不夠高：停在內容的位置");
        assert_eq!(settled_top(300.0, 0.0, 900.0, 400.0), 0.0);
    }
}
