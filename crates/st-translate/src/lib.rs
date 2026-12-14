//! 免金鑰的文字翻譯（Google、Microsoft）。全部是阻塞 API，由呼叫端放在背景執行緒。
//!
//! 端點備援順序：
//! - 偏好 [`Provider::Google`]：`Google translate_a/t (gtx)` → `Microsoft Edge translatetext` → `Google clients5` → `Bing ttranslatev3`
//! - 偏好 [`Provider::Microsoft`]：`Microsoft Edge translatetext` → `Bing ttranslatev3` → `Google translate_a/t (gtx)` → `Google clients5`

use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use st_i18n::tr;

mod chunk;
mod cooldown;
mod endpoints;
mod http;
mod language;
#[cfg(test)]
mod test_support;

pub use language::Language;

use cooldown::{CooldownTable, EndpointId};
use endpoints::{BingSessionCache, translate_with_endpoint};
use http::{HttpClient, HttpError};

/// 偏好的翻譯服務提供者。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Google,
    Microsoft,
}

/// 單一段落的翻譯結果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translated {
    pub text: String,
    pub detected: Option<String>,
    pub provider: Provider,
}

/// 翻譯失敗原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslateError {
    /// 連線失敗、DNS 錯誤或逾時。
    Network(String),
    /// 翻譯端點限流（HTTP 429／403）。
    RateLimited,
    /// 回應格式異常、過大或非預期錯誤頁。
    BadResponse(String),
    /// 目標語言不受支援。
    UnsupportedLanguage(String),
    /// 呼叫端取消本次翻譯。
    Cancelled,
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            TranslateError::Network(m) => tr!(
                zh_tw: format!("無法連線至翻譯服務：{m}"),
                zh_cn: format!("无法连接到翻译服务：{m}"),
                ja: format!("翻訳サービスに接続できません：{m}"),
                en: format!("Failed to connect to translation service: {m}"),
            ),
            TranslateError::RateLimited => tr!(
                zh_tw: "翻譯請求次數超過限制，請稍後再試".to_string(),
                zh_cn: "翻译请求次数超过限制，请稍后再试".to_string(),
                ja: "翻訳リクエストの上限に達したため、しばらくしてから再試行してください".to_string(),
                en: "Translation rate limit exceeded; please try again later".to_string(),
            ),
            TranslateError::BadResponse(m) => tr!(
                zh_tw: format!("翻譯服務回應異常：{m}"),
                zh_cn: format!("翻译服务响应异常：{m}"),
                ja: format!("翻訳サービスの応答が不正です：{m}"),
                en: format!("Translation service returned an invalid response: {m}"),
            ),
            TranslateError::UnsupportedLanguage(lang) => tr!(
                zh_tw: format!("不支援的目標語言：{lang}"),
                zh_cn: format!("不支持的目标语言：{lang}"),
                ja: format!("未対応の翻訳先言語です：{lang}"),
                en: format!("Unsupported target language: {lang}"),
            ),
            TranslateError::Cancelled => tr!(
                zh_tw: "已取消翻譯".to_string(),
                zh_cn: "已取消翻译".to_string(),
                ja: "翻訳をキャンセルしました".to_string(),
                en: "Translation cancelled".to_string(),
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for TranslateError {}

struct ServiceState {
    cooldown: Mutex<CooldownTable>,
    bing_cache: BingSessionCache,
}

impl ServiceState {
    const fn new() -> Self {
        Self {
            cooldown: Mutex::new(CooldownTable::new()),
            bing_cache: BingSessionCache::new(),
        }
    }
}

static GLOBAL_STATE: ServiceState = ServiceState::new();

/// 一次翻多段；回傳的順序與數量和 `texts` 相同。空白的段落原樣回傳，不送出。
///
/// 全部是阻塞呼叫，應由呼叫端放在背景執行緒；`cancel` 設為 `true` 時會盡快回傳 [`TranslateError::Cancelled`]。
pub fn translate(
    preferred: Provider,
    texts: &[&str],
    target: &Language,
    cancel: &AtomicBool,
) -> Result<Vec<Translated>, TranslateError> {
    let http = HttpClient::configured();
    translate_with_state(
        &http,
        &GLOBAL_STATE,
        preferred,
        texts,
        *target,
        cancel,
        Instant::now(),
    )
}

fn endpoint_order(preferred: Provider) -> [EndpointId; EndpointId::COUNT] {
    match preferred {
        Provider::Google => [
            EndpointId::GoogleGtx,
            EndpointId::MicrosoftEdge,
            EndpointId::GoogleClients5,
            EndpointId::BingWeb,
        ],
        Provider::Microsoft => [
            EndpointId::MicrosoftEdge,
            EndpointId::BingWeb,
            EndpointId::GoogleGtx,
            EndpointId::GoogleClients5,
        ],
    }
}

fn translate_with_state(
    http: &HttpClient,
    state: &ServiceState,
    preferred: Provider,
    texts: &[&str],
    target: Language,
    cancel: &AtomicBool,
    now: Instant,
) -> Result<Vec<Translated>, TranslateError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(TranslateError::Cancelled);
    }
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if texts.iter().all(|t| t.trim().is_empty()) {
        return Ok(texts
            .iter()
            .map(|&text| Translated {
                text: text.to_string(),
                detected: None,
                provider: preferred,
            })
            .collect());
    }

    let mut saw_rate_limited = false;
    let mut last_error: Option<TranslateError> = None;

    for endpoint in endpoint_order(preferred) {
        if cancel.load(Ordering::Relaxed) {
            return Err(TranslateError::Cancelled);
        }

        // 先檢查行程內冷卻狀態，冷卻中的端點直接跳過改試下一個。
        let cooled = state
            .cooldown
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_cooldown_error(endpoint, now);
        if let Some(err) = cooled {
            if matches!(err, TranslateError::RateLimited) {
                saw_rate_limited = true;
            }
            last_error = Some(err);
            continue;
        }

        match translate_with_endpoint(endpoint, http, &state.bing_cache, texts, target, cancel, now)
        {
            Ok(result) => {
                state
                    .cooldown
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .record_success(endpoint);
                return Ok(result);
            }
            Err(HttpError::Cancelled) => return Err(TranslateError::Cancelled),
            Err(HttpError::Failure(kind)) => {
                // 不支援的語言屬於請求本身問題，記錄錯誤但仍嘗試其他端點（以防不同服務支援範圍不同）。
                let err = state
                    .cooldown
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .record_failure(endpoint, kind, now);
                if matches!(err, TranslateError::RateLimited) {
                    saw_rate_limited = true;
                }
                last_error = Some(err);
            }
        }
    }

    if saw_rate_limited {
        Err(TranslateError::RateLimited)
    } else {
        Err(last_error
            .unwrap_or_else(|| TranslateError::Network("all translation endpoints failed".into())))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use serde_json::json;
    use st_i18n::Lang;

    use super::*;
    use crate::cooldown::{NOT_FOUND_COOLDOWN, RATE_LIMIT_COOLDOWN, TRANSIENT_COOLDOWN};
    use crate::http::MAX_RESPONSE_BYTES;
    use crate::test_support::{RecordedRequest, Response, Server};

    fn bing_page_html() -> String {
        r#"<html><script>IG:"0123456789ABCDEF";var params_AbusePreventionHelper = [1734100000000,"tok_abc",3600000];</script><div id="tta_outGDCont" data-iid="translator.5024"></div></html>"#
            .to_string()
    }

    struct Harness {
        http: HttpClient,
        state: ServiceState,
    }

    impl Harness {
        fn new(url: &str) -> Self {
            Self {
                http: HttpClient::new(
                    Some(url.to_string()),
                    Duration::from_secs(2),
                    Duration::from_secs(4),
                ),
                state: ServiceState::new(),
            }
        }

        fn with_timeout(url: &str, endpoint_timeout: Duration) -> Self {
            Self {
                http: HttpClient::new(
                    Some(url.to_string()),
                    Duration::from_secs(2),
                    endpoint_timeout,
                ),
                state: ServiceState::new(),
            }
        }

        fn translate(
            &self,
            preferred: Provider,
            texts: &[&str],
            lang: &str,
            cancel: &AtomicBool,
            now: Instant,
        ) -> Result<Vec<Translated>, TranslateError> {
            translate_with_state(
                &self.http,
                &self.state,
                preferred,
                texts,
                Language::parse(lang).unwrap(),
                cancel,
                now,
            )
        }
    }

    #[test]
    fn error_display_covers_all_four_languages_without_trailing_period() {
        let errors = [
            TranslateError::Network("timeout".into()),
            TranslateError::RateLimited,
            TranslateError::BadResponse("HTTP 500".into()),
            TranslateError::UnsupportedLanguage("xx".into()),
            TranslateError::Cancelled,
        ];
        for lang in Lang::ALL {
            st_i18n::scoped(lang, || {
                for err in &errors {
                    let msg = err.to_string();
                    assert!(!msg.is_empty(), "{lang:?} {err:?}");
                    assert!(
                        !msg.ends_with('.') && !msg.ends_with('。'),
                        "must not end with period: {lang:?} {msg:?}"
                    );
                }
            });
        }
    }

    #[test]
    fn blank_only_and_empty_inputs_never_hit_network() {
        let server = Server::routed(|_| panic!("network should not be called"));
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);
        let now = Instant::now();

        assert_eq!(
            h.translate(Provider::Google, &[], "繁體中文", &cancel, now)
                .unwrap(),
            Vec::new()
        );
        let blanks = h
            .translate(
                Provider::Microsoft,
                &["", "   ", "\n\t"],
                "繁體中文",
                &cancel,
                now,
            )
            .unwrap();
        assert_eq!(
            blanks,
            vec![
                Translated {
                    text: "".into(),
                    detected: None,
                    provider: Provider::Microsoft,
                },
                Translated {
                    text: "   ".into(),
                    detected: None,
                    provider: Provider::Microsoft,
                },
                Translated {
                    text: "\n\t".into(),
                    detected: None,
                    provider: Provider::Microsoft,
                },
            ]
        );
        assert!(server.requests().is_empty());
    }

    #[test]
    fn google_gtx_translates_batch_preserves_blanks_and_fixes_han_detection() {
        let server = Server::routed(|req: &RecordedRequest| {
            assert_eq!(req.method, "POST");
            assert!(
                req.headers
                    .to_ascii_lowercase()
                    .contains("application/x-www-form-urlencoded")
            );
            assert!(
                req.target
                    .starts_with("/google/gtx/translate_a/t?client=gtx&sl=auto&tl=zh-TW")
            );
            assert!(req.body_str().contains("q="));
            Response::json(200, json!([["你好世界", "ja"], ["測試", "en"]]).to_string())
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        let result = h
            .translate(
                Provider::Google,
                &["こんにちは、世界", "  ", "測試"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap();

        assert_eq!(
            result,
            vec![
                Translated {
                    text: "你好世界".into(),
                    detected: Some("ja".into()),
                    provider: Provider::Google,
                },
                Translated {
                    text: "  ".into(),
                    detected: None,
                    provider: Provider::Google,
                },
                Translated {
                    text: "測試".into(),
                    // 驗證純繁中從 "en" 修正為 "zh-TW"。
                    detected: Some("zh-TW".into()),
                    provider: Provider::Google,
                },
            ]
        );
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn google_clients5_succeeds_when_gtx_and_edge_fail() {
        let server = Server::routed(|req: &RecordedRequest| {
            if req.target.starts_with("/google/gtx/") {
                return Response::json(429, b"limit");
            }
            if req.target.starts_with("/microsoft/edge/") {
                return Response::json(503, b"down");
            }
            if req.target.starts_with("/google/clients5/") {
                assert_eq!(req.method, "POST");
                return Response::json(200, json!([["早安", "ja"]]).to_string());
            }
            panic!("unexpected {}", req.target);
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        let out = h
            .translate(
                Provider::Google,
                &["おはよう"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap();
        assert_eq!(out[0].text, "早安");
        assert_eq!(out[0].detected.as_deref(), Some("ja"));
        assert_eq!(out[0].provider, Provider::Google);
        assert_eq!(server.requests().len(), 3);
    }

    #[test]
    fn preferred_microsoft_tries_edge_then_bing_before_google() {
        let server = Server::routed(|req: &RecordedRequest| {
            if req.target.starts_with("/microsoft/edge/") {
                assert_eq!(req.method, "POST");
                assert!(req.headers.to_ascii_lowercase().contains("application/json"));
                assert!(req.target.contains("to=zh-Hant"));
                return Response::json(503, b"service unavailable");
            }
            if req.target == "/bing/translator" {
                assert_eq!(req.method, "GET");
                return Response::html(200, bing_page_html());
            }
            if req.target.starts_with("/bing/ttranslatev3?") {
                assert_eq!(req.method, "POST");
                assert!(req.body_str().contains("to=zh-Hant"));
                assert!(req.body_str().contains("token=tok_abc"));
                assert!(req.body_str().contains("key=1734100000000"));
                return Response::json(
                    200,
                    json!([{
                        "detectedLanguage": {"language": "ja", "score": 1.0},
                        "translations": [{"text": "你好，世界", "to": "zh-Hant"}]
                    }])
                    .to_string(),
                );
            }
            panic!("unexpected request to {}", req.target);
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        let out = h
            .translate(
                Provider::Microsoft,
                &["こんにちは、世界"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap();

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "你好，世界");
        assert_eq!(out[0].detected.as_deref(), Some("ja"));
        assert_eq!(out[0].provider, Provider::Microsoft);

        let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
        assert!(targets[0].starts_with("/microsoft/edge/"));
        assert_eq!(targets[1], "/bing/translator");
        assert!(targets[2].starts_with("/bing/ttranslatev3?"));
    }

    #[test]
    fn falls_back_through_all_four_endpoints_in_google_order() {
        let server = Server::routed(|req: &RecordedRequest| {
            if req.target.starts_with("/google/gtx/") {
                return Response::json(429, b"rate limited");
            }
            if req.target.starts_with("/microsoft/edge/") {
                // HTTP 200 但回傳驗證 HTML 頁也必須視為異常並切換下一個。
                return Response::html(200, b"<html><body>Captcha</body></html>");
            }
            if req.target.starts_with("/google/clients5/") {
                return Response::json(404, b"not found");
            }
            if req.target == "/bing/translator" {
                return Response::html(200, bing_page_html());
            }
            if req.target.starts_with("/bing/ttranslatev3?") {
                return Response::json(
                    200,
                    json!([{
                        "detectedLanguage": {"language": "en"},
                        "translations": [{"text": "早安", "to": "zh-Hant"}]
                    }])
                    .to_string(),
                );
            }
            panic!("unexpected {}", req.target);
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        let out = h
            .translate(
                Provider::Google,
                &["good morning"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap();

        assert_eq!(out[0].text, "早安");
        assert_eq!(out[0].provider, Provider::Microsoft);

        let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
        assert_eq!(targets.len(), 5);
        assert!(targets[0].starts_with("/google/gtx/"));
        assert!(targets[1].starts_with("/microsoft/edge/"));
        assert!(targets[2].starts_with("/google/clients5/"));
        assert_eq!(targets[3], "/bing/translator");
        assert!(targets[4].starts_with("/bing/ttranslatev3?"));
    }

    #[test]
    fn bing_retries_once_on_http_200_token_expiry_and_handles_status_code_429() {
        let page_hits = Arc::new(AtomicUsize::new(0));
        let post_hits = Arc::new(AtomicUsize::new(0));
        let page_hits_srv = Arc::clone(&page_hits);
        let post_hits_srv = Arc::clone(&post_hits);

        let server = Server::routed(move |req: &RecordedRequest| {
            if req.target == "/bing/translator" {
                let n = page_hits_srv.fetch_add(1, Ordering::Relaxed);
                let token = if n == 0 { "old_tok" } else { "new_tok" };
                let html = format!(
                    r#"<html><script>IG:"ABCDEF";var params_AbusePreventionHelper=[123,"{token}",3600000];</script><div data-iid="translator.5024"></div></html>"#
                );
                return Response::html(200, html);
            }
            if req.target.starts_with("/bing/ttranslatev3?") {
                let n = post_hits_srv.fetch_add(1, Ordering::Relaxed);
                if n == 0 {
                    // 第一次回 HTTP 200 但內容是 token 過期（statusCode 205）。
                    return Response::json(200, json!({"statusCode": 205}).to_string());
                }
                if n == 1 {
                    assert!(req.body_str().contains("token=new_tok"));
                    return Response::json(
                        200,
                        json!([{"translations": [{"text": "成功"}]}]).to_string(),
                    );
                }
                // 後續請求回 HTTP 200 內嵌 statusCode 429，應觸發 RateLimited 冷卻。
                return Response::json(200, json!({"statusCode": 429}).to_string());
            }
            Response::json(500, b"fail others")
        });

        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);
        let t0 = Instant::now();

        let out = h
            .translate(Provider::Microsoft, &["test"], "繁體中文", &cancel, t0)
            .unwrap();
        assert_eq!(out[0].text, "成功");
        assert_eq!(page_hits.load(Ordering::Relaxed), 2);
        assert_eq!(post_hits.load(Ordering::Relaxed), 2);

        let err = h
            .translate(Provider::Microsoft, &["test2"], "繁體中文", &cancel, t0)
            .unwrap_err();
        assert_eq!(err, TranslateError::RateLimited);
    }

    #[test]
    fn endpoint_timeout_counts_toward_transient_cooldown() {
        let server = Server::routed(|req: &RecordedRequest| {
            if req.target.starts_with("/google/gtx/") {
                // 延遲遠超過測試設定的 150ms 單端點逾時。
                return Response::json(200, b"[[\"late\",\"en\"]]")
                    .delay(Duration::from_millis(450));
            }
            if req.target.starts_with("/microsoft/edge/") {
                return Response::json(
                    200,
                    json!([{"translations": [{"text": "快"}]}]).to_string(),
                );
            }
            panic!("unexpected {}", req.target);
        });

        let h = Harness::with_timeout(&server.url, Duration::from_millis(150));
        let cancel = AtomicBool::new(false);
        let t0 = Instant::now();

        // 兩次連續逾時後，第三次呼叫應直接跳過 GoogleGtx 打 Edge。
        assert_eq!(
            h.translate(Provider::Google, &["a"], "繁體中文", &cancel, t0)
                .unwrap()[0]
                .provider,
            Provider::Microsoft
        );
        assert_eq!(
            h.translate(Provider::Google, &["b"], "繁體中文", &cancel, t0)
                .unwrap()[0]
                .provider,
            Provider::Microsoft
        );
        let before = server.requests().len();
        let started = Instant::now();
        assert_eq!(
            h.translate(Provider::Google, &["c"], "繁體中文", &cancel, t0)
                .unwrap()[0]
                .provider,
            Provider::Microsoft
        );
        // 第三次直接跳過冷卻中的 GoogleGtx，只會多 1 筆 Edge 請求且不必等 150ms 逾時。
        assert_eq!(server.requests().len(), before + 1);
        assert!(started.elapsed() < Duration::from_millis(120));
    }

    #[test]
    fn cooldown_skips_rate_limited_and_404_endpoints_and_prefers_rate_limited_error() {
        let server = Server::routed(|req: &RecordedRequest| {
            if req.target.starts_with("/google/gtx/") {
                return Response::json(429, b"too many requests");
            }
            if req.target.starts_with("/microsoft/edge/") {
                return Response::json(404, b"gone");
            }
            if req.target.starts_with("/google/clients5/") {
                return Response::json(500, b"server error");
            }
            if req.target == "/bing/translator" {
                return Response::json(502, b"bad gateway");
            }
            panic!("unexpected {}", req.target);
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);
        let t0 = Instant::now();

        // 第一次呼叫：4 個端點都會被打過一次；因 gtx 回 429，總錯誤優先回 RateLimited。
        let err1 = h
            .translate(Provider::Google, &["hi"], "繁體中文", &cancel, t0)
            .unwrap_err();
        assert_eq!(err1, TranslateError::RateLimited);
        assert_eq!(server.requests().len(), 4);

        // 10 秒後再呼叫：gtx（5m 冷卻）與 edge（30m 冷卻）都被跳過，只打 clients5 與 bing！
        // 且這是 clients5 與 bing 的第 2 次連續 5xx，它們也會進入 1 分鐘冷卻。
        let err2 = h
            .translate(
                Provider::Google,
                &["hi"],
                "繁體中文",
                &cancel,
                t0 + Duration::from_secs(10),
            )
            .unwrap_err();
        assert_eq!(err2, TranslateError::RateLimited);
        assert_eq!(server.requests().len(), 6);

        // 再 10 秒後：全部 4 個端點都在冷卻中，零網路請求並仍優先回 RateLimited。
        let err3 = h
            .translate(
                Provider::Google,
                &["hi"],
                "繁體中文",
                &cancel,
                t0 + Duration::from_secs(20),
            )
            .unwrap_err();
        assert_eq!(err3, TranslateError::RateLimited);
        assert_eq!(server.requests().len(), 6);

        // 超過 1 分鐘後：clients5 與 bing 解除 1 分鐘冷卻會被重新嘗試；gtx 與 edge 仍在冷卻。
        let _ = h.translate(
            Provider::Google,
            &["hi"],
            "繁體中文",
            &cancel,
            t0 + Duration::from_secs(10) + TRANSIENT_COOLDOWN,
        );
        assert_eq!(server.requests().len(), 8);

        // 超過 5 分鐘後：gtx 解除冷卻；超過 30 分鐘後：edge 解除冷卻。
        let _ = h.translate(
            Provider::Google,
            &["hi"],
            "繁體中文",
            &cancel,
            t0 + RATE_LIMIT_COOLDOWN,
        );
        assert_eq!(server.requests().len(), 11);

        let _ = h.translate(
            Provider::Google,
            &["hi"],
            "繁體中文",
            &cancel,
            t0 + NOT_FOUND_COOLDOWN,
        );
        assert_eq!(server.requests().len(), 15);
    }

    #[test]
    fn rejects_response_larger_than_one_mib() {
        let server = Server::routed(|_| {
            let mut huge = vec![b' '; MAX_RESPONSE_BYTES + 16];
            huge[0] = b'[';
            Response::json(200, huge)
        });
        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        let err = h
            .translate(
                Provider::Google,
                &["hello"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap_err();
        assert!(matches!(err, TranslateError::BadResponse(msg) if msg.contains("1 MiB")));
    }

    #[test]
    fn cancellation_while_waiting_for_headers_returns_promptly() {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let ready = Mutex::new(Some(ready_tx));
        let resume = Mutex::new(Some(resume_rx));

        let server = Server::routed(move |_| {
            let rdy = ready.lock().unwrap().take().unwrap();
            let res = resume.lock().unwrap().take().unwrap();
            Response::json(200, b"[[\"ok\",\"en\"]]").stall_before_headers(rdy, res)
        });

        let h = Harness::new(&server.url);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);

        let trigger = std::thread::spawn(move || {
            ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            cancel_worker.store(true, Ordering::Relaxed);
        });

        let started = Instant::now();
        let err = h
            .translate(
                Provider::Google,
                &["hello"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap_err();
        let elapsed = started.elapsed();

        trigger.join().unwrap();
        let _ = resume_tx.send(());
        assert_eq!(err, TranslateError::Cancelled);
        assert!(
            elapsed < Duration::from_secs(1),
            "cancel took too long: {elapsed:?}"
        );
    }

    #[test]
    fn cancellation_during_body_read_returns_promptly() {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let ready = Mutex::new(Some(ready_tx));
        let resume = Mutex::new(Some(resume_rx));

        let server = Server::routed(move |_| {
            let rdy = ready.lock().unwrap().take().unwrap();
            let res = resume.lock().unwrap().take().unwrap();
            // 兩塊資料，第一塊送出後卡住，驗證讀取途中取消也能在 1 秒內放手。
            let mut body = vec![b' '; 32 * 1024];
            body[0] = b'[';
            Response::json(200, body).stall_during_body(rdy, res)
        });

        let h = Harness::new(&server.url);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);

        let trigger = std::thread::spawn(move || {
            ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            cancel_worker.store(true, Ordering::Relaxed);
        });

        let started = Instant::now();
        let err = h
            .translate(
                Provider::Google,
                &["hello"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap_err();
        let elapsed = started.elapsed();

        trigger.join().unwrap();
        let _ = resume_tx.send(());
        assert_eq!(err, TranslateError::Cancelled);
        assert!(
            elapsed < Duration::from_secs(1),
            "cancel during read took too long: {elapsed:?}"
        );
    }

    #[test]
    fn splits_long_paragraph_across_edge_batches_and_reassembles_in_order() {
        let server = Server::routed(|req: &RecordedRequest| {
            assert!(req.target.starts_with("/microsoft/edge/"));
            let inputs: Vec<String> = serde_json::from_slice(&req.body).unwrap();
            let resp: Vec<serde_json::Value> = inputs
                .iter()
                .map(|s| {
                    json!({
                        "detectedLanguage": {"language": "ja"},
                        "translations": [{"text": format!("【{s}】"), "to": "zh-Hant"}]
                    })
                })
                .collect();
            Response::json(200, serde_json::to_vec(&resp).unwrap())
        });

        let h = Harness::new(&server.url);
        let cancel = AtomicBool::new(false);

        // Edge 上限 1,000 字元；用超過 1,000 字元的兩段日文驗證切分與接回。
        let line = "これはテストの文章です。";
        let long_para = format!("{}\n{}", line.repeat(60), line.repeat(60));
        assert!(long_para.encode_utf16().count() > 1_000);

        let out = h
            .translate(
                Provider::Microsoft,
                &["短い", &long_para, "最後"],
                "繁體中文",
                &cancel,
                Instant::now(),
            )
            .unwrap();

        assert_eq!(out.len(), 3);
        assert_eq!(out[0].text, "【短い】");
        assert!(out[1].text.contains('\n'));
        assert!(out[1].text.starts_with("【これはテスト"));
        assert!(out[1].text.ends_with("文章です。】"));
        assert_eq!(out[2].text, "【最後】");
        assert!(server.requests().len() >= 2);
    }

    #[test]
    fn production_client_enforces_https_only() {
        let client = HttpClient::new(None, Duration::from_secs(5), Duration::from_secs(8));
        assert!(client.https_only());
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_build_ignores_debug_api_env_var() {
        assert_eq!(http::debug_api_base(), None);
        assert!(HttpClient::configured().https_only());
    }

    // ---- 實網測試（各端點各一個，需以 `--ignored` 手動執行） ----

    fn run_live_endpoint(endpoint: EndpointId) {
        let http = HttpClient::new(
            None,
            http::CONNECT_TIMEOUT,
            http::ENDPOINT_TIMEOUT,
        );
        let bing = BingSessionCache::new();
        let cancel = AtomicBool::new(false);
        let target = Language::parse("繁體中文").unwrap();
        let out = translate_with_endpoint(
            endpoint,
            &http,
            &bing,
            &["こんにちは、世界", "おはよう"],
            target,
            &cancel,
            Instant::now(),
        )
        .unwrap_or_else(|err| {
            let msg = match err {
                HttpError::Cancelled => "Cancelled".to_string(),
                HttpError::Failure(f) => format!("{:?}", f.into_error()),
            };
            panic!("{endpoint:?} live test failed: {msg}");
        });
        assert_eq!(out.len(), 2);
        assert!(!out[0].text.trim().is_empty());
        assert!(!out[1].text.trim().is_empty());
        assert_eq!(out[0].provider, endpoint.provider());
        assert_eq!(out[1].provider, endpoint.provider());
        eprintln!(
            "[LIVE {endpoint:?}] [0]={:?} ({:?}) [1]={:?} ({:?}) provider={:?}",
            out[0].text, out[0].detected, out[1].text, out[1].detected, out[0].provider
        );
    }

    #[test]
    #[ignore = "hits live Google translate_a/t?client=gtx endpoint"]
    fn live_google_gtx() {
        run_live_endpoint(EndpointId::GoogleGtx);
    }

    #[test]
    #[ignore = "hits live Microsoft Edge translatetext endpoint"]
    fn live_microsoft_edge() {
        run_live_endpoint(EndpointId::MicrosoftEdge);
    }

    #[test]
    #[ignore = "hits live Google clients5 dict-chrome-ex endpoint"]
    fn live_google_clients5() {
        run_live_endpoint(EndpointId::GoogleClients5);
    }

    #[test]
    #[ignore = "hits live Bing ttranslatev3 endpoint"]
    fn live_bing_web() {
        run_live_endpoint(EndpointId::BingWeb);
    }
}
