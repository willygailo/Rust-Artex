use crate::auth::{ip_in_cidrs, resolve_client_ip};
use crate::state::AppState;
use artex_core::password::sha256_hex;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{Value, json};
use std::net::SocketAddr;

/// Stateless Streamable HTTP MCP Server (`/mcp`).
/// Explicitly bypasses HTTP Basic Auth per spec; enforces Origin rejection, CIDR allowlist,
/// Bearer `artex_mcp_*` token scopes, and audit logging.
pub async fn serve_mcp(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    // Reject cross-origin browser requests
    if headers.contains_key("origin") {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "cross-origin browser requests rejected on /mcp" })),
        )
            .into_response();
    }

    let cfg = state.mcp_cfg.read().await.clone();
    if !cfg.enabled {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "MCP server disabled" }))).into_response();
    }

    let xff = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let client_ip = resolve_client_ip(peer.ip(), xff, &cfg.trusted_proxies);
    if !cfg.allowlist_cidrs.is_empty() && !ip_in_cidrs(client_ip, &cfg.allowlist_cidrs) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "source IP not allowed",
                "observed_ip": client_ip.to_string()
            })),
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

    let tok_row: Option<(i64, String, Value)> = sqlx::query_as(
        "SELECT id, name, scopes FROM api_tokens
         WHERE token_hash = $1 AND revoked_at IS NULL
         AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(&token_hash)
    .fetch_optional(pg.pool())
    .await
    .ok()
    .flatten();

    let Some((token_id, token_name, scopes_val)) = tok_row else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid or revoked MCP token" })),
        )
            .into_response();
    };

    let scopes: Vec<String> = serde_json::from_value(scopes_val).unwrap_or_default();
    let rpc_id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body.get("method").and_then(|v| v.as_str()).unwrap_or("");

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
        "tools/list" => {
            let tools = visible_mcp_tools(&scopes);
            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "tools": tools } })
        }
        "tools/call" => {
            let tname = body["params"]["name"].as_str().unwrap_or("");
            let args = body["params"]["arguments"].clone();
            let (ok, payload, err_msg) = dispatch_mcp_tool(&state, &scopes, tname, &args).await;
            let _ = sqlx::query(
                "INSERT INTO mcp_audit_log (token_id, token_name, tool_name, arguments, ok, error_reason, source_ip)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(token_id)
            .bind(&token_name)
            .bind(tname)
            .bind(&args)
            .bind(ok)
            .bind(err_msg.as_deref().unwrap_or(""))
            .bind(client_ip.to_string())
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

pub fn visible_mcp_tools(scopes: &[String]) -> Vec<Value> {
    let has = |s: &str| scopes.iter().any(|x| x == s);
    let mut out = Vec::new();
    if has("read") {
        for (name, desc) in [
            ("list_tasks", "List tasks filtered by company_id, category_id, or status"),
            ("get_task", "Get single task status, duration, goals, and finding counts"),
            ("get_task_graph", "Get task exploration graph overview"),
            ("list_task_findings", "List confirmed findings for a task (no raw traffic)"),
            ("list_companies", "List companies"),
            ("list_task_categories", "List task categories"),
            ("list_llm_profiles", "List LLM profiles (keys redacted)"),
        ] {
            out.push(json!({ "name": name, "description": desc, "inputSchema": { "type": "object" } }));
        }
    }
    if has("task:create") {
        out.push(json!({ "name": "spawn_task", "description": "Create and launch a new task", "inputSchema": { "type": "object" } }));
    }
    if has("task:control") {
        for (name, desc) in [
            ("pause_task", "Pause a running task"),
            ("resume_task", "Resume a paused task"),
            ("add_task_hint", "Append a hint node to a task exploration"),
        ] {
            out.push(json!({ "name": name, "description": desc, "inputSchema": { "type": "object" } }));
        }
    }
    out
}

async fn dispatch_mcp_tool(
    state: &AppState,
    scopes: &[String],
    name: &str,
    args: &Value,
) -> (bool, Value, Option<String>) {
    let has = |s: &str| scopes.iter().any(|x| x == s);
    let Some(pg) = state.engine.pg.clone() else {
        return (false, Value::Null, Some("database unavailable".into()));
    };
    match name {
        "list_tasks" if has("read") => match pg.list_tasks(args["status"].as_str(), 100).await {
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
        "list_companies" if has("read") => match pg.list_companies().await {
            Ok(v) => (true, json!(v), None),
            Err(e) => (false, Value::Null, Some(e.to_string())),
        },
        "list_task_findings" if has("read") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            let rows = pg
                .query_json_rows(
                    "SELECT id, title, severity, vuln_type, status, summary, created_at FROM findings WHERE task_id = $1 ORDER BY id DESC LIMIT 200",
                    vec![tid.to_string()],
                )
                .await
                .unwrap_or_default();
            (true, json!(rows), None)
        }
        "pause_task" if has("task:control") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            state.engine.pause_task(tid);
            let _ = pg.set_task_status(tid, "paused").await;
            (true, json!({ "task_id": tid, "status": "paused" }), None)
        }
        "resume_task" if has("task:control") => {
            let tid = args["task_id"].as_i64().unwrap_or(0);
            state.engine.resume_task(tid);
            let _ = pg.set_task_status(tid, "running").await;
            (true, json!({ "task_id": tid, "status": "running" }), None)
        }
        _ => (false, Value::Null, Some(format!("forbidden or unsupported MCP tool '{name}'"))),
    }
}
