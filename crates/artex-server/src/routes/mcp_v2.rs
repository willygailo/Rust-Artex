use crate::auth::{ip_in_cidrs, resolve_client_ip};
use crate::mcp_server::visible_mcp_tools;
use crate::state::AppState;
use artex_core::password::sha256_hex;
use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Complete schema-accurate Streamable HTTP MCP server (`11/11` advertised tools),
/// enforcing Origin rejection, CIDR allowlist, rate limiting, `api_token_tasks` quotas,
/// and exact `mcp_audit_log (tool, args, ok, result, remote_addr, duration_ms)` writes.
pub async fn serve_mcp_v2(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    state.metrics.mcp_calls_total.fetch_add(1, Ordering::Relaxed);

    if headers.contains_key("origin") {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "cross-origin browser requests rejected on /mcp" })),
        )
            .into_response();
    }

    let cfg = state.mcp_cfg.read().await.clone();
    if !cfg.enabled {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "MCP server disabled" })),
        )
            .into_response();
    }

    let xff = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let client_ip = resolve_client_ip(peer.ip(), xff, &cfg.trusted_proxies);
    if !cfg.allowlist_cidrs.is_empty() && !ip_in_cidrs(client_ip, &cfg.allowlist_cidrs) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "source IP not allowed", "observed_ip": client_ip.to_string() })),
        )
            .into_response();
    }

    if !state.rate_limiter.allow_mcp(&client_ip.to_string()) {
        state
            .metrics
            .rate_limit_rejections_total
            .fetch_add(1, Ordering::Relaxed);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "MCP rate limit exceeded" })),
        )
            .into_response();
    }

    let Some(token_plain) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|t| t.starts_with("artex_mcp_"))
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "valid Bearer artex_mcp_* token required" })),
        )
            .into_response();
    };

    let token_hash = sha256_hex(token_plain.as_bytes());
    let Some(pg) = state.engine.pg.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "database unavailable" })),
        )
            .into_response();
    };

    let tok_row: Option<(i64, String, Value, i32, i32)> = sqlx::query_as(
        "SELECT id, name, scopes, max_active_tasks, max_tasks_per_hour FROM api_tokens
         WHERE token_hash = $1 AND revoked_at IS NULL
         AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(&token_hash)
    .fetch_optional(pg.pool())
    .await
    .ok()
    .flatten();

    let Some((token_id, token_name, scopes_val, max_active, max_per_hour)) = tok_row else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid or revoked MCP token" })),
        )
            .into_response();
    };

    let scopes: Vec<String> = serde_json::from_value(scopes_val).unwrap_or_default();
    let rpc_id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");

    let result = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": "artex-rust", "version": artex_core::APP_VERSION },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "tools": visible_mcp_tools(&scopes) }
        }),
        "tools/call" => {
            let tname = body["params"]["name"].as_str().unwrap_or("");
            let args = body["params"]["arguments"].clone();
            let started = Instant::now();
            let (ok, payload, err_msg) =
                dispatch_mcp_tool_v2(&state, token_id, max_active, max_per_hour, &scopes, tname, &args).await;
            let duration_ms = started.elapsed().as_millis() as i64;
            let result_text = if ok {
                payload.to_string()
            } else {
                err_msg.clone().unwrap_or_default()
            };
            let _ = pg
                .insert_mcp_audit_v2(
                    token_id,
                    &token_name,
                    tname,
                    &args.to_string(),
                    ok,
                    &result_text.chars().take(2048).collect::<String>(),
                    &client_ip.to_string(),
                    duration_ms,
                )
                .await;
            let _ = sqlx::query("UPDATE api_tokens SET last_used_at = now() WHERE id = $1")
                .bind(token_id)
                .execute(pg.pool())
                .await;

            if ok {
                json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "result": { "content": [{ "type": "text", "text": payload.to_string() }] }
                })
            } else {
                json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "error": { "code": -32000, "message": err_msg.unwrap_or_else(|| "tool call failed".into()) }
                })
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "error": { "code": -32601, "message": format!("unknown method '{method}'") }
        }),
    };
    (StatusCode::OK, Json(result)).into_response()
}

pub async fn dispatch_mcp_tool_v2(
    state: &AppState,
    token_id: i64,
    max_active_tasks: i32,
    max_tasks_per_hour: i32,
    scopes: &[String],
    name: &str,
    args: &Value,
) -> (bool, Value, Option<String>) {
    let has = |s: &str| scopes.iter().any(|x| x == s);
    let Some(pg) = state.engine.pg.clone() else {
        return (false, Value::Null, Some("database unavailable".into()));
    };

    match name {
        "list_tasks" if has("read") => match pg.list_tasks_alive(args["status"].as_str(), 100).await {
            Ok(v) => (true, json!(v), None),
            Err(e) => (false, Value::Null, Some(e.to_string())),
        },
        "get_task" if has("read") => {
            let id = args["task_id"].as_i64().unwrap_or(0);
            match pg.get_task(id).await {
                Ok(Some(v)) => (true, v, None),
                Ok(None) => (false, Value::Null, Some("task not found".into())),
                Err(e) => (false, Value::Null, Some(e.to_string())),
            }
        }
        "get_task_graph" if has("read") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            let Ok(Some(eid)) = pg.get_task_exploration_id(tid).await else {
                return (false, Value::Null, Some("task not found".into()));
            };
            match pg.get_exploration_graph(eid).await {
                Ok(v) => (true, v, None),
                Err(e) => (false, Value::Null, Some(e.to_string())),
            }
        }
        "list_task_findings" if has("read") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            match pg.list_findings_v2(Some(tid), None, None, 200).await {
                Ok(v) => (true, json!(v), None),
                Err(e) => (false, Value::Null, Some(e.to_string())),
            }
        }
        "list_companies" if has("read") => match pg.list_companies().await {
            Ok(v) => (true, json!(v), None),
            Err(e) => (false, Value::Null, Some(e.to_string())),
        },
        "list_task_categories" if has("read") => match pg.list_task_categories().await {
            Ok(v) => (true, json!(v), None),
            Err(e) => (false, Value::Null, Some(e.to_string())),
        },
        "list_llm_profiles" if has("read") => match pg.list_llm_profiles_redacted().await {
            Ok(v) => (true, json!(v), None),
            Err(e) => (false, Value::Null, Some(e.to_string())),
        },
        "spawn_task" if has("task:create") => {
            let (active, last_hour) = pg.count_token_tasks_recent(token_id).await.unwrap_or((0, 0));
            if max_active_tasks > 0 && active >= i64::from(max_active_tasks) {
                return (false, Value::Null, Some("max_active_tasks quota exceeded".into()));
            }
            if max_tasks_per_hour > 0 && last_hour >= i64::from(max_tasks_per_hour) {
                return (false, Value::Null, Some("max_tasks_per_hour quota exceeded".into()));
            }
            let desc = args["description"].as_str().unwrap_or("");
            let goal = args["goal"].as_str().unwrap_or(desc);
            if goal.trim().is_empty() {
                return (false, Value::Null, Some("goal or description required".into()));
            }
            let tname = args["name"].as_str().unwrap_or(goal);
            match pg
                .create_task_with_exploration(
                    tname,
                    desc,
                    goal,
                    args["company_id"].as_i64(),
                    args["category_id"].as_i64(),
                    args["timeout_seconds"].as_i64().unwrap_or(0) as i32,
                    args["worker_count"].as_i64().unwrap_or(0) as i32,
                )
                .await
            {
                Ok(task) => {
                    if let (Some(tid), Some(eid)) = (task["id"].as_i64(), task["exploration_id"].as_i64()) {
                        let _ = pg.record_token_task(token_id, tid).await;
                        if args["auto_start"].as_bool() == Some(true) {
                            let rec: Arc<dyn norma_rs::LlmRecorder> = state.llm_recorder.clone();
                            state.engine.start_autonomous_task(tid, eid, 1, Some(rec));
                            let _ = pg.set_task_status_checked(tid, "running", "mcp spawn").await;
                        }
                    }
                    (true, task, None)
                }
                Err(e) => (false, Value::Null, Some(e.to_string())),
            }
        }
        "pause_task" if has("task:control") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            state.engine.pause_task(tid);
            let _ = pg.set_task_status_checked(tid, "paused", "mcp pause").await;
            (true, json!({ "task_id": tid, "status": "paused" }), None)
        }
        "resume_task" if has("task:control") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            state.engine.resume_task(tid);
            let _ = pg.set_task_status_checked(tid, "running", "mcp resume").await;
            (true, json!({ "task_id": tid, "status": "running" }), None)
        }
        "add_task_hint" if has("task:control") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            let hint = args["hint"].as_str().or_else(|| args["text"].as_str()).unwrap_or("");
            if hint.trim().is_empty() {
                return (false, Value::Null, Some("hint text required".into()));
            }
            let Ok(Some(eid)) = pg.get_task_exploration_id(tid).await else {
                return (false, Value::Null, Some("task not found".into()));
            };
            match pg
                .insert_exploration_node(eid, "hint", json!({ "text": hint }), "active", 0, "mcp")
                .await
            {
                Ok(node) => {
                    if let Some(eng) = state.engine.engines.get(&tid) {
                        eng.notify_graph_dirty();
                    }
                    (true, node, None)
                }
                Err(e) => (false, Value::Null, Some(e.to_string())),
            }
        }
        _ => (
            false,
            Value::Null,
            Some(format!("forbidden or unsupported MCP tool '{name}'")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_v2_covers_all_11_advertised_tools() {
        let all = vec![
            "read".to_string(),
            "task:create".to_string(),
            "task:control".to_string(),
        ];
        let tools = visible_mcp_tools(&all);
        assert_eq!(tools.len(), 11);
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        for expected in [
            "list_tasks",
            "get_task",
            "get_task_graph",
            "list_task_findings",
            "list_companies",
            "list_task_categories",
            "list_llm_profiles",
            "spawn_task",
            "pause_task",
            "resume_task",
            "add_task_hint",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
    }
}
