//! State machine *exponential backoff* deterministik untuk auto-reconnect stream Radio & TV (Plan 11).

use std::time::Duration;

pub const DEFAULT_BASE_DELAY_SECS: u64 = 1;
pub const DEFAULT_MAX_DELAY_SECS: u64 = 30;
pub const DEFAULT_MAX_ATTEMPTS: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconnectDecision {
    RetryAfter(Duration),
    Exhausted,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    base_delay_secs: u64,
    max_delay_secs: u64,
    max_attempts: u32,
    attempts: u32,
    cancelled: bool,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self::new(
            DEFAULT_BASE_DELAY_SECS,
            DEFAULT_MAX_DELAY_SECS,
            DEFAULT_MAX_ATTEMPTS,
        )
    }
}

impl ReconnectPolicy {
    #[must_use]
    pub fn new(base_delay_secs: u64, max_delay_secs: u64, max_attempts: u32) -> Self {
        Self {
            base_delay_secs: base_delay_secs.max(1),
            max_delay_secs: max_delay_secs.max(base_delay_secs.max(1)),
            max_attempts,
            attempts: 0,
            cancelled: false,
        }
    }

    #[must_use]
    pub const fn attempts(&self) -> u32 {
        self.attempts
    }

    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Dipanggil saat stream kembali berstatus `Live` untuk mereset hitungan percobaan ulang.
    pub fn on_live(&mut self) {
        self.attempts = 0;
        self.cancelled = false;
    }

    /// Dipanggil saat pengguna menekan **Stop** atau mengganti channel agar backoff berhenti.
    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    /// Reset penuh untuk sesi pemutaran channel baru.
    pub fn reset(&mut self) {
        self.attempts = 0;
        self.cancelled = false;
    }

    /// Menghitung keputusan reconnect berikutnya ketika koneksi terputus.
    pub fn on_disconnect(&mut self) -> ReconnectDecision {
        if self.cancelled {
            return ReconnectDecision::Cancelled;
        }
        if self.attempts >= self.max_attempts {
            return ReconnectDecision::Exhausted;
        }
        let exp = self.attempts.min(16);
        let factor = 1_u64.checked_shl(exp).unwrap_or(u64::MAX);
        let delay_secs = self
            .base_delay_secs
            .saturating_mul(factor)
            .min(self.max_delay_secs);
        self.attempts += 1;
        ReconnectDecision::RetryAfter(Duration::from_secs(delay_secs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_exponential_backoff_cap_and_exhaustion() {
        let mut policy = ReconnectPolicy::new(1, 30, 7);
        let delays: Vec<u64> = (0..7)
            .map(|_| match policy.on_disconnect() {
                ReconnectDecision::RetryAfter(d) => d.as_secs(),
                other => panic!("harus RetryAfter, dapat {other:?}"),
            })
            .collect();
        assert_eq!(delays, vec![1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(policy.on_disconnect(), ReconnectDecision::Exhausted);
    }

    #[test]
    fn resets_on_live_and_stops_when_cancelled() {
        let mut policy = ReconnectPolicy::new(1, 10, 3);
        assert_eq!(
            policy.on_disconnect(),
            ReconnectDecision::RetryAfter(Duration::from_secs(1))
        );
        assert_eq!(
            policy.on_disconnect(),
            ReconnectDecision::RetryAfter(Duration::from_secs(2))
        );
        policy.on_live();
        assert_eq!(policy.attempts(), 0);
        assert_eq!(
            policy.on_disconnect(),
            ReconnectDecision::RetryAfter(Duration::from_secs(1))
        );

        policy.cancel();
        assert!(policy.is_cancelled());
        assert_eq!(policy.on_disconnect(), ReconnectDecision::Cancelled);
        policy.reset();
        assert!(!policy.is_cancelled());
        assert_eq!(policy.attempts(), 0);
    }
}
