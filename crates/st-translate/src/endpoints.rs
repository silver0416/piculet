//! 四個免金鑰翻譯端點的請求組裝與嚴格回應解析。
//!
//! 來源註記：
//! - Google `translate_a/t` 繁體中文誤判為 `"en"` 的修正規則參考自 MIT 授權專案
//!   `Hon-Lu/OverTranslate`（`GoogleWebTranslator.cs`）。
//! - Bing `/translator` token 提前續約與 HTTP 200 內嵌 `statusCode` 錯誤判斷參考自
//!   `Hon-Lu/OverTranslate`（`BingSession.cs`、`BingTranslator.cs`，MIT）。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::chunk::{Batch, build_batches};
use crate::cooldown::{EndpointId, FailureKind};
use crate::http::{HttpClient, HttpError, HttpRequest, HttpResponse, check_cancel};
use crate::{Language, Provider, TranslateError, Translated};

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36";
const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36 Edg/133.0.0.0";

const GOOGLE_GTX_MAX_ITEMS: usize = 50;
const GOOGLE_GTX_MAX_CHARS: usize = 5_000;
const GOOGLE_CLIENTS5_MAX_ITEMS: usize = 50;
const GOOGLE_CLIENTS5_MAX_CHARS: usize = 5_000;
const EDGE_MAX_ITEMS: usize = 25;
const EDGE_MAX_CHARS: usize = 1_000;
const BING_MAX_ITEMS: usize = 1;
const BING_MAX_CHARS: usize = 1_000;

const BING_MIN_TTL: Duration = Duration::from_secs(60);
const BING_MAX_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const BING_REFRESH_SKEW: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug)]
struct BingSession {
    key: String,
    token: String,
    ig: String,
    iid: String,
    expires_at: Instant,
    sequence: u64,
}

#[derive(Default)]
pub(crate) struct BingSessionCache {
    inner: Mutex<Option<BingSession>>,
}

impl BingSessionCache {
    pub(crate) const fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn current(&self, now: Instant) -> Option<BingSession> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let session = guard.as_mut()?;
        if now >= session.expires_at {
            *guard = None;
            return None;
        }
        session.sequence = session.sequence.saturating_add(1);
        Some(session.clone())
    }

    fn store(&self, mut session: BingSession) -> BingSession {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        session.sequence = 1;
        *guard = Some(session.clone());
        session
    }

    fn invalidate(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = None;
    }
}

pub(crate) struct PieceResult {
    pub(crate) text: String,
    pub(crate) detected: Option<String>,
}

impl EndpointId {
    pub(crate) const fn provider(self) -> Provider {
        match self {
            EndpointId::GoogleGtx | EndpointId::GoogleClients5 => Provider::Google,
            EndpointId::MicrosoftEdge | EndpointId::BingWeb => Provider::Microsoft,
        }
    }

    pub(crate) const fn limits(self) -> (usize, usize) {
        match self {
            EndpointId::GoogleGtx => (GOOGLE_GTX_MAX_ITEMS, GOOGLE_GTX_MAX_CHARS),
            EndpointId::MicrosoftEdge => (EDGE_MAX_ITEMS, EDGE_MAX_CHARS),
            EndpointId::GoogleClients5 => (GOOGLE_CLIENTS5_MAX_ITEMS, GOOGLE_CLIENTS5_MAX_CHARS),
            EndpointId::BingWeb => (BING_MAX_ITEMS, BING_MAX_CHARS),
        }
    }
}

/// 透過單一指定端點完成全部非空白段落的分批翻譯與段落重組。
pub(crate) fn translate_with_endpoint(
    endpoint: EndpointId,
    http: &HttpClient,
    bing_cache: &BingSessionCache,
    texts: &[&str],
    target: Language,
    cancel: &AtomicBool,
    now: Instant,
) -> Result<Vec<Translated>, HttpError> {
    check_cancel(cancel)?;
    let (max_items, max_chars) = endpoint.limits();
    let batches = build_batches(texts, max_items, max_chars);

    let mut assembled_text: Vec<String> = vec![String::new(); texts.len()];
    let mut assembled_detected: Vec<Option<String>> = vec![None; texts.len()];

    for batch in &batches {
        check_cancel(cancel)?;
        let deadline = Instant::now() + http.endpoint_timeout();
        let results = match endpoint {
            EndpointId::GoogleGtx => {
                call_google_t(http, endpoint, batch, target, deadline, cancel)?
            }
            EndpointId::GoogleClients5 => {
                call_google_t(http, endpoint, batch, target, deadline, cancel)?
            }
            EndpointId::MicrosoftEdge => {
                call_microsoft_edge(http, batch, target, deadline, cancel)?
            }
            EndpointId::BingWeb => {
                call_bing_web(http, bing_cache, batch, target, deadline, cancel, now)?
            }
        };

        if results.len() != batch.pieces.len() {
            return Err(HttpError::Failure(FailureKind::Other(
                TranslateError::BadResponse(format!(
                    "expected {} translations, got {}",
                    batch.pieces.len(),
                    results.len()
                )),
            )));
        }

        for (piece, translated) in batch.pieces.iter().zip(results) {
            let slot = &mut assembled_text[piece.paragraph];
            slot.push_str(&translated.text);
            slot.push_str(piece.trailing);
            if assembled_detected[piece.paragraph].is_none() {
                assembled_detected[piece.paragraph] = translated.detected;
            }
        }
    }

    let provider = endpoint.provider();
    let mut out = Vec::with_capacity(texts.len());
    for (idx, &original) in texts.iter().enumerate() {
        if original.trim().is_empty() {
            out.push(Translated {
                text: original.to_string(),
                detected: None,
                provider,
            });
        } else {
            out.push(Translated {
                text: std::mem::take(&mut assembled_text[idx]),
                detected: assembled_detected[idx].take(),
                provider,
            });
        }
    }
    Ok(out)
}

fn endpoint_url(http: &HttpClient, endpoint: EndpointId, target: Language) -> String {
    match (http.test_base(), endpoint) {
        (Some(base), EndpointId::GoogleGtx) => format!(
            "{base}/google/gtx/translate_a/t?client=gtx&sl=auto&tl={}",
            target.google_code()
        ),
        (None, EndpointId::GoogleGtx) => format!(
            "https://translate.googleapis.com/translate_a/t?client=gtx&sl=auto&tl={}",
            target.google_code()
        ),
        (Some(base), EndpointId::GoogleClients5) => format!(
            "{base}/google/clients5/translate_a/t?client=dict-chrome-ex&sl=auto&tl={}",
            target.google_code()
        ),
        (None, EndpointId::GoogleClients5) => format!(
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl={}",
            target.google_code()
        ),
        (Some(base), EndpointId::MicrosoftEdge) => format!(
            "{base}/microsoft/edge/translate/translatetext?from=&to={}",
            target.microsoft_code()
        ),
        (None, EndpointId::MicrosoftEdge) => format!(
            "https://edge.microsoft.com/translate/translatetext?from=&to={}",
            target.microsoft_code()
        ),
        (Some(base), EndpointId::BingWeb) => format!("{base}/bing/translator"),
        (None, EndpointId::BingWeb) => "https://www.bing.com/translator".to_string(),
    }
}

fn bing_translate_url(http: &HttpClient, session: &BingSession) -> String {
    let ig = url_encode(&session.ig);
    let iid = url_encode(&session.iid);
    let seq = session.sequence;
    match http.test_base() {
        Some(base) => format!("{base}/bing/ttranslatev3?isVertical=1&IG={ig}&IID={iid}.{seq}"),
        None => format!("https://www.bing.com/ttranslatev3?isVertical=1&IG={ig}&IID={iid}.{seq}"),
    }
}

fn call_google_t(
    http: &HttpClient,
    endpoint: EndpointId,
    batch: &Batch<'_>,
    target: Language,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Vec<PieceResult>, HttpError> {
    let url = endpoint_url(http, endpoint, target);
    let mut form = String::new();
    for (idx, piece) in batch.pieces.iter().enumerate() {
        if idx > 0 {
            form.push('&');
        }
        form.push_str("q=");
        form.push_str(&url_encode(piece.text));
    }

    let response = http.send(
        HttpRequest::Post {
            url,
            content_type: "application/x-www-form-urlencoded; charset=UTF-8",
            headers: vec![
                ("User-Agent", BROWSER_UA.to_string()),
                ("Accept", "application/json, text/plain, */*".to_string()),
            ],
            body: form.into_bytes(),
        },
        deadline,
        cancel,
    )?;

    check_http_status(&response)?;
    let sources: Vec<&str> = batch.pieces.iter().map(|p| p.text).collect();
    parse_google_t_response(&response.body, &sources).map_err(HttpError::Failure)
}

fn call_microsoft_edge(
    http: &HttpClient,
    batch: &Batch<'_>,
    target: Language,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Vec<PieceResult>, HttpError> {
    let url = endpoint_url(http, EndpointId::MicrosoftEdge, target);
    let payload: Vec<&str> = batch.pieces.iter().map(|p| p.text).collect();
    let body = serde_json::to_vec(&payload).map_err(|err| {
        HttpError::Failure(FailureKind::Other(TranslateError::BadResponse(
            err.to_string(),
        )))
    })?;

    let response = http.send(
        HttpRequest::Post {
            url,
            content_type: "application/json; charset=UTF-8",
            headers: vec![
                ("User-Agent", EDGE_UA.to_string()),
                ("Accept", "application/json".to_string()),
            ],
            body,
        },
        deadline,
        cancel,
    )?;

    check_http_status(&response)?;
    parse_edge_response(&response.body, payload.len(), target).map_err(HttpError::Failure)
}

fn call_bing_web(
    http: &HttpClient,
    cache: &BingSessionCache,
    batch: &Batch<'_>,
    target: Language,
    deadline: Instant,
    cancel: &AtomicBool,
    now: Instant,
) -> Result<Vec<PieceResult>, HttpError> {
    let piece = batch.pieces.first().ok_or_else(|| {
        HttpError::Failure(FailureKind::Other(TranslateError::BadResponse(
            "empty bing batch".into(),
        )))
    })?;

    let mut retried_token = false;
    loop {
        check_cancel(cancel)?;
        let session = match cache.current(now) {
            Some(session) => session,
            None => fetch_bing_session(http, cache, deadline, cancel, now)?,
        };

        let url = bing_translate_url(http, &session);
        let form = format!(
            "fromLang=auto-detect&to={}&text={}&token={}&key={}",
            url_encode(target.microsoft_code()),
            url_encode(piece.text),
            url_encode(&session.token),
            url_encode(&session.key),
        );

        let response = http.send(
            HttpRequest::Post {
                url,
                content_type: "application/x-www-form-urlencoded; charset=UTF-8",
                headers: vec![
                    ("User-Agent", BROWSER_UA.to_string()),
                    ("Accept", "application/json, text/plain, */*".to_string()),
                    ("Origin", "https://www.bing.com".to_string()),
                    ("Referer", "https://www.bing.com/translator".to_string()),
                ],
                body: form.into_bytes(),
            },
            deadline,
            cancel,
        )?;

        if response.status == 401 && !retried_token {
            cache.invalidate();
            retried_token = true;
            continue;
        }
        if let Err(err) = check_http_status(&response) {
            if response.status != 400 {
                cache.invalidate();
            }
            return Err(err);
        }

        match parse_bing_response(&response.body) {
            Ok(result) => return Ok(vec![result]),
            Err(BingParseError::TokenExpired) if !retried_token => {
                cache.invalidate();
                retried_token = true;
                continue;
            }
            Err(BingParseError::TokenExpired) => {
                cache.invalidate();
                return Err(HttpError::Failure(FailureKind::Other(
                    TranslateError::BadResponse("Bing session token rejected".into()),
                )));
            }
            Err(BingParseError::KeepSession(failure)) => return Err(HttpError::Failure(failure)),
            Err(BingParseError::InvalidateSession(failure)) => {
                cache.invalidate();
                return Err(HttpError::Failure(failure));
            }
        }
    }
}

fn fetch_bing_session(
    http: &HttpClient,
    cache: &BingSessionCache,
    deadline: Instant,
    cancel: &AtomicBool,
    now: Instant,
) -> Result<BingSession, HttpError> {
    let url = endpoint_url(
        http,
        EndpointId::BingWeb,
        Language::parse("en").expect("static language"),
    );
    let response = http.send(
        HttpRequest::Get {
            url,
            headers: vec![
                ("User-Agent", BROWSER_UA.to_string()),
                ("Accept", "text/html,application/xhtml+xml".to_string()),
            ],
        },
        deadline,
        cancel,
    )?;
    check_http_status(&response)?;

    let html = std::str::from_utf8(&response.body).map_err(|_| {
        HttpError::Failure(FailureKind::Other(TranslateError::BadResponse(
            "Bing page is not valid UTF-8".into(),
        )))
    })?;
    let session = parse_bing_session_html(html, now).map_err(HttpError::Failure)?;
    Ok(cache.store(session))
}

fn check_http_status(response: &HttpResponse) -> Result<(), HttpError> {
    match response.status {
        200..=299 => Ok(()),
        403 | 429 => Err(HttpError::Failure(FailureKind::RateLimited)),
        404 => Err(HttpError::Failure(FailureKind::NotFound(
            TranslateError::BadResponse("HTTP 404".into()),
        ))),
        500..=599 => Err(HttpError::Failure(FailureKind::Transient(
            TranslateError::BadResponse(format!("HTTP {}", response.status)),
        ))),
        other => Err(HttpError::Failure(FailureKind::Other(
            TranslateError::BadResponse(format!("HTTP {other}")),
        ))),
    }
}

/// 檢查 HTTP 200 回應是否實為 HTML 錯誤頁或 CAPTCHA 驗證頁，避免誤當正常內容解析。
fn reject_html_or_challenge(body: &[u8]) -> Result<(), FailureKind> {
    let trimmed = body
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(&[][..], |idx| &body[idx..]);
    if trimmed.is_empty() {
        return Err(FailureKind::Other(TranslateError::BadResponse(
            "empty response body".into(),
        )));
    }
    if trimmed.starts_with(b"<") {
        return Err(FailureKind::Other(TranslateError::BadResponse(
            "unexpected HTML or verification page".into(),
        )));
    }
    Ok(())
}

fn parse_google_t_response(body: &[u8], sources: &[&str]) -> Result<Vec<PieceResult>, FailureKind> {
    reject_html_or_challenge(body)?;
    let json: Value = serde_json::from_slice(body)
        .map_err(|err| FailureKind::Other(TranslateError::BadResponse(err.to_string())))?;
    let array = json.as_array().ok_or_else(|| {
        FailureKind::Other(TranslateError::BadResponse(
            "Google response is not a JSON array".into(),
        ))
    })?;
    if array.len() != sources.len() {
        return Err(FailureKind::Other(TranslateError::BadResponse(format!(
            "Google response length mismatch: expected {}, got {}",
            sources.len(),
            array.len()
        ))));
    }

    let mut results = Vec::with_capacity(array.len());
    for (item, &source) in array.iter().zip(sources) {
        let (text, raw_detected) = match item {
            Value::Array(pair) => {
                let text = pair.first().and_then(Value::as_str).ok_or_else(|| {
                    FailureKind::Other(TranslateError::BadResponse(
                        "Google translation item missing text".into(),
                    ))
                })?;
                let detected = pair
                    .get(1)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                (text.to_string(), detected)
            }
            Value::String(text) => (text.clone(), None),
            _ => {
                return Err(FailureKind::Other(TranslateError::BadResponse(
                    "Google translation item has unexpected type".into(),
                )));
            }
        };
        let detected = fix_google_detected_language(raw_detected, source);
        results.push(PieceResult { text, detected });
    }
    Ok(results)
}

/// 修正 Google `translate_a/t` 把純繁體中文（如「測試」）誤判為 `"en"` 的已知問題。
///
/// 邏輯參考自 `Hon-Lu/OverTranslate`（MIT，`GoogleWebTranslator.cs`）。
pub(crate) fn fix_google_detected_language(
    reported: Option<String>,
    source: &str,
) -> Option<String> {
    match reported.as_deref() {
        Some("en") if is_han_without_latin_or_kana(source) => Some("zh-TW".to_string()),
        _ => reported,
    }
}

fn is_han_without_latin_or_kana(text: &str) -> bool {
    let mut has_han = false;
    for ch in text.chars() {
        if is_han(ch) {
            has_han = true;
        } else if ch.is_ascii_alphabetic() || is_kana(ch) {
            return false;
        }
    }
    has_han
}

fn is_han(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
    )
}

fn is_kana(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{FF65}'..='\u{FF9F}')
}

fn parse_edge_response(
    body: &[u8],
    expected_len: usize,
    target: Language,
) -> Result<Vec<PieceResult>, FailureKind> {
    reject_html_or_challenge(body)?;
    let json: Value = serde_json::from_slice(body)
        .map_err(|err| FailureKind::Other(TranslateError::BadResponse(err.to_string())))?;

    if let Some(err_obj) = json.get("error").and_then(Value::as_object) {
        let code = err_obj.get("code").and_then(Value::as_i64).unwrap_or(0);
        if code == 400036 {
            return Err(FailureKind::Other(TranslateError::UnsupportedLanguage(
                target.code().to_string(),
            )));
        }
        let message = err_obj
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Microsoft error response");
        return Err(FailureKind::Other(TranslateError::BadResponse(
            message.to_string(),
        )));
    }

    let array = json.as_array().ok_or_else(|| {
        FailureKind::Other(TranslateError::BadResponse(
            "Edge response is not a JSON array".into(),
        ))
    })?;
    if array.len() != expected_len {
        return Err(FailureKind::Other(TranslateError::BadResponse(format!(
            "Edge response length mismatch: expected {expected_len}, got {}",
            array.len()
        ))));
    }

    let mut results = Vec::with_capacity(array.len());
    for item in array {
        let text = item
            .get("translations")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(|first| first.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                FailureKind::Other(TranslateError::BadResponse(
                    "Edge item missing translations[0].text".into(),
                ))
            })?;
        let detected = item
            .get("detectedLanguage")
            .and_then(|d| d.get("language"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        results.push(PieceResult {
            text: text.to_string(),
            detected,
        });
    }
    Ok(results)
}

enum BingParseError {
    TokenExpired,
    KeepSession(FailureKind),
    InvalidateSession(FailureKind),
}

fn parse_bing_response(body: &[u8]) -> Result<PieceResult, BingParseError> {
    reject_html_or_challenge(body).map_err(BingParseError::InvalidateSession)?;
    let json: Value = serde_json::from_slice(body).map_err(|err| {
        BingParseError::InvalidateSession(FailureKind::Other(TranslateError::BadResponse(
            err.to_string(),
        )))
    })?;

    // Bing 被拒或限流時仍常回 HTTP 200，錯誤碼藏在 JSON 根物件的 `statusCode` 裡。
    if let Some(obj) = json.as_object() {
        let status = obj.get("statusCode").and_then(Value::as_u64).unwrap_or(0);
        return Err(match status {
            401 | 205 => BingParseError::TokenExpired,
            403 | 429 => BingParseError::InvalidateSession(FailureKind::RateLimited),
            404 => BingParseError::InvalidateSession(FailureKind::NotFound(
                TranslateError::BadResponse("HTTP 404".into()),
            )),
            500..=599 => BingParseError::InvalidateSession(FailureKind::Transient(
                TranslateError::BadResponse(format!("HTTP {status}")),
            )),
            400 => BingParseError::KeepSession(FailureKind::Other(TranslateError::BadResponse(
                "Bing statusCode 400".into(),
            ))),
            other => BingParseError::InvalidateSession(FailureKind::Other(
                TranslateError::BadResponse(format!("Bing statusCode {other}")),
            )),
        });
    }

    let array = json.as_array().ok_or_else(|| {
        BingParseError::InvalidateSession(FailureKind::Other(TranslateError::BadResponse(
            "Bing response is not a JSON array".into(),
        )))
    })?;
    let first = array.first().ok_or_else(|| {
        BingParseError::InvalidateSession(FailureKind::Other(TranslateError::BadResponse(
            "Bing response array is empty".into(),
        )))
    })?;
    let text = first
        .get("translations")
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .and_then(|entry| entry.get("text"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            BingParseError::InvalidateSession(FailureKind::Other(TranslateError::BadResponse(
                "Bing response missing translations[0].text".into(),
            )))
        })?;
    let detected = first
        .get("detectedLanguage")
        .and_then(|d| d.get("language"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    Ok(PieceResult {
        text: text.to_string(),
        detected,
    })
}

/// 從 Bing `/translator` HTML 解析 `params_AbusePreventionHelper`、`IG`、`data-iid`。
///
/// 一律走純文字切片加 `serde_json`，絕不執行或 eval 網頁腳本。
fn parse_bing_session_html(html: &str, now: Instant) -> Result<BingSession, FailureKind> {
    let array_slice = extract_json_array_after(html, "params_AbusePreventionHelper").ok_or_else(
        || {
            FailureKind::Other(TranslateError::BadResponse(
                "Bing session token not found in page".into(),
            ))
        },
    )?;
    let params: Value = serde_json::from_str(array_slice)
        .map_err(|err| FailureKind::Other(TranslateError::BadResponse(err.to_string())))?;
    let items = params.as_array().ok_or_else(|| {
        FailureKind::Other(TranslateError::BadResponse(
            "Bing params_AbusePreventionHelper is not an array".into(),
        ))
    })?;

    let key = match items.first() {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => {
            return Err(FailureKind::Other(TranslateError::BadResponse(
                "Bing session key missing".into(),
            )));
        }
    };
    let token = items
        .get(1)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            FailureKind::Other(TranslateError::BadResponse(
                "Bing session token missing".into(),
            ))
        })?
        .to_string();
    let expiry_ms = items
        .get(2)
        .and_then(Value::as_u64)
        .filter(|&ms| ms > 0)
        .ok_or_else(|| {
            FailureKind::Other(TranslateError::BadResponse(
                "Bing session expiry missing".into(),
            ))
        })?;

    let ttl = Duration::from_millis(expiry_ms).clamp(BING_MIN_TTL, BING_MAX_TTL);
    // 提前續約，避免快過期的 token 在送出途中失效。
    let skew = if ttl > BING_REFRESH_SKEW * 2 {
        BING_REFRESH_SKEW
    } else {
        ttl / 2
    };
    let expires_at = now + ttl.saturating_sub(skew);

    let ig = extract_quoted_after(html, "IG:\"")
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or("0123456789ABCDEF0123456789ABCDEF")
        .to_string();
    let iid = extract_quoted_after(html, "data-iid=\"")
        .filter(|s| {
            s.starts_with("translator.")
                && s["translator.".len()..]
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                && s.len() > "translator.".len()
        })
        .unwrap_or("translator.5024")
        .to_string();

    Ok(BingSession {
        key,
        token,
        ig,
        iid,
        expires_at,
        sequence: 0,
    })
}

fn extract_json_array_after<'a>(html: &'a str, marker: &str) -> Option<&'a str> {
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let eq = rest.find('=')?;
    let after_eq = rest[eq + 1..].trim_start();
    if !after_eq.starts_with('[') {
        return None;
    }

    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0usize;
    for (idx, ch) in after_eq.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&after_eq[..=idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_quoted_after<'a>(html: &'a str, prefix: &str) -> Option<&'a str> {
    let start = html.find(prefix)? + prefix.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// 標準 `application/x-www-form-urlencoded` 編碼（RFC 3986 unreserved 保留，空白轉 `+`）。
fn url_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_google_traditional_chinese_misdetection_only_for_pure_han() {
        assert_eq!(
            fix_google_detected_language(Some("en".into()), "測試"),
            Some("zh-TW".into())
        );
        assert_eq!(
            fix_google_detected_language(Some("en".into()), "這個問題很難！"),
            Some("zh-TW".into())
        );
        // 含拉丁字母或日文假名時不可誤覆寫為 zh-TW。
        assert_eq!(
            fix_google_detected_language(Some("en".into()), "Hello 測試"),
            Some("en".into())
        );
        assert_eq!(
            fix_google_detected_language(Some("en".into()), "東京のテスト"),
            Some("en".into())
        );
        assert_eq!(
            fix_google_detected_language(Some("ja".into()), "東京"),
            Some("ja".into())
        );
    }

    #[test]
    fn parses_bing_session_html_and_rejects_challenge_pages() {
        let now = Instant::now();
        let html = r#"<html><script>IG:"ABCDEF123456";var params_AbusePreventionHelper = [1734100000000,"tok]en\"123",3600000];</script><div id="tta_outGDCont" data-iid="translator.5028"></div></html>"#;
        let session = parse_bing_session_html(html, now).unwrap();
        assert_eq!(session.key, "1734100000000");
        assert_eq!(session.token, "tok]en\"123");
        assert_eq!(session.ig, "ABCDEF123456");
        assert_eq!(session.iid, "translator.5028");
        assert!(session.expires_at > now);

        let challenge = "<html><body>Please verify you are human</body></html>";
        assert!(matches!(
            parse_bing_session_html(challenge, now),
            Err(FailureKind::Other(TranslateError::BadResponse(_)))
        ));
    }

    #[test]
    fn rejects_html_pages_returned_with_http_200() {
        let html = b"  <!DOCTYPE html><html><body>Sorry, unusual traffic</body></html>";
        assert!(matches!(
            parse_google_t_response(html, &["hello"]),
            Err(FailureKind::Other(TranslateError::BadResponse(_)))
        ));
        assert!(matches!(
            parse_edge_response(html, 1, Language::parse("zh-TW").unwrap()),
            Err(FailureKind::Other(TranslateError::BadResponse(_)))
        ));
        assert!(matches!(
            parse_bing_response(html),
            Err(BingParseError::InvalidateSession(FailureKind::Other(
                TranslateError::BadResponse(_)
            )))
        ));
    }
}
