use crate::change::ChangeDetector;
use crate::detection::{Detector, Features, ReadCause, ReadStamp, TextChange};
use crate::stability::{History, InkSignature, MotionGrid};
use crate::track::{
    self,
    find::{Finder, MIN_READ_INTERVAL},
};
use crate::{PauseReason, Thresholds, Utterance, WatchError, WatchEvent, WatchOptions, WatchStats};
use st_ocr::{BgraImage, Engine, OcrError, OcrOutput};
use st_platform::{PlatformError, RegionFrame, RegionSource, ScreenRect, open_region_source};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};

const STOP_TIMEOUT: Duration = Duration::from_secs(1);
const CALLBACK_IDLE: u8 = 0;
const CALLBACK_ACTIVE: u8 = 1;
const CALLBACK_STOPPED: u8 = 2;

#[cfg(all(test, windows))]
mod replay;

#[derive(Default)]
struct Control {
    cancel: Arc<AtomicBool>,
    callback: AtomicU8,
    ocr_thread: OnceLock<Thread>,
    frames: AtomicU64,
    ocr_attempts: AtomicU64,
}

impl Control {
    fn emit(&self, sink: &mut impl FnMut(WatchEvent), event: WatchEvent) {
        self.deliver(|| sink(event));
    }

    fn deliver(&self, callback: impl FnOnce()) {
        if self
            .callback
            .compare_exchange(
                CALLBACK_IDLE,
                CALLBACK_ACTIVE,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            callback();
            // A stop that arrived during this callback closes delivery permanently.
            let _ = self.callback.compare_exchange(
                CALLBACK_ACTIVE,
                CALLBACK_IDLE,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }
}

/// 單次的畫面變動監看。離開作用域會停止。
pub struct ChangeWatch(WatchHandle);

impl ChangeWatch {
    /// 停止監看。若回呼已開始，最多等待約一秒。
    pub fn stop(self) {
        self.0.stop();
    }
}

pub(crate) fn start_change(
    rect: ScreenRect,
    threshold: f32,
    on_changed: impl FnOnce() + Send + 'static,
) -> Result<ChangeWatch, WatchError> {
    if !(0.0..=1.0).contains(&threshold) {
        return Err(WatchError::InvalidThresholds);
    }
    validate_rect(rect)?;
    spawn(move |control| {
        let Ok(mut source) = open_region_source(rect) else {
            return;
        };
        let mut detector = ChangeDetector::new(threshold);
        let mut deadline = Instant::now();
        loop {
            match source.next(deadline, &control.cancel) {
                Ok(Some(frame)) => {
                    if detector.observe(&frame) {
                        control.deliver(on_changed);
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => detector.reset(),
            }
            deadline = Instant::now() + Duration::from_millis(500);
        }
    })
    .map(ChangeWatch)
}

pub struct WatchHandle {
    control: Arc<Control>,
    worker: Option<JoinHandle<()>>,
    finished: Receiver<()>,
}

impl WatchHandle {
    /// 喚醒監看執行緒並等待停止。一秒內未退出時，讓已開始的回呼自行返回。
    /// 停止後不會派送新的回呼。從回呼內停止時跳過等待自身。
    pub fn stop(mut self) {
        self.shutdown();
    }

    pub fn stats(&self) -> WatchStats {
        WatchStats {
            captured_frames: self.control.frames.load(Ordering::Relaxed),
            ocr_attempts: self.control.ocr_attempts.load(Ordering::Relaxed),
        }
    }

    fn shutdown(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.control
            .callback
            .store(CALLBACK_STOPPED, Ordering::Release);
        self.control.cancel.store(true, Ordering::Release);
        worker.thread().unpark();
        if let Some(ocr) = self.control.ocr_thread.get() {
            ocr.unpark();
        }
        if worker.thread().id() != thread::current().id()
            && self.finished.recv_timeout(STOP_TIMEOUT) != Err(mpsc::RecvTimeoutError::Timeout)
        {
            let _ = worker.join();
        }
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(crate) fn start(
    options: WatchOptions,
    sink: impl FnMut(WatchEvent) + Send + 'static,
) -> Result<WatchHandle, WatchError> {
    validate(options.thresholds)?;
    validate_rect(options.rect)?;
    spawn(move |control| monitor(options, control, sink))
}

fn validate_rect(rect: ScreenRect) -> Result<(), WatchError> {
    if !cfg!(windows) {
        return Err(WatchError::Capture(st_platform::PlatformError::Unsupported));
    }
    if rect.width == 0 || rect.height == 0 {
        return Err(WatchError::Capture(
            st_platform::PlatformError::RegionOutsideDesktop,
        ));
    }
    Ok(())
}

fn validate(thresholds: Thresholds) -> Result<(), WatchError> {
    let now = Instant::now();
    let intervals = [
        thresholds.idle_interval,
        thresholds.active_interval,
        thresholds.max_wait,
        thresholds.empty_confirmation,
        thresholds.fallback_interval,
        thresholds.motion_interval,
    ];
    if intervals
        .into_iter()
        .any(|duration| duration.is_zero() || now.checked_add(duration).is_none())
        || thresholds.active_interval > thresholds.idle_interval
        || thresholds.settle > thresholds.max_wait
        || thresholds.edge_contrast == 0
        || !(1..=16).contains(&thresholds.changed_samples_per_tile)
        || thresholds.min_line_confidence_percent > 100
    {
        Err(WatchError::InvalidThresholds)
    } else {
        Ok(())
    }
}

fn spawn(run: impl FnOnce(Arc<Control>) + Send + 'static) -> Result<WatchHandle, WatchError> {
    let control = Arc::new(Control::default());
    let (finish, finished) = mpsc::channel();
    let worker = thread::Builder::new()
        .name("piculet-watch".into())
        .spawn({
            let control = Arc::clone(&control);
            move || {
                run(control);
                drop(finish);
            }
        })
        .map_err(|error| WatchError::Worker(error.to_string()))?;
    Ok(WatchHandle {
        control,
        worker: Some(worker),
        finished,
    })
}

struct Pending {
    frame: Arc<BgraImage>,
    rect: ScreenRect,
    captured_at: Instant,
    at: Duration,
    luma: Vec<Option<u8>>,
}

struct InFlight {
    stamp: ReadStamp,
    at: Duration,
    rect: ScreenRect,
    captured_at: Instant,
    original_frame: Arc<BgraImage>,
    motion: MotionGrid,
}

trait Runtime {
    fn now(&self) -> Instant;
    fn capture(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError>;
    fn poll(&mut self) -> Result<Result<OcrOutput, OcrError>, mpsc::TryRecvError>;
    fn submit(&mut self, image: BgraImage) -> Result<(), OcrError>;
    fn wait_until(&mut self, deadline: Instant);
}

struct Live {
    source: RegionSource,
    jobs: mpsc::SyncSender<BgraImage>,
    results: Receiver<Result<OcrOutput, OcrError>>,
    ocr: Thread,
}

impl Runtime for Live {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn capture(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<Option<RegionFrame>, PlatformError> {
        self.source.next(deadline, cancel)
    }

    fn poll(&mut self) -> Result<Result<OcrOutput, OcrError>, mpsc::TryRecvError> {
        self.results.try_recv()
    }

    fn submit(&mut self, image: BgraImage) -> Result<(), OcrError> {
        self.jobs.send(image).map_err(|_| ocr_worker_stopped())?;
        self.ocr.unpark();
        Ok(())
    }

    fn wait_until(&mut self, deadline: Instant) {
        thread::park_timeout(deadline.saturating_duration_since(Instant::now()));
    }
}

fn monitor(options: WatchOptions, control: Arc<Control>, mut sink: impl FnMut(WatchEvent)) {
    let mut emit = |event| control.emit(&mut sink, event);
    let source = match open_region_source(options.rect) {
        Ok(source) => source,
        Err(error) => {
            emit(WatchEvent::Failed(WatchError::Capture(error)));
            return;
        }
    };

    let (jobs, receive_jobs) = mpsc::sync_channel(1);
    let (results, receive_results) = mpsc::channel();
    let ocr_worker = thread::Builder::new()
        .name("piculet-watch-ocr".into())
        .spawn({
            let control = Arc::clone(&control);
            let monitor = thread::current();
            move || {
                let _ = control.ocr_thread.set(thread::current());
                recognize(options.ocr, receive_jobs, results, &control.cancel, monitor);
            }
        });
    let ocr_worker = match ocr_worker {
        Ok(worker) => worker,
        Err(error) => {
            emit(WatchEvent::Failed(WatchError::Worker(error.to_string())));
            return;
        }
    };
    let mut runtime = Live {
        source,
        jobs,
        results: receive_results,
        ocr: ocr_worker.thread().clone(),
    };
    run(
        &mut runtime,
        options.thresholds,
        options.find_subtitles,
        &control,
        |_, event| emit(event),
    );
    drop(runtime);
    ocr_worker.thread().unpark();
    let _ = ocr_worker.join();
}

fn run(
    runtime: &mut impl Runtime,
    thresholds: Thresholds,
    find_subtitles: bool,
    control: &Control,
    mut emit: impl FnMut(Instant, WatchEvent),
) {
    let origin = runtime.now();
    let mut deadline = origin;
    let mut detector = Detector::new(thresholds);
    let mut finder = find_subtitles.then(Finder::default);
    if find_subtitles {
        detector.use_whole_region();
    }
    let mut last_find_read = None;
    let mut history = History::new();
    let mut signature = InkSignature::default();
    let mut last_rect = None;
    let mut paused = None;
    let mut latest = None;
    let mut in_flight = None::<InFlight>;

    while !control.cancel.load(Ordering::Acquire) {
        let now = runtime.now();
        if now >= deadline {
            match runtime.capture(now, &control.cancel) {
                Ok(Some(frame)) => {
                    control.frames.fetch_add(1, Ordering::Relaxed);
                    if paused.take().is_some() {
                        emit(runtime.now(), WatchEvent::Resumed);
                    }
                    if last_rect
                        .replace(frame.rect)
                        .is_some_and(|rect| rect != frame.rect)
                    {
                        detector.reset_visual();
                        history.clear();
                        signature = InkSignature::default();
                        if let Some(finder) = &mut finder {
                            *finder = Finder::default();
                        }
                    }
                    let at = frame.captured_at.saturating_duration_since(origin);
                    let original = Arc::new(BgraImage {
                        width: frame.width,
                        height: frame.height,
                        data: frame.bgra,
                    });
                    let interval =
                        History::interval(&original, thresholds.active_interval, thresholds.settle);
                    history.push(at, Arc::clone(&original), thresholds.settle);
                    deadline = now + interval;
                    latest = history.ready(thresholds.settle, interval).then(|| {
                        let features = Features::stable(
                            frame.width,
                            frame.height,
                            &history.view(),
                            thresholds,
                        );
                        Pending {
                            frame: original,
                            rect: frame.rect,
                            captured_at: frame.captured_at,
                            at,
                            luma: detector.observe(at, features),
                        }
                    });
                }
                Ok(None) => break,
                Err(error) => {
                    let reason = PauseReason::from(error);
                    if paused.as_ref() != Some(&reason) {
                        detector.reset_visual();
                        history.clear();
                        signature = InkSignature::default();
                        emit(runtime.now(), WatchEvent::Paused(reason.clone()));
                        paused = Some(reason);
                    }
                    latest = None;
                    deadline = runtime.now() + thresholds.idle_interval;
                }
            }
        }

        match runtime.poll() {
            Ok(result) => {
                let flight = in_flight.take().expect("OCR result has an in-flight frame");
                match result {
                    Ok(output) if detector.accepts(flight.stamp) => {
                        if let Some(event) = event_for(
                            &mut detector,
                            &mut signature,
                            finder.as_mut(),
                            thresholds,
                            flight,
                            output,
                        ) {
                            emit(runtime.now(), event);
                        }
                    }
                    Ok(_) | Err(OcrError::Cancelled) => {}
                    Err(error) => {
                        emit(runtime.now(), WatchEvent::Failed(WatchError::Ocr(error)));
                        break;
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                emit(
                    runtime.now(),
                    WatchEvent::Failed(WatchError::Ocr(ocr_worker_stopped())),
                );
                break;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }

        if control.cancel.load(Ordering::Acquire) {
            break;
        }
        if in_flight.is_none()
            && last_find_read.is_none_or(|last| runtime.now() - last >= MIN_READ_INTERVAL)
            && let Some(cause) = latest.as_ref().and_then(|frame| {
                detector.ready(frame.at, &frame.luma).filter(|&cause| {
                    find_subtitles
                        || detector.can_reread_visible_ink(frame.at, cause)
                        || !signature.appears_in(&frame.frame)
                })
            })
        {
            let Pending {
                frame,
                rect,
                captured_at,
                at,
                luma,
            } = latest.take().expect("ready frame");
            let (image, motion) = history.composite();
            if find_subtitles {
                last_find_read = Some(runtime.now());
            }
            if let Err(error) = runtime.submit(image) {
                emit(runtime.now(), WatchEvent::Failed(WatchError::Ocr(error)));
                break;
            }
            control.ocr_attempts.fetch_add(1, Ordering::Relaxed);
            in_flight = Some(InFlight {
                stamp: detector.submitted(at, luma, cause),
                at,
                rect,
                captured_at,
                original_frame: frame,
                motion,
            });
        }
        runtime.wait_until(deadline);
    }
}

fn recognize(
    engine: Engine,
    jobs: Receiver<BgraImage>,
    results: Sender<Result<OcrOutput, OcrError>>,
    cancel: &Arc<AtomicBool>,
    monitor: Thread,
) {
    while !cancel.load(Ordering::Acquire) {
        let image = match jobs.try_recv() {
            Ok(image) => image,
            Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => {
                thread::park();
                continue;
            }
        };
        let result = st_ocr::recognize(image, &engine, Arc::clone(cancel));
        if results.send(result).is_err() {
            break;
        }
        monitor.unpark();
    }
}

fn event_for(
    detector: &mut Detector,
    signature: &mut InkSignature,
    mut finder: Option<&mut Finder>,
    thresholds: Thresholds,
    frame: InFlight,
    mut result: OcrOutput,
) -> Option<WatchEvent> {
    if let Some(finder) = finder.as_mut() {
        result = finder.select(
            frame.at,
            &frame.original_frame,
            track::filter(result, thresholds.min_line_confidence_percent),
        );
    }
    let ink_still_visible = finder
        .as_ref()
        .is_none_or(|finder| finder.same_selected_position(&result.lines))
        && signature.appears_in(&frame.original_frame);
    let wait = match frame.motion.density(&result.lines) {
        4.. => thresholds.active_interval.saturating_mul(2),
        1..=3 => thresholds.active_interval,
        _ if frame.stamp.cause == ReadCause::MaxWait => thresholds.active_interval,
        _ => Duration::ZERO,
    };
    let (change, result) = detector.recognized(frame.at, result, ink_still_visible, wait)?;
    Some(match change {
        TextChange::Utterance { seq, revision } => {
            if let Some(finder) = finder {
                finder.sent(&result.lines, revision);
            }
            *signature = InkSignature::from_lines(&frame.original_frame, &result.lines);
            WatchEvent::Utterance(Utterance {
                seq,
                revision,
                text: result.text,
                lines: result.lines,
                rect: frame.rect,
                captured_at: frame.captured_at,
                original_frame: frame.original_frame,
            })
        }
        TextChange::Cleared { seq } => {
            if let Some(finder) = finder {
                finder.cleared();
            }
            *signature = InkSignature::default();
            WatchEvent::Cleared { seq }
        }
    })
}

fn ocr_worker_stopped() -> OcrError {
    OcrError::Engine(
        st_i18n::tr!(
            zh_tw: "文字辨識工作執行緒已結束",
            zh_cn: "文字识别工作线程已结束",
            ja: "文字認識のワーカースレッドは終了しました",
            en: "The text recognition worker has stopped",
        )
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utterance_reuses_the_original_capture_allocation() {
        let thresholds = Thresholds::default();
        let mut detector = Detector::new(thresholds);
        let mut history = History::new();
        let original = Arc::new(BgraImage {
            width: 32,
            height: 16,
            data: [42, 53, 64, 255].repeat(512),
        });
        history.push(Duration::ZERO, Arc::clone(&original), thresholds.settle);
        let captured_at = Instant::now();
        let frame = InFlight {
            stamp: detector.submitted(Duration::ZERO, Vec::new(), ReadCause::Settled),
            at: Duration::ZERO,
            rect: ScreenRect {
                x: 32,
                y: 16,
                width: 32,
                height: 16,
            },
            captured_at,
            original_frame: Arc::clone(&original),
            motion: history.composite().1,
        };
        let output = OcrOutput {
            text: "字幕".into(),
            lines: Vec::new(),
            language: None,
            elapsed: Duration::ZERO,
        };
        let Some(WatchEvent::Utterance(utterance)) = event_for(
            &mut detector,
            &mut InkSignature::default(),
            None,
            thresholds,
            frame,
            output,
        ) else {
            panic!("expected an utterance");
        };
        assert!(Arc::ptr_eq(&utterance.original_frame, &original));
        assert_eq!(utterance.captured_at, captured_at);
    }

    #[test]
    fn drop_wakes_a_sleeping_worker() {
        let (started, ready) = mpsc::channel();
        let (stopped, done) = mpsc::channel();
        let handle = spawn(move |control| {
            started.send(()).unwrap();
            while !control.cancel.load(Ordering::Acquire) {
                thread::park();
            }
            stopped.send(()).unwrap();
        })
        .unwrap();
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(handle);
        done.try_recv()
            .expect("Drop waited for the worker before returning");
    }

    #[test]
    fn slow_callback_cannot_prolong_stop_or_start_another_callback() {
        let (entered, waiting) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (exited, finished) = mpsc::channel();
        let handle = spawn(move |control| {
            let mut callbacks = 0;
            let mut sink = |_| {
                callbacks += 1;
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
            };
            control.emit(&mut sink, WatchEvent::Resumed);
            control.emit(&mut sink, WatchEvent::Resumed);
            exited.send(callbacks).unwrap();
        })
        .unwrap();
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        let at = Instant::now();
        handle.stop();
        assert!(at.elapsed() < Duration::from_secs(2));
        release.send(()).unwrap();
        assert_eq!(finished.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
    }
}
