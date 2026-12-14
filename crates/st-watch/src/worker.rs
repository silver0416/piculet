use crate::change::ChangeDetector;
use crate::detection::{Detector, Features, TextChange};
use crate::{PauseReason, Thresholds, Utterance, WatchError, WatchEvent, WatchOptions, WatchStats};
use st_ocr::{BgraImage, Engine, OcrError, OcrOutput};
use st_platform::{RegionFrame, ScreenRect, open_region_source};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};

const STOP_TIMEOUT: Duration = Duration::from_secs(1);
const CALLBACK_IDLE: u8 = 0;
const CALLBACK_ACTIVE: u8 = 1;
const CALLBACK_STOPPED: u8 = 2;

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
    ];
    if intervals
        .into_iter()
        .any(|duration| duration.is_zero() || now.checked_add(duration).is_none())
        || thresholds.active_interval > thresholds.idle_interval
        || thresholds.settle > thresholds.max_wait
        || thresholds.edge_contrast == 0
        || !(1..=16).contains(&thresholds.changed_samples_per_tile)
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
    frame: RegionFrame,
    at: Duration,
    luma: Vec<u8>,
}

struct InFlight {
    version: u64,
    at: Duration,
    rect: ScreenRect,
    captured_at: Instant,
}

fn monitor(options: WatchOptions, control: Arc<Control>, mut sink: impl FnMut(WatchEvent)) {
    let mut emit = |event| control.emit(&mut sink, event);
    let mut source = match open_region_source(options.rect) {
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
    let thresholds = options.thresholds;
    let origin = Instant::now();
    let mut deadline = origin;
    let mut last_sample_started = origin;
    let mut detector = Detector::new(thresholds);
    let mut last_rect = None;
    let mut paused = None;
    let mut latest = None;
    let mut in_flight = None::<InFlight>;

    while !control.cancel.load(Ordering::Acquire) {
        let now = Instant::now();
        if now >= deadline {
            last_sample_started = now;
            match source.next(now, &control.cancel) {
                Ok(Some(frame)) => {
                    control.frames.fetch_add(1, Ordering::Relaxed);
                    if paused.take().is_some() {
                        emit(WatchEvent::Resumed);
                    }
                    if last_rect
                        .replace(frame.rect)
                        .is_some_and(|rect| rect != frame.rect)
                    {
                        detector.reset_visual();
                    }
                    let at = frame.captured_at.saturating_duration_since(origin);
                    let features =
                        Features::from_bgra(frame.width, frame.height, &frame.bgra, thresholds);
                    let luma = detector.observe(at, features);
                    let interval = if in_flight.is_some() {
                        thresholds.active_interval
                    } else {
                        detector.interval()
                    };
                    deadline = last_sample_started + interval;
                    latest = Some(Pending { frame, at, luma });
                }
                Ok(None) => break,
                Err(error) => {
                    let reason = PauseReason::from(error);
                    if paused.as_ref() != Some(&reason) {
                        detector.reset_visual();
                        emit(WatchEvent::Paused(reason.clone()));
                        paused = Some(reason);
                    }
                    latest = None;
                    deadline = Instant::now() + thresholds.idle_interval;
                }
            }
        }

        match receive_results.try_recv() {
            Ok(result) => {
                let flight = in_flight.take().expect("OCR result has an in-flight frame");
                match result {
                    Ok(output) if detector.accepts(flight.version) => {
                        if let Some(event) = event_for(&mut detector, flight, output) {
                            emit(event);
                        }
                        deadline = deadline.min(last_sample_started + detector.interval());
                    }
                    Ok(_) | Err(OcrError::Cancelled) => {}
                    Err(error) => {
                        emit(WatchEvent::Failed(WatchError::Ocr(error)));
                        break;
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                emit(WatchEvent::Failed(WatchError::Ocr(ocr_worker_stopped())));
                break;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }

        if control.cancel.load(Ordering::Acquire) {
            break;
        }
        if in_flight.is_none()
            && latest
                .as_ref()
                .is_some_and(|frame| detector.ready(frame.at, &frame.luma))
        {
            let Pending { frame, at, luma } = latest.take().expect("ready frame");
            let image = BgraImage {
                width: frame.width,
                height: frame.height,
                data: frame.bgra,
            };
            if jobs.send(image).is_err() {
                emit(WatchEvent::Failed(WatchError::Ocr(ocr_worker_stopped())));
                break;
            }
            ocr_worker.thread().unpark();
            control.ocr_attempts.fetch_add(1, Ordering::Relaxed);
            in_flight = Some(InFlight {
                version: detector.submitted(at, luma),
                at,
                rect: frame.rect,
                captured_at: frame.captured_at,
            });
            deadline = deadline.min(last_sample_started + thresholds.active_interval);
        }
        thread::park_timeout(deadline.saturating_duration_since(Instant::now()));
    }
    drop(jobs);
    ocr_worker.thread().unpark();
    let _ = ocr_worker.join();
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

fn event_for(detector: &mut Detector, frame: InFlight, result: OcrOutput) -> Option<WatchEvent> {
    Some(
        match detector.recognized(frame.at, &result.text, &result.lines)? {
            TextChange::Utterance { seq, revision } => WatchEvent::Utterance(Utterance {
                seq,
                revision,
                text: result.text,
                lines: result.lines,
                rect: frame.rect,
                captured_at: frame.captured_at,
            }),
            TextChange::Cleared { seq } => WatchEvent::Cleared { seq },
        },
    )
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
