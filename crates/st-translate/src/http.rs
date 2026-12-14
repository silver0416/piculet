//! 可取消的阻塞式 HTTP 客戶端（HTTPS 限制、逾時、1 MiB 回應上限）。

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::TranslateError;
use crate::cooldown::FailureKind;

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const ENDPOINT_TIMEOUT: Duration = Duration::from_secs(8);
pub(crate) const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const READ_CHUNK_SIZE: usize = 16 * 1024;
const CANCEL_POLL: Duration = Duration::from_millis(50);

/// 僅在 debug 版讀取 `PICULET_TRANSLATE_API` 指向本機測試伺服器；release 版永遠忽略。
#[cfg(debug_assertions)]
pub(crate) fn debug_api_base() -> Option<String> {
    std::env::var("PICULET_TRANSLATE_API")
        .ok()
        .map(|url| url.trim().trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty())
}

#[cfg(not(debug_assertions))]
pub(crate) fn debug_api_base() -> Option<String> {
    None
}

#[derive(Clone)]
pub(crate) struct HttpClient {
    agent: ureq::Agent,
    test_base: Option<String>,
    endpoint_timeout: Duration,
}

pub(crate) struct HttpResponse {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
}

pub(crate) enum HttpRequest {
    Get {
        url: String,
        headers: Vec<(&'static str, String)>,
    },
    Post {
        url: String,
        content_type: &'static str,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    },
}

pub(crate) enum HttpError {
    Cancelled,
    Failure(FailureKind),
}

impl HttpClient {
    pub(crate) fn configured() -> Self {
        Self::new(debug_api_base(), CONNECT_TIMEOUT, ENDPOINT_TIMEOUT)
    }

    pub(crate) fn new(
        test_base: Option<String>,
        connect_timeout: Duration,
        endpoint_timeout: Duration,
    ) -> Self {
        let base = test_base.map(|s| s.trim_end_matches('/').to_string());
        let is_test = base.is_some();
        let config = ureq::Agent::config_builder()
            .https_only(!is_test)
            .http_status_as_error(false)
            .timeout_connect(Some(connect_timeout))
            .timeout_global(Some(endpoint_timeout));
        // 本機測試流量不可被系統代理攔走；正式模式保留 ureq 預設環境變數代理行為。
        let config = if is_test { config.proxy(None) } else { config };
        Self {
            agent: config.build().into(),
            test_base: base,
            endpoint_timeout,
        }
    }

    pub(crate) fn test_base(&self) -> Option<&str> {
        self.test_base.as_deref()
    }

    pub(crate) fn endpoint_timeout(&self) -> Duration {
        self.endpoint_timeout
    }

    #[cfg(test)]
    pub(crate) fn https_only(&self) -> bool {
        self.agent.config().https_only()
    }

    /// 在獨立工作執行緒執行請求與有限大小讀取，讓呼叫端能在取消後約 50ms 內返回而不受卡住的 socket 拖累。
    pub(crate) fn send(
        &self,
        request: HttpRequest,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, HttpError> {
        check_cancel(cancel)?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(HttpError::Failure(FailureKind::Transient(
                TranslateError::Network("request timed out".into()),
            )));
        }

        let agent = self.agent.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stopped);
        let (tx, rx) = mpsc::sync_channel::<Result<HttpResponse, FailureKind>>(1);

        std::thread::Builder::new()
            .name("piculet-translate-http".into())
            .spawn(move || {
                let outcome = execute_request(&agent, request, remaining, &worker_stop);
                let _ = tx.send(outcome);
            })
            .map_err(|err| {
                HttpError::Failure(FailureKind::Other(TranslateError::Network(err.to_string())))
            })?;

        loop {
            if cancel.load(Ordering::Relaxed) {
                stopped.store(true, Ordering::Relaxed);
                return Err(HttpError::Cancelled);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                stopped.store(true, Ordering::Relaxed);
                return Err(HttpError::Failure(FailureKind::Transient(
                    TranslateError::Network("request timed out".into()),
                )));
            }
            match rx.recv_timeout(left.min(CANCEL_POLL)) {
                Ok(Ok(response)) => {
                    check_cancel(cancel)?;
                    return Ok(response);
                }
                Ok(Err(failure)) => {
                    check_cancel(cancel)?;
                    return Err(HttpError::Failure(failure));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(HttpError::Failure(FailureKind::Other(
                        TranslateError::Network("HTTP worker exited unexpectedly".into()),
                    )));
                }
            }
        }
    }
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<(), HttpError> {
    if cancel.load(Ordering::Relaxed) {
        Err(HttpError::Cancelled)
    } else {
        Ok(())
    }
}

fn execute_request(
    agent: &ureq::Agent,
    request: HttpRequest,
    remaining: Duration,
    stopped: &AtomicBool,
) -> Result<HttpResponse, FailureKind> {
    if stopped.load(Ordering::Relaxed) {
        return Err(FailureKind::Other(TranslateError::Cancelled));
    }

    let response = match request {
        HttpRequest::Get { url, headers } => {
            let mut builder = agent
                .get(&url)
                .config()
                .timeout_global(Some(remaining))
                .build();
            for (name, value) in headers {
                builder = builder.header(name, value);
            }
            builder.call()
        }
        HttpRequest::Post {
            url,
            content_type,
            headers,
            body,
        } => {
            let mut builder = agent
                .post(&url)
                .config()
                .timeout_global(Some(remaining))
                .build()
                .header("Content-Type", content_type);
            for (name, value) in headers {
                builder = builder.header(name, value);
            }
            builder.send(body)
        }
    }
    .map_err(classify_ureq_error)?;

    let status = response.status().as_u16();
    let mut body = response.into_body();
    let mut reader = body.as_reader().take(MAX_RESPONSE_BYTES as u64 + 1);
    let mut bytes = Vec::new();
    let mut buf = [0u8; READ_CHUNK_SIZE];

    while !stopped.load(Ordering::Relaxed) {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                bytes.extend_from_slice(&buf[..n]);
                if bytes.len() > MAX_RESPONSE_BYTES {
                    return Err(FailureKind::Other(TranslateError::BadResponse(
                        "Response exceeds 1 MiB".into(),
                    )));
                }
            }
            Err(err) => return Err(classify_io_error(err)),
        }
    }

    Ok(HttpResponse { status, body: bytes })
}

fn classify_ureq_error(err: ureq::Error) -> FailureKind {
    match err {
        ureq::Error::Timeout(_) => {
            FailureKind::Transient(TranslateError::Network(err.to_string()))
        }
        ureq::Error::Io(ref io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            FailureKind::Transient(TranslateError::Network(err.to_string()))
        }
        other => FailureKind::Other(TranslateError::Network(other.to_string())),
    }
}

fn classify_io_error(err: std::io::Error) -> FailureKind {
    if matches!(
        err.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        FailureKind::Transient(TranslateError::Network(err.to_string()))
    } else {
        FailureKind::Other(TranslateError::Network(err.to_string()))
    }
}
