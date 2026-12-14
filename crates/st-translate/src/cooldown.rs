//! 各翻譯端點各自的行程內冷卻狀態（不寫檔）。

use std::time::{Duration, Instant};

use crate::TranslateError;

pub(crate) const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(5 * 60);
pub(crate) const NOT_FOUND_COOLDOWN: Duration = Duration::from_secs(30 * 60);
pub(crate) const TRANSIENT_COOLDOWN: Duration = Duration::from_secs(60);

/// 單一端點這次嘗試的失敗分類，用於決定是否進入冷卻與冷卻時間。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FailureKind {
    /// HTTP 429／403：立即冷卻 5 分鐘。
    RateLimited,
    /// HTTP 404：立即冷卻 30 分鐘。
    NotFound(TranslateError),
    /// HTTP 5xx 或逾時：連續 2 次後冷卻 1 分鐘。
    Transient(TranslateError),
    /// 其他失敗（非逾時連線失敗、格式錯誤等）：本次換下一個端點，不進入長期冷卻。
    Other(TranslateError),
}

#[cfg(test)]
impl FailureKind {
    pub(crate) fn into_error(self) -> TranslateError {
        match self {
            FailureKind::RateLimited => TranslateError::RateLimited,
            FailureKind::NotFound(e) | FailureKind::Transient(e) | FailureKind::Other(e) => e,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EndpointId {
    GoogleGtx = 0,
    MicrosoftEdge = 1,
    GoogleClients5 = 2,
    BingWeb = 3,
}

impl EndpointId {
    pub(crate) const COUNT: usize = 4;

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, Default)]
struct Slot {
    cooldown_until: Option<Instant>,
    consecutive_transient: u8,
    last_error: Option<TranslateError>,
}

/// 行程內各端點冷卻表，由呼叫端包在 `Mutex` 內共享。
#[derive(Clone, Debug, Default)]
pub(crate) struct CooldownTable {
    slots: [Slot; EndpointId::COUNT],
}

impl CooldownTable {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [
                Slot {
                    cooldown_until: None,
                    consecutive_transient: 0,
                    last_error: None,
                },
                Slot {
                    cooldown_until: None,
                    consecutive_transient: 0,
                    last_error: None,
                },
                Slot {
                    cooldown_until: None,
                    consecutive_transient: 0,
                    last_error: None,
                },
                Slot {
                    cooldown_until: None,
                    consecutive_transient: 0,
                    last_error: None,
                },
            ],
        }
    }

    /// 若端點仍在冷卻中，回傳它進入冷卻時記錄的錯誤。
    pub(crate) fn active_cooldown_error(
        &self,
        endpoint: EndpointId,
        now: Instant,
    ) -> Option<TranslateError> {
        let slot = &self.slots[endpoint.index()];
        if slot.cooldown_until.is_some_and(|until| now < until) {
            Some(
                slot.last_error
                    .clone()
                    .unwrap_or(TranslateError::RateLimited),
            )
        } else {
            None
        }
    }

    /// 端點成功後清除冷卻與連續失敗計數。
    pub(crate) fn record_success(&mut self, endpoint: EndpointId) {
        let slot = &mut self.slots[endpoint.index()];
        slot.cooldown_until = None;
        slot.consecutive_transient = 0;
        slot.last_error = None;
    }

    /// 依失敗分類更新冷卻時間，並回傳對應的公開錯誤型別。
    pub(crate) fn record_failure(
        &mut self,
        endpoint: EndpointId,
        kind: FailureKind,
        now: Instant,
    ) -> TranslateError {
        let slot = &mut self.slots[endpoint.index()];
        match kind {
            FailureKind::RateLimited => {
                slot.cooldown_until = Some(now + RATE_LIMIT_COOLDOWN);
                slot.consecutive_transient = 0;
                slot.last_error = Some(TranslateError::RateLimited);
                TranslateError::RateLimited
            }
            FailureKind::NotFound(err) => {
                slot.cooldown_until = Some(now + NOT_FOUND_COOLDOWN);
                slot.consecutive_transient = 0;
                slot.last_error = Some(err.clone());
                err
            }
            FailureKind::Transient(err) => {
                slot.consecutive_transient = slot.consecutive_transient.saturating_add(1);
                if slot.consecutive_transient >= 2 {
                    slot.cooldown_until = Some(now + TRANSIENT_COOLDOWN);
                    slot.consecutive_transient = 0;
                }
                slot.last_error = Some(err.clone());
                err
            }
            FailureKind::Other(err) => {
                // 非 5xx／逾時會打斷「連續」計數，避免零星錯誤累積觸發誤判。
                slot.consecutive_transient = 0;
                slot.last_error = Some(err.clone());
                err
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_cools_down_for_five_minutes() {
        let mut table = CooldownTable::new();
        let t0 = Instant::now();
        let err = table.record_failure(EndpointId::GoogleGtx, FailureKind::RateLimited, t0);
        assert_eq!(err, TranslateError::RateLimited);
        assert_eq!(
            table.active_cooldown_error(EndpointId::GoogleGtx, t0 + Duration::from_secs(299)),
            Some(TranslateError::RateLimited)
        );
        assert_eq!(
            table.active_cooldown_error(EndpointId::GoogleGtx, t0 + RATE_LIMIT_COOLDOWN),
            None
        );
    }

    #[test]
    fn not_found_cools_down_for_thirty_minutes() {
        let mut table = CooldownTable::new();
        let t0 = Instant::now();
        let err = table.record_failure(
            EndpointId::MicrosoftEdge,
            FailureKind::NotFound(TranslateError::BadResponse("HTTP 404".into())),
            t0,
        );
        assert_eq!(err, TranslateError::BadResponse("HTTP 404".into()));
        assert!(
            table
                .active_cooldown_error(EndpointId::MicrosoftEdge, t0 + Duration::from_secs(1799))
                .is_some()
        );
        assert_eq!(
            table.active_cooldown_error(EndpointId::MicrosoftEdge, t0 + NOT_FOUND_COOLDOWN),
            None
        );
    }

    #[test]
    fn two_consecutive_transient_failures_cool_down_for_one_minute() {
        let mut table = CooldownTable::new();
        let t0 = Instant::now();
        let e500 = TranslateError::BadResponse("HTTP 502".into());
        table.record_failure(
            EndpointId::BingWeb,
            FailureKind::Transient(e500.clone()),
            t0,
        );
        // 第一次不進入冷卻。
        assert_eq!(table.active_cooldown_error(EndpointId::BingWeb, t0), None);
        // 第二次連續 5xx／逾時進入 1 分鐘冷卻。
        table.record_failure(
            EndpointId::BingWeb,
            FailureKind::Transient(TranslateError::Network("timeout".into())),
            t0,
        );
        assert!(
            table
                .active_cooldown_error(EndpointId::BingWeb, t0 + Duration::from_secs(59))
                .is_some()
        );
        assert_eq!(
            table.active_cooldown_error(EndpointId::BingWeb, t0 + TRANSIENT_COOLDOWN),
            None
        );
    }

    #[test]
    fn success_resets_consecutive_transient_counter() {
        let mut table = CooldownTable::new();
        let t0 = Instant::now();
        let transient = || FailureKind::Transient(TranslateError::BadResponse("HTTP 503".into()));
        table.record_failure(EndpointId::GoogleClients5, transient(), t0);
        table.record_success(EndpointId::GoogleClients5);
        table.record_failure(EndpointId::GoogleClients5, transient(), t0);
        assert_eq!(
            table.active_cooldown_error(EndpointId::GoogleClients5, t0),
            None
        );
    }
}
