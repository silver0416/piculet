use crate::worker::{self, Job, Recognition};
use crate::{BgraImage, OcrError, OcrLine};
use st_paddle::{PaddleError, PaddleOcr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock, atomic::AtomicBool};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(120);

enum Command {
    Recognize(PathBuf, Job),
    Remove(PathBuf, Sender<Result<(), PaddleError>>),
    #[cfg(all(windows, test))]
    IsCached(Sender<bool>),
}

fn queue() -> Result<&'static Sender<Command>, OcrError> {
    static QUEUE: OnceLock<Result<Sender<Command>, OcrError>> = OnceLock::new();
    QUEUE
        .get_or_init(|| worker::spawn("Piculet-paddle-ocr", run))
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn model_path(models_dir: &Path) -> PathBuf {
    models_dir.join(st_paddle::MODEL_DIR_NAME)
}

pub(crate) fn recognize(
    image: BgraImage,
    models_dir: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<Recognition, OcrError> {
    let queue = queue()?;
    worker::recognize(image, cancel, |job| {
        queue
            .send(Command::Recognize(model_path(models_dir), job))
            .map_err(|_| worker::disconnected())
    })
}

pub(crate) fn remove(models_dir: &Path) -> Result<(), String> {
    let (reply, receive) = mpsc::channel();
    queue()
        .map_err(|error| error.to_string())?
        .send(Command::Remove(model_path(models_dir), reply))
        .map_err(|_| worker::disconnected().to_string())?;
    receive
        .recv()
        .map_err(|_| worker::disconnected().to_string())?
        .map_err(|error| error.to_string())
}

struct Cached {
    directory: PathBuf,
    engine: PaddleOcr,
    last_used: Instant,
}

fn run(commands: Receiver<Command>) {
    let mut cached: Option<Cached> = None;
    loop {
        let command = if let Some(model) = &cached {
            match commands.recv_timeout(IDLE.saturating_sub(model.last_used.elapsed())) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => {
                    cached = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else if let Ok(command) = commands.recv() {
            command
        } else {
            break;
        };
        if cached
            .as_ref()
            .is_some_and(|model| model.last_used.elapsed() >= IDLE)
        {
            cached = None;
        }
        match command {
            Command::Recognize(directory, job) => {
                let result =
                    st_i18n::scoped(job.lang, || recognize_job(&mut cached, directory, &job));
                let _ = job.reply.send(result);
            }
            Command::Remove(directory, reply) => {
                if cached
                    .as_ref()
                    .is_some_and(|model| model.directory == directory)
                {
                    cached = None;
                }
                let _ = reply.send(st_paddle::remove(&directory));
            }
            #[cfg(all(windows, test))]
            Command::IsCached(reply) => {
                let _ = reply.send(cached.is_some());
            }
        }
    }
}

fn recognize_job(
    cached: &mut Option<Cached>,
    directory: PathBuf,
    job: &Job,
) -> Result<Recognition, OcrError> {
    worker::check_cancel(&job.cancel)?;
    if !st_paddle::is_installed(&directory) {
        if cached
            .as_ref()
            .is_some_and(|model| model.directory == directory)
        {
            *cached = None;
        }
        return Err(OcrError::ModelsMissing);
    }
    if cached
        .as_ref()
        .is_some_and(|model| model.directory != directory)
    {
        *cached = None;
    }
    let model = match cached {
        Some(model) => model,
        None => {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            let threads = (cores / 2).clamp(1, 4);
            let engine = PaddleOcr::load(&directory, threads).map_err(paddle_error)?;
            cached.insert(Cached {
                directory,
                engine,
                last_used: Instant::now(),
            })
        }
    };
    worker::check_cancel(&job.cancel)?;
    let result = model.engine.recognize(
        job.image.width,
        job.image.height,
        &job.image.data,
        &job.cancel,
    );
    model.last_used = Instant::now();
    let lines = result
        .map_err(paddle_error)?
        .into_iter()
        .filter(|line| line.score >= 0.5 && !line.text.trim().is_empty())
        .map(|line| OcrLine {
            text: line.text,
            x: line.x,
            y: line.y,
            width: line.width,
            height: line.height,
            score: Some(line.score),
        })
        .collect();
    Ok((lines, None))
}

fn paddle_error(error: PaddleError) -> OcrError {
    match error {
        PaddleError::NotInstalled => OcrError::ModelsMissing,
        PaddleError::Cancelled => OcrError::Cancelled,
        error => OcrError::Engine(error.to_string()),
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use crate::synthetic::{FIXTURES, draw, memory_mib};
    use crate::{Engine, paddle_models};

    #[test]
    fn returns_models_missing_without_downloading() {
        let absent = std::env::temp_dir().join(format!("st-ocr-missing-{}", std::process::id()));
        assert!(!absent.exists());
        let (_, font, text) = FIXTURES[3];
        let result = crate::recognize(
            draw(640, 120, font, 22, text, 1, 1),
            &Engine::Paddle {
                models_dir: absent.clone(),
            },
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(result, Err(OcrError::ModelsMissing));
        assert!(!absent.exists());
    }

    #[test]
    #[ignore = "requires verified PP-OCRv5 model files and waits two minutes for eviction"]
    fn synthetic_paddle_benchmark_and_idle_eviction() {
        let models_dir = PathBuf::from(std::env::var_os("ST_OCR_TEST_MODELS").unwrap());
        if !paddle_models::is_installed(&models_dir) {
            assert_eq!(std::env::var("ST_OCR_TEST_DOWNLOAD").as_deref(), Ok("1"));
            paddle_models::download(&models_dir, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        }
        let engine = Engine::Paddle { models_dir };
        let cancel = Arc::new(AtomicBool::new(false));
        let (baseline, _, private_before) = memory_mib();
        let (_, font, text) = FIXTURES[3];
        for attempt in 0..4 {
            let output = crate::recognize(
                draw(2560, 1440, font, 21, text, 3, 36),
                &engine,
                Arc::clone(&cancel),
            )
            .unwrap();
            assert!(!output.text.is_empty() && output.language.is_none());
            eprintln!(
                "Paddle 2560x1440 attempt={attempt} lines={} chars={} ms={:.2}",
                output.lines.len(),
                output.text.chars().count(),
                output.elapsed.as_secs_f64() * 1000.0,
            );
        }
        for (language, font, text) in FIXTURES {
            let output = crate::recognize(
                draw(640, 120, font, 29, text, 1, 1),
                &engine,
                Arc::clone(&cancel),
            )
            .unwrap();
            assert!(!output.text.is_empty());
            assert!(
                output
                    .lines
                    .iter()
                    .all(|line| { line.score.is_some_and(|score| (0.5..=1.0).contains(&score)) })
            );
            eprintln!(
                "Paddle {}: exact match = {}",
                language.code(),
                output.text == text
            );
        }
        let (warm, peak, private_warm) = memory_mib();
        assert!(is_cached());
        std::thread::sleep(IDLE + Duration::from_secs(2));
        let (idle, _, private_idle) = memory_mib();
        assert!(!is_cached());
        eprintln!(
            "Paddle process RSS MiB: before={baseline:.1} warm={warm:.1} peak={peak:.1} idle={idle:.1}; private MiB: before={private_before:.1} warm={private_warm:.1} idle={private_idle:.1}"
        );
    }

    fn is_cached() -> bool {
        let (reply, receive) = mpsc::channel();
        queue().unwrap().send(Command::IsCached(reply)).unwrap();
        receive.recv().unwrap()
    }
}
