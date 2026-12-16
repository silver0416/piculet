//! 連續翻譯：監看一個自訂快捷鍵的固定範圍，畫面上的文字換了就送出。
//!
//! 監看與本機辨識在 st-watch。這裡決定每一句什麼時候送、要不要送，以及帶哪些前文給模型。

use std::collections::{HashMap, VecDeque};

use st_watch::{Utterance, WatchEvent, WatchHandle, WatchOptions};

use super::*;

/// 兩次送出至少隔這麼久。使用者快速按過好幾句時，只送最後停下來的那一句。
const MIN_SEND_INTERVAL: Duration = Duration::from_millis(750);
/// 一小時內最多送出幾次。畫面一直變動（誤把影片圈進範圍）時不會無止盡地花錢。
const HOURLY_LIMIT: usize = 600;
const HOUR: Duration = Duration::from_secs(3600);
/// 帶給模型的前文最多幾句、總共幾個字。滿了就丟掉較舊的一半，而不是每句往前滑一格：
/// 前文的開頭維持不變，模型供應商的提示詞快取才用得上。
const CONTEXT_LINES: usize = 16;
const CONTEXT_CHARS: usize = 4000;
/// 記住幾句譯文。同一句再出現（回想、重看）時直接顯示，不再送出。
const CACHE_LINES: usize = 256;
/// 每翻完這麼多句，請模型從最近的台詞更新一次這個應用程式的翻譯記憶。
const EXTRACT_EVERY: usize = 8;

/// 連續翻譯目前的狀態（給畫面顯示）。
#[derive(Clone, Debug, PartialEq)]
pub struct WatchStatus {
    /// 正在監看的自訂快捷鍵（`Shortcut::id`）。
    pub shortcut_id: String,
    /// 譯文顯示在哪裡（開始時的設定）。
    pub display_mode: DisplayMode,
    /// 監看範圍所在的螢幕（字幕定位用）。
    pub monitor: Option<MonitorInfo>,
    /// 開始監看時在前景的應用程式（執行檔名）；認不出來時是空字串。換記憶專案時對照的就是它。
    pub app: String,
    /// 翻譯記憶用的是哪個記憶專案（[`Settings::memory_project`]）；沒有在用記憶時是 None。
    pub project: Option<String>,
    /// 暫時擷取不到畫面時的原因（目前介面語言，可直接顯示）；正常監看時是 None。
    pub paused: Option<String>,
    /// 開始到現在出現過幾句。
    pub lines: u64,
    /// 這一輪是不是自己找出字幕（開始時的 [`Shortcut::find_subtitles`]；監看途中改了下一次開始才生效）。
    pub find_subtitles: bool,
}

pub(super) struct Watch {
    status: WatchStatus,
    generation: u64,
    rect: ScreenRect,
    /// 監看執行緒；還在啟動時是 None。
    handle: Option<WatchHandle>,
    _events: Task<()>,
    /// 等送出間隔過了再送 `pending`。
    timer: Option<Task<()>>,
    pending: Option<Heard>,
    last_sent: Option<Instant>,
    sent: VecDeque<Instant>,
    /// 畫面上那一句對應的 Session。
    active: Option<Active>,
    /// 用覆蓋原文顯示時，畫面上該蓋哪一份譯文。
    cover: Cover,
    memory: Memory,
    /// 開始監看時那個應用程式的視窗標題，換記憶專案時一起記進新的專案。
    title: String,
    /// 這個記憶專案的翻譯記憶（跨次啟動保留）；不使用記憶或不存檔時是 None。
    profile: Option<Remembered>,
}

/// 長期的翻譯記憶，和它存在哪裡。
struct Remembered {
    store: st_memory::Store,
    profile: st_memory::Profile,
    /// 上次更新之後又翻完幾句。
    since_update: usize,
    /// 正在請模型更新；停止監看時一起取消。
    updating: Option<(Arc<AtomicBool>, Task<()>)>,
    dirty: bool,
}

impl Remembered {
    fn save(&mut self) {
        if std::mem::take(&mut self.dirty)
            && let Err(e) = self.store.save(&self.profile)
        {
            log::warn!("翻譯記憶寫入失敗：{e}");
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

struct Active {
    session: u64,
    seq: u64,
    source: String,
}

/// 收到的一句，加上覆蓋原文要用的各塊位置與顏色（不是用覆蓋原文顯示時是 None）。
struct Heard {
    utterance: Utterance,
    blocks: Option<Vec<st_overlay::Block>>,
}

/// 用那一句辨識時的原始畫面與各行外框，算出覆蓋原文的各塊（和單次擷取同一套）。
///
/// 所有視窗都設了不被擷取，監看看到的是覆蓋層底下的原文，不會讀到自己蓋上去的譯文。設了
/// `PICULET_ALLOW_CAPTURE`（拍示範圖用）時這個保護關掉了，監看會讀到自己蓋上去的譯文，當成新的一句：
/// 這是除錯用的設定，不另外處理。
fn overlay_blocks(utterance: &Utterance) -> Vec<st_overlay::Block> {
    let frame = &utterance.original_frame;
    let image = st_overlay::Image { width: frame.width, height: frame.height, bgra: &frame.data };
    st_overlay::analyze(&image, &utterance.lines, &st_overlay::Options::default())
}

/// 記得的譯文能不能直接用、不送出。覆蓋原文要每一塊各自的譯文，只有一塊時才用得上；`blocks` 是 None＝不是覆蓋原文。
fn reusable(cached: Option<&str>, blocks: Option<usize>) -> Option<&str> {
    cached.filter(|_| blocks.is_none_or(|n| n == 1))
}

/// 連續翻譯用覆蓋原文時，畫面上該蓋哪一份譯文。
///
/// - 新的一句出現：上一句的覆蓋立刻收掉（底下的原文已經不是那一句了），新的譯文回來再蓋上去。
/// - 同一句的補完：舊的覆蓋先留著，新的譯文回來才換掉。
/// - 文字從畫面上消失：收掉。停止監看時整個 [`Watch`] 都不在了，一樣不蓋（[`live_shown`]）。
#[derive(Default)]
struct Cover {
    /// 畫面上現在是哪一句（最後收到的）；文字從畫面上消失後是 None。
    on_screen: Option<u64>,
    /// 同一句補完後重送：新的譯文回來之前，先蓋著上一版。
    held: Option<(u64, Overlay)>,
}

impl Cover {
    /// 收到一句。換了一句（seq 變了）回傳 true：畫面上要重畫。
    fn arrive(&mut self, seq: u64) -> bool {
        if self.on_screen == Some(seq) {
            return false;
        }
        self.on_screen = Some(seq);
        self.held = self.held.take().filter(|(held, _)| *held == seq);
        true
    }

    /// 第 `seq` 句從畫面上消失。是畫面上那一句才回傳 true。
    fn clear(&mut self, seq: u64) -> bool {
        if self.on_screen != Some(seq) {
            return false;
        }
        self.on_screen = None;
        self.held = None;
        true
    }

    /// 同一句的補完要重送，上一版（`overlay`）要被換掉：有譯文就先留著。沒有譯文的不取代更早留著的那一版。
    fn hold(&mut self, seq: u64, overlay: Option<Overlay>) {
        if let Some(overlay) = overlay.filter(|o| o.translated() > 0) {
            self.held = Some((seq, overlay));
        }
    }

    /// 第 `seq` 句的 `overlay` 現在要不要蓋、蓋哪一份。
    fn shown<'a>(&'a self, seq: u64, overlay: &'a Overlay) -> Option<&'a Overlay> {
        if self.on_screen != Some(seq) {
            return None;
        }
        let held = self.held.as_ref().filter(|(held, _)| *held == seq).map(|(_, o)| o);
        match held {
            Some(held) if overlay.translated() == 0 => Some(held),
            _ => Some(overlay),
        }
    }
}

/// 連續翻譯送出的那一筆（第 `seq` 句；不是畫面上那一輪的句子是 None）現在要蓋什麼。
/// `cover` 是 None＝已經停止監看：一律不蓋。
fn live_shown<'a>(cover: Option<&'a Cover>, seq: Option<u64>, overlay: &'a Overlay) -> Option<&'a Overlay> {
    cover?.shown(seq?, overlay)
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(remembered) = self.profile.as_mut() {
            if let Some((cancel, _)) = remembered.updating.take() {
                cancel.store(true, Ordering::SeqCst);
            }
            remembered.save();
        }
        // 停止要等監看執行緒收尾，最久約一秒：不在主執行緒上等。
        if let Some(handle) = self.handle.take() {
            let _ = std::thread::Builder::new().name("watch-stop".into()).spawn(move || handle.stop());
        }
    }
}

/// 這一輪監看看過的句子：給模型的前文，以及重複句子的譯文。只放在記憶體，停止就清掉。
#[derive(Default)]
struct Memory {
    lines: VecDeque<Line>,
    cache: HashMap<String, String>,
    cache_order: VecDeque<String>,
    /// 模型、提示詞與目標語言；換了之後舊的譯文不能再拿來用。
    signature: String,
}

struct Line {
    seq: u64,
    source: String,
    translation: String,
}

impl Memory {
    /// 模型或提示詞換了：先前的譯文是別的設定產生的，不再當成前文與快取。
    fn retarget(&mut self, signature: String) {
        if self.signature != signature {
            *self = Memory { signature, ..Memory::default() };
        }
    }

    fn record(&mut self, seq: u64, source: &str, translation: &str) {
        let (source, translation) = (one_line(source), one_line(translation));
        if source.is_empty() || translation.is_empty() {
            return;
        }
        if self.cache.insert(source.clone(), translation.clone()).is_none() {
            self.cache_order.push_back(source.clone());
            if self.cache_order.len() > CACHE_LINES
                && let Some(oldest) = self.cache_order.pop_front()
            {
                self.cache.remove(&oldest);
            }
        }
        // 半句之後補完的同一句：換掉，不要讓半句留在前文裡。
        match self.lines.iter_mut().find(|l| l.seq == seq) {
            Some(line) => (line.source, line.translation) = (source, translation),
            None => self.lines.push_back(Line { seq, source, translation }),
        }
        let chars: usize = self.lines.iter().map(Line::chars).sum();
        if self.lines.len() > CONTEXT_LINES || chars > CONTEXT_CHARS {
            self.lines.drain(..self.lines.len().div_ceil(2));
        }
    }

    fn cached(&self, source: &str) -> Option<&str> {
        self.cache.get(&one_line(source)).map(String::as_str)
    }

    /// `seq` 之前的句子，舊的在前。沒有就是 None。
    fn context(&self, seq: u64) -> Option<String> {
        let mut out = String::new();
        for line in self.lines.iter().filter(|l| l.seq < seq) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("SRC: {}\nOUT: {}", line.source, line.translation));
        }
        (!out.is_empty()).then_some(out)
    }
}

impl Line {
    fn chars(&self) -> usize {
        self.source.chars().count() + self.translation.chars().count()
    }
}

/// 折成一行：前文一句一行，重複句子的比對也不受換行位置影響。
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl AppState {
    /// 連續翻譯進行中時的狀態；沒有在監看是 None。
    pub fn watching(&self) -> Option<&WatchStatus> {
        self.watch.as_ref().map(|w| &w.status).or(self.preview_watch.as_ref())
    }

    /// 覆蓋層現在要畫的內容。單次擷取就是目前這一筆的；連續翻譯送出的要看畫面上是不是還是那一句（[`Cover`]）。
    pub fn shown_overlay(&self) -> Option<&Overlay> {
        let s = self.current.as_ref()?;
        let overlay = s.overlay.as_ref()?;
        if !s.continuous {
            return Some(overlay);
        }
        match self.watch.as_ref() {
            Some(watch) => {
                let seq = watch.active.as_ref().filter(|a| a.session == s.id).map(|a| a.seq);
                live_shown(Some(&watch.cover), seq, overlay)
            }
            // 預覽沒有真的在監看：照樣蓋。
            None if self.preview_watch.is_some() => Some(overlay),
            None => live_shown(None, None, overlay),
        }
    }

    /// 這一輪監看現在該用的設定：監看途中設定可能被改，每一句都照當下的。
    /// 快捷鍵被刪掉、不再連續翻譯或換了範圍時是 None（要停止）。
    fn watch_plan(&self) -> Option<CapturePlan> {
        let watch = self.watch.as_ref()?;
        let shortcut = self
            .settings
            .shortcut(&watch.status.shortcut_id)
            .filter(|s| s.watches() && s.fixed_region.map(screen_rect) == Some(watch.rect))?;
        Some(CapturePlan::shortcut(&self.settings, shortcut))
    }

    /// 停止連續翻譯。正在翻的那一句照常完成。
    pub fn stop_watch(&mut self, cx: &mut Context<Self>) {
        if self.watch.take().is_some() {
            log::info!("連續翻譯：停止");
            if let Some(sys) = self.system() {
                sys.set_watching(false);
            }
            cx.emit(AppEvent::WatchChanged);
            cx.notify();
        }
    }

    /// 連續翻譯的快捷鍵：沒在監看就開始，正在監看它就停止。還沒有範圍（或要求重新圈選）時先圈。
    pub(super) fn toggle_watch(&mut self, shortcut_id: &str, cx: &mut Context<Self>) {
        if self.watch.as_ref().is_some_and(|w| w.status.shortcut_id == shortcut_id) {
            return self.stop_watch(cx);
        }
        let Some(shortcut) = self.settings.shortcut(shortcut_id) else { return };
        if !shortcut.picks_region_next() {
            return self.start_watch(shortcut_id, cx);
        }
        let id = shortcut_id.to_string();
        self.run_region_selection(fixed_region_hint(), None, cx, move |this, result, cx| match result {
            Ok(Some(pick)) => {
                this.save_fixed_region(Some(&id), pick.rect, cx);
                this.start_watch(&id, cx);
            }
            Ok(None) => {}
            Err(e) => log::warn!("指定固定擷取範圍失敗：{e}"),
        });
    }

    fn start_watch(&mut self, shortcut_id: &str, cx: &mut Context<Self>) {
        let Some(shortcut) = self.settings.shortcut(shortcut_id) else { return };
        let Some(rect) = shortcut.fixed_region.map(screen_rect) else { return };
        let display_mode = shortcut.display.unwrap_or(self.settings.display_mode);
        let find_subtitles = shortcut.find_subtitles;
        // 換一個範圍監看，或上一輪還沒收尾：先結束。
        self.watch = None;

        // 按下快捷鍵時在前景的應用程式就是被翻譯的那個。
        let (app, title) = match self.foreground_app() {
            Some(app) => (app.exe_name, app.title),
            None => (String::new(), String::new()),
        };
        let project = self.settings.memory_project(&app).map(str::to_string);
        let profile = project.as_deref().and_then(|project| self.open_memory(project, &title));
        let generation = self.next_watch;
        self.next_watch += 1;
        let engine_kind = self.settings.ocr.engine;
        let language_setting = self.settings.ocr.windows_language.clone();
        let ui_lang = st_i18n::current();
        let models_dir = Settings::models_dir();
        let (tx, rx) = async_channel::unbounded::<WatchEvent>();
        let events = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let started = cx
                .background_executor()
                .spawn(async move {
                    // 連續翻譯一次只用一種語言辨識：每一句都跑所有語言太慢，也沒有時間讓決策模型挑。
                    let ocr = match engine_kind {
                        OcrEngine::Windows => {
                            let available = st_ocr::windows_languages();
                            let language = st_ocr::resolve_windows_language(&language_setting, ui_lang, &available);
                            st_ocr::Engine::Windows { language }
                        }
                        OcrEngine::Paddle => st_ocr::Engine::Paddle { models_dir },
                    };
                    let thresholds = st_watch::Thresholds::default();
                    let options = WatchOptions { rect, ocr, thresholds, find_subtitles };
                    st_watch::start(options, move |event| {
                        let _ = tx.send_blocking(event);
                    })
                })
                .await;
            let alive = match started {
                Ok(handle) => this.update(cx, |this, _| this.on_watch_started(generation, handle)),
                Err(e) => this.update(cx, |this, cx| this.fail_watch(generation, e.to_string(), cx)),
            };
            if alive.is_err() {
                return;
            }
            while let Ok(event) = rx.recv().await {
                if this.update(cx, |this, cx| this.on_watch_event(generation, event, cx)).is_err() {
                    break;
                }
            }
        });
        log::info!("連續翻譯：開始監看 {}×{}{}", rect.width, rect.height, if find_subtitles { "，自動尋找字幕" } else { "" });
        if let Some(sys) = self.system() {
            sys.set_watching(true);
        }
        self.watch = Some(Watch {
            status: WatchStatus {
                shortcut_id: shortcut_id.to_string(),
                display_mode,
                monitor: st_platform::monitor_from_rect(rect),
                app,
                project,
                paused: None,
                lines: 0,
                find_subtitles,
            },
            generation,
            rect,
            handle: None,
            _events: events,
            timer: None,
            pending: None,
            last_sent: None,
            sent: VecDeque::new(),
            active: None,
            cover: Cover::default(),
            memory: Memory::default(),
            title,
            profile,
        });
        cx.emit(AppEvent::WatchChanged);
        cx.notify();
    }

    fn on_watch_started(&mut self, generation: u64, handle: WatchHandle) {
        match self.watch.as_mut().filter(|w| w.generation == generation) {
            Some(watch) => watch.handle = Some(handle),
            // 啟動途中就被停掉了。
            None => drop(std::thread::Builder::new().name("watch-stop".into()).spawn(move || handle.stop())),
        }
    }

    /// 監看無法繼續：停止，並把原因顯示成一次失敗的回應。
    fn fail_watch(&mut self, generation: u64, message: String, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_ref().filter(|w| w.generation == generation) else { return };
        let plan = match self.settings.shortcut(&watch.status.shortcut_id) {
            Some(shortcut) => CapturePlan::shortcut(&self.settings, shortcut),
            None => CapturePlan::general(&self.settings),
        };
        let monitor = st_platform::monitor_from_rect(watch.rect);
        self.stop_watch(cx);
        let id = self.begin_session(plan, monitor, Some(ReusedShot::default()), cx);
        self.fail(id, message, cx);
    }

    fn on_watch_event(&mut self, generation: u64, event: WatchEvent, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_mut().filter(|w| w.generation == generation) else { return };
        match event {
            WatchEvent::Utterance(utterance) => {
                // 只記位置與字數，不記內容。
                log::debug!(
                    "連續翻譯：收到第 {} 句（修訂 {}）、{} 字，各行位置 {:?}",
                    utterance.seq,
                    utterance.revision,
                    utterance.text.chars().count(),
                    utterance
                        .lines
                        .iter()
                        .map(|l| (l.x.round(), l.y.round(), l.width.round(), l.height.round()))
                        .collect::<Vec<_>>()
                );
                // 換了一句：上一句蓋上去的譯文立刻收掉，不用等這一句送出。
                if watch.cover.arrive(utterance.seq) {
                    cx.notify();
                }
                let overlay = self.watch_plan().is_some_and(|p| p.display == DisplayMode::Overlay);
                let blocks = overlay.then(|| overlay_blocks(&utterance));
                if blocks.as_ref().is_some_and(Vec::is_empty) {
                    // 沒有可以蓋的文字（例如只有數字）：這一句不蓋，也不算錯誤。還在等送出的上一句已經不在畫面上，
                    // 譯好也沒有地方蓋，一起放棄。
                    log::debug!("連續翻譯：第 {} 句沒有可以覆蓋的文字", utterance.seq);
                    if let Some(watch) = self.watch.as_mut() {
                        watch.pending = None;
                    }
                    return;
                }
                self.queue_utterance(Heard { utterance, blocks }, cx)
            }
            // 字幕模式：文字消失時譯文留著，使用者可能還在讀，下一句出現就會換掉。
            // 覆蓋原文：蓋在上面的譯文跟著收掉，不然會蓋在已經沒有字的畫面上。
            WatchEvent::Cleared { seq } => {
                log::debug!("連續翻譯：第 {seq} 句從畫面上消失");
                if watch.cover.clear(seq) {
                    // 覆蓋原文：還在等送出的就是這一句的話，譯好也沒有地方蓋了，不送。
                    let covering = self.watch_plan().is_some_and(|p| p.display == DisplayMode::Overlay);
                    if let Some(watch) = self.watch.as_mut()
                        && covering
                        && watch.pending.as_ref().is_some_and(|h| h.utterance.seq == seq)
                    {
                        watch.pending = None;
                    }
                    cx.notify();
                }
            }
            WatchEvent::Paused(reason) => {
                watch.status.paused = Some(reason.to_string());
                cx.emit(AppEvent::WatchChanged);
                cx.notify();
            }
            WatchEvent::Resumed => {
                watch.status.paused = None;
                cx.emit(AppEvent::WatchChanged);
                cx.notify();
            }
            WatchEvent::Failed(e) => self.fail_watch(generation, e.to_string(), cx),
        }
    }

    fn queue_utterance(&mut self, heard: Heard, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_mut() else { return };
        let generation = watch.generation;
        let cached = watch.memory.cached(&heard.utterance.text);
        let wait = match watch.last_sent {
            // 記得譯文的句子不用送出，不必等。
            Some(_) if reusable(cached, heard.blocks.as_ref().map(Vec::len)).is_some() => Duration::ZERO,
            Some(at) => MIN_SEND_INTERVAL.saturating_sub(at.elapsed()),
            None => Duration::ZERO,
        };
        if wait.is_zero() {
            watch.timer = None;
            watch.pending = None;
            return self.send_utterance(heard, cx);
        }
        // 還在等的那一句被新的取代：只有停下來的那一句會送出。
        watch.pending = Some(heard);
        if watch.timer.is_none() {
            watch.timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| {
                    let Some(watch) = this.watch.as_mut().filter(|w| w.generation == generation) else { return };
                    watch.timer = None;
                    if let Some(heard) = watch.pending.take() {
                        this.send_utterance(heard, cx);
                    }
                })
                .ok();
            }));
        }
    }

    fn send_utterance(&mut self, heard: Heard, cx: &mut Context<Self>) {
        // 監看途中設定可能被改：每一句都照當下的設定。快捷鍵被刪掉、不再連續翻譯或換了範圍就停止。
        let Some(plan) = self.watch_plan() else { return self.stop_watch(cx) };
        let Heard { utterance, blocks } = heard;
        // 收到之後才改成覆蓋原文（或改掉）：照送出時的設定。
        let blocks = match plan.display {
            DisplayMode::Overlay => Some(blocks.unwrap_or_else(|| overlay_blocks(&utterance))),
            _ => None,
        };
        if blocks.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        let translator = Translator::from_model(&plan.model);
        // 覆蓋原文不用使用者選的提示詞，固定只做翻譯：換過顯示方式，先前的譯文就不能再拿來用。
        let prompt = match plan.display {
            DisplayMode::Overlay => Some("[overlay]".to_string()),
            _ => self.settings.presets.iter().find(|p| p.id == plan.preset_id).map(|p| self.settings.render_prompt(p)),
        };
        let signature = format!("{}\n{}\n{}", plan.model, self.settings.target_language, prompt.unwrap_or_default());
        let engine = self.settings.ocr.engine;
        let monitor = st_platform::monitor_from_rect(utterance.rect);

        let Some(watch) = self.watch.as_mut() else { return };
        watch.status.display_mode = plan.display;
        watch.memory.retarget(signature);
        let cached = reusable(watch.memory.cached(&utterance.text), blocks.as_ref().map(Vec::len)).map(str::to_string);
        // 翻譯服務一次只收一句，前文與記憶都用不上。
        let context = if translator.is_none() { watch.memory.context(utterance.seq) } else { None };
        let recalled = match watch.profile.as_mut().filter(|_| translator.is_none() && cached.is_none()) {
            Some(remembered) => {
                // 前幾句提到的角色，這一句沒寫名字也可能在說話。
                let recent: Vec<&str> = watch.memory.lines.iter().rev().take(4).rev().map(|l| l.source.as_str()).collect();
                let recalled = st_memory::recall_with_context(&remembered.profile, &utterance.text, &recent);
                st_memory::touch(&mut remembered.profile, &utterance.text, unix_now());
                remembered.dirty = true;
                recalled
            }
            None => None,
        };
        let now = Instant::now();
        while watch.sent.front().is_some_and(|at| now.duration_since(*at) >= HOUR) {
            watch.sent.pop_front();
        }
        let over_limit = cached.is_none() && watch.sent.len() >= HOURLY_LIMIT;
        if cached.is_none() && !over_limit {
            watch.last_sent = Some(now);
            watch.sent.push_back(now);
        }
        if utterance.revision == 0 {
            watch.status.lines += 1;
        }
        // 台詞內容和截圖一樣不寫進記錄檔。
        log::info!(
            "連續翻譯：第 {} 句（修訂 {}）、{} 字{}{}",
            utterance.seq,
            utterance.revision,
            utterance.text.chars().count(),
            blocks.as_ref().map(|b| format!("、覆蓋 {} 塊", b.len())).unwrap_or_default(),
            if cached.is_some() { "，沿用先前的譯文" } else if over_limit { "，已達上限" } else { "" }
        );
        // 同一句的補完：直接取代畫面上那半句，半句不留在記錄裡。覆蓋原文時半句的譯文先蓋著，新的回來再換。
        let completes = watch.active.as_ref().filter(|a| a.seq == utterance.seq).map(|a| a.session);
        if completes.is_some() && self.current.as_ref().map(|s| s.id) == completes
            && let Some(mut half) = self.current.take()
        {
            half.stop();
            if let Some(watch) = self.watch.as_mut() {
                watch.cover.hold(utterance.seq, half.overlay.take());
            }
        }

        let ocr = OcrInfo {
            text: utterance.text.clone(),
            engine,
            language: None,
            line_count: utterance.lines.len(),
            elapsed: Duration::ZERO,
            candidates: Vec::new(),
            chosen: 0,
            choice: None,
        };
        let overlay = blocks.map(|blocks| Overlay::new(utterance.rect, blocks));
        let reuse = ReusedShot { ocr: Some(ocr), overlay, continuous: true, ..ReusedShot::default() };
        let id = self.begin_session(plan, monitor, Some(reuse), cx);
        if let Some(watch) = self.watch.as_mut() {
            watch.active = Some(Active { session: id, seq: utterance.seq, source: utterance.text });
        }
        if let Some(text) = cached {
            let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
            s.fill_cached(text);
            s.first_token_at = Some(Instant::now());
            s.phase = Phase::Done;
            s.finished_at = Some(Instant::now());
            cx.emit(AppEvent::SessionFinished { id });
            cx.notify();
        } else if over_limit {
            let message = tr!(
                zh_tw: format!("已達每小時 {HOURLY_LIMIT} 次的送出上限"),
                zh_cn: format!("已达每小时 {HOURLY_LIMIT} 次的发送上限"),
                ja: format!("1 時間あたり {HOURLY_LIMIT} 回の送信上限に達しました"),
                en: format!("Reached the limit of {HOURLY_LIMIT} requests per hour"),
            );
            self.fail(id, message, cx);
        } else {
            if let Some(s) = self.current.as_mut().filter(|s| s.id == id) {
                s.context = context;
                s.memory = recalled;
            }
            self.start_request(id, cx);
        }
    }

    /// 一次回應完成了：是連續翻譯的句子就記下來，當成之後的前文。
    pub(super) fn remember_line(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_mut() else { return };
        let Some(active) = watch.active.as_ref().filter(|a| a.session == id) else { return };
        let Some(s) = self.current.as_ref().filter(|s| s.id == id && s.phase == Phase::Done) else { return };
        watch.memory.record(active.seq, &active.source, &s.text);
        // 翻譯服務的譯文不拿來更新記憶：沒有模型可以整理，也沒有地方用得上。
        let by_model = Translator::from_model(&s.model).is_none();
        if let Some(remembered) = watch.profile.as_mut().filter(|_| by_model) {
            remembered.profile.lines_seen += 1;
            remembered.since_update += 1;
            remembered.dirty = true;
            if remembered.since_update >= EXTRACT_EVERY && remembered.updating.is_none() {
                self.update_memory(cx);
            }
        }
    }

    // ───────────────────────── 翻譯記憶（給設定畫面） ─────────────────────────

    fn memory_store(&self) -> Option<st_memory::Store> {
        // 預覽與測試不讀寫使用者的資料。
        if !self.persist {
            return None;
        }
        st_memory::Store::open(Settings::memory_dir()).map_err(|e| log::warn!("翻譯記憶無法開啟：{e}")).ok()
    }

    /// 所有記憶專案，最近更新的在前。會讀磁碟：打開頁面或內容變動時呼叫，不要每次重繪都呼叫。
    pub fn memory_profiles(&self) -> Vec<st_memory::ProfileInfo> {
        if !self.persist {
            let info = |p: &st_memory::Profile| st_memory::ProfileInfo {
                app: p.app.clone(),
                title: p.title.clone(),
                terms: p.terms.len(),
                characters: p.characters.len(),
                updated_at: p.updated_at,
            };
            let mut list: Vec<_> = self.preview_memory.iter().map(info).collect();
            list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.app.cmp(&b.app)));
            return list;
        }
        let mut list = self.memory_store().and_then(|store| store.list().ok()).unwrap_or_default();
        // 正在連續翻譯的那一份以記憶體裡的為準：第一次翻譯還沒存過檔，或有還沒寫進去的變動。
        if let Some(live) = self.watch.as_ref().and_then(|w| w.profile.as_ref()) {
            let p = &live.profile;
            let info = st_memory::ProfileInfo {
                app: p.app.clone(),
                title: p.title.clone(),
                terms: p.terms.len(),
                characters: p.characters.len(),
                updated_at: p.updated_at.max(list.iter().find(|i| same_name(&i.app, &p.app)).map_or(0, |i| i.updated_at)),
            };
            list.retain(|i| !same_name(&i.app, &p.app));
            list.push(info);
        }
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.app.cmp(&b.app)));
        list
    }

    /// 某個記憶專案的翻譯記憶。正在連續翻譯用它時是記憶體裡最新的那一份。
    pub fn memory_profile(&self, app: &str) -> Option<st_memory::Profile> {
        if !self.persist {
            return self.preview_memory.iter().find(|p| same_name(&p.app, app)).cloned();
        }
        if let Some(live) = self.live_memory(app) {
            return Some(live.profile.clone());
        }
        self.memory_store().map(|store| store.load(app)).filter(|p| !p.app.is_empty())
    }

    /// 存下使用者改過的翻譯記憶。使用者新增或改過的項目要先把 `locked` 設成 true，自動更新才不會蓋掉。
    ///
    /// 寫不進磁碟時回傳錯誤（畫面要讓使用者知道）；記憶體裡進行中的那一份仍會換成新的。
    pub fn save_memory_profile(&mut self, mut profile: st_memory::Profile, cx: &mut Context<Self>) -> std::io::Result<()> {
        profile.enforce_limits();
        if !self.persist {
            match self.preview_memory.iter_mut().find(|p| same_name(&p.app, &profile.app)) {
                Some(existing) => *existing = profile,
                None => self.preview_memory.push(profile),
            }
            cx.notify();
            return self.preview_memory_error.take().map_or(Ok(()), Err);
        }
        let saved = st_memory::Store::open(Settings::memory_dir()).and_then(|store| store.save(&profile));
        if let Err(e) = &saved {
            log::warn!("翻譯記憶寫入失敗：{e}");
        }
        // 正在連續翻譯這個應用程式：下一句就用改過的內容。
        let app = profile.app.clone();
        if let Some(live) = self.watch.as_mut().and_then(|w| w.profile.as_mut()).filter(|r| same_name(&r.profile.app, &app)) {
            live.profile = profile;
            // 沒寫成功的留到停止監看時再試一次。
            live.dirty = saved.is_err();
        }
        cx.notify();
        saved
    }

    /// 刪掉某個記憶專案，對照到它的應用程式也一起拿掉（之後照預設規則）。
    /// 正在連續翻譯用它時，這一輪改用預設規則的專案；還是它（以執行檔名為鍵的專案）就從空白重新開始。
    pub fn delete_memory(&mut self, app: &str, cx: &mut Context<Self>) {
        if self.settings.unbind_project(app) {
            self.schedule_save(cx);
            cx.emit(AppEvent::SettingsChanged);
        }
        if !self.persist {
            self.preview_memory.retain(|p| !same_name(&p.app, app));
            self.retarget_watch_memory(cx);
            return cx.notify();
        }
        if let Some(live) = self.watch.as_mut().and_then(|w| w.profile.as_mut()).filter(|r| same_name(&r.profile.app, app)) {
            let title = std::mem::take(&mut live.profile.title);
            live.profile = st_memory::Profile::new(app);
            live.profile.title = title;
            live.since_update = 0;
            live.dirty = false;
        }
        if let Some(store) = self.memory_store()
            && let Err(e) = store.delete(app)
        {
            log::warn!("翻譯記憶刪除失敗：{e}");
        }
        self.retarget_watch_memory(cx);
        cx.notify();
    }

    /// 「目前的應用程式」：連續翻譯中是開始時記下的那個，否則是現在在前景的（Piculet 自己在前景時是前一個）。
    /// 認不出來時是空字串。
    pub fn current_app(&self) -> String {
        match self.watching() {
            Some(watch) => watch.app.clone(),
            None => self.foreground_app().map(|app| app.exe_name).unwrap_or_default(),
        }
    }

    /// 在前景的應用程式。預覽與測試不看真的視窗，用 [`AppState::preview_set_app`] 設的。
    pub(super) fn foreground_app(&self) -> Option<st_platform::AppIdentity> {
        if self.persist {
            return st_platform::foreground_app();
        }
        let exe_name = self.preview_app.clone()?;
        Some(st_platform::AppIdentity { title: String::new(), exe_name })
    }

    /// 讓 `app`（執行檔名；空字串＝認不出來的應用程式）改用 `project`（None＝不使用記憶），寫進設定。
    /// 連續翻譯正在翻這個應用程式時立刻換：舊的專案有變動先存檔、取消進行中的更新、載入新的。
    /// 這一輪的前文與譯文快取不受影響。
    pub fn switch_memory_project(&mut self, app: &str, project: Option<&str>, cx: &mut Context<Self>) {
        self.settings.bind_memory(app, project.unwrap_or_default());
        self.schedule_save(cx);
        if self.watching().is_some_and(|w| same_name(&w.app, app)) {
            self.retarget_watch_memory(cx);
        }
        cx.emit(AppEvent::SettingsChanged);
        cx.notify();
    }

    /// 建立一個空的記憶專案。名稱不能用或寫不進磁碟時回傳原因，成功時回傳專案的鍵。
    pub fn create_memory_project(&mut self, name: &str, cx: &mut Context<Self>) -> Result<String, NewProjectError> {
        let key = st_memory::project_name(name).map_err(|e| match e {
            st_memory::ProjectNameError::Empty => NewProjectError::Empty,
            st_memory::ProjectNameError::TooLong => NewProjectError::TooLong,
        })?;
        if self.memory_profiles().iter().any(|p| same_name(&p.app, &key)) {
            return Err(NewProjectError::Taken);
        }
        let mut profile = st_memory::Profile::new(key.clone());
        profile.updated_at = unix_now();
        self.save_memory_profile(profile, cx).map_err(|e| NewProjectError::Io(e.to_string()))?;
        Ok(key)
    }

    /// 連續翻譯的記憶專案照目前的設定重新決定；和原本的不同就換過去，並通知畫面。
    fn retarget_watch_memory(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.watching() else { return };
        let project = self.settings.memory_project(&status.app).map(str::to_string);
        let unchanged = match (&project, &status.project) {
            (Some(a), Some(b)) => same_name(a, b),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        match self.watch.as_mut() {
            Some(watch) => {
                if let Some(old) = watch.profile.take() {
                    close_project(old);
                }
                let title = watch.title.clone();
                let profile = project.as_deref().and_then(|p| self.open_memory(p, &title));
                let Some(watch) = self.watch.as_mut() else { return };
                watch.profile = profile;
                watch.status.project = project;
            }
            None => {
                if let Some(preview) = self.preview_watch.as_mut() {
                    preview.project = project;
                }
            }
        }
        log::info!("連續翻譯：換記憶專案");
        cx.emit(AppEvent::WatchChanged);
        cx.notify();
    }

    /// 單次擷取用：這個應用程式的翻譯記憶裡，這段文字中出現的術語與角色。只讀，不帶情境摘要。
    pub(super) fn recall_for_capture(&self, app: &str, text: &str) -> Option<String> {
        if !self.settings.auto_memory {
            return None;
        }
        let profile = self.memory_profile(app)?;
        st_memory::recall_terms(&profile, text)
    }

    fn live_memory(&self, app: &str) -> Option<&Remembered> {
        self.watch.as_ref().and_then(|w| w.profile.as_ref()).filter(|r| same_name(&r.profile.app, app))
    }

    /// 預覽用：假的翻譯記憶。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_set_memory(&mut self, profiles: Vec<st_memory::Profile>, cx: &mut Context<Self>) {
        self.preview_memory = profiles;
        cx.notify();
    }

    /// 預覽用：下一次儲存翻譯記憶時假裝寫不進去。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn preview_fail_next_memory_save(&mut self) {
        self.preview_memory_error = Some(std::io::Error::other("preview: memory could not be saved"));
    }

    /// 連續翻譯要用的記憶專案：還沒有的從空白開始（翻完第一批句子才存檔）。`title` 是被翻譯的視窗標題。
    fn open_memory(&self, project: &str, title: &str) -> Option<Remembered> {
        // 預覽與測試不讀寫使用者的資料。
        if !self.persist {
            return None;
        }
        let store = match st_memory::Store::open(Settings::memory_dir()) {
            Ok(store) => store,
            Err(e) => {
                log::warn!("翻譯記憶無法開啟：{e}");
                return None;
            }
        };
        Some(open_project(store, project, title))
    }

    /// 請模型從最近翻完的台詞整理出新的術語、角色與情境摘要。在背景進行，不影響下一句。
    fn update_memory(&mut self, cx: &mut Context<Self>) {
        let settings = &self.settings;
        let lang = st_i18n::current();
        let Some(watch) = self.watch.as_mut() else { return };
        let generation = watch.generation;
        let Some(model) = settings.shortcut(&watch.status.shortcut_id).map(|c| c.model.clone().unwrap_or_else(|| settings.model.clone()))
        else {
            return;
        };
        let Some(remembered) = watch.profile.as_mut() else { return };
        // 結果回來時要確認還是同一個專案（中途可能換過）。
        let project = remembered.profile.app.clone();
        let recent: Vec<st_memory::Line> = watch
            .memory
            .lines
            .iter()
            .rev()
            // 看的範圍比更新的間隔長，前後兩次重疊：後面的台詞才能回頭修正前面記錯的。
            .take(CONTEXT_LINES)
            .rev()
            .map(|l| st_memory::Line { source: &l.source, translation: &l.translation })
            .collect();
        if recent.is_empty() || Translator::from_model(&model).is_some() {
            return;
        }
        let request = st_memory::extraction_request(&remembered.profile, &recent, settings.target_language.trim(), lang);
        let req = ChatRequest {
            api_key: settings.api_key.trim().to_string(),
            model,
            system_prompt: request.system,
            user_prompt: request.user,
            image: None,
            screen_text: None,
            context: None,
            memory: None,
            max_tokens: Some(max_tokens_for(None)),
            temperature: Some(0.2),
            reasoning_effort: None,
        };
        remembered.since_update = 0;
        // 也算進每小時的送出次數。
        watch.sent.push_back(Instant::now());
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = async_channel::bounded(1);
        let flag = cancel.clone();
        std::thread::Builder::new()
            .name("memory-update".into())
            .spawn(move || {
                let mut reply = String::new();
                let result = st_openrouter::stream_chat(&req, &flag, |event| {
                    if let StreamEvent::Delta(delta) = event {
                        reply.push_str(&delta);
                    }
                });
                let _ = tx.send_blocking(result.map(|()| reply));
            })
            .ok();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(result) = rx.recv().await {
                this.update(cx, |this, cx| this.on_memory_updated(generation, &project, result, cx)).ok();
            }
        });
        remembered.updating = Some((cancel, task));
    }

    fn on_memory_updated(
        &mut self,
        generation: u64,
        project: &str,
        result: Result<String, OpenRouterError>,
        cx: &mut Context<Self>,
    ) {
        let Some(watch) = self.watch.as_mut().filter(|w| w.generation == generation) else { return };
        let Some(remembered) = watch.profile.as_mut() else { return };
        if !apply_memory_update(remembered, project, result, unix_now()) {
            return;
        }
        cx.notify();
    }
}

/// 不再用這個記憶專案：進行中的更新取消（結果回來時也會因為專案不同被丟掉），有變動才存檔。
fn close_project(mut old: Remembered) {
    if let Some((cancel, _)) = old.updating.take() {
        cancel.store(true, Ordering::SeqCst);
    }
    old.save();
}

/// 載入一個記憶專案（還沒有的是空白的），記下現在翻譯的視窗標題。
fn open_project(store: st_memory::Store, project: &str, title: &str) -> Remembered {
    let mut profile = store.load(project);
    if profile.app.is_empty() {
        profile = st_memory::Profile::new(project);
    }
    if !title.trim().is_empty() {
        profile.title = title.to_string();
    }
    log::info!("翻譯記憶：{} 筆術語、{} 個角色", profile.terms.len(), profile.characters.len());
    Remembered { store, profile, since_update: 0, updating: None, dirty: false }
}

/// 套用模型整理出的記憶更新。`project` 是開始整理時的專案：中途換了專案，結果就丟掉，不寫進新的專案。
/// 有改到內容並存檔時回傳 `true`。
fn apply_memory_update(
    remembered: &mut Remembered,
    project: &str,
    result: Result<String, OpenRouterError>,
    now: u64,
) -> bool {
    if !same_name(&remembered.profile.app, project) {
        log::info!("翻譯記憶：整理期間換了專案，丟掉這次的結果");
        return false;
    }
    remembered.updating = None;
    {
        // 更新失敗不打擾使用者：翻譯照常，下一輪再試。
        match result.map_err(|e| e.to_string()).and_then(|reply| {
            st_memory::apply_extraction(&mut remembered.profile, &reply, now).map_err(|e| e.to_string())
        }) {
            Ok(changes) => {
                log::info!(
                    "翻譯記憶：新增 {} 筆術語、更新 {} 筆，新增 {} 個角色、更新 {} 個{}",
                    changes.terms_added,
                    changes.terms_updated,
                    changes.characters_added,
                    changes.characters_updated,
                    if changes.summary_changed { "，摘要已更新" } else { "" }
                );
                remembered.dirty = true;
                remembered.save();
                true
            }
            Err(e) => {
                log::warn!("翻譯記憶更新失敗：{e}");
                false
            }
        }
    }
}

/// 新增記憶專案失敗的原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewProjectError {
    /// 沒有名稱。
    Empty,
    /// 名稱太長。
    TooLong,
    /// 已經有同名的專案（不分大小寫）。
    Taken,
    /// 寫不進磁碟。
    Io(String),
}

impl NewProjectError {
    /// 顯示在名稱欄位下方的說明（目前介面語言）。
    pub fn message(&self) -> String {
        match self {
            NewProjectError::Empty => tr!(
                zh_tw: "請輸入專案名稱",
                zh_cn: "请输入项目名称",
                ja: "プロジェクト名を入力してください",
                en: "Enter a project name",
            )
            .into(),
            NewProjectError::TooLong => {
                let max = st_memory::MAX_PROJECT_NAME_CHARS;
                tr!(
                    zh_tw: format!("名稱最多 {max} 個字"),
                    zh_cn: format!("名称最多 {max} 个字"),
                    ja: format!("名前は {max} 文字以内で入力してください"),
                    en: format!("Use at most {max} characters"),
                )
            }
            NewProjectError::Taken => tr!(
                zh_tw: "已有同名的記憶專案",
                zh_cn: "已有同名的记忆项目",
                ja: "同じ名前のメモリプロジェクトがすでにあります",
                en: "A memory project with this name already exists",
            )
            .into(),
            NewProjectError::Io(e) => tr!(
                zh_tw: format!("無法儲存：{e}"),
                zh_cn: format!("无法保存：{e}"),
                ja: format!("保存できません：{e}"),
                en: format!("Couldn't save: {e}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 測試用的暫存資料夾，結束時刪掉。不碰使用者的資料。
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            use std::sync::atomic::AtomicU64;
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("piculet-watch-test-{}-{id}-{label}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn store(&self) -> st_memory::Store {
            st_memory::Store::open(&self.0).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const REPLY: &str = r#"{"terms": [{"source": "霧笛", "target": "霧號", "note": ""}], "characters": [], "summary": "抵達燈塔。"}"#;

    #[test]
    fn switching_saves_the_old_project_only_when_it_changed_and_cancels_its_update() {
        let dir = TempDir::new("switch");
        // 沒有變動：不寫檔（不會替沒用過的專案留下空檔案）。
        let clean = open_project(dir.store(), "Game.exe", "標題");
        assert_eq!((clean.since_update, clean.profile.title.as_str()), (0, "標題"));
        close_project(clean);
        assert!(dir.store().list().unwrap().is_empty());

        // 有變動：存檔；進行中的更新被取消。
        let mut dirty = open_project(dir.store(), "Game.exe", "標題");
        dirty.profile.summary = "改過".into();
        dirty.dirty = true;
        dirty.since_update = 5;
        let cancel = Arc::new(AtomicBool::new(false));
        dirty.updating = Some((cancel.clone(), Task::ready(())));
        close_project(dirty);
        assert!(cancel.load(Ordering::SeqCst));
        assert_eq!(dir.store().load("Game.exe").summary, "改過");

        // 再換回來：讀到存下的內容，計數從 0 開始；沒有新標題時保留原本的。
        let again = open_project(dir.store(), "game.exe", " ");
        assert_eq!(again.profile.summary, "改過");
        assert_eq!(again.profile.title, "標題");
        assert_eq!(again.since_update, 0);
    }

    #[test]
    fn a_memory_update_for_another_project_is_dropped() {
        let dir = TempDir::new("key-check");
        // 開始整理時是「舊專案」，回來時已經換成「新專案」：丟掉，不寫進新的。
        let mut current = open_project(dir.store(), "新專案", "");
        let cancel = Arc::new(AtomicBool::new(false));
        current.updating = Some((cancel, Task::ready(())));
        assert!(!apply_memory_update(&mut current, "舊專案", Ok(REPLY.into()), 10));
        assert!(current.profile.terms.is_empty());
        assert!(current.updating.is_some(), "新專案自己的更新不受影響");
        assert!(dir.store().list().unwrap().is_empty());

        // 同一個專案（大小寫不同也算）：套用並存檔。
        assert!(apply_memory_update(&mut current, "新專案", Ok(REPLY.into()), 10));
        assert_eq!(current.profile.terms.len(), 1);
        assert!(current.updating.is_none());
        assert!(!current.dirty);
        assert_eq!(dir.store().load("新專案").terms.len(), 1);
        let mut upper = open_project(dir.store(), "Game.exe", "");
        assert!(apply_memory_update(&mut upper, "GAME.EXE", Ok(REPLY.into()), 10));

        // 模型回了看不懂的東西：不改、不存。
        let mut broken = open_project(dir.store(), "壞掉", "");
        assert!(!apply_memory_update(&mut broken, "壞掉", Ok("not json".into()), 10));
        assert!(broken.profile.terms.is_empty());
    }

    #[test]
    fn new_project_errors_read_naturally() {
        st_i18n::scoped(st_i18n::Lang::ZhTw, || {
            assert_eq!(NewProjectError::Empty.message(), "請輸入專案名稱");
            assert_eq!(NewProjectError::TooLong.message(), "名稱最多 48 個字");
            assert_eq!(NewProjectError::Taken.message(), "已有同名的記憶專案");
        });
        st_i18n::scoped(st_i18n::Lang::En, || {
            assert_eq!(NewProjectError::Io("disk full".into()).message(), "Couldn't save: disk full");
        });
    }

    #[test]
    fn context_lists_earlier_lines_and_replaces_a_completed_half() {
        let mut memory = Memory::default();
        assert_eq!(memory.context(1), None);
        memory.record(1, "こん", "你");
        memory.record(1, "こんにちは\n世界", "你好，\n世界");
        memory.record(2, "おはよう", "早安");
        // 送第 2 句時只帶它之前的；第 1 句是補完後的版本，折成一行。
        assert_eq!(memory.context(2).as_deref(), Some("SRC: こんにちは 世界\nOUT: 你好， 世界"));
        assert_eq!(
            memory.context(3).as_deref(),
            Some("SRC: こんにちは 世界\nOUT: 你好， 世界\nSRC: おはよう\nOUT: 早安")
        );
    }

    #[test]
    fn context_drops_the_older_half_when_full() {
        let mut memory = Memory::default();
        for seq in 1..=CONTEXT_LINES as u64 {
            memory.record(seq, &format!("s{seq}"), &format!("t{seq}"));
        }
        let full = memory.context(u64::MAX).unwrap();
        assert!(full.starts_with("SRC: s1\n"));
        // 再多一句：丟掉較舊的一半，之後幾句的開頭都不變。
        memory.record(17, "s17", "t17");
        let halved = memory.context(u64::MAX).unwrap();
        assert!(halved.starts_with("SRC: s10\n"), "{halved}");
        memory.record(18, "s18", "t18");
        assert!(memory.context(u64::MAX).unwrap().starts_with("SRC: s10\n"));

        // 很長的句子：照字數也會丟。
        let mut memory = Memory::default();
        let long = "長".repeat(CONTEXT_CHARS / 2);
        memory.record(1, &long, "a");
        memory.record(2, &long, "b");
        assert_eq!(memory.lines.len(), 1);
        assert_eq!(memory.lines[0].seq, 2);
    }

    #[test]
    fn cache_remembers_repeated_lines_until_the_setup_changes() {
        let mut memory = Memory::default();
        memory.retarget("model-a".into());
        memory.record(1, "同じ  台詞", "同一句台詞");
        // 換行位置不同也算同一句。
        assert_eq!(memory.cached("同じ\n台詞"), Some("同一句台詞"));
        assert_eq!(memory.cached("別の台詞"), None);
        // 沒譯出東西的不記。
        memory.record(2, "空", "  ");
        assert_eq!(memory.cached("空"), None);

        memory.retarget("model-a".into());
        assert!(memory.cached("同じ 台詞").is_some());
        memory.retarget("model-b".into());
        assert_eq!(memory.cached("同じ 台詞"), None);
        assert_eq!(memory.context(u64::MAX), None);
    }

    // ───────────────────────── 即時蓋字 ─────────────────────────

    /// 一份 `blocks` 塊、前 `translated` 塊譯好的覆蓋內容。`tag` 區分是哪一版。
    fn overlay(tag: &str, blocks: usize, translated: usize) -> Overlay {
        let block = |i: usize| OverlayBlock {
            x: 0.0,
            y: i as f32 * 20.0,
            width: 100.0,
            height: 16.0,
            background: [0, 0, 0],
            foreground: [255, 255, 255],
            font_px: 12.0,
            bold: false,
            align: OverlayAlign::Start,
            lines: 1,
            source: format!("{tag}-{i}"),
            translation: (i < translated).then(|| format!("{tag} 譯文 {i}")),
        };
        Overlay {
            rect: ScreenRect { x: 0, y: 0, width: 100, height: 100 },
            blocks: (0..blocks).map(block).collect(),
            showing_original: false,
        }
    }

    #[test]
    fn a_new_line_takes_the_old_cover_away_at_once() {
        let mut cover = Cover::default();
        let first = overlay("第一句", 1, 1);
        assert!(cover.arrive(1));
        assert_eq!(cover.shown(1, &first), Some(&first));
        // 同一句再收到一次（例如補完）：不用重畫。
        assert!(!cover.arrive(1));
        // 第二句出現：還在翻（或還在等送出間隔）的第一句不再蓋，就算它的譯文之後才回來也一樣。
        assert!(cover.arrive(2));
        assert_eq!(cover.shown(1, &first), None);
        // 第二句的譯文還沒回來：那一份什麼都沒譯好，蓋了等於沒蓋；回來了就蓋上去。
        let second = overlay("第二句", 2, 0);
        assert_eq!(cover.shown(2, &second).map(Overlay::translated), Some(0));
        let second = overlay("第二句", 2, 1);
        assert_eq!(cover.shown(2, &second), Some(&second));
    }

    #[test]
    fn a_completed_line_keeps_the_old_cover_until_its_translation_arrives() {
        let mut cover = Cover::default();
        cover.arrive(1);
        let half = overlay("半句", 1, 1);
        // 補完的那一版送出，半句被換掉：先留著半句的譯文。
        cover.hold(1, Some(half.clone()));
        let full = overlay("整句", 2, 0);
        assert_eq!(cover.shown(1, &full), Some(&half));
        // 又補完一次，上一版還沒譯好就被換掉：繼續蓋著半句，不換成什麼都沒有的那一版。
        cover.hold(1, Some(overlay("整句", 2, 0)));
        assert_eq!(cover.shown(1, &full), Some(&half));
        // 新的譯文回來了（一塊也算）：換成新的。
        let full = overlay("整句", 2, 1);
        assert_eq!(cover.shown(1, &full), Some(&full));
        // 換下一句時留著的上一版一起丟掉。
        cover.arrive(2);
        let next = overlay("下一句", 1, 0);
        assert_eq!(cover.shown(2, &next), Some(&next));
        assert!(cover.held.is_none());
    }

    #[test]
    fn cleared_text_takes_the_cover_away() {
        let mut cover = Cover::default();
        cover.arrive(1);
        cover.hold(1, Some(overlay("半句", 1, 1)));
        let line = overlay("整句", 1, 1);
        // 別句消失（已經換過句了）：不影響畫面上這一句。
        assert!(!cover.clear(7));
        assert_eq!(cover.shown(1, &line), Some(&line));
        // 畫面上這一句消失：不蓋，留著的上一版也不蓋。
        assert!(cover.clear(1));
        assert_eq!(cover.shown(1, &line), None);
        assert_eq!(cover.shown(1, &overlay("整句", 1, 0)), None);
        // 下一句出現就照常。
        cover.arrive(2);
        let next = overlay("下一句", 1, 1);
        assert_eq!(cover.shown(2, &next), Some(&next));
    }

    #[test]
    fn stopping_takes_the_cover_away() {
        let mut cover = Cover::default();
        cover.arrive(1);
        let line = overlay("一句", 1, 1);
        assert_eq!(live_shown(Some(&cover), Some(1), &line), Some(&line));
        // 停止連續翻譯：監看（和它的 Cover）不在了，最後一句就算還在翻、之後才譯好也不蓋。
        assert_eq!(live_shown(None, Some(1), &line), None);
        // 不是這一輪送出的那一筆（例如被重送取代的）：不蓋。
        assert_eq!(live_shown(Some(&cover), None, &line), None);
    }

    #[test]
    fn a_cached_line_is_filled_without_sending_only_with_one_block() {
        let mut memory = Memory::default();
        memory.record(1, "こんにちは", "你好");
        let cached = memory.cached("こんにちは");
        // 字幕與回應視窗：記得就直接用。
        assert_eq!(reusable(cached, None), Some("你好"));
        // 覆蓋原文只有一塊：直接填上，不送出。
        assert_eq!(reusable(cached, Some(1)), Some("你好"));
        // 好幾塊：記得的是整句的譯文，分不回各塊，照常送出（也照常算送出間隔與每小時上限）。
        assert_eq!(reusable(cached, Some(2)), None);
        assert_eq!(reusable(memory.cached("別の台詞"), Some(1)), None);
    }

    /// 連續翻譯收到的一句：一行 `text`，外框是 `line`，畫面是深色底上幾道亮色筆畫。
    fn utterance(text: &str) -> Utterance {
        let (width, height) = (240u32, 48u32);
        let mut data = [24u8, 20, 20, 255].repeat((width * height) as usize);
        for y in 14..34 {
            for x in (20..220).filter(|x| x % 5 < 2) {
                let at = ((y * width + x) * 4) as usize;
                data[at..at + 3].copy_from_slice(&[235, 235, 235]);
            }
        }
        let line = st_ocr::OcrLine { text: text.into(), x: 18.0, y: 12.0, width: 204.0, height: 24.0, score: None };
        Utterance {
            seq: 1,
            revision: 0,
            text: text.into(),
            lines: vec![line],
            rect: ScreenRect { x: 100, y: 200, width, height },
            captured_at: Instant::now(),
            original_frame: Arc::new(st_ocr::BgraImage { width, height, data }),
        }
    }

    #[test]
    fn blocks_come_from_the_frame_the_line_was_read_from() {
        let blocks = overlay_blocks(&utterance("Where are you going?"));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text, "Where are you going?");
        // 底色取自那一句的畫面（深色），字色是亮色。
        assert!(blocks[0].background.iter().all(|c| *c < 60), "{:?}", blocks[0].background);
        assert!(blocks[0].foreground.iter().all(|c| *c > 180), "{:?}", blocks[0].foreground);
        // 只有數字：沒有可以蓋的文字，這一句不蓋（不算錯誤）。
        assert!(overlay_blocks(&utterance("120 / 360")).is_empty());
    }

    #[test]
    fn cache_forgets_the_oldest_lines() {
        let mut memory = Memory::default();
        for seq in 0..=CACHE_LINES as u64 {
            memory.record(seq, &format!("s{seq}"), "t");
        }
        assert_eq!(memory.cached("s0"), None);
        assert!(memory.cached("s1").is_some());
        assert_eq!(memory.cache.len(), CACHE_LINES);
    }
}
