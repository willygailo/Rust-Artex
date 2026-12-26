use crate::routes::helpers::{db_err, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/exploration/frontier", get(frontier))
        .route("/api/exploration/intents", get(intents))
        .route("/api/exploration/graph", get(graph))
        .route("/api/exploration/nodes", get(nodes))
        .route("/api/exploration/activity", get(activity))
        .route("/api/exploration/activity/history", get(activity))
        .route("/api/exploration/activity/{seq}", get(activity_detail))
        .route("/api/exploration/main-sessions", get(main_sessions))
        .route("/api/exploration/main-session/new", post(new_main_session))
        .route("/api/exploration/tokens", get(token_stats))
        .route("/api/tokens/daily", get(token_daily))
        .route("/api/tokens/conversations", get(token_conversations))
        .route("/api/tokens/usage", get(token_stats))
        .route("/api/audit", get(audit_log))
        .route("/api/gc", post(run_gc))
        .route("/api/report", get(get_report))
        .route("/api/side-questions/{req_id}/events", get(side_events))
        .route("/api/side-questions/{req_id}/cancel", post(side_cancel))
}

async fn frontier(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok());
    let sql = if eid.is_some() {
        "SELECT * FROM exploration_nodes WHERE exploration_id = $1 AND kind = 'intent' AND state = 'open' ORDER BY priority DESC, id ASC LIMIT 200"
    } else {
        "SELECT * FROM exploration_nodes WHERE kind = 'intent' AND state = 'open' ORDER BY priority DESC, id ASC LIMIT 200"
    };
    let mut query = sqlx::query(sql);
    if let Some(id) = eid { query = query.bind(id); }
    match query.fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn intents(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok());
    if let Some(id) = eid {
        return match pg.list_exploration_nodes(id, Some("intent"), 200).await { Ok(v) => json_ok(json!({ "items": v })), Err(e) => db_err(e) };
    }
    match sqlx::query("SELECT * FROM exploration_nodes WHERE kind = 'intent' ORDER BY id DESC LIMIT 200").fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn graph(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    if eid <= 0 { return json_ok(json!({ "nodes": [], "edges": [] })); }
    match pg.get_exploration_graph(eid).await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn nodes(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let kind = q.get("kind").map(String::as_str);
    match pg.list_exploration_nodes(eid, kind, 200).await { Ok(v) => json_ok(json!({ "items": v })), Err(e) => db_err(e) }
}

async fn activity(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok());
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    match pg.list_activity(eid, limit).await { Ok(v) => json_ok(json!({ "items": v })), Err(e) => db_err(e) }
}

async fn activity_detail(State(state): State<AppState>, Path(seq): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM activity WHERE id = $1").bind(seq).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("activity entry not found"),
        Err(e) => db_err(e),
    }
}

async fn main_sessions(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let eid = q.get("exploration_id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    match pg.list_main_sessions(eid).await { Ok(v) => json_ok(json!({ "items": v })), Err(e) => db_err(e) }
}

async fn new_main_session(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let eid = body["exploration_id"].as_i64().unwrap_or(0);
    match pg.create_main_session(eid).await { Ok(seq) => json_ok(json!({ "ok": true, "seq": seq })), Err(e) => db_err(e) }
}

async fn token_stats(State(state): State<AppState>) -> Response {
    let (calls, inp, out) = state.llm_recorder.totals();
    json_ok(json!({
        "in_memory_calls": calls,
        "input_tokens": inp,
        "output_tokens": out,
        "by_model": state.llm_recorder.by_model(),
    }))
}

async fn token_daily(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let days = q.get("days").and_then(|s| s.parse().ok()).unwrap_or(30);
    match pg.token_usage_daily(days).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn token_conversations(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query(
        "SELECT conversation_id,
                COALESCE(SUM(input_tokens), 0)::bigint AS input_tokens,
                COALESCE(SUM(output_tokens), 0)::bigint AS output_tokens
         FROM conversation_activities GROUP BY 1 ORDER BY 1 DESC LIMIT 200",
    )
    .fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn audit_log(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_mcp_audit(200).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn run_gc(State(state): State<AppState>) -> Response {
    state.rate_limiter.prune_idle(std::time::Duration::from_secs(3600));
    json_ok(json!({ "ok": true, "gc": "completed" }))
}

async fn get_report(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "summary": {}, "findings": [] })); };
    let stats = pg.finding_stats_v2().await.unwrap_or_else(|_| json!({}));
    let items = pg.list_findings_v2(None, None, None, 200).await.unwrap_or_default();
    json_ok(json!({ "summary": stats, "findings": items }))
}

async fn side_events(State(state): State<AppState>, Path(req_id): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "id": req_id, "status": "unavailable" })); };
    match sqlx::query("SELECT * FROM side_question_requests WHERE id = $1").bind(&req_id).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("side question request not found"),
        Err(e) => db_err(e),
    }
}

async fn side_cancel(State(state): State<AppState>, Path(req_id): Path<String>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE side_question_requests SET status = 'cancelled' WHERE id = $1 AND status = 'running'")
        .bind(&req_id).execute(pg.pool()).await
    {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0, "id": req_id })),
        Err(e) => db_err(e),
    }
}
