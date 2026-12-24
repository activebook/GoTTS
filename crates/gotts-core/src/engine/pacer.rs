//! Per-provider minimum gap between requests (`docs/05-algorithms.md` §10).
//!
//! The pacer keeps us polite by default; quick free-tier 429s that still happen are the
//! retry layer's problem, not this one's.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::engine::retry::sleep_cancel_aware;
use crate::error::ProviderError;

/// Minimum gap between two requests to the same provider, in milliseconds.
#[must_use]
pub fn min_interval_ms(provider: &str) -> u64 {
    match provider {
        "openrouter" => 1_000,
        "elevenlabs" => 250,
        "cartesia" => 200,
        "fish" => 250,
        // edge, gemini, openai_compat, deepgram: no gap.
        _ => 0,
    }
}

/// Remembers when each provider was last called.
#[derive(Debug, Default)]
pub struct Pacer {
    last: Mutex<HashMap<String, Instant>>,
}

impl Pacer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Wait until this provider may be called again, then stamp it.
    ///
    /// Cancel-aware: a cancelled job stops waiting and never sends the request.
    pub async fn wait(
        &self,
        provider: &str,
        token: &CancellationToken,
    ) -> Result<(), ProviderError> {
        let interval = Duration::from_millis(min_interval_ms(provider));
        let earliest = {
            let last = self.last.lock().unwrap();
            last.get(provider).map(|stamp| *stamp + interval)
        };

        if let Some(earliest) = earliest {
            let now = Instant::now();
            if earliest > now {
                sleep_cancel_aware(earliest - now, token).await?;
            }
        }

        self.last
            .lock()
            .unwrap()
            .insert(provider.to_string(), Instant::now());
        Ok(())
    }

    /// Forget all stamps (tests).
    #[cfg(test)]
    fn reset(&self) {
        self.last.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_table_matches_the_docs() {
        assert_eq!(min_interval_ms("edge"), 0);
        assert_eq!(min_interval_ms("gemini"), 0);
        assert_eq!(min_interval_ms("openai_compat"), 0);
        assert_eq!(min_interval_ms("deepgram"), 0);
        assert_eq!(min_interval_ms("openrouter"), 1_000);
        assert_eq!(min_interval_ms("elevenlabs"), 250);
        assert_eq!(min_interval_ms("cartesia"), 200);
        assert_eq!(min_interval_ms("fish"), 250);
        assert_eq!(
            min_interval_ms("something-new"),
            0,
            "unknown providers are not throttled"
        );
    }

    #[tokio::test]
    async fn providers_without_a_gap_return_immediately() {
        let pacer = Pacer::new();
        let token = CancellationToken::new();
        let started = Instant::now();

        pacer.wait("edge", &token).await.unwrap();
        pacer.wait("edge", &token).await.unwrap();

        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[tokio::test]
    async fn a_throttled_provider_waits_for_its_gap() {
        let pacer = Pacer::new();
        let token = CancellationToken::new();

        pacer.wait("elevenlabs", &token).await.unwrap();
        let started = Instant::now();
        pacer.wait("elevenlabs", &token).await.unwrap();
        let waited = started.elapsed();

        assert!(
            waited >= Duration::from_millis(250),
            "the second call must wait, waited {waited:?}"
        );
        assert!(
            waited < Duration::from_millis(1_000),
            "and only for the gap"
        );
    }

    #[tokio::test]
    async fn an_idle_gap_is_not_waited_for() {
        let pacer = Pacer::new();
        let token = CancellationToken::new();

        pacer.wait("cartesia", &token).await.unwrap();
        tokio::time::sleep(Duration::from_millis(260)).await;
        let started = Instant::now();
        pacer.wait("cartesia", &token).await.unwrap();

        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[tokio::test]
    async fn cancelling_while_waiting_fails_fast() {
        let pacer = Pacer::new();
        let token = CancellationToken::new();
        pacer.wait("openrouter", &token).await.unwrap();

        let canceller = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            canceller.cancel();
        });

        let started = Instant::now();
        let err = pacer.wait("openrouter", &token).await.unwrap_err();
        assert!(matches!(err, ProviderError::Cancelled));
        assert!(started.elapsed() < Duration::from_millis(900));
    }

    #[tokio::test]
    async fn reset_forgets_the_stamps() {
        let pacer = Pacer::new();
        let token = CancellationToken::new();
        pacer.wait("fish", &token).await.unwrap();
        pacer.reset();
        let started = Instant::now();
        pacer.wait("fish", &token).await.unwrap();
        assert!(started.elapsed() < Duration::from_millis(100));
    }
}
