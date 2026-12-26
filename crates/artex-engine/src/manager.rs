use crate::engine::{StreamEvent, TaskEngine};
use artex_core::Config;
use artex_db::{PgStore, SqliteTrafficStore};
use artex_evidence::EvidenceStore;
use artex_intercept::InterceptGuard;
use artex_sandbox::{SandboxConfig, SandboxManager};
use artex_traffic::{EgressBlacklist, ProxyRouter};
use dashmap::DashMap;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct EngineManager {
    pub cfg: Config,
    pub pg: Option<PgStore>,
    pub traffic: SqliteTrafficStore,
    pub evidence: EvidenceStore,
    pub sandbox: SandboxManager,
    pub intercept: InterceptGuard,
    pub blacklist: EgressBlacklist,
    pub proxy_router: ProxyRouter,
    pub events: broadcast::Sender<StreamEvent>,
    pub logs: broadcast::Sender<String>,
    pub engines: Arc<DashMap<i64, TaskEngine>>,
}

impl EngineManager {
    pub fn new(
        cfg: Config,
        pg: Option<PgStore>,
        traffic: SqliteTrafficStore,
        evidence: EvidenceStore,
    ) -> Self {
        let (events, _) = broadcast::channel(1024);
        let (logs, _) = broadcast::channel(1024);
        Self {
            cfg,
            pg,
            traffic,
            evidence,
            sandbox: SandboxManager::new(SandboxConfig::default()),
            intercept: InterceptGuard::new(),
            blacklist: EgressBlacklist::default(),
            proxy_router: ProxyRouter::default(),
            events,
            logs,
            engines: Arc::new(DashMap::new()),
        }
    }

    pub fn start_task_engine(&self, task_id: i64, exploration_id: i64, max_workers: usize) -> Option<TaskEngine> {
        let pg = self.pg.clone()?;
        if let Some(existing) = self.engines.get(&task_id) {
            return Some(existing.clone());
        }
        let eng = TaskEngine::spawn(task_id, exploration_id, max_workers, pg, self.events.clone());
        eng.notify_graph_dirty();
        self.engines.insert(task_id, eng.clone());
        Some(eng)
    }

    pub fn pause_task(&self, task_id: i64) {
        if let Some(eng) = self.engines.get(&task_id) {
            eng.set_paused(true);
        }
    }

    pub fn resume_task(&self, task_id: i64) {
        if let Some(eng) = self.engines.get(&task_id) {
            eng.set_paused(false);
            eng.notify_graph_dirty();
        }
    }

    pub fn stop_task(&self, task_id: i64) {
        if let Some((_, eng)) = self.engines.remove(&task_id) {
            eng.stop();
        }
    }

    pub fn stop_all(&self) {
        let keys: Vec<i64> = self.engines.iter().map(|e| *e.key()).collect();
        for k in keys {
            self.stop_task(k);
        }
    }

    pub fn emit_log(&self, line: impl Into<String>) {
        let _ = self.logs.send(line.into());
    }

    /// Launches an autonomous task engine backed by `norma-rs::AgentRunner` and `dual_graph_v2`.
    pub fn start_autonomous_task(
        &self,
        task_id: i64,
        exploration_id: i64,
        max_workers: usize,
        recorder: Option<Arc<dyn norma_rs::LlmRecorder>>,
    ) -> Option<TaskEngine> {
        let pg = self.pg.clone()?;
        if let Some(existing) = self.engines.get(&task_id) {
            return Some(existing.clone());
        }
        let eng = crate::worker_runner::spawn_autonomous_engine(
            task_id,
            exploration_id,
            max_workers,
            self.cfg.clone(),
            pg,
            self.intercept.clone(),
            self.events.clone(),
            recorder,
        );
        eng.notify_graph_dirty();
        self.engines.insert(task_id, eng.clone());
        Some(eng)
    }

    /// Spawns background schedule, trigger, and notification outbox runners when PostgreSQL is connected.
    pub fn spawn_background_runners(&self, cancel: tokio_util::sync::CancellationToken) -> bool {
        let Some(pg) = self.pg.clone() else {
            return false;
        };
        crate::schedule_runner::spawn_schedule_runner(
            pg.clone(),
            self.events.clone(),
            cancel.clone(),
            std::time::Duration::from_secs(30),
        );
        crate::trigger_runner::spawn_trigger_runner(
            pg.clone(),
            self.events.clone(),
            cancel.clone(),
            std::time::Duration::from_secs(30),
        );
        crate::notify_dispatcher::spawn_notify_dispatcher(
            pg,
            cancel,
            std::time::Duration::from_secs(10),
        );
        true
    }
}
