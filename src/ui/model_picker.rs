//! 「選擇模型」畫面：蓋住標題列以下整個設定視窗。
//!
//! 免金鑰的翻譯服務（[`Translator`]）和模型在同一個欄位裡選：左邊自成一類，「全部」裡排在模型前面、用一條線分開。
//! 它們是內建的，模型清單還沒載入或載入失敗時照樣能選。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::input::{InputEvent, InputState};
use st_config::Translator;
use st_i18n::{Lang, tr};
use st_openrouter::ModelInfo;

use crate::state::{AppState, ModelsState};

use super::anim::{self, Tween};
use super::components::{
    BadgeKind, Btn, Icon, alert_error, badge, icon, skeleton_line, text_field,
};
use super::theme::*;
use super::{model_info, provider};

const ROW_H: f32 = 56.;
const COLUMN_HEADER_H: f32 = 32.;
const CONTEXT_W: f32 = 64.;
const PRICE_W: f32 = 148.;
const STAR_W: f32 = 32.;
const FILTER_H: f32 = 34.;
const FILTER_GAP: f32 = 2.;
const UNKNOWN: &str = "—";

/// 挑哪一種模型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    /// 一般（聊天）模型與翻譯服務。`vision_only`：要送截圖，只能用支援影像輸入的模型（翻譯服務不受限，它一律送文字）。
    Chat { vision_only: bool },
    /// 決策模型（Decisions API）。
    Decision,
}

/// 開啟時要給的資料。
#[derive(Clone, Debug)]
pub struct PickerRequest {
    pub kind: PickerKind,
    /// 目前選的模型 id；None＝目前是「不指定」。
    pub current: Option<String>,
    /// 清單最上面「不指定」那一項的標題與副標題，例如（「使用預設模型」、「Gemini 3.8 Flash」）；None＝沒有這一項。
    pub none_option: Option<(SharedString, SharedString)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelPickerEvent {
    /// 選好了；None＝選了「不指定」。宿主套用後關掉這個畫面。
    Picked(Option<String>),
    /// 返回，沒有選。
    Closed,
}

pub struct ModelPicker {
    state: Entity<AppState>,
    request: PickerRequest,
    focus: FocusHandle,
    search: Entity<InputState>,
    language: Lang,
    query: SharedString,
    filter: Filter,
    data: PickerData,
    cursor: Option<usize>,
    scroll: UniformListScrollHandle,
    capsule_top: Tween,
    list_opacity: Tween,
    opacity: Tween,
    offset: Tween,
    star_bounce: Option<(SharedString, Instant)>,
    closing: bool,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ModelPickerEvent> for ModelPicker {}

impl Focusable for ModelPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ModelPicker {
    pub fn new(
        state: Entity<AppState>,
        request: PickerRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(search_placeholder()));
        let input_focus = search.focus_handle(cx);
        window.focus(&input_focus);

        let filter = match request.kind {
            PickerKind::Chat { .. } => {
                let settings = &state.read(cx).settings;
                let translator = request.current.as_deref().filter(|id| Translator::from_model(id).is_some());
                if translator.is_some_and(|id| !settings.is_favorite_model(id)) {
                    Filter::Translators
                } else if settings.favorite_models.is_empty() {
                    Filter::All
                } else {
                    Filter::Favorites
                }
            }
            PickerKind::Decision => Filter::All,
        };
        let kind = request.kind;
        let data = PickerData::build(state.read(cx), &request, &filter, "");
        let cursor = initial_cursor(&data.rows, request.current.as_deref());
        let on_input =
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.set_query(input.read(cx).value(), cx);
                }
            });
        let on_state = cx.observe_in(&state, window, |this, _, window, cx| {
            this.refresh(window, cx)
        });
        let picker = cx.entity().downgrade();
        let picker_focus = focus.clone();
        let on_keys = cx.intercept_keystrokes(move |event, window, cx| {
            // GPUI resolves input actions and the host window's Esc binding before key-down listeners.
            if !event.keystroke.modifiers.modified()
                && (input_focus.is_focused(window) || picker_focus.contains_focused(window, cx))
            {
                let _ = picker.update(cx, |this, cx| this.on_key(&event.keystroke.key, window, cx));
            }
        });
        if matches!(
            catalog(state.read(cx), kind),
            ModelsState::NotLoaded | ModelsState::Failed(_)
        ) {
            state.update(cx, |state, cx| load_catalog(state, kind, cx));
        }

        let scroll = UniformListScrollHandle::new();
        if let Some(index) = cursor {
            scroll.scroll_to_item(index, ScrollStrategy::Center);
        }

        let mut opacity = Tween::new(0.);
        opacity.set(1., anim::ENTER, anim::EASE_OUT);
        let mut offset = Tween::new(12.);
        offset.set(0., anim::ENTER, anim::EASE_OUT);
        Self {
            state,
            request,
            focus,
            search,
            language: st_i18n::current(),
            query: SharedString::default(),
            capsule_top: Tween::new(filter_top(data.filter_index(&filter))),
            filter,
            data,
            cursor,
            scroll,
            list_opacity: Tween::new(1.),
            opacity,
            offset,
            star_bounce: None,
            closing: false,
            _subscriptions: [on_input, on_state, on_keys],
        }
    }

    #[allow(dead_code)] // Used by the standalone picker preview.
    pub(crate) fn preview_query(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search.update(cx, |input, cx| {
            input.set_value(query.to_owned(), window, cx)
        });
        self.set_query(query.to_owned().into(), cx);
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = st_i18n::current();
        if self.language != lang {
            self.language = lang;
            self.search.update(cx, |input, cx| {
                input.set_placeholder(search_placeholder(), window, cx)
            });
        }
        self.rebuild(false, cx);
    }

    fn rebuild(&mut self, reset: bool, cx: &mut Context<Self>) {
        let previous = self
            .cursor
            .and_then(|index| self.data.rows[index].selection());
        self.data = PickerData::build(
            self.state.read(cx),
            &self.request,
            &self.filter,
            &self.query,
        );
        self.cursor = if reset {
            self.scroll = UniformListScrollHandle::new();
            None
        } else {
            let top = filter_top(self.data.filter_index(&self.filter));
            if top != self.capsule_top.target() {
                self.capsule_top.jump(top);
            }
            previous.and_then(|selection| {
                self.data
                    .rows
                    .iter()
                    .position(|row| row.selection().as_ref() == Some(&selection))
            })
        }
        .or_else(|| move_cursor(&self.data.rows, None, 1));
        cx.notify();
    }

    fn set_query(&mut self, query: SharedString, cx: &mut Context<Self>) {
        if self.closing || self.query == query {
            return;
        }
        let first_text = self.query.is_empty() && !query.is_empty();
        self.query = query;
        if first_text && self.filter == Filter::Favorites {
            self.set_filter(Filter::All, cx);
        } else {
            self.rebuild(true, cx);
        }
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if self.closing || self.filter == filter {
            return;
        }
        self.filter = filter;
        self.rebuild(true, cx);
        self.capsule_top.set(
            filter_top(self.data.filter_index(&self.filter)),
            anim::SEG_SLIDE,
            anim::EASE_OUT,
        );
        self.list_opacity.jump(0.);
        self.list_opacity.set(1., anim::POP_FADE, anim::EASE_OUT);
    }

    fn toggle_favorite(&mut self, id: SharedString, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if !reduced_motion() && !self.state.read(cx).settings.is_favorite_model(&id) {
            self.star_bounce = Some((id.clone(), Instant::now()));
        }
        self.state
            .update(cx, |state, cx| state.toggle_favorite_model(&id, cx));
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.finish(ModelPickerEvent::Closed, cx);
    }

    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(selection) = self.data.rows.get(index).and_then(Row::selection) {
            self.finish(
                ModelPickerEvent::Picked(selection.map(|id| id.to_string())),
                cx,
            );
        }
    }

    fn finish(&mut self, event: ModelPickerEvent, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.closing = true;
        if reduced_motion() {
            cx.emit(event);
            return;
        }
        self.opacity.set(0., anim::POP_FADE, anim::EASE_OUT);
        cx.spawn(async move |picker, cx| {
            cx.background_executor()
                .timer(anim::dur(anim::POP_FADE))
                .await;
            let _ = picker.update(cx, |_, cx| cx.emit(event));
        })
        .detach();
        cx.notify();
    }

    fn on_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let page = || {
            let viewport = self.scroll.0.borrow().base_handle.bounds().size.height;
            (f32::from(viewport) / ROW_H).floor().max(1.) as isize
        };
        let direction = match key {
            "up" => -1,
            "down" => 1,
            "pageup" => -page(),
            "pagedown" => page(),
            "escape" | "enter" => 0,
            _ => return,
        };
        cx.stop_propagation();
        window.prevent_default();
        if self.closing {
            return;
        }
        match key {
            "escape" if self.query.is_empty() => self.go_back(cx),
            "escape" => {
                self.search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.set_query(SharedString::default(), cx);
            }
            "enter" => {
                if let Some(index) = self.cursor {
                    self.pick(index, cx);
                }
            }
            _ => {
                self.cursor = move_cursor(&self.data.rows, self.cursor, direction);
                if let Some(index) = self.cursor {
                    self.scroll.scroll_to_item(
                        index,
                        if direction < 0 {
                            ScrollStrategy::Top
                        } else {
                            ScrollStrategy::Bottom
                        },
                    );
                }
                cx.notify();
            }
        }
    }
}

fn search_placeholder() -> &'static str {
    tr!(zh_tw: "搜尋", zh_cn: "搜索", ja: "検索", en: "Search")
}

fn catalog(state: &AppState, kind: PickerKind) -> &ModelsState {
    match kind {
        PickerKind::Chat { .. } => &state.models,
        PickerKind::Decision => &state.decision_models,
    }
}

fn load_catalog(state: &mut AppState, kind: PickerKind, cx: &mut Context<AppState>) {
    match kind {
        PickerKind::Chat { .. } => state.load_models(cx),
        PickerKind::Decision => state.load_decision_models(cx),
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Filter {
    Favorites,
    All,
    Translators,
    Provider(SharedString),
}

struct FilterItem {
    filter: Filter,
    label: SharedString,
    /// 清單還沒載入時不知道數量。
    count: Option<usize>,
}

/// 側欄在供應商前面的幾項：常用、全部、翻譯服務。
const FIXED_FILTERS: usize = 3;

fn filter_top(index: usize) -> f32 {
    index as f32 * (FILTER_H + FILTER_GAP)
        + if index >= FIXED_FILTERS {
            1. + 2. * SPACE_2 + FILTER_GAP
        } else {
            0.
        }
}

fn provider_counts(models: &[ModelInfo], vision_only: bool) -> (usize, Vec<FilterItem>) {
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for model in models
        .iter()
        .filter(|model| is_available(model, vision_only))
    {
        total += 1;
        if let Some(slug) = provider::slug(&model.id) {
            *counts.entry(slug).or_insert(0) += 1;
        }
    }
    let mut items: Vec<_> = counts
        .into_iter()
        .map(|(slug, count)| FilterItem {
            filter: Filter::Provider(slug.to_owned().into()),
            label: provider::name(slug),
            count: Some(count),
        })
        .collect();
    items.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.label.cmp(&b.label))
    });
    (total, items)
}

fn is_available(model: &ModelInfo, vision_only: bool) -> bool {
    !vision_only || model.vision
}

fn matches_query(name: &str, id: &str, provider_name: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let fields = [
        name.to_lowercase(),
        id.to_lowercase(),
        provider_name.to_lowercase(),
    ];
    words
        .iter()
        .all(|word| fields.iter().any(|field| field.contains(word)))
}

fn filtered_models<'a>(
    models: &'a [ModelInfo],
    vision_only: bool,
    filter: &Filter,
    words: &[String],
) -> Vec<&'a ModelInfo> {
    let mut matches: Vec<_> = models
        .iter()
        .filter(|model| {
            let slug = provider::slug(&model.id);
            is_available(model, vision_only)
                && match filter {
                    Filter::Provider(provider) => slug == Some(provider.as_ref()),
                    _ => true,
                }
                && (words.is_empty()
                    || matches_query(
                        model_info::short_name(&model.name),
                        &model.id,
                        &slug.map(provider::name).unwrap_or_default(),
                        words,
                    ))
        })
        .collect();
    matches.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| {
                model_info::short_name(&a.name)
                    .to_lowercase()
                    .cmp(&model_info::short_name(&b.name).to_lowercase())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

fn custom_id<'a>(query: &'a str, models: &[ModelInfo]) -> Option<&'a str> {
    let id = query.trim();
    (id.contains('/')
        && !id.contains(char::is_whitespace)
        && models.iter().all(|model| model.id != id))
    .then_some(id)
}

/// 清單裡的名稱。
fn row_name<'a>(id: &'a str, model: Option<&'a ModelInfo>) -> &'a str {
    match Translator::from_model(id) {
        Some(translator) => translator.name(),
        None => model.map_or(id, |model| model_info::short_name(&model.name)),
    }
}

/// 符合搜尋的翻譯服務。
fn translator_rows(kind: PickerKind, favorites: &[String], words: &[String]) -> Vec<Row> {
    Translator::ALL
        .into_iter()
        .filter(|translator| {
            let author = provider::slug(translator.id()).map(provider::name).unwrap_or_default();
            let group = format!("{author} {}", model_info::translation_service());
            matches_query(translator.name(), translator.id(), &group, words)
        })
        .map(|translator| {
            let favorite = favorites.iter().any(|id| id == translator.id());
            Row::Model(ModelRow::new(translator.id(), None, kind, favorite))
        })
        .collect()
}

struct ModelRow {
    id: SharedString,
    name: SharedString,
    /// 是翻譯服務，不是模型。
    translator: bool,
    context: String,
    price: String,
    known: bool,
    enabled: bool,
    favorite: bool,
}

impl ModelRow {
    fn new(id: &str, model: Option<&ModelInfo>, kind: PickerKind, favorite: bool) -> Self {
        if Translator::from_model(id).is_some() {
            return Self {
                id: id.to_owned().into(),
                name: row_name(id, None).to_owned().into(),
                translator: true,
                context: String::new(),
                price: model_info::free().into(),
                known: true,
                enabled: true,
                favorite,
            };
        }
        let price = match kind {
            PickerKind::Decision => {
                model_info::price_label(model.and_then(|model| model.prompt_price_per_m))
            }
            PickerKind::Chat { .. } => model.map_or_else(|| UNKNOWN.into(), model_info::price_pair),
        };
        Self {
            id: id.to_owned().into(),
            name: row_name(id, model).to_owned().into(),
            translator: false,
            context: model
                .and_then(|model| model.context_length)
                .map_or_else(|| UNKNOWN.into(), model_info::context_label),
            price,
            known: model.is_some(),
            enabled: model.is_none_or(|model| {
                is_available(
                    model,
                    matches!(kind, PickerKind::Chat { vision_only: true }),
                )
            }),
            favorite,
        }
    }
}

enum Row {
    Model(ModelRow),
    NoneOption,
    Custom(SharedString),
    Skeleton(usize),
}

impl Row {
    // The outer option marks a selectable row; the inner option is the model ID.
    fn selection(&self) -> Option<Option<SharedString>> {
        match self {
            Self::Model(model) if model.enabled => Some(Some(model.id.clone())),
            Self::Custom(id) => Some(Some(id.clone())),
            Self::NoneOption => Some(None),
            _ => None,
        }
    }
}

fn move_cursor(rows: &[Row], current: Option<usize>, step: isize) -> Option<usize> {
    let selectable = |index: &usize| rows[*index].selection().is_some();
    let Some(current) = current else {
        return (0..rows.len()).find(selectable);
    };
    let target = current
        .saturating_add_signed(step)
        .min(rows.len().saturating_sub(1));
    if step < 0 {
        (0..=target)
            .rev()
            .find(selectable)
            .or_else(|| (target..=current).find(selectable))
    } else {
        (target..rows.len())
            .find(selectable)
            .or_else(|| (current..=target).rev().find(selectable))
    }
}

/// 開啟時停在目前選的那一列（直接按 Enter 不會改掉設定）；不在清單裡就停在第一個能選的。
fn initial_cursor(rows: &[Row], current: Option<&str>) -> Option<usize> {
    rows.iter()
        .position(|row| row.selection().is_some_and(|id| id.as_ref().map(SharedString::as_ref) == current))
        .or_else(|| move_cursor(rows, None, 1))
}

enum Body {
    List,
    Failed(String),
    EmptyFavorites,
    Empty,
}

struct PickerData {
    filters: Vec<FilterItem>,
    rows: Vec<Row>,
    body: Body,
}

impl PickerData {
    fn filter_index(&self, filter: &Filter) -> usize {
        self.filters
            .iter()
            .position(|item| &item.filter == filter)
            .unwrap_or(1)
    }

    fn build(state: &AppState, request: &PickerRequest, filter: &Filter, query: &str) -> Self {
        let source = catalog(state, request.kind);
        let models = match source {
            ModelsState::Loaded(models) => models.as_slice(),
            _ => &[],
        };
        let favorites = &state.settings.favorite_models;
        let vision_only = matches!(request.kind, PickerKind::Chat { vision_only: true });
        let is_favorites = *filter == Filter::Favorites;
        let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        let filters = if matches!(request.kind, PickerKind::Chat { .. }) {
            let (total, providers) = provider_counts(models, vision_only);
            let mut filters = vec![
                FilterItem {
                    filter: Filter::Favorites,
                    count: Some(favorites.len()),
                    label: tr!(zh_tw: "常用", zh_cn: "常用", ja: "お気に入り", en: "Favorites")
                        .into(),
                },
                FilterItem {
                    filter: Filter::All,
                    count: matches!(source, ModelsState::Loaded(_)).then_some(total + Translator::ALL.len()),
                    label: tr!(zh_tw: "全部", zh_cn: "全部", ja: "すべて", en: "All").into(),
                },
                FilterItem {
                    filter: Filter::Translators,
                    count: Some(Translator::ALL.len()),
                    label: tr!(zh_tw: "翻譯服務", zh_cn: "翻译服务", ja: "翻訳サービス", en: "Translators").into(),
                },
            ];
            filters.extend(providers);
            filters
        } else {
            Vec::new()
        };

        let mut rows = Vec::new();
        if words.is_empty() && request.none_option.is_some() {
            rows.push(Row::NoneOption);
        }
        let specials = rows.len();
        let mut body = Body::List;
        if is_favorites {
            let by_id: HashMap<_, _> = models
                .iter()
                .map(|model| (model.id.as_str(), model))
                .collect();
            for id in favorites {
                let model = by_id.get(id.as_str()).copied();
                let name = row_name(id, model);
                let author = provider::slug(id).map(provider::name).unwrap_or_default();
                if matches_query(name, id, &author, &words) {
                    rows.push(Row::Model(ModelRow::new(id, model, request.kind, true)));
                }
            }
        } else if *filter == Filter::Translators {
            rows.extend(translator_rows(request.kind, favorites, &words));
        } else {
            if *filter == Filter::All && matches!(request.kind, PickerKind::Chat { .. }) {
                rows.extend(translator_rows(request.kind, favorites, &words));
            }
            match source {
                ModelsState::NotLoaded | ModelsState::Loading => {
                    rows.extend((0..8).map(Row::Skeleton))
                }
                ModelsState::Failed(error) => body = Body::Failed(error.clone()),
                ModelsState::Loaded(_) => {
                    let favored: HashSet<_> = favorites.iter().map(String::as_str).collect();
                    rows.extend(
                        filtered_models(models, vision_only, filter, &words)
                            .into_iter()
                            .map(|model| {
                                Row::Model(ModelRow::new(
                                    &model.id,
                                    Some(model),
                                    request.kind,
                                    favored.contains(model.id.as_str()),
                                ))
                            }),
                    );
                }
            }
        }
        if let Some(id) = custom_id(query, models)
            && !rows
                .iter()
                .any(|row| matches!(row, Row::Model(model) if model.id.as_ref() == id))
        {
            rows.push(Row::Custom(id.to_owned().into()));
        }
        if matches!(body, Body::List) && rows.len() == specials {
            body = if is_favorites && favorites.is_empty() {
                Body::EmptyFavorites
            } else {
                Body::Empty
            };
        }
        Self {
            filters,
            rows,
            body,
        }
    }
}

impl ModelPicker {
    fn is_chat(&self) -> bool {
        matches!(self.request.kind, PickerKind::Chat { .. })
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let title = if self.is_chat() {
            tr!(zh_tw: "選擇模型", zh_cn: "选择模型", ja: "モデルを選択", en: "Select model")
        } else {
            tr!(zh_tw: "選擇決策模型", zh_cn: "选择决策模型", ja: "判定モデルを選択", en: "Select decision model")
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(56.))
            .px(px(SPACE_4))
            .gap(px(SPACE_3))
            .border_b_1()
            .border_color(BORDER)
            .child(
                Btn::new("picker-back")
                    .round()
                    .icon(Icon::ArrowLeft)
                    .tooltip(tr!(zh_tw: "返回", zh_cn: "返回", ja: "戻る", en: "Back"))
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(FS_LG))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(TEXT_STRONG)
                    .child(title),
            )
            .child(
                text_field("picker-search", &self.search, window, cx)
                    .w(px(280.))
                    .flex_none()
                    .child(div().flex_none().child(icon(Icon::Search, 14., TEXT_DIM))),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let items = self.data.filters.iter().enumerate().map(|(index, item)| {
            let selected = self.filter == item.filter;
            let glyph = match &item.filter {
                Filter::Favorites => icon(
                    Icon::Star,
                    16.,
                    if selected { TEXT_STRONG } else { TEXT_DIM },
                )
                .into_any_element(),
                Filter::All => icon(
                    Icon::Cpu,
                    16.,
                    if selected { TEXT_STRONG } else { TEXT_DIM },
                )
                .into_any_element(),
                Filter::Translators => icon(
                    Icon::Languages,
                    16.,
                    if selected { TEXT_STRONG } else { TEXT_DIM },
                )
                .into_any_element(),
                Filter::Provider(slug) => provider_icon(Some(slug), 16., TEXT, &item.label),
            };
            let filter = item.filter.clone();
            div()
                .id(("picker-filter", index))
                .flex()
                .items_center()
                .flex_none()
                .h(px(FILTER_H))
                .px(px(10.))
                .gap(px(SPACE_2))
                .rounded_full()
                .text_size(px(FS_SM))
                .text_color(if selected { TEXT_STRONG } else { TEXT_DIM })
                .when(selected, |d| d.font_weight(WEIGHT_SEMIBOLD))
                .when(!selected, |d| d.hover(|s| s.bg(CONTROL).text_color(TEXT)))
                .active(|s| s.bg(CONTROL_HOVER))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.search.focus_handle(cx));
                    this.set_filter(filter.clone(), cx);
                }))
                .child(
                    div()
                        .size(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(item.label.clone()),
                )
                .children(item.count.map(|count| {
                    mono(
                        div()
                            .flex_none()
                            .text_size(px(FS_XS))
                            .font_weight(WEIGHT_NORMAL)
                            .text_color(TEXT_DIM)
                            .child(count.to_string()),
                    )
                }))
        });
        let mut filters = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(FILTER_GAP))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(self.capsule_top.value()))
                    .h(px(FILTER_H))
                    .rounded_full()
                    .bg(CONTROL_HOVER),
            );
        for (index, item) in items.enumerate() {
            if index == FIXED_FILTERS {
                filters = filters.child(div().h(px(1.)).flex_none().my(px(SPACE_2)).bg(BORDER));
            }
            filters = filters.child(item);
        }
        div()
            .id("picker-sidebar")
            .w(px(184.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(BORDER)
            .p(px(SPACE_2))
            .overflow_y_scroll()
            .child(filters)
    }

    fn render_column_header(&self) -> Div {
        let name = tr!(zh_tw: "模型", zh_cn: "模型", ja: "モデル", en: "Model");
        let context = tr!(zh_tw: "上下文", zh_cn: "上下文", ja: "コンテキスト", en: "Context");
        let price = if self.is_chat() {
            tr!(zh_tw: "價格（每百萬 Token）", zh_cn: "价格（每百万 Token）", ja: "価格（100 万トークン）", en: "Price (per 1M tokens)")
        } else {
            tr!(zh_tw: "輸入價格（每百萬 Token）", zh_cn: "输入价格（每百万 Token）", ja: "入力価格（100 万トークン）", en: "Input price (per 1M tokens)")
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(COLUMN_HEADER_H))
            .px(px(SPACE_4))
            .gap(px(SPACE_3))
            .text_size(px(FS_XS))
            .font_weight(WEIGHT_SEMIBOLD)
            .text_color(TEXT_DIM)
            .border_b_1()
            .border_color(BORDER)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(self.is_chat(), |d| {
                d.child(numeric_column(CONTEXT_W, context))
            })
            .child(numeric_column(PRICE_W, price))
            .when(self.is_chat(), |d| d.child(div().flex_none().w(px(STAR_W))))
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let picker = cx.entity();
        if matches!(self.data.body, Body::List) {
            return uniform_list("picker-list", self.data.rows.len(), move |range, _, cx| {
                let view = picker.read(cx);
                let weak = picker.downgrade();
                range
                    .map(|index| view.render_row(index, &weak))
                    .collect::<Vec<_>>()
            })
            .flex_1()
            .min_h_0()
            .w_full()
            .track_scroll(self.scroll.clone())
            .into_any_element();
        }
        let status = match &self.data.body {
            Body::List => unreachable!(),
            Body::Failed(error) => div().flex().flex_col().items_center().gap(px(SPACE_3)).w_full().max_w(px(420.))
                .child(alert_error(
                    tr!(zh_tw: "無法載入模型清單", zh_cn: "无法加载模型列表", ja: "モデル一覧を読み込めません", en: "Couldn't load models"),
                    error.clone(),
                ))
                .child(
                    Btn::new("picker-retry").icon(Icon::RefreshCw)
                        .label(tr!(zh_tw: "重試", zh_cn: "重试", ja: "再試行", en: "Retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.closing {
                                window.focus(&this.search.focus_handle(cx));
                                let kind = this.request.kind;
                                this.state.update(cx, |state, cx| load_catalog(state, kind, cx));
                            }
                        })),
                ),
            Body::EmptyFavorites => div().text_size(px(FS_SM)).text_color(TEXT_DIM).child(
                tr!(zh_tw: "尚無常用模型", zh_cn: "尚无常用模型", ja: "お気に入りはありません", en: "No favorites"),
            ),
            Body::Empty => div().text_size(px(FS_SM)).text_color(TEXT_DIM).child(
                tr!(zh_tw: "找不到符合的模型", zh_cn: "未找到匹配的模型", ja: "一致するモデルがありません", en: "No matching models"),
            ),
        };
        // 載入失敗或沒有符合的模型時，清單裡只有幾個固定的項目：自訂 ID（最後一個）在下面，其他的在上面。
        // 一樣用 uniform_list 排：一般的版面裡，名稱（只有一行、可以縮短的字）會被排成 0 寬。
        let total = self.data.rows.len();
        let above = total - usize::from(matches!(self.data.rows.last(), Some(Row::Custom(_))));
        let fixed_rows = |id: &'static str, from: usize, to: usize| {
            let picker = picker.clone();
            (to > from).then(|| {
                uniform_list(id, to - from, move |range, _, cx| {
                    let view = picker.read(cx);
                    let weak = picker.downgrade();
                    range.map(|index| view.render_row(from + index, &weak)).collect::<Vec<_>>()
                })
                .flex_none()
                .w_full()
                .h(px(ROW_H * (to - from) as f32))
            })
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .children(fixed_rows("picker-above", 0, above))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .min_h_0()
                    .px(px(SPACE_4))
                    .child(status),
            )
            .children(fixed_rows("picker-below", above, total))
            .into_any_element()
    }

    fn render_row(&self, index: usize, picker: &WeakEntity<Self>) -> AnyElement {
        let row = &self.data.rows[index];
        // 翻譯服務的最後一列和後面的模型之間有一條線。
        let is_translator = |row: &Row| matches!(row, Row::Model(model) if model.translator);
        let ends_translators = self.filter == Filter::All
            && is_translator(row)
            && self.data.rows.get(index + 1).is_some_and(|next| !is_translator(next));
        let (name, subtitle, context, price, glyph, model, selected) = match row {
            Row::Skeleton(index) => return render_skeleton(*index),
            Row::Model(model) => {
                let slug = provider::slug(&model.id);
                let author = slug.map(provider::name).unwrap_or_else(|| model.name.clone());
                (
                    model.name.clone(),
                    if model.translator {
                        Some(model_info::translation_service().into())
                    } else {
                        model.known.then(|| model.id.clone())
                    },
                    model.context.as_str(),
                    model.price.as_str(),
                    provider_icon(slug, 18., if model.enabled { TEXT } else { TEXT_DIM }, &author),
                    Some(model),
                    self.request.current.as_deref() == Some(model.id.as_ref()),
                )
            }
            Row::NoneOption => {
                let (title, subtitle) = self.request.none_option.as_ref().expect("none option row has content");
                (
                    title.clone(),
                    (!subtitle.is_empty()).then(|| subtitle.clone()),
                    "",
                    "",
                    icon(Icon::RotateCcw, 16., TEXT_DIM).into_any_element(),
                    None,
                    self.request.current.is_none(),
                )
            }
            Row::Custom(id) => (
                tr!(zh_tw: "使用自訂模型 ID", zh_cn: "使用自定义模型 ID", ja: "カスタムモデル ID を使用", en: "Use custom model ID").into(),
                Some(id.clone()),
                "",
                "",
                icon(Icon::Plus, 16., TEXT_DIM).into_any_element(),
                None,
                self.request.current.as_deref() == Some(id.as_ref()),
            ),
        };
        let enabled = model.is_none_or(|model| model.enabled);
        let cursor = self.cursor == Some(index);
        let target = picker.clone();
        div().id(("picker-row", index)).relative().flex().items_center().flex_none().w_full()
            .h(px(ROW_H)).px(px(SPACE_4)).gap(px(SPACE_3))
            .when(ends_translators, |d| d.border_b_1().border_color(BORDER))
            .when(cursor, |d| d.bg(CONTROL).child(
                div().absolute().top_0().left_0().right_0().bottom_0().border_1().border_color(BORDER_STRONG),
            ))
            .when(!cursor && selected, |d| d.bg(CONTROL_HOVER))
            .when(enabled, |d| d.cursor_pointer()
                .when(!cursor, |d| d.hover(|s| s.bg(CONTROL)))
                .active(|s| s.bg(CONTROL_HOVER))
                .on_click(move |_, _, cx| {
                    let _ = target.update(cx, |this, cx| this.pick(index, cx));
                }))
            .child(div().flex().flex_1().min_w_0().items_center().gap(px(SPACE_3))
                .child(icon_frame(glyph))
                .child(
                    div().flex().flex_col().flex_1().min_w_0()
                        .child(div().flex().items_center().gap(px(SPACE_2))
                            .child(div().min_w_0().child(
                                div().w_full().text_ellipsis().line_clamp(1).text_size(px(FS_MD)).font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(if enabled { TEXT_STRONG } else { TEXT_DIM }).child(name),
                            ))
                            .when(selected, |d| d.child(div().flex_none().child(icon(Icon::Check, 14., PRIMARY)))))
                        .children(subtitle.map(|text| {
                            let line = div().w_full().text_ellipsis().line_clamp(1).text_size(px(FS_XS)).text_color(TEXT_DIM).child(text);
                            // 模型代號用等寬字。
                            if is_translator(row) { line } else { mono(line) }
                        })),
                ))
            .map(|d| if enabled {
                d.when(self.is_chat(), |d| d.child(model_number(CONTEXT_W, context)))
                    .child(model_number(PRICE_W, price))
            } else {
                // 不能選的模型不需要價格，標記放在那兩欄，窄視窗才不會擠掉名稱。
                d.child(div().flex().flex_none().justify_end().w(px(CONTEXT_W + SPACE_3 + PRICE_W)).child(badge(
                    tr!(zh_tw: "不支援影像", zh_cn: "不支持图像", ja: "画像非対応", en: "No image input"),
                    BadgeKind::Quiet,
                )))
            })
            .when(self.is_chat(), |d| d.child(div().flex_none().w(px(STAR_W))
                .children(model.map(|model| self.render_star(model, picker)))))
            .into_any_element()
    }

    fn render_star(&self, model: &ModelRow, picker: &WeakEntity<Self>) -> Stateful<Div> {
        let id = model.id.clone();
        let target = picker.clone();
        let (glyph, tooltip) = if model.favorite {
            (
                Icon::StarFilled,
                tr!(zh_tw: "移除常用", zh_cn: "移除常用", ja: "お気に入りから削除", en: "Remove from favorites"),
            )
        } else {
            (
                Icon::Star,
                tr!(zh_tw: "加入常用", zh_cn: "加入常用", ja: "お気に入りに追加", en: "Add to favorites"),
            )
        };
        let scale = self
            .star_bounce
            .as_ref()
            .filter(|(id, _)| model.favorite && id == &model.id)
            .map_or(1., |(_, at)| {
                let t = anim::progress(*at, Duration::ZERO, anim::PILL_BOUNCE);
                let bounce = 1. - (2. * t - 1.).abs();
                1. + 0.25 * anim::ease_out(bounce)
            });
        div()
            .id("picker-star")
            .group("picker-star")
            .size(px(STAR_W))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(CONTROL_HOVER))
            .active(|s| s.bg(CONTROL))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::element(move |_, _| sans(div()).child(tooltip))
                    .build(window, cx)
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = target.update(cx, |this, cx| {
                    window.focus(&this.search.focus_handle(cx));
                    this.toggle_favorite(id.clone(), cx);
                });
            })
            .child(
                icon(glyph, 16., if model.favorite { ACCENT } else { TEXT_DIM })
                    .group_hover("picker-star", |s| s.text_color(ACCENT))
                    .with_transformation(Transformation::scale(size(scale, scale))),
            )
    }
}

fn numeric_column(width: f32, text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .w(px(width))
        .text_right()
        .truncate()
        .child(text.into())
}

fn model_number(width: f32, text: &str) -> Div {
    mono(
        numeric_column(width, text.to_owned())
            .text_size(px(FS_XS))
            .text_color(TEXT_DIM),
    )
}

fn provider_icon(slug: Option<&str>, extent: f32, color: Rgba, name: &str) -> AnyElement {
    match slug.and_then(provider::logo) {
        Some(path) => svg()
            .path(path)
            .size(px(extent))
            .text_color(color)
            .into_any_element(),
        None => div()
            .text_size(px(FS_SM))
            .font_weight(WEIGHT_SEMIBOLD)
            .text_color(TEXT_DIM)
            .child(
                name.chars()
                    .next()
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
            )
            .into_any_element(),
    }
}

fn icon_frame(glyph: impl IntoElement) -> Div {
    div()
        .size(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(CONTROL)
        .child(glyph)
}

fn render_skeleton(index: usize) -> AnyElement {
    let phase = index as f32 * 0.07;
    div()
        .flex()
        .items_center()
        .flex_none()
        .w_full()
        .h(px(ROW_H))
        .px(px(SPACE_4))
        .gap(px(SPACE_3))
        .child(icon_frame(div()))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(SPACE_2))
                .child(skeleton_line(
                    ("picker-skeleton-name", index),
                    relative(0.40),
                    phase,
                ))
                .child(skeleton_line(
                    ("picker-skeleton-id", index),
                    relative(0.28),
                    phase,
                )),
        )
        .into_any_element()
}

impl Render for ModelPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .star_bounce
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= anim::dur(anim::PILL_BOUNCE))
        {
            self.star_bounce = None;
        }
        if self.opacity.is_animating()
            || self.offset.is_animating()
            || self.capsule_top.is_animating()
            || self.list_opacity.is_animating()
            || self.star_bounce.is_some()
        {
            window.request_animation_frame();
        }
        let offset = px(self.offset.value());
        let sidebar = self.is_chat().then(|| self.render_sidebar(cx));
        let body = self.render_body(cx);
        let header = self.render_header(window, cx);
        sans(div())
            .id("model-picker")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(BG)
            .occlude()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.search.focus_handle(cx));
                    window.prevent_default();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(offset)
                    .bottom(-offset)
                    .left_0()
                    .right_0()
                    .opacity(self.opacity.value())
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div().flex().flex_1().min_h_0().children(sidebar).child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .child(self.render_column_header())
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_h_0()
                                        .opacity(self.list_opacity.value())
                                        .child(body),
                                ),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Filter, ModelInfo, ModelRow, PickerKind, Row, custom_id, filtered_models, initial_cursor,
        matches_query, move_cursor, provider_counts, translator_rows,
    };
    use st_config::Translator;
    use st_i18n::Lang;

    fn model(id: &str, name: &str, created: Option<u64>, vision: bool) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: name.into(),
            context_length: None,
            created,
            prompt_price_per_m: None,
            completion_price_per_m: None,
            vision,
            reasoning: None,
        }
    }

    #[test]
    fn requires_every_search_word_across_name_id_and_provider() {
        let query = |value: &str| {
            value
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        };
        let matches = |words: &str| {
            matches_query(
                "Vision Fast",
                "acme/model-new",
                "Open Research",
                &query(words),
            )
        };
        assert!(matches(" \tFAST RESEARCH new  "));
        assert!(matches("acme"));
        assert!(!matches("fast unknown"));
    }

    #[test]
    fn sorts_by_latest_then_name_and_filters_by_provider_and_vision() {
        let models = [
            model("alpha/old", "A", None, true),
            model("alpha/zebra", "Alpha: Zebra", Some(3), true),
            model("other/text", "Other: Text", Some(4), false),
            model("alpha/beta", "Alpha: Beta", Some(3), true),
            model("other/alpha", "Other: Alpha", Some(4), true),
        ];
        let all = filtered_models(&models, true, &Filter::All, &[]);
        let ids: Vec<_> = all.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(
            ids,
            ["other/alpha", "alpha/beta", "alpha/zebra", "alpha/old"]
        );
        let one = filtered_models(
            &models,
            false,
            &Filter::Provider("alpha".into()),
            &["beta".into()],
        );
        assert_eq!(one, [&models[3]]);
    }

    #[test]
    fn sidebar_counts_eligible_models_and_breaks_ties_by_provider_name() {
        let models = [
            model("zeta/text", "Text", None, false),
            model("zeta/vision", "Vision", None, true),
            model("gamma/vision", "Vision", None, true),
            model("beta/text", "Text", None, false),
            model("~beta/vision", "Vision", None, true),
        ];
        let summarize = |vision_only| {
            let (total, providers) = provider_counts(&models, vision_only);
            (
                total,
                providers
                    .into_iter()
                    .map(|item| (item.label.to_string(), item.count.unwrap()))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            summarize(false),
            (
                5,
                vec![("Beta".into(), 2), ("Zeta".into(), 2), ("Gamma".into(), 1)]
            )
        );
        assert_eq!(
            summarize(true),
            (
                3,
                vec![("Beta".into(), 1), ("Gamma".into(), 1), ("Zeta".into(), 1)]
            )
        );
    }

    #[test]
    fn custom_id_requires_a_slash_and_no_spaces_and_is_not_in_the_catalog() {
        let models = [model("alpha/known", "Known", None, false)];
        assert_eq!(
            custom_id("  alpha/custom:free \t", &models),
            Some("alpha/custom:free")
        );
        for query in [
            "alpha/known",
            "alpha/white space",
            "alpha/\twhite",
            "no-slash",
            "  ",
        ] {
            assert_eq!(custom_id(query, &models), None);
        }
    }

    #[test]
    fn keyboard_steps_and_pages_skip_disabled_rows_and_stop_at_ends() {
        let disabled = || {
            Row::Model(ModelRow::new(
                "example/text",
                Some(&model("example/text", "Example", None, false)),
                PickerKind::Chat { vision_only: true },
                true,
            ))
        };
        let rows = [
            Row::Skeleton(0),
            Row::NoneOption,
            disabled(),
            Row::Custom("example/a".into()),
            Row::Custom("example/b".into()),
            Row::Custom("example/c".into()),
            disabled(),
        ];
        assert_eq!(move_cursor(&[], None, 1), None);
        assert_eq!(move_cursor(&rows, None, 1), Some(1));
        assert_eq!(move_cursor(&rows, Some(1), -1), Some(1));
        assert_eq!(move_cursor(&rows, Some(1), 1), Some(3));
        assert_eq!(move_cursor(&rows, Some(1), 3), Some(4));
        assert_eq!(move_cursor(&rows, Some(5), -3), Some(1));
        assert_eq!(move_cursor(&rows, Some(5), 3), Some(5));
    }

    #[test]
    fn translators_are_always_selectable_free_and_searchable() {
        st_i18n::scoped(Lang::ZhTw, || {
            // 送截圖的情況也選得到。
            let kind = PickerKind::Chat { vision_only: true };
            let rows = |favorites: &[String], words: &[&str]| {
                let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
                translator_rows(kind, favorites, &words)
            };
            let all = rows(&[Translator::Microsoft.id().into()], &[]);
            let ids: Vec<_> = all.iter().map(|row| row.selection().flatten().unwrap().to_string()).collect();
            assert_eq!(ids, Translator::ALL.map(|t| t.id().to_string()));
            let Row::Model(microsoft) = &all[1] else { panic!() };
            assert_eq!((microsoft.name.as_ref(), microsoft.price.as_str()), ("Microsoft 翻譯", "免費"));
            assert!(microsoft.enabled && microsoft.favorite);

            assert_eq!(rows(&[], &["google"]).len(), 1);
            assert_eq!(rows(&[], &["翻譯"]).len(), 2);
            assert_eq!(rows(&[], &["翻譯服務", "microsoft"]).len(), 1);
            assert!(rows(&[], &["gemini"]).is_empty());
        });
    }

    #[test]
    fn opens_on_the_current_choice() {
        let rows = [
            Row::NoneOption,
            Row::Custom("example/a".into()),
            Row::Custom("example/b".into()),
        ];
        assert_eq!(initial_cursor(&rows, Some("example/b")), Some(2));
        assert_eq!(initial_cursor(&rows, None), Some(0));
        assert_eq!(initial_cursor(&rows, Some("example/missing")), Some(0));
        assert_eq!(initial_cursor(&rows[1..], None), Some(0));
        assert_eq!(initial_cursor(&[], None), None);
    }
}
