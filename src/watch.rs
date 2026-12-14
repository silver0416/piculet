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
    /// 翻譯記憶用的是哪個應用程式（執行檔名）；沒有在用記憶時是 None。
    pub app: Option<String>,
    /// 暫時擷取不到畫面時的原因（目前介面語言，可直接顯示）；正常監看時是 None。
    pub paused: Option<String>,
    /// 開始到現在出現過幾句。
    pub lines: u64,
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
    pending: Option<Utterance>,
    last_sent: Option<Instant>,
    sent: VecDeque<Instant>,
    /// 畫面上那一句對應的 Session。
    active: Option<Active>,
    memory: Memory,
    /// 這個應用程式的翻譯記憶（跨次啟動保留）；關掉、不存檔或認不出應用程式時是 None。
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
        // 換一個範圍監看，或上一輪還沒收尾：先結束。
        self.watch = None;

        let profile = self.open_memory();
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
                    let options = WatchOptions { rect, ocr, thresholds: st_watch::Thresholds::default() };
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
        log::info!("連續翻譯：開始監看 {}×{}", rect.width, rect.height);
        if let Some(sys) = self.system() {
            sys.set_watching(true);
        }
        self.watch = Some(Watch {
            status: WatchStatus {
                shortcut_id: shortcut_id.to_string(),
                display_mode,
                monitor: st_platform::monitor_from_rect(rect),
                app: profile.as_ref().map(|r| r.profile.app.clone()),
                paused: None,
                lines: 0,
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
            memory: Memory::default(),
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
                self.queue_utterance(utterance, cx)
            }
            // 文字消失時譯文留著：使用者可能還在讀，下一句出現就會換掉。
            WatchEvent::Cleared { seq } => log::debug!("連續翻譯：第 {seq} 句從畫面上消失"),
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

    fn queue_utterance(&mut self, utterance: Utterance, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_mut() else { return };
        let generation = watch.generation;
        let wait = match watch.last_sent {
            // 記得譯文的句子不用送出，不必等。
            Some(_) if watch.memory.cached(&utterance.text).is_some() => Duration::ZERO,
            Some(at) => MIN_SEND_INTERVAL.saturating_sub(at.elapsed()),
            None => Duration::ZERO,
        };
        if wait.is_zero() {
            watch.timer = None;
            watch.pending = None;
            return self.send_utterance(utterance, cx);
        }
        // 還在等的那一句被新的取代：只有停下來的那一句會送出。
        watch.pending = Some(utterance);
        if watch.timer.is_none() {
            watch.timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| {
                    let Some(watch) = this.watch.as_mut().filter(|w| w.generation == generation) else { return };
                    watch.timer = None;
                    if let Some(utterance) = watch.pending.take() {
                        this.send_utterance(utterance, cx);
                    }
                })
                .ok();
            }));
        }
    }

    fn send_utterance(&mut self, utterance: Utterance, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_ref() else { return };
        // 監看途中設定可能被改：每一句都照當下的設定。快捷鍵被刪掉、不再連續翻譯或換了範圍就停止。
        let shortcut = self
            .settings
            .shortcut(&watch.status.shortcut_id)
            .filter(|s| s.watches() && s.fixed_region.map(screen_rect) == Some(watch.rect));
        let Some(shortcut) = shortcut else { return self.stop_watch(cx) };
        let plan = CapturePlan::shortcut(&self.settings, shortcut);
        let translator = Translator::from_model(&plan.model);
        let prompt = self.settings.presets.iter().find(|p| p.id == plan.preset_id).map(|p| self.settings.render_prompt(p));
        let signature = format!("{}\n{}\n{}", plan.model, self.settings.target_language, prompt.unwrap_or_default());
        let engine = self.settings.ocr.engine;
        let monitor = st_platform::monitor_from_rect(utterance.rect);

        let Some(watch) = self.watch.as_mut() else { return };
        watch.memory.retarget(signature);
        let cached = watch.memory.cached(&utterance.text).map(str::to_string);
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
            "連續翻譯：第 {} 句（修訂 {}）、{} 字{}",
            utterance.seq,
            utterance.revision,
            utterance.text.chars().count(),
            if cached.is_some() { "，沿用先前的譯文" } else if over_limit { "，已達上限" } else { "" }
        );
        // 同一句的補完：直接取代畫面上那半句，半句不留在記錄裡。
        let completes = watch.active.as_ref().filter(|a| a.seq == utterance.seq).map(|a| a.session);
        if completes.is_some() && self.current.as_ref().map(|s| s.id) == completes
            && let Some(mut half) = self.current.take()
        {
            half.stop();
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
        let reuse = ReusedShot { ocr: Some(ocr), ..ReusedShot::default() };
        let id = self.begin_session(plan, monitor, Some(reuse), cx);
        if let Some(s) = self.current.as_mut().filter(|s| s.id == id) {
            s.continuous = true;
        }
        if let Some(watch) = self.watch.as_mut() {
            watch.active = Some(Active { session: id, seq: utterance.seq, source: utterance.text });
        }
        if let Some(text) = cached {
            let Some(s) = self.current.as_mut().filter(|s| s.id == id) else { return };
            s.text = text;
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

    /// 有翻譯記憶的應用程式，最近更新的在前。會讀磁碟：打開頁面或內容變動時呼叫，不要每次重繪都呼叫。
    pub fn memory_profiles(&self) -> Vec<st_memory::ProfileInfo> {
        if !self.persist {
            let info = |p: &st_memory::Profile| st_memory::ProfileInfo {
                app: p.app.clone(),
                title: p.title.clone(),
                terms: p.terms.len(),
                characters: p.characters.len(),
                updated_at: p.updated_at,
            };
            return self.preview_memory.iter().map(info).collect();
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
                updated_at: p.updated_at.max(list.iter().find(|i| i.app.eq_ignore_ascii_case(&p.app)).map_or(0, |i| i.updated_at)),
            };
            list.retain(|i| !i.app.eq_ignore_ascii_case(&p.app));
            list.push(info);
        }
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.app.cmp(&b.app)));
        list
    }

    /// 某個應用程式的翻譯記憶。正在連續翻譯它時是記憶體裡最新的那一份。
    pub fn memory_profile(&self, app: &str) -> Option<st_memory::Profile> {
        if !self.persist {
            return self.preview_memory.iter().find(|p| p.app.eq_ignore_ascii_case(app)).cloned();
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
            match self.preview_memory.iter_mut().find(|p| p.app.eq_ignore_ascii_case(&profile.app)) {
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
        if let Some(live) = self.watch.as_mut().and_then(|w| w.profile.as_mut()).filter(|r| r.profile.app.eq_ignore_ascii_case(&app)) {
            live.profile = profile;
            // 沒寫成功的留到停止監看時再試一次。
            live.dirty = saved.is_err();
        }
        cx.notify();
        saved
    }

    /// 刪掉某個應用程式的翻譯記憶。正在連續翻譯它時，這一輪改用空白的記憶重新開始。
    pub fn delete_memory(&mut self, app: &str, cx: &mut Context<Self>) {
        if !self.persist {
            self.preview_memory.retain(|p| !p.app.eq_ignore_ascii_case(app));
            return cx.notify();
        }
        if let Some(live) = self.watch.as_mut().and_then(|w| w.profile.as_mut()).filter(|r| r.profile.app.eq_ignore_ascii_case(app)) {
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
        self.watch.as_ref().and_then(|w| w.profile.as_ref()).filter(|r| r.profile.app.eq_ignore_ascii_case(app))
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

    /// 這次監看要用的翻譯記憶：依按下快捷鍵時在前景的應用程式（就是被翻譯的那個）。
    fn open_memory(&self) -> Option<Remembered> {
        // 預覽與測試不讀寫使用者的資料。
        if !self.persist || !self.settings.auto_memory {
            return None;
        }
        let app = st_platform::foreground_app()?;
        let store = match st_memory::Store::open(Settings::memory_dir()) {
            Ok(store) => store,
            Err(e) => {
                log::warn!("翻譯記憶無法開啟：{e}");
                return None;
            }
        };
        let mut profile = store.load(&app.exe_name);
        if profile.app.is_empty() {
            profile = st_memory::Profile::new(app.exe_name);
        }
        profile.title = app.title;
        log::info!("翻譯記憶：{} 筆術語、{} 個角色", profile.terms.len(), profile.characters.len());
        Some(Remembered { store, profile, since_update: 0, updating: None, dirty: false })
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
                this.update(cx, |this, cx| this.on_memory_updated(generation, result, cx)).ok();
            }
        });
        remembered.updating = Some((cancel, task));
    }

    fn on_memory_updated(&mut self, generation: u64, result: Result<String, OpenRouterError>, cx: &mut Context<Self>) {
        let Some(watch) = self.watch.as_mut().filter(|w| w.generation == generation) else { return };
        let Some(remembered) = watch.profile.as_mut() else { return };
        remembered.updating = None;
        // 更新失敗不打擾使用者：翻譯照常，下一輪再試。
        match result.map_err(|e| e.to_string()).and_then(|reply| {
            st_memory::apply_extraction(&mut remembered.profile, &reply, unix_now()).map_err(|e| e.to_string())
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
                cx.notify();
            }
            Err(e) => log::warn!("翻譯記憶更新失敗：{e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
