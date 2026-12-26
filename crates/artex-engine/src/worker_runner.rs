use crate::engine::{StreamEvent, TaskEngine};
use artex_agent::{builtin_roles, register_dual_graph_tools_v2};
use artex_core::Config;
use artex_core::error::{AppError, AppResult};
use artex_db::PgStore;
use artex_intercept::InterceptGuard;
use artex_sandbox::ToolGuardConfig;
use norma_rs::{
    AgentConfig, AgentEvent, AgentRunner, AnthropicProvider, GeminiToolProvider, LlmPool,
    LlmProvider, NoaConfig, OpenAiChatProvider, RecordingProvider, RetryPolicy, RetryingProvider,
    ToolContext, ToolRegistry, register_default_tools,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Builds an [`LlmPool`] from PostgreSQL `llm_profiles` (falling back to environment API keys).
pub async fn build_llm_pool_from_db(
    db: Option<&PgStore>,
    recorder: Option<Arc<dyn norma_rs::LlmRecorder>>,
    task_id: Option<i64>,
) -> (LlmPool, String) {
    let mut providers: Vec<Arc<dyn LlmProvider>> = Vec::new();
    let mut default_model = std::env::var("ARTEX_LLM_MODEL").unwrap_or_else(|_| "claude-sonnet-4-20250514".into());

    if let Some(pg) = db
        && let Ok(rows) = sqlx::query(
            "SELECT id, name, format, base_url, proxy, model, api_key, is_default,
                    retry_connect_attempts, retry_connect_interval_ms,
                    retry_empty_attempts, retry_empty_interval_ms,
                    retry_stream_attempts, retry_stream_interval_ms
             FROM llm_profiles
             WHERE pool_exclude = false AND api_key IS NOT NULL AND api_key <> ''
             ORDER BY is_default DESC, priority DESC, id ASC
             LIMIT 10",
        )
        .fetch_all(pg.pool())
        .await
    {
        for r in rows {
            let v = artex_db::pg::row_to_json(r);
            let id = v["id"].to_string();
            let fmt = v["format"].as_str().unwrap_or("openai");
            let base = v["base_url"].as_str().unwrap_or("").to_string();
            let proxy = v["proxy"].as_str().filter(|s| !s.is_empty()).map(String::from);
            let key = v["api_key"].as_str().unwrap_or("").to_string();
            let model = v["model"].as_str().unwrap_or("").to_string();
            if v["is_default"].as_bool() == Some(true) && !model.is_empty() {
                default_model = model;
            }
            let policy = RetryPolicy {
                connect_attempts: v["retry_connect_attempts"].as_i64().unwrap_or(0) as i32,
                connect_interval_ms: v["retry_connect_interval_ms"].as_i64().unwrap_or(0) as u64,
                empty_attempts: v["retry_empty_attempts"].as_i64().unwrap_or(0) as i32,
                empty_interval_ms: v["retry_empty_interval_ms"].as_i64().unwrap_or(0) as u64,
                stream_attempts: v["retry_stream_attempts"].as_i64().unwrap_or(0) as i32,
                stream_interval_ms: v["retry_stream_interval_ms"].as_i64().unwrap_or(0) as u64,
                ..Default::default()
            };
            let built: Option<Arc<dyn LlmProvider>> = match fmt {
                "anthropic" => AnthropicProvider::new(id, base, key, proxy)
                    .ok()
                    .map(|p| wrap_provider(p, policy, recorder.clone(), task_id)),
                "gemini" => GeminiToolProvider::from_config(id, base, key, proxy)
                    .ok()
                    .map(|p| wrap_provider(p, policy, recorder.clone(), task_id)),
                _ => OpenAiChatProvider::new(id, base, key, proxy)
                    .ok()
                    .map(|p| wrap_provider(p, policy, recorder.clone(), task_id)),
            };
            if let Some(p) = built {
                providers.push(p);
            }
        }
    }

    if providers.is_empty() {
        let base = std::env::var("ARTEX_LLM_BASE_URL").unwrap_or_default();
        let proxy = std::env::var("ARTEX_LLM_PROXY").ok().filter(|s| !s.is_empty());
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY")
            && !key.is_empty()
            && let Ok(p) = AnthropicProvider::new("env-anthropic".into(), base.clone(), key, proxy.clone())
        {
            providers.push(wrap_provider(p, RetryPolicy::default(), recorder.clone(), task_id));
        }
        if let Ok(key) = std::env::var("OPENAI_API_KEY")
            && !key.is_empty()
            && let Ok(p) = OpenAiChatProvider::new("env-openai".into(), base, key, proxy)
        {
            providers.push(wrap_provider(p, RetryPolicy::default(), recorder, task_id));
        }
    }

    (LlmPool::new(providers, 3, Duration::from_secs(60)), default_model)
}

fn wrap_provider<P: LlmProvider + 'static>(
    inner: P,
    policy: RetryPolicy,
    recorder: Option<Arc<dyn norma_rs::LlmRecorder>>,
    task_id: Option<i64>,
) -> Arc<dyn LlmProvider> {
    let retrying = RetryingProvider::new(inner, policy);
    if let Some(rec) = recorder {
        Arc::new(RecordingProvider::new(retrying, rec, task_id))
    } else {
        Arc::new(retrying)
    }
}

/// Runs a single autonomous worker turn sequence for a claimed intent node,
/// persisting every event to PostgreSQL `activity` and broadcasting SSE `StreamEvent`s.
#[allow(clippy::too_many_arguments)]
pub async fn execute_intent_with_agent(
    task_id: i64,
    exploration_id: i64,
    intent: &Value,
    cfg: &Config,
    db: &PgStore,
    _intercept: &InterceptGuard,
    events: &broadcast::Sender<StreamEvent>,
    recorder: Option<Arc<dyn norma_rs::LlmRecorder>>,
    cancel: CancellationToken,
) -> AppResult<String> {
    let node_id = intent["id"].as_i64().unwrap_or(0);
    let title = intent["payload"]["title"]
        .as_str()
        .or_else(|| intent["payload"]["summary"].as_str())
        .unwrap_or("Explore target intent");
    let body = intent["payload"]["body"].as_str().unwrap_or("");

    let (pool, model) = build_llm_pool_from_db(Some(db), recorder, Some(task_id)).await;
    if pool.status().is_empty() {
        return Err(AppError::Unavailable(
            "no LLM profile or API key configured for autonomous worker".into(),
        ));
    }

    let reg = ToolRegistry::new();
    register_default_tools(&reg);
    register_dual_graph_tools_v2(&reg, db.clone(), exploration_id);

    let role = builtin_roles()
        .into_iter()
        .find(|r| r.key == "worker")
        .unwrap_or_else(|| builtin_roles().remove(0));

    let workspace = cfg.data_dir.join("tasks").join(task_id.to_string());
    let _ = std::fs::create_dir_all(&workspace);

    let tool_ctx = ToolContext {
        workspace_dir: workspace,
        task_id: Some(task_id),
        proxy_url: if cfg.proxy_addr.trim().is_empty() {
            None
        } else {
            Some(format!("http://{}", cfg.proxy_addr))
        },
        tool_guard: ToolGuardConfig {
            memory_limit_mb: cfg.tool_memory_limit_mb,
            timeout_s: cfg.tool_timeout_s,
            pids_limit: cfg.tool_pids_limit,
            cgroup_parent: cfg.tool_cgroup_parent.clone(),
            ..Default::default()
        },
    };

    let (ev_tx, mut ev_rx) = mpsc::channel::<AgentEvent>(128);
    let db_ev = db.clone();
    let sse_ev = events.clone();
    let fwd = tokio::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            let _ = db_ev
                .insert_activity_entry(
                    exploration_id,
                    Some(node_id),
                    "worker",
                    &ev.kind,
                    None,
                    &ev.detail.chars().take(180).collect::<String>(),
                    &ev.detail,
                    None,
                    None,
                    false,
                )
                .await;
            let _ = sse_ev.send(StreamEvent {
                kind: "worker_event".into(),
                task_id: Some(task_id),
                ts: chrono::Utc::now().to_rfc3339(),
                payload: json!({
                    "node_id": node_id,
                    "turn": ev.turn,
                    "event": ev.kind,
                    "detail": ev.detail,
                }),
            });
        }
    });

    let runner = AgentRunner::new(pool, reg);
    let agent_cfg = AgentConfig {
        model,
        system_prompt: role.system_prompt,
        max_turns: role.max_turns,
        max_tokens: Some(4096),
        noa: NoaConfig::default(),
    };
    let prompt = format!("Execute intent #{node_id}: {title}\n\n{body}");
    let res = runner
        .run(&agent_cfg, &tool_ctx, &prompt, cancel, Some(ev_tx))
        .await;
    let _ = fwd.await;

    match res {
        Ok(done) => {
            let _ = db
                .insert_activity_entry(
                    exploration_id,
                    Some(node_id),
                    "worker",
                    "result",
                    None,
                    &format!("completed in {} turn(s)", done.turns_used),
                    &done.final_text,
                    Some(done.usage.input_tokens as i32),
                    Some(done.usage.output_tokens as i32),
                    false,
                )
                .await;
            let _ = db
                .update_exploration_node_state(exploration_id, node_id, "intent", "done", None)
                .await;
            Ok(done.final_text)
        }
        Err(err) => {
            let _ = db
                .update_exploration_node_state(
                    exploration_id,
                    node_id,
                    "intent",
                    "blocked",
                    Some(&err.to_string()),
                )
                .await;
            Err(err)
        }
    }
}

/// Spawns an autonomous [`TaskEngine`] loop that claims intents and executes them with `AgentRunner`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_autonomous_engine(
    task_id: i64,
    exploration_id: i64,
    max_workers: usize,
    cfg: Config,
    db: PgStore,
    intercept: InterceptGuard,
    events: broadcast::Sender<StreamEvent>,
    recorder: Option<Arc<dyn norma_rs::LlmRecorder>>,
) -> TaskEngine {
    let cancel = CancellationToken::new();
    let (graph_dirty_tx, mut graph_dirty_rx) = watch::channel(0u64);
    let (paused_tx, paused_rx) = watch::channel(false);
    let worker_slots = Arc::new(Semaphore::new(max_workers.max(1)));

    let cancel_loop = cancel.clone();
    let db_loop = db.clone();
    let events_loop = events.clone();
    let dirty_loop_tx = graph_dirty_tx.clone();
    tokio::spawn(async move {
        info!(task_id, exploration_id, max_workers, "autonomous task engine started");
        loop {
            tokio::select! {
                _ = cancel_loop.cancelled() => {
                    info!(task_id, "autonomous task engine cancelled");
                    break;
                }
                changed = graph_dirty_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    if *paused_rx.borrow() {
                        continue;
                    }
                    let Ok(permit) = worker_slots.clone().try_acquire_owned() else {
                        continue;
                    };
                    let worker_id = format!("auto-{task_id}-{}", chrono::Utc::now().timestamp_millis());
                    match db_loop.claim_next_intent(exploration_id, &worker_id).await {
                        Ok(Some(intent)) => {
                            let cfg_w = cfg.clone();
                            let db_w = db_loop.clone();
                            let int_w = intercept.clone();
                            let ev_w = events_loop.clone();
                            let rec_w = recorder.clone();
                            let c_w = cancel_loop.clone();
                            let dirty_tx = dirty_loop_tx.clone();
                            tokio::spawn(async move {
                                let _ = ev_w.send(StreamEvent {
                                    kind: "intent_claimed".into(),
                                    task_id: Some(task_id),
                                    ts: chrono::Utc::now().to_rfc3339(),
                                    payload: intent.clone(),
                                });
                                if let Err(e) = execute_intent_with_agent(
                                    task_id,
                                    exploration_id,
                                    &intent,
                                    &cfg_w,
                                    &db_w,
                                    &int_w,
                                    &ev_w,
                                    rec_w,
                                    c_w,
                                )
                                .await
                                {
                                    warn!(task_id, error = %e, "autonomous worker intent failed");
                                }
                                drop(permit);
                                let next = dirty_tx.borrow().wrapping_add(1);
                                let _ = dirty_tx.send(next);
                            });
                        }
                        _ => drop(permit),
                    }
                }
            }
        }
    });

    TaskEngine {
        task_id,
        exploration_id,
        cancel,
        graph_dirty_tx,
        paused_tx,
        max_workers,
    }
}
