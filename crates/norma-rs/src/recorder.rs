use crate::llm::{LlmProvider, LlmRequest, LlmResponse};
use artex_core::error::AppResult;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, RwLock};
use std::time::Instant;

/// Structured call record captured around every LLM invocation for observability,
/// token accounting, and `/api/llm/records`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmCallRecord {
    pub id: String,
    pub ts: String,
    pub profile_id: String,
    pub provider_kind: String,
    pub model: String,
    pub task_id: Option<i64>,
    pub latency_ms: u64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub tool_calls_count: usize,
    pub ok: bool,
    pub stop_reason: String,
    pub error: String,
    pub prompt_preview: String,
    pub response_preview: String,
}

pub trait LlmRecorder: Send + Sync {
    fn record(&self, rec: LlmCallRecord);
}

/// Bounded in-memory ring buffer storing recent LLM call records with zero external state.
#[derive(Clone)]
pub struct InMemoryLlmRecorder {
    cap: usize,
    entries: Arc<RwLock<VecDeque<LlmCallRecord>>>,
}

impl Default for InMemoryLlmRecorder {
    fn default() -> Self {
        Self::new(500)
    }
}

impl InMemoryLlmRecorder {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: Arc::new(RwLock::new(VecDeque::new())),
        }
    }

    pub fn list(&self, limit: usize, model: Option<&str>, task_id: Option<i64>) -> Vec<LlmCallRecord> {
        let Ok(guard) = self.entries.read() else {
            return Vec::new();
        };
        guard
            .iter()
            .rev()
            .filter(|r| model.is_none_or(|m| m.is_empty() || r.model == m))
            .filter(|r| task_id.is_none_or(|t| r.task_id == Some(t)))
            .take(limit.clamp(1, 500))
            .cloned()
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<LlmCallRecord> {
        self.entries.read().ok()?.iter().find(|r| r.id == id).cloned()
    }

    pub fn delete_by_id(&self, id: &str) -> bool {
        let Ok(mut guard) = self.entries.write() else {
            return false;
        };
        let before = guard.len();
        guard.retain(|r| r.id != id);
        guard.len() < before
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }

    pub fn by_model(&self) -> Vec<serde_json::Value> {
        let mut map = std::collections::BTreeMap::<String, (u64, i64, i64, i64)>::new();
        if let Ok(guard) = self.entries.read() {
            for r in guard.iter() {
                let e = map.entry(r.model.clone()).or_default();
                e.0 += 1;
                e.1 += r.input_tokens;
                e.2 += r.output_tokens;
                e.3 += r.cache_read_tokens;
            }
        }
        map.into_iter()
            .map(|(model, (calls, input_tokens, output_tokens, cache_read_tokens))| {
                serde_json::json!({
                    "model": model,
                    "calls": calls,
                    "input_tokens": input_tokens,
                    "output_tokens": output_tokens,
                    "cache_read_tokens": cache_read_tokens,
                })
            })
            .collect()
    }

    pub fn totals(&self) -> (u64, i64, i64) {
        let Ok(guard) = self.entries.read() else {
            return (0, 0, 0);
        };
        guard.iter().fold((0u64, 0i64, 0i64), |(c, i, o), r| {
            (c + 1, i + r.input_tokens, o + r.output_tokens)
        })
    }
}

impl LlmRecorder for InMemoryLlmRecorder {
    fn record(&self, rec: LlmCallRecord) {
        if let Ok(mut guard) = self.entries.write() {
            while guard.len() >= self.cap {
                guard.pop_front();
            }
            guard.push_back(rec);
        }
    }
}

/// Provider wrapper that records every invocation's latency, usage, and redacted previews.
pub struct RecordingProvider<P> {
    inner: P,
    recorder: Arc<dyn LlmRecorder>,
    task_id: Option<i64>,
}

impl<P: LlmProvider> RecordingProvider<P> {
    pub fn new(inner: P, recorder: Arc<dyn LlmRecorder>, task_id: Option<i64>) -> Self {
        Self {
            inner,
            recorder,
            task_id,
        }
    }
}

#[async_trait]
impl<P: LlmProvider> LlmProvider for RecordingProvider<P> {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn provider_kind(&self) -> &str {
        self.inner.provider_kind()
    }

    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let started = Instant::now();
        let prompt_preview = redact_and_truncate(
            req.messages
                .last()
                .map(|m| m.content.as_str())
                .unwrap_or(""),
            512,
        );
        let result = self.inner.complete(req).await;
        let latency_ms = started.elapsed().as_millis() as u64;

        match &result {
            Ok(resp) => {
                self.recorder.record(LlmCallRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    ts: chrono::Utc::now().to_rfc3339(),
                    profile_id: self.inner.id().to_string(),
                    provider_kind: self.inner.provider_kind().to_string(),
                    model: req.model.clone(),
                    task_id: self.task_id,
                    latency_ms,
                    input_tokens: resp.usage.input_tokens,
                    output_tokens: resp.usage.output_tokens,
                    cache_read_tokens: resp.usage.cache_read_tokens,
                    tool_calls_count: resp.tool_calls.len(),
                    ok: true,
                    stop_reason: resp.stop_reason.clone(),
                    error: String::new(),
                    prompt_preview,
                    response_preview: redact_and_truncate(&resp.content, 512),
                });
            }
            Err(err) => {
                self.recorder.record(LlmCallRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    ts: chrono::Utc::now().to_rfc3339(),
                    profile_id: self.inner.id().to_string(),
                    provider_kind: self.inner.provider_kind().to_string(),
                    model: req.model.clone(),
                    task_id: self.task_id,
                    latency_ms,
                    input_tokens: 0,
                    output_tokens: 0,
                    cache_read_tokens: 0,
                    tool_calls_count: 0,
                    ok: false,
                    stop_reason: "error".into(),
                    error: redact_and_truncate(&err.to_string(), 512),
                    prompt_preview,
                    response_preview: String::new(),
                });
            }
        }
        result
    }
}

pub fn redact_and_truncate(text: &str, max_chars: usize) -> String {
    let mut cleaned = text.to_string();
    for needle in ["sk-", "AIza", "artex_mcp_", "Bearer "] {
        if let Some(pos) = cleaned.find(needle) {
            let end = cleaned[pos..]
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .map(|o| pos + o)
                .unwrap_or(cleaned.len());
            if end > pos + needle.len() + 4 {
                cleaned.replace_range(pos + needle.len()..end, "[REDACTED]");
            }
        }
    }
    cleaned.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_bounds_and_redacts_secrets() {
        let rec = InMemoryLlmRecorder::new(2);
        for i in 0..3 {
            rec.record(LlmCallRecord {
                id: format!("r-{i}"),
                ts: "2026-12-26T00:00:00Z".into(),
                profile_id: "p1".into(),
                provider_kind: "openai".into(),
                model: "gpt-test".into(),
                task_id: Some(1),
                latency_ms: 10,
                input_tokens: 5,
                output_tokens: 7,
                cache_read_tokens: 0,
                tool_calls_count: 0,
                ok: true,
                stop_reason: "stop".into(),
                error: String::new(),
                prompt_preview: redact_and_truncate("key sk-1234567890abcdef", 120),
                response_preview: "ok".into(),
            });
        }
        let items = rec.list(10, None, None);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "r-2");
        assert!(items[0].prompt_preview.contains("sk-[REDACTED]"));
        assert_eq!(rec.totals(), (2, 10, 14));
        assert_eq!(rec.by_model()[0]["calls"], 2);
    }
}
