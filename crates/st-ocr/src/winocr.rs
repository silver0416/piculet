use crate::layout::append_word;
use crate::worker;
use crate::{BgraImage, OcrError, OcrLanguage, OcrLine, OcrOutput};
use image::{DynamicImage, RgbaImage, imageops};
use st_i18n::{Lang, tr};
use std::collections::HashMap;
use std::ops::Range;
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock, atomic::AtomicBool};
use std::time::{Duration, Instant};
use windows::Foundation::Rect;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapBufferAccessMode, BitmapPixelFormat, SoftwareBitmap,
};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Win32::System::WinRT::{
    IMemoryBufferByteAccess, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
};
use windows::core::{HSTRING, Interface};
use windows_future::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};

enum Command {
    Languages(Sender<Vec<OcrLanguage>>),
    Recognize(Batch),
}

type Reply = (usize, Result<OcrOutput, OcrError>);

struct Batch {
    image: BgraImage,
    tags: Vec<String>,
    cancel: Arc<AtomicBool>,
    lang: Lang,
    reply: Sender<Reply>,
}

fn queue() -> Result<&'static Sender<Command>, OcrError> {
    static QUEUE: OnceLock<Result<Sender<Command>, OcrError>> = OnceLock::new();
    QUEUE
        .get_or_init(|| worker::spawn("Piculet-windows-ocr", run))
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn languages() -> Vec<OcrLanguage> {
    let (reply, receive) = mpsc::channel();
    if let Ok(queue) = queue()
        && queue.send(Command::Languages(reply)).is_ok()
    {
        return receive.recv().unwrap_or_default();
    }
    Vec::new()
}

pub(crate) fn recognize_each(
    image: BgraImage,
    tags: &[String],
    cancel: Arc<AtomicBool>,
) -> Vec<(String, Result<OcrOutput, OcrError>)> {
    if tags.is_empty() {
        return Vec::new();
    }
    let (reply, receive) = mpsc::channel();
    let submitted = worker::check_cancel(&cancel)
        .and_then(|()| crate::validate_image(&image))
        .and_then(|()| {
            queue()?
                .send(Command::Recognize(Batch {
                    image,
                    tags: tags.to_vec(),
                    cancel: Arc::clone(&cancel),
                    lang: st_i18n::current(),
                    reply,
                }))
                .map_err(|_| worker::disconnected())
        });
    let mut outputs = vec![None; tags.len()];
    let error = match submitted {
        Ok(()) => receive_batch(&receive, &mut outputs, &cancel),
        Err(error) => error,
    };
    tags.iter()
        .cloned()
        .zip(
            outputs
                .into_iter()
                .map(|result| result.unwrap_or_else(|| Err(error.clone()))),
        )
        .collect()
}

fn receive_batch(
    receive: &Receiver<Reply>,
    outputs: &mut [Option<Result<OcrOutput, OcrError>>],
    cancel: &AtomicBool,
) -> OcrError {
    let mut remaining = outputs.len();
    while remaining > 0 {
        if worker::check_cancel(cancel).is_err() {
            for (index, result) in receive.try_iter() {
                outputs[index] = Some(result);
            }
            return OcrError::Cancelled;
        }
        match receive.recv_timeout(Duration::from_millis(20)) {
            Ok((index, result)) => {
                outputs[index] = Some(result);
                remaining -= 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return worker::check_cancel(cancel)
                    .err()
                    .unwrap_or_else(worker::disconnected);
            }
        }
    }
    // No output slots are empty if each reply arrived.
    OcrError::Cancelled
}

struct Apartment;

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        // This dedicated worker never runs a GUI or initializes an STA.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn run(commands: Receiver<Command>) {
    let apartment = Apartment::enter();
    let mut engines = HashMap::new();
    for command in commands {
        match command {
            Command::Languages(reply) => {
                let langs = if apartment.is_ok() {
                    installed_languages().unwrap_or_default()
                } else {
                    Vec::new()
                };
                engines.retain(|key: &String, _| {
                    langs
                        .iter()
                        .any(|language| language.tag.eq_ignore_ascii_case(key))
                });
                let _ = reply.send(langs);
            }
            Command::Recognize(batch) => st_i18n::scoped(batch.lang, || {
                let maximum = apartment
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|_| OcrEngine::MaxImageDimension())
                    .map_err(windows_error);
                match maximum {
                    Ok(maximum) => run_batch(&batch, &mut engines, maximum),
                    Err(error) => {
                        for index in 0..batch.tags.len() {
                            let _ = batch.reply.send((index, Err(error.clone())));
                        }
                    }
                }
            }),
        }
    }
}

fn installed_languages() -> windows::core::Result<Vec<OcrLanguage>> {
    let mut langs = Vec::new();
    let languages = OcrEngine::AvailableRecognizerLanguages()?;
    for index in 0..languages.Size()? {
        let language = languages.GetAt(index)?;
        let tag = language.LanguageTag()?.to_string();
        let name = language
            .NativeName()
            .map_or_else(|_| tag.clone(), |name| name.to_string());
        langs.push(OcrLanguage { tag, name });
    }
    Ok(langs)
}

fn engine_for<'a>(
    engines: &'a mut HashMap<String, OcrEngine>,
    tag: &str,
) -> Result<&'a OcrEngine, OcrError> {
    use std::collections::hash_map::Entry;
    Ok(match engines.entry(tag.to_ascii_lowercase()) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => {
            let installed = installed_languages().map_err(windows_error)?;
            let language = installed
                .iter()
                .find(|language| language.tag.eq_ignore_ascii_case(tag))
                .ok_or_else(|| OcrError::LanguageNotInstalled(tag.into()))?;
            let language = Language::CreateLanguage(&HSTRING::from(language.tag.as_str()))
                .map_err(windows_error)?;
            let engine = OcrEngine::TryCreateFromLanguage(&language).map_err(windows_error)?;
            entry.insert(engine)
        }
    })
}

fn fit_size(width: u32, height: u32, maximum: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest > maximum {
        let scale =
            |value| ((u64::from(value) * u64::from(maximum) / u64::from(longest)) as u32).max(1);
        return (scale(width), scale(height));
    }
    (width, height)
}

fn concurrency_budget(languages: usize) -> usize {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let minimum = if languages > 1 { 2 } else { 1 };
    (threads / 2).clamp(minimum, 4)
}

fn run_batch(batch: &Batch, engines: &mut HashMap<String, OcrEngine>, maximum: u32) {
    let capacity = concurrency_budget(batch.tags.len());
    let image = &batch.image;
    let dimensions = fit_size(image.width, image.height, maximum);
    let bandable = dimensions == (image.width, image.height)
        && image.height >= 900
        && u64::from(image.width) * u64::from(image.height) >= 1920 * 1080;

    for (wave, tags) in batch.tags.chunks(capacity).enumerate() {
        if worker::check_cancel(&batch.cancel).is_err() {
            break;
        }
        let bands = if bandable {
            bands_per_language(tags, capacity)
        } else {
            vec![1; tags.len()]
        };
        let mut pending = Vec::new();
        for (index, (tag, bands)) in tags.iter().zip(bands).enumerate() {
            let index = wave * capacity + index;
            match start_language(index, tag, engines, batch, dimensions, bands as u32) {
                Ok(candidate) => pending.push(candidate),
                Err(error) => {
                    let _ = batch.reply.send((index, Err(error)));
                }
            }
        }
        let (wake, completions) = mpsc::channel();
        for piece in pending
            .iter()
            .filter_map(|entry| entry.pieces.as_ref().ok())
            .flatten()
        {
            let wake = wake.clone();
            let _ = piece
                .operation
                .SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
                    let _ = wake.send(());
                    Ok(())
                }));
        }
        while !pending.is_empty() {
            // Publish a finished language without waiting for earlier languages in the input.
            if let Some(index) = pending.iter().position(PendingLanguage::ready) {
                let entry = pending.swap_remove(index);
                let index = entry.index;
                let result = finish_language(entry, batch, dimensions, maximum);
                let _ = batch.reply.send((index, result));
            } else {
                // Continue draining after cancellation, and poll as a fallback if registration failed.
                let _ = completions.recv_timeout(Duration::from_millis(15));
            }
        }
    }
}

fn bands_per_language(tags: &[String], capacity: usize) -> Vec<usize> {
    let mut bands = (0..tags.len())
        .map(|index| capacity / tags.len() + usize::from(index < capacity % tags.len()))
        .collect::<Vec<_>>();
    if capacity == 4
        && tags.len() == 2
        && let Some(index) = tags
            .iter()
            .position(|tag| Lang::from_tag(tag) == Some(Lang::ZhTw))
        && Lang::from_tag(&tags[1 - index]) == Some(Lang::Ja)
    {
        // Traditional Chinese takes longer on dense Japanese text than the Japanese engine.
        bands[index] = 3;
        bands[1 - index] = 1;
    }
    bands
}

struct PendingLanguage {
    index: usize,
    engine: OcrEngine,
    tag: String,
    started: Instant,
    pieces: Result<Vec<Piece>, OcrError>,
    bands: u32,
}

impl PendingLanguage {
    fn ready(&self) -> bool {
        match &self.pieces {
            Ok(pieces) => pieces
                .iter()
                .all(|piece| !matches!(piece.operation.Status(), Ok(AsyncStatus::Started))),
            Err(_) => true,
        }
    }
}

struct Piece {
    operation: IAsyncOperation<OcrResult>,
    _engine: OcrEngine,
    _bitmap: SoftwareBitmap,
    scale_x: f32,
    scale_y: f32,
    band: Option<(u32, Range<u32>)>,
}

impl Piece {
    fn start(
        engine: OcrEngine,
        bitmap: SoftwareBitmap,
        scale_x: f32,
        scale_y: f32,
        band: Option<(u32, Range<u32>)>,
    ) -> Result<Self, OcrError> {
        let operation = engine.RecognizeAsync(&bitmap).map_err(windows_error)?;
        Ok(Self {
            operation,
            _engine: engine,
            _bitmap: bitmap,
            scale_x,
            scale_y,
            band,
        })
    }

    fn finish(self, cancel: &AtomicBool) -> Result<Vec<OcrLine>, OcrError> {
        let result = self.operation.get();
        worker::check_cancel(cancel)?;
        let result = result.map_err(windows_error)?;
        let mut lines =
            extract_lines(&result, self.scale_x, self.scale_y).map_err(windows_error)?;
        if let Some((start, core)) = self.band {
            lines.retain_mut(|line| {
                line.y += start as f32;
                let center = line.y + line.height / 2.0;
                center >= core.start as f32 && center < core.end as f32
            });
        }
        Ok(lines)
    }
}

fn start_language(
    index: usize,
    tag: &str,
    engines: &mut HashMap<String, OcrEngine>,
    batch: &Batch,
    dimensions: (u32, u32),
    bands: u32,
) -> Result<PendingLanguage, OcrError> {
    worker::check_cancel(&batch.cancel)?;
    let started = Instant::now();
    let engine = engine_for(engines, tag)?.clone();
    let language = engine.RecognizerLanguage().map_err(windows_error)?;
    let tag = language.LanguageTag().map_err(windows_error)?.to_string();
    let pieces = if bands > 1 {
        let overlap = if batch.tags.len() == 1 { 60 } else { 32 };
        start_bands(&language, &batch.image, bands, overlap, &batch.cancel)
    } else {
        let native = if batch.tags.len() == 1 {
            Ok(engine.clone())
        } else {
            // Also covers duplicate input tags. A WinRT engine only accepts one in-flight call.
            OcrEngine::TryCreateFromLanguage(&language).map_err(windows_error)
        };
        native
            .and_then(|native| start_at(native, &batch.image, dimensions, &batch.cancel))
            .map(|piece| vec![piece])
    };
    Ok(PendingLanguage {
        index,
        started,
        engine,
        tag,
        pieces,
        bands,
    })
}

fn start_bands(
    language: &Language,
    image: &BgraImage,
    bands: u32,
    overlap: u32,
    cancel: &AtomicBool,
) -> Result<Vec<Piece>, OcrError> {
    let stride = image.width as usize * 4;
    let mut pieces: Vec<Piece> = Vec::new();
    for band in 0..bands {
        let piece = (|| {
            worker::check_cancel(cancel)?;
            let top = band * image.height / bands;
            let bottom = (band + 1) * image.height / bands;
            let start = top.saturating_sub(overlap);
            let end = (bottom + overlap).min(image.height);
            let data = &image.data[start as usize * stride..end as usize * stride];
            let bitmap = software_bitmap(image.width, end - start, data).map_err(windows_error)?;
            let engine = OcrEngine::TryCreateFromLanguage(language).map_err(windows_error)?;
            Piece::start(engine, bitmap, 1.0, 1.0, Some((start, top..bottom)))
        })();
        match piece {
            Ok(piece) => pieces.push(piece),
            Err(error) => {
                for piece in pieces {
                    let _ = piece.operation.get();
                }
                return Err(error);
            }
        }
    }
    Ok(pieces)
}

fn finish_language(
    entry: PendingLanguage,
    batch: &Batch,
    dimensions: (u32, u32),
    maximum: u32,
) -> Result<OcrOutput, OcrError> {
    let cancel = &batch.cancel;
    let image = &batch.image;
    let mut lines = entry.pieces.and_then(|pieces| {
        let mut output = Ok(Vec::new());
        for piece in pieces {
            let result = piece.finish(cancel);
            if let Ok(lines) = &mut output {
                match result {
                    Ok(result) => lines.extend(result),
                    Err(error) => output = Err(error),
                }
            }
        }
        output
    });
    worker::check_cancel(cancel)?;
    // Recover from runtimes that reject banded OCR, or from layouts missed by all bands.
    if entry.bands > 1 && !matches!(&lines, Ok(lines) if !lines.is_empty()) {
        lines = recognize_at(&entry.engine, image, dimensions, cancel);
    }
    let mut lines = lines?;
    let (width, height) = (image.width, image.height);
    let area = u64::from(width) * u64::from(height);
    let is_small = width.min(height) <= 640 && area <= 675_000;
    let mostly_small_text =
        lines.iter().filter(|line| line.height < 14.0).count() > lines.len() / 2;
    if is_small && (lines.is_empty() || mostly_small_text) && width.max(height) <= maximum / 2 {
        let larger = recognize_at(&entry.engine, image, (width * 2, height * 2), cancel)?;
        if result_coverage(&larger) > result_coverage(&lines) {
            lines = larger;
        }
        if lines.is_empty() && area <= 100_000 && width.max(height) <= maximum / 3 {
            lines = recognize_at(&entry.engine, image, (width * 3, height * 3), cancel)?;
        }
    }
    Ok(OcrOutput {
        elapsed: entry.started.elapsed(),
        text: crate::layout(&lines),
        lines,
        language: Some(entry.tag),
    })
}

fn result_coverage(lines: &[OcrLine]) -> (usize, usize) {
    let characters = lines
        .iter()
        .map(|line| line.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    (characters, lines.len())
}

fn recognize_at(
    engine: &OcrEngine,
    image: &BgraImage,
    dimensions: (u32, u32),
    cancel: &AtomicBool,
) -> Result<Vec<OcrLine>, OcrError> {
    start_at(engine.clone(), image, dimensions, cancel)?.finish(cancel)
}

fn start_at(
    engine: OcrEngine,
    image: &BgraImage,
    (width, height): (u32, u32),
    cancel: &AtomicBool,
) -> Result<Piece, OcrError> {
    let scale_x = image.width as f32 / width as f32;
    let scale_y = image.height as f32 / height as f32;
    let resized;
    let data = if (width, height) == (image.width, image.height) {
        &image.data
    } else {
        // The filter operates independently on each channel, so BGRA byte order is preserved.
        let source = RgbaImage::from_raw(image.width, image.height, image.data.clone())
            .ok_or_else(worker::invalid_image)?;
        resized = DynamicImage::ImageRgba8(source)
            .resize_exact(width, height, imageops::FilterType::Triangle)
            .into_rgba8()
            .into_raw();
        &resized
    };
    worker::check_cancel(cancel)?;
    let bitmap = software_bitmap(width, height, data).map_err(windows_error)?;
    worker::check_cancel(cancel)?;
    Piece::start(engine, bitmap, scale_x, scale_y, None)
}

fn software_bitmap(width: u32, height: u32, data: &[u8]) -> windows::core::Result<SoftwareBitmap> {
    let bitmap = SoftwareBitmap::CreateWithAlpha(
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
        BitmapAlphaMode::Ignore,
    )?;
    let buffer = bitmap.LockBuffer(BitmapBufferAccessMode::Write)?;
    let plane = buffer.GetPlaneDescription(0)?;
    let reference = buffer.CreateReference()?;
    let bytes: IMemoryBufferByteAccess = reference.cast()?;
    let mut pointer = null_mut();
    let mut capacity = 0;
    unsafe { bytes.GetBuffer(&mut pointer, &mut capacity) }?;
    let pitch = width as usize * 4;
    let stride = usize::try_from(plane.Stride).map_err(|_| bitmap_buffer_error())?;
    let offset = usize::try_from(plane.StartIndex).map_err(|_| bitmap_buffer_error())?;
    let len = (height as usize - 1)
        .checked_mul(stride)
        .and_then(|length| length.checked_add(pitch))
        .filter(|&len| {
            offset
                .checked_add(len)
                .is_some_and(|end| end <= capacity as usize)
        })
        .ok_or_else(bitmap_buffer_error)?;
    if pointer.is_null() || stride < pitch || data.len() != pitch * height as usize {
        return Err(bitmap_buffer_error());
    }
    // The bitmap is write-locked, and the reference and byte-access interfaces stay alive here.
    let dest = unsafe { std::slice::from_raw_parts_mut(pointer.add(offset), len) };
    if pitch == stride {
        dest.copy_from_slice(data);
    } else {
        for (row, pixels) in dest.chunks_mut(stride).zip(data.chunks_exact(pitch)) {
            row[..pitch].copy_from_slice(pixels);
        }
    }
    drop(bytes);
    drop(reference);
    drop(buffer);
    Ok(bitmap)
}

fn bitmap_buffer_error() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::core::HRESULT(0x8007_0057_u32 as i32))
}

fn extract_lines(
    result: &windows::Media::Ocr::OcrResult,
    scale_x: f32,
    scale_y: f32,
) -> windows::core::Result<Vec<OcrLine>> {
    let mut output = Vec::new();
    let lines = result.Lines()?;
    for i in 0..lines.Size()? {
        let words = lines.GetAt(i)?.Words()?;
        let mut text = String::new();
        let mut bounds: Option<Rect> = None;
        for j in 0..words.Size()? {
            let word = words.GetAt(j)?;
            let string = word.Text()?.to_string();
            let string = string.trim();
            if string.is_empty() {
                continue;
            }
            let rect = word.BoundingRect()?;
            bounds = Some(match bounds {
                Some(previous) => {
                    let previous_right = previous.X + previous.Width;
                    let right = rect.X + rect.Width;
                    let gap = (rect.X - previous_right).max(previous.X - right);
                    if gap > previous.Height.max(rect.Height) * 3.0 {
                        // Windows can group words from both sides of a column gutter in one line.
                        output.push(scaled_line(
                            std::mem::take(&mut text),
                            previous,
                            scale_x,
                            scale_y,
                        ));
                        rect
                    } else {
                        let x = previous.X.min(rect.X);
                        let y = previous.Y.min(rect.Y);
                        Rect {
                            X: x,
                            Y: y,
                            Width: previous_right.max(right) - x,
                            Height: (previous.Y + previous.Height).max(rect.Y + rect.Height) - y,
                        }
                    }
                }
                None => rect,
            });
            append_word(&mut text, string);
        }
        if let Some(bounds) = bounds {
            output.push(scaled_line(text, bounds, scale_x, scale_y));
        }
    }
    Ok(output)
}

fn scaled_line(text: String, bounds: Rect, scale_x: f32, scale_y: f32) -> OcrLine {
    OcrLine {
        text,
        score: None,
        x: bounds.X * scale_x,
        y: bounds.Y * scale_y,
        width: bounds.Width * scale_x,
        height: bounds.Height * scale_y,
    }
}

fn windows_error(error: windows::core::Error) -> OcrError {
    let code = error.code().0 as u32;
    OcrError::Engine(tr!(
        zh_tw: format!("Windows 文字辨識錯誤（0x{code:08X}）"),
        zh_cn: format!("Windows 文字识别错误（0x{code:08X}）"),
        ja: format!("Windows の文字認識エラー（0x{code:08X}）"),
        en: format!("Windows text recognition error (0x{code:08X})"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::{FIXTURES, draw, memory_mib};
    use crate::{Engine, layout, recognize, recognize_windows_each, text_quality};
    use st_i18n::Lang;
    use std::time::Instant;

    #[test]
    fn scale_respects_windows_limit_and_keeps_full_hd_native() {
        assert_eq!(fit_size(640, 120, 4096), (640, 120));
        assert_eq!(fit_size(2560, 1440, 4096), (2560, 1440));
        assert_eq!(fit_size(5120, 1440, 4096), (4096, 1152));
        assert_eq!(fit_size(2100, 120, 4096), (2100, 120));
    }

    fn traditional_and_japanese() -> Option<[String; 2]> {
        let installed = crate::windows_languages();
        let tag = |lang| {
            installed
                .iter()
                .find(|item| Lang::from_tag(&item.tag) == Some(lang))
                .map(|item| item.tag.clone())
        };
        Some([tag(Lang::ZhTw)?, tag(Lang::Ja)?])
    }

    #[test]
    fn batch_keeps_input_order_across_invalid_tags_and_more_than_four_requests() {
        let Some([traditional, japanese]) = traditional_and_japanese() else {
            return;
        };
        let unavailable = "not-an-installed-language".to_owned();
        let tags = [
            japanese.clone(),
            unavailable.clone(),
            traditional.clone(),
            japanese,
            traditional,
        ];
        let image = draw(640, 120, FIXTURES[2].1, 22, FIXTURES[2].2, 1, 1);
        let outputs = recognize_windows_each(image, &tags, Arc::new(AtomicBool::new(false)));
        assert_eq!(
            outputs.iter().map(|(tag, _)| tag).collect::<Vec<_>>(),
            tags.iter().collect::<Vec<_>>()
        );
        assert_eq!(
            outputs[1].1,
            Err(OcrError::LanguageNotInstalled(unavailable))
        );
        for (tag, output) in outputs.into_iter().filter(|(tag, _)| tag != &tags[1]) {
            assert_eq!(output.unwrap().language.as_deref(), Some(tag.as_str()));
        }
    }

    #[test]
    fn cancelled_batch_preserves_result_slots_without_starting_engines() {
        let image = BgraImage {
            width: 1,
            height: 1,
            data: vec![255; 4],
        };
        let tags = ["ja".to_owned(), "zh-Hant-TW".to_owned()];
        let outputs = recognize_windows_each(image, &tags, Arc::new(AtomicBool::new(true)));
        assert_eq!(outputs, tags.map(|tag| (tag, Err(OcrError::Cancelled))));
    }

    #[test]
    fn cancellation_collects_replies_already_published_by_other_languages() {
        let (send, receive) = mpsc::channel();
        send.send((1, Err(OcrError::LanguageNotInstalled("ja".into()))))
            .unwrap();
        let mut outputs = [None, None];
        assert_eq!(
            receive_batch(&receive, &mut outputs, &AtomicBool::new(true)),
            OcrError::Cancelled
        );
        assert_eq!(
            outputs,
            [None, Some(Err(OcrError::LanguageNotInstalled("ja".into())))]
        );
    }

    #[test]
    fn total_bands_in_every_wave_stay_within_four() {
        let tags = ["ja", "zh-Hant-TW", "en-US", "zh-CN", "ko", "fr"].map(str::to_owned);
        for capacity in 1..=4 {
            for wave in tags.chunks(capacity) {
                let bands = bands_per_language(wave, capacity);
                assert_eq!(bands.len(), wave.len());
                assert!(bands.iter().all(|count| *count > 0));
                assert_eq!(bands.iter().sum::<usize>(), capacity);
            }
        }
    }

    #[test]
    fn quality_prefers_each_native_engine_on_synthetic_traditional_and_japanese() {
        let Some(tags) = traditional_and_japanese() else {
            return;
        };
        for (correct, font, pixels, sample) in [
            (0, FIXTURES[0].1, 29, "今天是個晴朗的好日子"),
            (1, FIXTURES[2].1, 24, "画面の文字を翻訳してください。"),
        ] {
            let image = draw(900, 120, font, pixels, sample, 1, 1);
            let [traditional, japanese]: [_; 2] =
                recognize_windows_each(image, &tags, Arc::new(AtomicBool::new(false)))
                    .try_into()
                    .unwrap();
            let outputs = [traditional.1.unwrap(), japanese.1.unwrap()];
            let scores = outputs.each_ref().map(|output| text_quality(&output.text));
            assert!(!outputs[correct].text.is_empty());
            assert!(scores[correct] > scores[1 - correct], "scores: {scores:?}");
        }
    }

    #[test]
    #[ignore = "run in release on an otherwise idle Windows machine to measure the OCR budget"]
    fn measures_two_language_2560_by_1440_synthetic_images() {
        let Some(tags) = traditional_and_japanese() else {
            return;
        };
        for (correct, pixels) in [(0, 29), (2, 21)] {
            let (_, font, sample) = FIXTURES[correct];
            let mut times = Vec::new();
            for _ in 0..6 {
                let image = draw(2560, 1440, font, pixels, sample, 3, 36);
                let start = Instant::now();
                let outputs =
                    recognize_windows_each(image, &tags, Arc::new(AtomicBool::new(false)));
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                let counts: Vec<_> = outputs
                    .into_iter()
                    .map(|(_, output)| output.unwrap().lines.len())
                    .collect();
                assert!(
                    counts[usize::from(correct != 0)] >= 36,
                    "recognized {counts:?} lines"
                );
            }
            eprintln!(
                "Two engines on {} synthetic text: {times:?} ms (first then five warm)",
                FIXTURES[correct].0.code()
            );
        }
    }

    #[test]
    fn matches_multiple_rendered_font_sizes_in_each_available_language() {
        let installed = crate::windows_languages();
        let _apartment = Apartment::enter().unwrap();
        let mut engines = HashMap::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let maximum = OcrEngine::MaxImageDimension().unwrap();
        eprintln!("Windows OCR maximum dimension: {maximum}");
        for (lang, font, sample) in FIXTURES {
            let Some(tag) = installed
                .iter()
                .find(|language| Lang::from_tag(&language.tag) == Some(lang))
            else {
                eprintln!("{} unavailable; skipped", lang.code());
                continue;
            };
            let engine = engine_for(&mut engines, &tag.tag).unwrap();
            for font_size in [8, 10, 12, 16, 22] {
                let image = draw(640, 120, font, font_size, sample, 1, 1);
                for factor in [1, 2, 3] {
                    if image.width * factor > maximum {
                        continue;
                    }
                    let start = Instant::now();
                    let lines = recognize_at(
                        engine,
                        &image,
                        (image.width * factor, image.height * factor),
                        &cancel,
                    )
                    .unwrap();
                    let elapsed = start.elapsed();
                    let exact = layout(&lines) == sample;
                    eprintln!(
                        "{} px={} factor={} exact={} lines={} ms={:.2}",
                        tag.tag,
                        font_size,
                        factor,
                        exact,
                        lines.len(),
                        elapsed.as_secs_f64() * 1000.0,
                    );
                }
                if font_size >= 16 {
                    let output = recognize(
                        image,
                        &Engine::Windows {
                            language: Some(tag.tag.clone()),
                        },
                        Arc::clone(&cancel),
                    )
                    .unwrap();
                    assert_eq!(output.language.as_deref(), Some(tag.tag.as_str()));
                    assert!(output.lines.iter().all(|line| {
                        line.score.is_none()
                            && line.x >= 0.0
                            && line.y >= 0.0
                            && line.x + line.width <= 640.0
                            && line.y + line.height <= 120.0
                    }));
                }
            }
        }
    }

    #[test]
    fn measures_dense_2560_by_1440_synthetic_image() {
        let memory_before = memory_mib().0;
        let installed = crate::windows_languages();
        for (lang, font, sample) in FIXTURES {
            let Some(tag) = installed
                .iter()
                .find(|language| Lang::from_tag(&language.tag) == Some(lang))
            else {
                continue;
            };
            let engine = Engine::Windows {
                language: Some(tag.tag.clone()),
            };
            let font_size = if lang == Lang::Ja { 21 } else { 29 };
            let mut times = Vec::new();
            let mut recognized = Vec::new();
            for _ in 0..6 {
                let output = recognize(
                    draw(2560, 1440, font, font_size, sample, 3, 36),
                    &engine,
                    Arc::new(AtomicBool::new(false)),
                )
                .unwrap();
                recognized.push(output.lines.len());
                times.push(output.elapsed.as_secs_f64() * 1000.0);
            }
            eprintln!(
                "{} 2560x1440 at {font_size}px: {times:?} ms, {recognized:?} lines (first then five warm)",
                tag.tag
            );
            assert!(recognized.iter().all(|count| *count > 0));
        }
        let (idle_after, peak, _) = memory_mib();
        eprintln!(
            "Windows process working set in MiB: before={memory_before:.1} after={idle_after:.1} peak={peak:.1}"
        );
    }
}
