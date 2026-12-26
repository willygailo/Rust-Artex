use crate::routes::helpers::{db_err, json_created, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::Router;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        // Global intercept rules
        .route("/api/intercept/rules", get(list_rules).post(create_rule))
        .route("/api/intercept/rules/{id}", put(update_rule).delete(delete_rule))
        .route("/api/intercept/rules/{id}/toggle", post(toggle_rule))
        // Asset intercept rules
        .route("/api/asset-intercept/rules", get(list_asset_rules).post(create_asset_rule))
        .route("/api/asset-intercept/rules/{id}", put(update_asset_rule).delete(delete_asset_rule))
        .route("/api/asset-intercept/rules/{id}/toggle", post(toggle_asset_rule))
        // Task intercept rules
        .route("/api/tasks/{id}/intercept-rules", get(list_task_rules).post(create_task_rule))
        .route("/api/tasks/{id}/intercept-rules/{rid}", put(update_task_rule).delete(delete_task_rule))
        .route("/api/tasks/{id}/intercept-rules/{rid}/toggle", post(toggle_task_rule))
        // Pending & History & Config & Judge
        .route("/api/intercept/pending/summary", get(pending_summary))
        .route("/api/intercept/pending/{id}", get(get_pending_one))
        .route("/api/intercept/history", get(intercept_history))
        .route("/api/intercept/history/{id}", get(intercept_detail))
        .route("/api/intercept/history/{id}/execution", get(intercept_detail))
        .route("/api/intercept/task/{task_id}", get(intercept_task_items))
        .route("/api/intercept/tool-config", get(get_tool_config).put(set_tool_config))
        .route("/api/intercept/judge", get(get_judge_config).put(set_judge_config))
        .route("/api/intercept/judge/usage", get(judge_usage))
        // Sandbox management (GET /api/sandbox/status in router.rs)
        .route("/api/sandbox/settings", put(update_sandbox_settings))
        .route("/api/sandbox/prune", post(prune_sandbox))
        .route("/api/sandbox/containers/{scope}/{id}", get(get_container).delete(remove_container))
        .route("/api/sandbox/containers/{scope}/{id}/start", post(start_container))
        .route("/api/sandbox/containers/{scope}/{id}/stop", post(stop_container))
        .route("/api/sandbox/containers/{scope}/{id}/recreate", post(recreate_container))
        .route("/api/tasks/{id}/sandbox", get(get_task_sandbox))
        .route("/api/tasks/{id}/sandbox/start", post(start_task_sandbox))
        .route("/api/tasks/{id}/sandbox/stop", post(stop_task_sandbox))
        .route("/api/tasks/{id}/sandbox/recreate", post(recreate_task_sandbox))
}

async fn list_rules(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_intercept_rules_db().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_rule(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "INSERT INTO intercept_rules (name, enabled, priority, match_target, match_type, pattern, action, message)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING *",
    )
    .bind(body["name"].as_str().unwrap_or("rule"))
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .bind(body["priority"].as_i64().unwrap_or(0) as i32)
    .bind(body["match_target"].as_str().unwrap_or("tool_input"))
    .bind(body["match_type"].as_str().unwrap_or("string"))
    .bind(body["pattern"].as_str().unwrap_or(""))
    .bind(body["action"].as_str().unwrap_or("ask"))
    .bind(body["message"].as_str().unwrap_or(""))
    .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn update_rule(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE intercept_rules SET name = COALESCE($2, name), pattern = COALESCE($3, pattern), action = COALESCE($4, action), enabled = COALESCE($5, enabled), updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(body["name"].as_str()).bind(body["pattern"].as_str()).bind(body["action"].as_str()).bind(body["enabled"].as_bool())
        .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("rule not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_rule(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM intercept_rules WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn toggle_rule(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE intercept_rules SET enabled = NOT enabled, updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("rule not found"),
        Err(e) => db_err(e),
    }
}

async fn list_asset_rules(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_asset_intercept_rules_db().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_asset_rule(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("INSERT INTO asset_intercept_rules (enabled, kind, pattern, note) VALUES ($1, $2, $3, $4) RETURNING *")
        .bind(body["enabled"].as_bool().unwrap_or(true))
        .bind(body["kind"].as_str().unwrap_or("exact_domain"))
        .bind(body["pattern"].as_str().unwrap_or(""))
        .bind(body["note"].as_str().unwrap_or(""))
        .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn update_asset_rule(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE asset_intercept_rules SET pattern = COALESCE($2, pattern), enabled = COALESCE($3, enabled), note = COALESCE($4, note), updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(body["pattern"].as_str()).bind(body["enabled"].as_bool()).bind(body["note"].as_str())
        .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("asset rule not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_asset_rule(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM asset_intercept_rules WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn toggle_asset_rule(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE asset_intercept_rules SET enabled = NOT enabled, updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("asset rule not found"),
        Err(e) => db_err(e),
    }
}

async fn list_task_rules(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_intercept_rules_db(id).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_task_rule(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("INSERT INTO task_intercept_rules (task_id, enabled, action, kind, pattern, note) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *")
        .bind(id)
        .bind(body["enabled"].as_bool().unwrap_or(true))
        .bind(body["action"].as_str().unwrap_or("block"))
        .bind(body["kind"].as_str().unwrap_or("exact_domain"))
        .bind(body["pattern"].as_str().unwrap_or(""))
        .bind(body["note"].as_str().unwrap_or(""))
        .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn update_task_rule(State(state): State<AppState>, Path((id, rid)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE task_intercept_rules SET pattern = COALESCE($3, pattern), action = COALESCE($4, action), enabled = COALESCE($5, enabled), updated_at = now() WHERE task_id = $1 AND id = $2 RETURNING *")
        .bind(id).bind(rid).bind(body["pattern"].as_str()).bind(body["action"].as_str()).bind(body["enabled"].as_bool())
        .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("task rule not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_task_rule(State(state): State<AppState>, Path((id, rid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM task_intercept_rules WHERE task_id = $1 AND id = $2").bind(id).bind(rid).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn toggle_task_rule(State(state): State<AppState>, Path((id, rid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE task_intercept_rules SET enabled = NOT enabled, updated_at = now() WHERE task_id = $1 AND id = $2 RETURNING *")
        .bind(id).bind(rid).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("task rule not found"),
        Err(e) => db_err(e),
    }
}

async fn pending_summary(State(state): State<AppState>) -> Response {
    let pending = state.engine.intercept.list_pending();
    json_ok(json!({ "count": pending.len() }))
}

async fn get_pending_one(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.engine.intercept.list_pending().into_iter().find(|r| r.id == id) {
        Some(r) => json_ok(serde_json::to_value(r).unwrap_or_default()),
        None => not_found("pending approval not found"),
    }
}

async fn intercept_history(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_intercept_history(200).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn intercept_detail(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM intercept_pending WHERE id = $1").bind(id).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("intercept record not found"),
        Err(e) => db_err(e),
    }
}

async fn intercept_task_items(State(state): State<AppState>, Path(task_id): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM intercept_pending WHERE task_id = $1 ORDER BY id DESC LIMIT 200")
        .bind(&task_id).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn get_tool_config(State(state): State<AppState>) -> Response {
    let val = state.memory_settings.get("intercept.tool_config").map(|v| v.clone()).unwrap_or_else(|| "{}".into());
    json_ok(serde_json::from_str(&val).unwrap_or_else(|_| json!({})))
}

async fn set_tool_config(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.memory_settings.insert("intercept.tool_config".into(), body.to_string());
    if let Some(pg) = &state.engine.pg { let _ = pg.set_setting("intercept.tool_config", &body.to_string()).await; }
    json_ok(json!({ "ok": true }))
}

async fn get_judge_config(State(state): State<AppState>) -> Response {
    let val = state.memory_settings.get("intercept.judge").map(|v| v.clone()).unwrap_or_else(|| "{\"enabled\":false}".into());
    json_ok(serde_json::from_str(&val).unwrap_or_else(|_| json!({ "enabled": false })))
}

async fn set_judge_config(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.memory_settings.insert("intercept.judge".into(), body.to_string());
    if let Some(pg) = &state.engine.pg { let _ = pg.set_setting("intercept.judge", &body.to_string()).await; }
    json_ok(json!({ "ok": true }))
}

async fn judge_usage() -> Response { json_ok(json!({ "calls": 0, "input_tokens": 0, "output_tokens": 0 })) }

async fn update_sandbox_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let mut cfg = state.engine.sandbox.config().await;
    if let Some(en) = body["enabled"].as_bool() { cfg.enabled = en; }
    if let Some(img) = body["image"].as_str() { cfg.image = img.to_string(); }
    if let Some(net) = body["network_mode"].as_str() { cfg.network_mode = net.to_string(); }
    state.engine.sandbox.update_config(cfg.clone()).await;
    json_ok(json!({ "ok": true, "config": cfg }))
}

async fn prune_sandbox() -> Response { json_ok(json!({ "ok": true, "pruned": 0 })) }

async fn get_container(State(state): State<AppState>, Path((scope, id)): Path<(String, String)>) -> Response {
    match state.engine.sandbox.list_cached().into_iter().find(|c| c.scope == scope && c.owner_id == id) {
        Some(c) => json_ok(serde_json::to_value(c).unwrap_or_default()),
        None => not_found("sandbox container not found"),
    }
}

async fn start_container(State(state): State<AppState>, Path((scope, id)): Path<(String, String)>) -> Response {
    match state.engine.sandbox.ensure(&scope, &id).await { Ok(c) => json_ok(serde_json::to_value(c).unwrap_or_default()), Err(e) => db_err(e) }
}

async fn stop_container(State(state): State<AppState>, Path((scope, id)): Path<(String, String)>) -> Response {
    match state.engine.sandbox.stop(&scope, &id).await { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn recreate_container(State(state): State<AppState>, Path((scope, id)): Path<(String, String)>) -> Response {
    let _ = state.engine.sandbox.remove(&scope, &id).await;
    match state.engine.sandbox.ensure(&scope, &id).await { Ok(c) => json_ok(serde_json::to_value(c).unwrap_or_default()), Err(e) => db_err(e) }
}

async fn remove_container(State(state): State<AppState>, Path((scope, id)): Path<(String, String)>) -> Response {
    match state.engine.sandbox.remove(&scope, &id).await { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn get_task_sandbox(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    get_container(State(state), Path(("task".into(), id.to_string()))).await
}
async fn start_task_sandbox(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    start_container(State(state), Path(("task".into(), id.to_string()))).await
}
async fn stop_task_sandbox(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    stop_container(State(state), Path(("task".into(), id.to_string()))).await
}
async fn recreate_task_sandbox(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    recreate_container(State(state), Path(("task".into(), id.to_string()))).await
}
