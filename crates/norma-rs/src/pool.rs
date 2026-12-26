use crate::llm::{LlmProvider, LlmRequest, LlmResponse};
use artex_core::error::{AppError, AppResult};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircuitState {
    pub profile_id: String,
    pub failures: u32,
    pub open: bool,
}

struct HealthEntry {
    failures: u32,
    opened_at: Option<Instant>,
}

/// Multi-profile failover pool with per-provider circuit breakers.
#[derive(Clone)]
pub struct LlmPool {
    providers: Arc<Vec<Arc<dyn LlmProvider>>>,
    health: Arc<DashMap<String, HealthEntry>>,
    failure_threshold: u32,
    cooldown: Duration,
}

impl LlmPool {
    pub fn new(providers: Vec<Arc<dyn LlmProvider>>, failure_threshold: u32, cooldown: Duration) -> Self {
        Self {
            providers: Arc::new(providers),
            health: Arc::new(DashMap::new()),
            failure_threshold: failure_threshold.max(1),
            cooldown,
        }
    }

    pub fn status(&self) -> Vec<CircuitState> {
        self.providers
            .iter()
            .map(|p| {
                let id = p.id().to_string();
                let (failures, open) = match self.health.get(&id) {
                    Some(h) => (h.failures, h.opened_at.is_some_and(|t| t.elapsed() < self.cooldown)),
                    None => (0, false),
                };
                CircuitState { profile_id: id, failures, open }
            })
            .collect()
    }

    pub fn reset(&self) {
        self.health.clear();
    }

    pub async fn complete_with_failover(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        if self.providers.is_empty() {
            return Err(AppError::Unavailable("no LLM profiles configured".into()));
        }
        let mut last_err = None;
        for p in self.providers.iter() {
            if self.is_open(p.id()) {
                continue;
            }
            match p.complete(req).await {
                Ok(res) => {
                    self.health.remove(p.id());
                    return Ok(res);
                }
                Err(e) => {
                    self.record_failure(p.id());
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::Unavailable("all LLM profiles circuit-open".into())))
    }

    fn is_open(&self, id: &str) -> bool {
        self.health
            .get(id)
            .and_then(|h| h.opened_at)
            .is_some_and(|t| t.elapsed() < self.cooldown)
    }

    fn record_failure(&self, id: &str) {
        let mut entry = self.health.entry(id.to_string()).or_insert(HealthEntry {
            failures: 0,
            opened_at: None,
        });
        entry.failures += 1;
        if entry.failures >= self.failure_threshold {
            entry.opened_at = Some(Instant::now());
        }
    }
}
