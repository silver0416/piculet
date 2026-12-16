//! 「覆蓋原文」的狀態：畫面上每一塊原文的位置、取樣到的顏色與譯文。
//!
//! 位置與顏色由本機辨識和 st-overlay 算出來，模型只負責按編號翻譯文字。單次擷取和連續翻譯的即時蓋字用同一套
//! 資料與繪製；連續翻譯的每一句由 `watch.rs` 用那一句的畫面與行框建立，什麼時候蓋、什麼時候收也由它決定。

// 覆蓋層的畫面接上之前，有幾個給它用的方法還沒有人呼叫。
#![allow(dead_code)]

use st_overlay::NumberedParser;

/// 畫面和擷取時相比，有這個比例以上的格子變了，覆蓋的譯文就不再對得上位置。
const SCREEN_CHANGE: f32 = 0.08;

use super::*;

/// 一次擷取的覆蓋內容。
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// 實際擷取到的範圍（實體螢幕像素）。各塊的座標相對於它的左上角，單位同樣是實體像素。
    pub rect: ScreenRect,
    /// 依閱讀順序。
    pub blocks: Vec<OverlayBlock>,
    /// 使用者切到看原文：覆蓋層先收起來。
    pub showing_original: bool,
}

/// 畫面上的一塊文字（一行，或合併成一段的幾行）。
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayBlock {
    /// 要蓋住的範圍：原文的筆畫加上少量邊緣。
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 取樣到的底色（RGB）。色塊一律不透明。
    pub background: [u8; 3],
    /// 取樣到的字色（RGB）；和底色的對比不足時已經換成近黑或近白。
    pub foreground: [u8; 3],
    /// 原文的字高（實體像素）。譯文放不下時由畫面縮小。
    pub font_px: f32,
    pub bold: bool,
    pub align: OverlayAlign,
    /// 這一塊合併了幾行原文。
    pub lines: u32,
    pub source: String,
    /// None＝還沒譯好（或這一塊失敗了）：保持原文，不蓋。
    pub translation: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayAlign {
    #[default]
    Start,
    Center,
    End,
}

impl From<st_overlay::Align> for OverlayAlign {
    fn from(align: st_overlay::Align) -> Self {
        match align {
            st_overlay::Align::Start => OverlayAlign::Start,
            st_overlay::Align::Center => OverlayAlign::Center,
            st_overlay::Align::End => OverlayAlign::End,
        }
    }
}

/// 一次覆蓋原文在送出與接收時的工作資料（不給畫面看）。
#[derive(Default)]
pub(super) struct Work {
    /// 模型串流回來的 `[編號] 譯文`，收完整一行才交出來。
    parser: Option<NumberedParser>,
    /// 盯著擷取範圍：畫面變了就通知。
    screen: Option<ScreenWatch>,
    _screen_task: Option<Task<()>>,
}

impl Work {
    /// 正在接收模型按編號回來的譯文。
    pub(super) fn receiving(&self) -> bool {
        self.parser.is_some()
    }
}

struct ScreenWatch(Option<st_watch::ChangeWatch>);

impl Drop for ScreenWatch {
    fn drop(&mut self) {
        // 停止要等監看執行緒收尾：不在主執行緒上等。
        if let Some(watch) = self.0.take() {
            let _ = std::thread::Builder::new().name("overlay-watch-stop".into()).spawn(move || watch.stop());
        }
    }
}

/// 模型回了東西，但沒有一行對得上編號。
pub(super) fn unusable_reply() -> &'static str {
    tr!(
        zh_tw: "模型未依格式回覆，無法對應到畫面上的文字",
        zh_cn: "模型未按格式回复，无法对应到画面上的文字",
        ja: "モデルの応答が形式に合わず、画面上のテキストに対応付けられません",
        en: "The model's reply didn't follow the format, so it can't be matched to the text on screen",
    )
}

impl Session {
    /// 把模型新送來的片段交給解析器（`None`＝串流結束，交出最後一行），收完整的行填進對應的塊。
    /// `text` 同步成目前所有譯文，複製與歷史紀錄看到的就是它。
    pub(super) fn fill_overlay(&mut self, delta: Option<&str>) {
        let Some(parser) = self.overlay_work.parser.as_mut() else { return };
        let lines = match delta {
            Some(delta) => parser.push(delta),
            None => parser.finish(),
        };
        if delta.is_none() {
            self.overlay_work.parser = None;
        }
        let Some(overlay) = self.overlay.as_mut() else { return };
        if lines.is_empty() {
            return;
        }
        for (index, translation) in lines {
            if let Some(block) = overlay.blocks.get_mut(index) {
                block.translation = Some(translation);
            }
        }
        self.text = overlay.text();
    }

    /// 連續翻譯遇到這一輪翻過的同一句：直接用記得的譯文。覆蓋原文只有一塊時才會走到這裡（`reusable`）。
    pub(super) fn fill_cached(&mut self, text: String) {
        match self.overlay.as_mut() {
            Some(overlay) => {
                if let Some(block) = overlay.blocks.first_mut() {
                    block.translation = Some(text);
                }
                self.text = overlay.text();
            }
            None => self.text = text,
        }
    }
}

impl Overlay {
    pub(super) fn new(rect: ScreenRect, blocks: Vec<st_overlay::Block>) -> Self {
        let blocks = blocks
            .into_iter()
            .map(|b| OverlayBlock {
                x: b.x,
                y: b.y,
                width: b.width,
                height: b.height,
                background: b.background,
                foreground: b.foreground,
                font_px: b.font_px,
                bold: b.bold,
                align: b.align.into(),
                lines: b.lines.max(1),
                source: b.text,
                translation: None,
            })
            .collect();
        Self { rect, blocks, showing_original: false }
    }

    /// 同樣的位置與顏色，譯文清空（重新翻譯用）。
    pub(super) fn cleared(&self) -> Self {
        let mut overlay = self.clone();
        overlay.showing_original = false;
        for block in &mut overlay.blocks {
            block.translation = None;
        }
        overlay
    }

    /// 送出去的文字：每塊一行 `[編號] 原文`。
    fn numbered(&self) -> String {
        let mut out = String::new();
        for (index, block) in self.blocks.iter().enumerate() {
            let source = block.source.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push_str(&format!("[{}] {source}\n", index + 1));
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// 已經譯好幾塊。
    pub fn translated(&self) -> usize {
        self.blocks.iter().filter(|b| b.translation.is_some()).count()
    }

    /// 全部譯文，依閱讀順序、一塊一段（給「複製」與「在視窗開啟」）。
    pub fn text(&self) -> String {
        let done = self.blocks.iter().filter_map(|b| b.translation.as_deref());
        done.map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

impl AppState {
    /// 覆蓋原文的請求：每一塊一行送出去。這個顯示方式固定只做翻譯，不用使用者選的提示詞。
    pub(super) fn start_overlay_request(&mut self, id: u64, cx: &mut Context<Self>) {
        // 模型翻譯時，這個應用程式用的記憶專案裡出現在畫面上的術語與角色也帶上。
        // 連續翻譯送出的一句已經帶好這一輪的前文與回想（和字幕模式一樣），不再另外找。
        let memory = self
            .current
            .as_ref()
            .filter(|s| s.id == id && !s.continuous && Translator::from_model(&s.model).is_none())
            .and_then(|s| Some((s.project.as_deref()?, s.overlay.as_ref()?)))
            .and_then(|(project, overlay)| {
                let text = overlay.blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>().join("\n");
                self.recall_for_capture(project, &text)
            });
        let settings = &self.settings;
        let target = settings.target_language.trim().to_string();
        let lang = st_i18n::current();
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        let Some(overlay) = s.overlay.as_ref() else { return };

        if let Some(translator) = Translator::from_model(&s.model) {
            let Some(language) = st_translate::Language::parse(&target) else {
                let message = unsupported_target(translator, &target);
                return self.fail(id, message, cx);
            };
            let preferred = match translator {
                Translator::Google => st_translate::Provider::Google,
                Translator::Microsoft => st_translate::Provider::Microsoft,
            };
            let sources: Vec<String> = overlay.blocks.iter().map(|b| b.source.clone()).collect();
            let cancel = s.cancel.clone();
            let (tx, rx) = async_channel::bounded(1);
            std::thread::Builder::new()
                .name(format!("translate-{id}"))
                .spawn(move || {
                    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
                    let _ = tx.send_blocking(st_translate::translate(preferred, &sources, &language, &cancel));
                })
                .ok();
            s.task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                if let Ok(result) = rx.recv().await {
                    this.update(cx, |this, cx| this.on_overlay_translated(id, result, cx)).ok();
                }
            }));
            return;
        }

        let (context, memory) = match s.continuous {
            true => (s.context.clone(), s.memory.clone()),
            false => (None, memory),
        };
        let mut system_prompt = st_config::text_system_prompt(lang).to_string();
        if context.is_some() {
            system_prompt.push_str(st_config::context_system_note(lang));
        }
        if memory.is_some() {
            system_prompt.push_str(st_config::memory_system_note(lang));
        }
        let reasoning_effort = resolve_effort(settings.reasoning_effort, find_model(&self.models, &s.model));
        let req = ChatRequest {
            api_key: settings.api_key.trim().to_string(),
            model: s.model.clone(),
            system_prompt,
            user_prompt: st_config::overlay_prompt(lang, &target),
            image: None,
            screen_text: Some(overlay.numbered()),
            context,
            memory,
            max_tokens: Some(max_tokens_for(reasoning_effort.as_deref())),
            temperature: Some(0.2),
            reasoning_effort,
        };
        s.overlay_work.parser = Some(NumberedParser::new(overlay.blocks.len()));
        self.spawn_chat(id, req, cx);
    }

    fn on_overlay_translated(
        &mut self,
        id: u64,
        result: Result<Vec<st_translate::Translated>, st_translate::TranslateError>,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
        if !s.phase.is_busy() {
            return;
        }
        let translated = match result {
            Ok(translated) => translated,
            Err(st_translate::TranslateError::Cancelled) => return,
            Err(e) => return self.fail(id, e.to_string(), cx),
        };
        let Some(overlay) = s.overlay.as_mut() else { return };
        if let Some(first) = translated.first() {
            // 選的服務不通時會自動改用另一家：顯示實際翻譯的那一家。
            s.model = match first.provider {
                st_translate::Provider::Google => Translator::Google,
                st_translate::Provider::Microsoft => Translator::Microsoft,
            }
            .id()
            .to_string();
        }
        for (block, item) in overlay.blocks.iter_mut().zip(translated) {
            block.translation = Some(item.text).filter(|t| !t.trim().is_empty());
        }
        s.text = overlay.text();
        log::info!("覆蓋原文：{}／{} 塊已翻譯、{} ms", overlay.translated(), overlay.blocks.len(), s.elapsed().as_millis());
        s.first_token_at = Some(Instant::now());
        s.phase = Phase::Done;
        s.finished_at = Some(Instant::now());
        s.task = None;
        // 連續翻譯的一句：記下來當之後的前文與快取。
        self.remember_line(id, cx);
        cx.emit(AppEvent::SessionFinished { id });
        cx.notify();
    }

    /// 覆蓋層出現後盯著擷取範圍：底下的畫面換了，譯文就不該繼續留在原來的位置。
    /// 只有單次擷取會用：連續翻譯什麼時候換、什麼時候收由監看決定（`watch.rs` 的 `Cover`）。
    pub(super) fn watch_overlay_screen(&mut self, id: u64, cx: &mut Context<Self>) {
        // 除錯時允許擷取自己的視窗：覆蓋層自己就會被當成畫面變了。
        if std::env::var_os("PICULET_ALLOW_CAPTURE").is_some() {
            return;
        }
        let Some(s) = self.current.as_mut().filter(|s| s.id == id && !s.continuous) else { return };
        let Some(rect) = s.overlay.as_ref().map(|o| o.rect) else { return };
        let (tx, rx) = async_channel::bounded(1);
        let watch = st_watch::watch_for_change(rect, SCREEN_CHANGE, move || {
            let _ = tx.send_blocking(());
        });
        match watch {
            Ok(watch) => {
                s.overlay_work.screen = Some(ScreenWatch(Some(watch)));
                s.overlay_work._screen_task = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    if rx.recv().await.is_ok() {
                        log::info!("覆蓋原文：畫面變了");
                        this.update(cx, |this, cx| this.close_overlay(id, cx)).ok();
                    }
                }));
            }
            Err(e) => log::warn!("覆蓋原文：無法監看畫面變動：{e}"),
        }
    }

    /// 收起這一次的覆蓋層（畫面變了，或使用者關掉）：還在翻就停止。`id` 不是目前這一筆時不做事。
    pub fn close_overlay(&mut self, id: u64, cx: &mut Context<Self>) {
        // 還在擷取或辨識時還沒有覆蓋內容，一樣要停：不然辨識完還是會送出去翻。
        let ours = |s: &&mut Session| s.id == id && (s.overlay.is_some() || s.display_mode == DisplayMode::Overlay);
        let Some(s) = self.current.as_mut().filter(ours) else { return };
        s.overlay_work = Work::default();
        log::info!("覆蓋原文：收起");
        if s.phase.is_busy() {
            self.cancel(cx);
        }
        cx.emit(AppEvent::OverlayClosed { id });
        cx.notify();
    }

    /// 覆蓋層上切換看原文／看譯文。
    pub fn toggle_overlay_original(&mut self, cx: &mut Context<Self>) {
        if let Some(overlay) = self.current.as_mut().and_then(|s| s.overlay.as_mut()) {
            overlay.showing_original = !overlay.showing_original;
            cx.notify();
        }
    }

    /// 預覽用：設定目前這筆的覆蓋內容。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_overlay(&mut self, overlay: Option<Overlay>, cx: &mut Context<Self>) {
        if let Some(s) = self.current.as_mut() {
            s.overlay = overlay;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(source: &str, translation: Option<&str>) -> OverlayBlock {
        OverlayBlock {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            background: [0, 0, 0],
            foreground: [255, 255, 255],
            font_px: 10.0,
            bold: false,
            align: OverlayAlign::Start,
            lines: 1,
            source: source.into(),
            translation: translation.map(str::to_string),
        }
    }

    #[test]
    fn numbered_text_is_one_line_per_block() {
        let overlay = Overlay {
            rect: ScreenRect { x: 0, y: 0, width: 100, height: 100 },
            blocks: vec![block("第一\n行", None), block("second  block", Some("x"))],
            showing_original: true,
        };
        assert_eq!(overlay.numbered(), "[1] 第一 行\n[2] second block");
        let cleared = overlay.cleared();
        assert!(!cleared.showing_original);
        assert_eq!(cleared.translated(), 0);
        assert_eq!(cleared.blocks[1].source, "second  block");
    }

    #[test]
    fn text_joins_finished_blocks_in_order() {
        let overlay = Overlay {
            rect: ScreenRect { x: 0, y: 0, width: 100, height: 100 },
            blocks: vec![block("a", Some(" 甲 ")), block("b", None), block("c", Some("丙")), block("d", Some(" "))],
            showing_original: false,
        };
        assert_eq!(overlay.translated(), 3);
        assert_eq!(overlay.text(), "甲\n\n丙");
    }
}
