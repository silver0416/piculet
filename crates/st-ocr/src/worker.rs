use crate::OcrError;
#[cfg(feature = "paddle")]
use crate::{BgraImage, OcrLine};
#[cfg(feature = "paddle")]
use st_i18n::Lang;
use st_i18n::tr;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
#[cfg(feature = "paddle")]
use std::{
    sync::{Arc, mpsc::RecvTimeoutError},
    time::Duration,
};

#[cfg(feature = "paddle")]
pub(crate) type Recognition = (Vec<OcrLine>, Option<String>);

#[cfg(feature = "paddle")]
pub(crate) struct Job {
    pub(crate) image: BgraImage,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) lang: Lang,
    pub(crate) reply: Sender<Result<Recognition, OcrError>>,
}

pub(crate) fn spawn<T: Send + 'static>(
    name: &str,
    run: impl FnOnce(Receiver<T>) + Send + 'static,
) -> Result<Sender<T>, OcrError> {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || run(receive))
        .map_err(|error| {
            OcrError::Engine(tr!(
                zh_tw: format!("無法啟動文字辨識工作執行緒（{error}）"),
                zh_cn: format!("无法启动文字识别工作线程（{error}）"),
                ja: format!("文字認識のワーカースレッドを起動できません（{error}）"),
                en: format!("Could not start the text recognition worker ({error})"),
            ))
        })?;
    Ok(send)
}

#[cfg(feature = "paddle")]
pub(crate) fn recognize(
    image: BgraImage,
    cancel: &Arc<AtomicBool>,
    send: impl FnOnce(Job) -> Result<(), OcrError>,
) -> Result<Recognition, OcrError> {
    let (reply, receive) = mpsc::channel();
    send(Job {
        image,
        cancel: Arc::clone(cancel),
        lang: st_i18n::current(),
        reply,
    })?;
    loop {
        check_cancel(cancel)?;
        match receive.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => {
                check_cancel(cancel)?;
                return result;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(disconnected()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<(), OcrError> {
    if cancel.load(Ordering::Relaxed) {
        Err(OcrError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn disconnected() -> OcrError {
    OcrError::Engine(
        tr!(
            zh_tw: "文字辨識工作執行緒已結束",
            zh_cn: "文字识别工作线程已结束",
            ja: "文字認識のワーカースレッドは終了しました",
            en: "The text recognition worker has stopped",
        )
        .into(),
    )
}

pub(crate) fn invalid_image() -> OcrError {
    OcrError::Engine(
        tr!(
            zh_tw: "文字辨識圖片的尺寸或像素資料無效",
            zh_cn: "文字识别图片的尺寸或像素数据无效",
            ja: "文字認識用の画像のサイズまたはピクセルデータが無効です",
            en: "The text recognition image has invalid dimensions or pixels",
        )
        .into(),
    )
}
