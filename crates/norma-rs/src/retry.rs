use crate::llm::{LlmProvider, LlmRequest, LlmResponse};
use artex_core::error::{AppError, AppResult};
use async_trait::async_trait;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Retry policy matching `llm_profiles.retry_*` columns:
/// - attempts: `0` = use global default, `-1` = disabled, `> 0` = explicit retry count
/// - interval_ms: `0` = exponential backoff with jitter, `> 0` = fixed millisecond interval
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetryPolicy {
    pub connect_attempts: i32,
    pub connect_interval_ms: u64,
    pub empty_attempts: i32,
    pub empty_interval_ms: u64,
    pub stream_attempts: i32,
    pub stream_interval_ms: u64,
    pub default_connect_attempts: u32,
    pub default_empty_attempts: u32,
    pub base_backoff_ms: u64,
    pub max_backoff_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            connect_attempts: 0,
            connect_interval_ms: 0,
            empty_attempts: 0,
            empty_interval_ms: 0,
            stream_attempts: 0,
            stream_interval_ms: 0,
            default_connect_attempts: 2,
            default_empty_attempts: 1,
            base_backoff_ms: 400,
            max_backoff_ms: 8_000,
        }
    }
}

impl RetryPolicy {
    pub fn effective_connect_retries(&self) -> u32 {
        resolve_attempts(self.connect_attempts, self.default_connect_attempts)
    }

    pub fn effective_empty_retries(&self) -> u32 {
        resolve_attempts(self.empty_attempts, self.default_empty_attempts)
    }

    pub fn effective_stream_retries(&self) -> u32 {
        resolve_attempts(self.stream_attempts, 1)
    }

    pub fn delay_for(&self, attempt_idx: u32, fixed_ms: u64) -> Duration {
        if fixed_ms > 0 {
            return Duration::from_millis(fixed_ms);
        }
        let exp = 1u64.checked_shl(attempt_idx.min(8)).unwrap_or(256);
        let raw = self.base_backoff_ms.saturating_mul(exp).min(self.max_backoff_ms);
        let jitter = if raw > 4 {
            rand::rng().random_range(0..(raw / 4))
        } else {
            0
        };
        Duration::from_millis(raw.saturating_add(jitter))
    }

    pub fn is_retryable_error(err: &AppError) -> bool {
        let msg = err.to_string().to_ascii_lowercase();
        matches!(err, AppError::Http(_) | AppError::RateLimited(_) | AppError::Unavailable(_))
            || msg.contains("429")
            || msg.contains("500")
            || msg.contains("502")
            || msg.contains("503")
            || msg.contains("504")
            || msg.contains("timeout")
            || msg.contains("timed out")
            || msg.contains("connection reset")
            || msg.contains("eof")
    }
}

fn resolve_attempts(override_val: i32, default_val: u32) -> u32 {
    if override_val < 0 {
        0
    } else if override_val == 0 {
        default_val
    } else {
        override_val as u32
    }
}

/// Decorator wrapping any [`LlmProvider`] with connect-error and empty-response retries.
pub struct RetryingProvider<P> {
    inner: P,
    policy: RetryPolicy,
}

impl<P: LlmProvider> RetryingProvider<P> {
    pub fn new(inner: P, policy: RetryPolicy) -> Self {
        Self { inner, policy }
    }

    pub fn policy(&self) -> &RetryPolicy {
        &self.policy
    }
}

#[async_trait]
impl<P: LlmProvider> LlmProvider for RetryingProvider<P> {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn provider_kind(&self) -> &str {
        self.inner.provider_kind()
    }

    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let max_err_retries = self.policy.effective_connect_retries();
        let max_empty_retries = self.policy.effective_empty_retries();
        let mut err_attempt = 0u32;
        let mut empty_attempt = 0u32;

        loop {
            match self.inner.complete(req).await {
                Ok(resp) => {
                    let empty = resp.content.trim().is_empty() && resp.tool_calls.is_empty();
                    if empty && empty_attempt < max_empty_retries {
                        let wait = self.policy.delay_for(empty_attempt, self.policy.empty_interval_ms);
                        empty_attempt += 1;
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    if RetryPolicy::is_retryable_error(&e) && err_attempt < max_err_retries {
                        let wait = self.policy.delay_for(err_attempt, self.policy.connect_interval_ms);
                        err_attempt += 1;
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                    return Err(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Usage;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct FlakyProvider {
        calls: Arc<AtomicU32>,
        fail_until: u32,
        empty_once: bool,
    }

    #[async_trait]
    impl LlmProvider for FlakyProvider {
        fn id(&self) -> &str { "flaky" }
        fn provider_kind(&self) -> &str { "openai" }
        async fn complete(&self, _req: &LlmRequest) -> AppResult<LlmResponse> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            if n <= self.fail_until {
                return Err(AppError::Internal("openai HTTP 503 temporary".into()));
            }
            if self.empty_once && n == self.fail_until + 1 {
                return Ok(LlmResponse {
                    content: "   ".into(),
                    tool_calls: vec![],
                    stop_reason: "stop".into(),
                    usage: Usage::default(),
                    raw_json: None,
                });
            }
            Ok(LlmResponse {
                content: "ok".into(),
                tool_calls: vec![],
                stop_reason: "stop".into(),
                usage: Usage::default(),
                raw_json: None,
            })
        }
    }

    #[tokio::test]
    async fn retries_transient_errors_and_empty_responses() {
        let calls = Arc::new(AtomicU32::new(0));
        let policy = RetryPolicy {
            connect_attempts: 2,
            connect_interval_ms: 1,
            empty_attempts: 1,
            empty_interval_ms: 1,
            ..Default::default()
        };
        let p = RetryingProvider::new(
            FlakyProvider {
                calls: calls.clone(),
                fail_until: 1,
                empty_once: true,
            },
            policy,
        );
        let req = LlmRequest {
            model: "gpt".into(),
            system: None,
            messages: vec![],
            tools: vec![],
            max_tokens: None,
            temperature: None,
        };
        let res = p.complete(&req).await.expect("should recover");
        assert_eq!(res.content, "ok");
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        let disabled = RetryPolicy { connect_attempts: -1, empty_attempts: -1, ..Default::default() };
        assert_eq!(disabled.effective_connect_retries(), 0);
        assert_eq!(disabled.effective_empty_retries(), 0);
    }
}
