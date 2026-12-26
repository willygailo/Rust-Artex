use artex_db::PgStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, broadcast, watch};
use tokio_util::sync::CancellationToken;
use tracing::info;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamEvent {
    pub kind: String,
    pub task_id: Option<i64>,
    pub ts: String,
    pub payload: Value,
}

#[derive(Clone)]
pub struct TaskEngine {
    pub task_id: i64,
    pub exploration_id: i64,
    pub cancel: CancellationToken,
    pub graph_dirty_tx: watch::Sender<u64>,
    pub paused_tx: watch::Sender<bool>,
    pub max_workers: usize,
}

impl TaskEngine {
    pub fn spawn(
        task_id: i64,
        exploration_id: i64,
        max_workers: usize,
        db: PgStore,
        events: broadcast::Sender<StreamEvent>,
    ) -> Self {
        let cancel = CancellationToken::new();
        let (graph_dirty_tx, mut graph_dirty_rx) = watch::channel(0u64);
        let (paused_tx, paused_rx) = watch::channel(false);
        let worker_slots = Arc::new(Semaphore::new(max_workers.max(1)));

        // Debounced planner/dispatcher loop
        let cancel_loop = cancel.clone();
        let db_loop = db.clone();
        let events_loop = events.clone();
        tokio::spawn(async move {
            info!(task_id, exploration_id, max_workers, "task engine loop started");
            loop {
                tokio::select! {
                    _ = cancel_loop.cancelled() => {
                        info!(task_id, "task engine cancelled");
                        break;
                    }
                    changed = graph_dirty_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        // Debounce rapid graph updates
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if *paused_rx.borrow() {
                            continue;
                        }
                        let _ = events_loop.send(StreamEvent {
                            kind: "graph_dirty".into(),
                            task_id: Some(task_id),
                            ts: chrono::Utc::now().to_rfc3339(),
                            payload: json!({ "exploration_id": exploration_id }),
                        });
                        // Attempt atomic intent claim for available worker slot
                        if let Ok(permit) = worker_slots.clone().try_acquire_owned() {
                            let worker_id = format!("worker-{task_id}-{}", chrono::Utc::now().timestamp_millis());
                            if let Ok(Some(intent)) = db_loop.claim_next_intent(exploration_id, &worker_id).await {
                                let ev_tx = events_loop.clone();
                                tokio::spawn(async move {
                                    let _ = ev_tx.send(StreamEvent {
                                        kind: "intent_claimed".into(),
                                        task_id: Some(task_id),
                                        ts: chrono::Utc::now().to_rfc3339(),
                                        payload: intent,
                                    });
                                    drop(permit);
                                });
                            } else {
                                drop(permit);
                            }
                        }
                    }
                }
            }
        });

        Self {
            task_id,
            exploration_id,
            cancel,
            graph_dirty_tx,
            paused_tx,
            max_workers,
        }
    }

    pub fn notify_graph_dirty(&self) {
        let next = self.graph_dirty_tx.borrow().wrapping_add(1);
        let _ = self.graph_dirty_tx.send(next);
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.paused_tx.send(paused);
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }
}
