//! Retry and backoff (`docs/05-algorithms.md` §9).
//!
//! A chunk is retried **alone** — earlier chunks are never re-synthesized. Everything here
//! is cancel-aware: a cancelled job stops sleeping and never starts another attempt.

use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::error::ProviderError;

/// Attempts per chunk, including the first one.
pub const MAX_ATTEMPTS: u32 = 3;
/// A `Retry-After` longer than this is reported to the user instead of slept through.
pub const MAX_SLEEP_MS: u64 = 60_000;

const BACKOFF_BASE_MS: u64 = 400;
const BACKOFF_CAP_MS: u64 = 8_000;
const JITTER_MS: u64 = 200;

/// `min(8000, 400 * 2^(attempt-1)) + jitter(0..200)`; `attempt` starts at 1.
#[must_use]
pub fn backoff_ms(attempt: u32) -> u64 {
    let shift = attempt.saturating_sub(1).min(16);
    (BACKOFF_BASE_MS << shift).min(BACKOFF_CAP_MS) + rand::random_range(0..JITTER_MS)
}

/// How long to wait before retrying `err`, or `None` when we must not sleep at all
/// (a `Retry-After` beyond [`MAX_SLEEP_MS`] — the UI shows "try again in n s" instead).
#[must_use]
pub fn retry_delay_ms(err: &ProviderError, attempt: u32) -> Option<u64> {
    let backoff = backoff_ms(attempt);
    let delay = match err {
        ProviderError::RateLimited {
            retry_after_ms: Some(server),
        } => backoff.max(*server),
        _ => backoff,
    };
    (delay <= MAX_SLEEP_MS).then_some(delay)
}

/// Run `call` until it succeeds, fails permanently, or the job is cancelled.
///
/// `call` is invoked at most [`MAX_ATTEMPTS`] times and must be cheap to re-create: it is
/// called again for every attempt.
pub async fn run<T, F, Fut>(token: &CancellationToken, mut call: F) -> Result<T, ProviderError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ProviderError>>,
{
    let mut attempt = 1;
    loop {
        if token.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        match call().await {
            Ok(value) => return Ok(value),
            Err(err) => {
                if attempt >= MAX_ATTEMPTS || !err.is_retryable() {
                    return Err(err);
                }
                let Some(delay) = retry_delay_ms(&err, attempt) else {
                    return Err(err);
                };
                sleep_cancel_aware(Duration::from_millis(delay), token).await?;
                attempt += 1;
            }
        }
    }
}

/// Sleep, or fail with `Cancelled` the moment the job is cancelled.
pub async fn sleep_cancel_aware(
    delay: Duration,
    token: &CancellationToken,
) -> Result<(), ProviderError> {
    tokio::select! {
        biased;
        () = token.cancelled() => Err(ProviderError::Cancelled),
        () = tokio::time::sleep(delay) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    // `run` takes `FnMut() -> Fut`, so a future may not borrow the closure's environment:
    // tests hand each attempt its own `Arc`, exactly like the engine does.

    #[test]
    fn backoff_follows_the_documented_schedule() {
        // attempt 1 → 400, 2 → 800, 3 → 1600 … capped at 8000, plus 0..200 ms of jitter.
        for (attempt, base) in [
            (1, 400),
            (2, 800),
            (3, 1_600),
            (5, 6_400),
            (6, 8_000),
            (9, 8_000),
        ] {
            let delay = backoff_ms(attempt);
            assert!(
                (base..base + JITTER_MS).contains(&delay),
                "attempt {attempt} → {delay}, expected {base}..{}",
                base + JITTER_MS
            );
        }
    }

    #[test]
    fn retry_after_wins_but_a_long_one_is_not_slept() {
        let rate_limited = ProviderError::RateLimited {
            retry_after_ms: Some(5_000),
        };
        let delay = retry_delay_ms(&rate_limited, 1).unwrap();
        assert!((5_000..5_000 + JITTER_MS).contains(&delay));

        let patient = ProviderError::RateLimited {
            retry_after_ms: Some(120_000),
        };
        assert_eq!(
            retry_delay_ms(&patient, 1),
            None,
            "two minutes is the UI's problem"
        );

        let network = ProviderError::Network("reset".into());
        let delay = retry_delay_ms(&network, 2).unwrap();
        assert!((800..800 + JITTER_MS).contains(&delay));
    }

    #[tokio::test]
    async fn a_retryable_failure_is_retried_up_to_three_times() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));

        let err = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(ProviderError::Network("reset".into()))
                }
            }
        })
        .await
        .unwrap_err();

        assert_eq!(calls.load(Ordering::SeqCst), MAX_ATTEMPTS);
        assert!(matches!(err, ProviderError::Network(_)));
    }

    #[tokio::test]
    async fn a_permanent_failure_is_not_retried() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));

        let err = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(ProviderError::InvalidVoice("Nope".into()))
                }
            }
        })
        .await
        .unwrap_err();

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(matches!(err, ProviderError::InvalidVoice(_)));
    }

    #[tokio::test]
    async fn a_retry_that_succeeds_returns_the_value() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));

        let value = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    let attempt = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    if attempt == 1 {
                        Err(ProviderError::Timeout)
                    } else {
                        Ok(attempt)
                    }
                }
            }
        })
        .await
        .unwrap();

        assert_eq!(value, 2);
    }

    #[tokio::test]
    async fn a_long_retry_after_returns_immediately() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));
        let started = std::time::Instant::now();

        let err = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(ProviderError::RateLimited {
                        retry_after_ms: Some(300_000),
                    })
                }
            }
        })
        .await
        .unwrap_err();

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "we must not sleep"
        );
        assert!(matches!(
            err,
            ProviderError::RateLimited {
                retry_after_ms: Some(300_000)
            }
        ));
    }

    #[tokio::test]
    async fn cancelling_during_backoff_stops_the_job() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));
        let canceller = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            canceller.cancel();
        });

        let err = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(ProviderError::Network("reset".into()))
                }
            }
        })
        .await
        .unwrap_err();

        assert!(matches!(err, ProviderError::Cancelled));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "no attempt after the cancel"
        );
    }

    #[tokio::test]
    async fn a_cancelled_token_never_calls_the_provider() {
        let token = CancellationToken::new();
        token.cancel();
        let calls = Arc::new(AtomicU32::new(0));

        let err = run(&token, {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok::<(), _>(())
                }
            }
        })
        .await
        .unwrap_err();

        assert!(matches!(err, ProviderError::Cancelled));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
