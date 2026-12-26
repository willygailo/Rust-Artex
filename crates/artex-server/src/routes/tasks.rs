use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, list_dir_entries, not_found, pg_or_503, safe_rel_join};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub fn router() -> Router<AppState> {
    Router::new()
        // POST /api/tasks (GET already in router.rs)
        .route("/api/tasks", post(create_task))
        .route("/api/tasks/{id}", patch(patch_task).delete(delete_task))
        .route("/api/tasks/{id}/category", patch(patch_task_category))
        .route("/api/tasks/category/batch", post(batch_task_category))
        .route("/api/tasks/control/batch", post(batch_task_control))
        // Task categories
        .route("/api/task-categories", get(list_categories).post(create_category))
        .route("/api/task-categories/{id}", patch(rename_category).delete(delete_category))
        // Task templates
        .route("/api/task-templates", get(list_templates).post(create_template))
        .route("/api/task-templates/{id}", patch(update_template).delete(delete_template))
        // Task archives
        .route("/api/task-archives", get(list_archives))
        .route("/api/task-archives/{id}", get(get_archive).delete(queue_archive_delete))
        .route("/api/tasks/{id}/archive", post(queue_archive))
        .route("/api/tasks/archive/batch", post(batch_queue_archive))
        .route("/api/task-archives/{id}/restore", post(queue_archive_restore))
        .route("/api/task-archives/restore/batch", post(batch_archive_restore))
        .route("/api/task-archives/delete/batch", post(batch_archive_delete))
        // Coverage & asset mapping
        .route("/api/tasks/{id}/coverage", get(task_coverage))
        .route("/api/tasks/{id}/coverage-graph", get(task_coverage_graph))
        .route("/api/tasks/{id}/topology-mapping", post(task_asset_mapping))
        .route("/api/tasks/{id}/topology-mapping/status", get(task_asset_mapping_status))
        .route("/api/tasks/{id}/asset-mapping", post(task_asset_mapping))
        .route("/api/tasks/{id}/asset-mapping/status", get(task_asset_mapping_status))
        .route("/api/tasks/{id}/asset-refs", get(task_asset_refs))
        .route("/api/tasks/{id}/assets", post(attach_task_assets))
        .route("/api/tasks/{id}/assets/{asset_id}", delete(detach_task_asset))
        .route("/api/tasks/{id}/intent-assets", get(task_intent_assets))
        // Task files
        .route("/api/tasks/{id}/files", get(task_files_list))
        .route("/api/tasks/{id}/files/all", get(task_files_all))
        .route("/api/tasks/{id}/files/read", get(task_files_read))
        .route("/api/tasks/{id}/files/download", get(task_files_read))
        .route("/api/tasks/{id}/files/preview", get(task_files_read))
        .route("/api/tasks/{id}/files/archive", get(task_files_archive))
        // Scope, goals, constraints
        .route("/api/tasks/{id}/scope", get(list_scope).post(add_scope))
        .route("/api/tasks/{id}/scope/{sid}", delete(delete_scope))
        .route("/api/tasks/{id}/goals", get(list_goals).post(add_goal))
        .route("/api/tasks/{id}/goals/{gid}", patch(edit_goal).delete(delete_goal))
        .route("/api/tasks/{id}/constraints", get(list_constraints).post(add_constraint))
        .route("/api/tasks/{id}/constraints/{cid}", patch(edit_constraint).delete(delete_constraint))
        // Task LLM chain & intents & chat status
        .route("/api/tasks/{id}/llm", put(update_task_llm))
        .route("/api/tasks/{id}/llm/resolution", get(task_llm_resolution))
        .route("/api/tasks/{id}/intents/{iid}/control", post(control_intent))
        .route("/api/tasks/{id}/intents/{iid}/messages", post(send_worker_message))
        .route("/api/tasks/{id}/intents/{iid}/rerun", post(rerun_intent))
        .route("/api/tasks/{id}/intents/rerun-blocked", post(rerun_blocked))
        .route("/api/tasks/{id}/chat/status", get(task_chat_status))
        .route("/api/tasks/{id}/chat/stop", post(stop_task_chat))
        .route("/api/active", post(set_active))
}

/// Schema-accurate replacement handler for `POST /api/tasks/{id}/control`
/// (normalizes `"stop"` -> `"done"` to satisfy `0001_schema.sql` CHECK constraint).
pub async fn control_task_v2(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> Response {
    let action = body["action"].as_str().unwrap_or("");
    let reason = body["reason"].as_str().unwrap_or("");
    match action {
        "pause" => state.engine.pause_task(id),
        "stop" => state.engine.stop_task(id),
        "resume" => state.engine.resume_task(id),
        "start" => {
            if let Some(pg) = &state.engine.pg
                && let Ok(Some(eid)) = pg.get_task_exploration_id(id).await
            {
                let rec: Arc<dyn norma_rs::LlmRecorder> = state.llm_recorder.clone();
                state.engine.start_autonomous_task(id, eid, 2, Some(rec));
            }
        }
        _ => return bad_req("unknown action; expected pause|stop|resume|start"),
    }
    if let Some(pg) = &state.engine.pg
        && let Err(e) = pg.set_task_status_checked(id, action, reason).await
    {
        return db_err(e);
    }
    json_ok(json!({
        "ok": true,
        "task_id": id,
        "action": action,
        "status": artex_db::pg_tasks::normalize_task_status(action)
    }))
}

async fn create_task(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let description = body["description"].as_str().unwrap_or("").trim();
    let goal = body["goal"].as_str().unwrap_or(description).trim();
    if goal.is_empty() {
        return bad_req("goal or description required");
    }
    let name = body["name"].as_str().unwrap_or(goal);
    let company_id = body["company_id"].as_i64();
    let category_id = body["category_id"].as_i64();
    let timeout_seconds = body["timeout_seconds"].as_i64().unwrap_or(0) as i32;
    let worker_count = body["worker_count"].as_i64().unwrap_or(0) as i32;

    match pg
        .create_task_with_exploration(name, description, goal, company_id, category_id, timeout_seconds, worker_count)
        .await
    {
        Ok(task) => {
            if body["auto_start"].as_bool() == Some(true)
                && let (Some(tid), Some(eid)) = (task["id"].as_i64(), task["exploration_id"].as_i64())
            {
                let rec: Arc<dyn norma_rs::LlmRecorder> = state.llm_recorder.clone();
                state.engine.start_autonomous_task(tid, eid, worker_count.max(1) as usize, Some(rec));
                let _ = pg.set_task_status_checked(tid, "running", "auto-started").await;
            }
            json_created(task)
        }
        Err(e) => db_err(e),
    }
}

async fn patch_task(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg
        .update_task_metadata(
            id,
            body["name"].as_str(),
            body["description"].as_str(),
            body["goal"].as_str(),
            body["remark"].as_str(),
            body["pinned"].as_bool(),
        )
        .await
    {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("task not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_task(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    state.engine.stop_task(id);
    match pg.soft_delete_task(id).await {
        Ok(ok) => json_ok(json!({ "ok": ok, "id": id })),
        Err(e) => db_err(e),
    }
}

async fn patch_task_category(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.update_task_category(id, body["category_id"].as_i64()).await {
        Ok(ok) => json_ok(json!({ "ok": ok })),
        Err(e) => db_err(e),
    }
}

async fn batch_task_category(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    match pg.batch_update_task_category(&ids, body["category_id"].as_i64()).await {
        Ok(n) => json_ok(json!({ "ok": true, "updated": n })),
        Err(e) => db_err(e),
    }
}

async fn batch_task_control(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let action = body["action"].as_str().unwrap_or("");
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let mut updated = 0usize;
    for id in ids {
        match action {
            "pause" => state.engine.pause_task(id),
            "stop" => state.engine.stop_task(id),
            "resume" => state.engine.resume_task(id),
            _ => return bad_req("unknown batch action"),
        }
        if pg.set_task_status_checked(id, action, "batch").await.unwrap_or(false) {
            updated += 1;
        }
    }
    json_ok(json!({ "ok": true, "updated": updated }))
}

async fn list_categories(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_categories().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_category(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    match pg.create_task_category(name).await { Ok(v) => json_created(v), Err(e) => db_err(e) }
}

async fn rename_category(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    match pg.rename_task_category(id, name).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("category not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_category(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_task_category(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn list_templates(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_templates().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_template(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    match pg
        .create_task_template(
            name,
            body["description"].as_str().unwrap_or(""),
            body["goal"].as_str().unwrap_or(""),
            body["remark"].as_str().unwrap_or(""),
            body["category_id"].as_i64(),
            body.get("intercept_rules").cloned().unwrap_or_else(|| json!([])),
            body["worker_count"].as_i64().unwrap_or(0) as i32,
        )
        .await
    {
        Ok(v) => json_created(v),
        Err(e) => db_err(e),
    }
}

async fn update_template(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "UPDATE task_templates SET
            name = COALESCE($2, name),
            description = COALESCE($3, description),
            goal = COALESCE($4, goal),
            remark = COALESCE($5, remark),
            updated_at = now()
         WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(body["name"].as_str())
    .bind(body["description"].as_str())
    .bind(body["goal"].as_str())
    .bind(body["remark"].as_str())
    .fetch_optional(pg.pool())
    .await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("template not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_template(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_task_template(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn list_archives(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_archives().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn get_archive(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM task_archives WHERE id = $1").bind(id).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("archive not found"),
        Err(e) => db_err(e),
    }
}

async fn queue_archive(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.queue_task_archive(id, "archive_queued").await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn batch_queue_archive(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let mut queued = Vec::new();
    for id in body["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
        if let Ok(v) = pg.queue_task_archive(id, "archive_queued").await { queued.push(v); }
    }
    json_ok(json!({ "items": queued }))
}

async fn queue_archive_restore(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE task_archives SET state = 'restore_queued', updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("archive not found"),
        Err(e) => db_err(e),
    }
}

async fn batch_archive_restore(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let res = sqlx::query("UPDATE task_archives SET state = 'restore_queued', updated_at = now() WHERE id = ANY($1)")
        .bind(&ids).execute(pg.pool()).await;
    match res { Ok(r) => json_ok(json!({ "ok": true, "updated": r.rows_affected() })), Err(e) => db_err(e) }
}

async fn queue_archive_delete(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE task_archives SET state = 'delete_queued', updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("archive not found"),
        Err(e) => db_err(e),
    }
}

async fn batch_archive_delete(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let res = sqlx::query("UPDATE task_archives SET state = 'delete_queued', updated_at = now() WHERE id = ANY($1)")
        .bind(&ids).execute(pg.pool()).await;
    match res { Ok(r) => json_ok(json!({ "ok": true, "updated": r.rows_affected() })), Err(e) => db_err(e) }
}

async fn task_coverage(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.task_coverage_summary(id).await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn task_coverage_graph(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.get_exploration_graph(eid).await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn task_asset_mapping(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    state.engine.start_task_engine(id, eid, 1);
    json_ok(json!({ "ok": true, "task_id": id, "status": "queued" }))
}

async fn task_asset_mapping_status(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    json_ok(json!({ "task_id": id, "running": state.engine.engines.contains_key(&id) }))
}

async fn task_asset_refs(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "SELECT l.*, a.type, a.domain, a.ip, a.url FROM task_asset_links l JOIN assets a ON a.id = l.asset_id WHERE l.task_id = $1 ORDER BY l.asset_id DESC LIMIT 500",
    )
    .bind(id).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn attach_task_assets(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let source = body["source"].as_str().unwrap_or("manual");
    let summary = body["summary"].as_str().unwrap_or("attached via API");
    let mut attached = 0usize;
    for aid in body["asset_ids"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
        if pg.attach_task_asset(id, aid, source, summary).await.is_ok() { attached += 1; }
    }
    json_ok(json!({ "ok": true, "attached": attached }))
}

async fn detach_task_asset(State(state): State<AppState>, Path((id, asset_id)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.detach_task_asset(id, asset_id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn task_intent_assets(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "SELECT ea.node_id, ea.asset_id, a.type, a.domain, a.ip, a.url
         FROM exploration_anchors ea
         JOIN exploration_nodes en ON en.id = ea.node_id
         JOIN tasks t ON t.exploration_id = en.exploration_id
         JOIN assets a ON a.id = ea.asset_id
         WHERE t.id = $1 AND en.kind = 'intent' LIMIT 500",
    )
    .bind(id).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn task_files_list(State(state): State<AppState>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    let root = state.cfg.data_dir.join("tasks").join(id.to_string());
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    match list_dir_entries(&root, rel) { Ok(items) => json_ok(json!({ "items": items })), Err(r) => r }
}

async fn task_files_all(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let root = state.cfg.data_dir.join("tasks").join(id.to_string());
    if !root.exists() { return json_ok(json!({ "items": [] })); }
    let mut items = Vec::new();
    for ent in walkdir::WalkDir::new(&root).max_depth(6).into_iter().flatten() {
        if ent.path().is_file() {
            let rel = ent.path().strip_prefix(&root).unwrap_or(ent.path()).to_string_lossy().replace('\\', "/");
            items.push(json!({ "path": rel, "size": ent.metadata().map(|m| m.len()).unwrap_or(0) }));
        }
    }
    json_ok(json!({ "items": items }))
}

async fn task_files_read(State(state): State<AppState>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    let root = state.cfg.data_dir.join("tasks").join(id.to_string());
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    let p = match safe_rel_join(&root, rel) { Ok(p) => p, Err(r) => return r };
    match std::fs::read(&p) {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&p).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref().to_string())], bytes).into_response()
        }
        Err(_) => not_found("file not found"),
    }
}

async fn task_files_archive(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let root = state.cfg.data_dir.join("tasks").join(id.to_string());
    if !root.exists() { return not_found("task workspace empty"); }
    let out = std::env::temp_dir().join(format!("artex-task-{id}-{}.tar.zst", chrono::Utc::now().timestamp_millis()));
    let manifest = artex_sync::BackupManifest {
        app_version: artex_core::APP_VERSION.into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        table_count: 0,
        includes_data_dir: true,
        includes_skills_dir: false,
    };
    if let Err(e) = artex_sync::create_dir_tar_zst(&out, Some(&root), None, &manifest) {
        return db_err(e);
    }
    let bytes = std::fs::read(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    ([(header::CONTENT_TYPE, "application/zstd")], bytes).into_response()
}

async fn list_scope(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.list_task_scope(id).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn add_scope(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let kind = body["kind"].as_str().unwrap_or("subdomain");
    match pg.add_task_scope_item(id, kind, body["domain"].as_str(), body["value"].as_str(), "manual", body["reason"].as_str()).await {
        Ok(v) => json_created(v),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn delete_scope(State(state): State<AppState>, Path((id, sid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_task_scope_item(id, sid).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn list_goals(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.list_exploration_nodes(eid, Some("goal"), 100).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn add_goal(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.insert_exploration_node(eid, "goal", body, "open", 0, "operator").await {
        Ok(v) => json_created(v),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn edit_goal(State(state): State<AppState>, Path((id, gid)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let new_state = body["state"].as_str().unwrap_or("open");
    match pg.update_exploration_node_state(eid, gid, "goal", new_state, body["reason"].as_str()).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("goal not found"),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn delete_goal(State(state): State<AppState>, Path((id, gid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let res = sqlx::query("DELETE FROM exploration_nodes WHERE id = $1 AND exploration_id = $2 AND kind = 'goal'")
        .bind(gid).bind(eid).execute(pg.pool()).await;
    match res { Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })), Err(e) => db_err(e) }
}

async fn list_constraints(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.list_constraints(eid).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn add_constraint(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.add_constraint(eid, body["kind"].as_str().unwrap_or("deny"), body["text"].as_str().unwrap_or(""), "operator").await {
        Ok(v) => json_created(v),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn edit_constraint(State(state): State<AppState>, Path((id, cid)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match sqlx::query("UPDATE task_constraints SET text = COALESCE($3, text), updated_at = now() WHERE exploration_id = $1 AND id = $2 RETURNING *")
        .bind(eid).bind(cid).bind(body["text"].as_str()).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("constraint not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_constraint(State(state): State<AppState>, Path((id, cid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    match pg.delete_constraint(eid, cid).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn update_task_llm(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["profile_ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    match pg.replace_task_llm_chain(id, &ids).await { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn task_llm_resolution(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.list_task_llm_chain(id).await { Ok(chain) => json_ok(json!({ "task_id": id, "chain": chain })), Err(e) => db_err(e) }
}

async fn control_intent(State(state): State<AppState>, Path((id, iid)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let new_state = match body["action"].as_str().unwrap_or("") {
        "pause" => "paused",
        "stop" => "stopped",
        "delete" => "deleted",
        "resume" | "open" => "open",
        _ => return bad_req("expected pause|stop|delete|resume|open"),
    };
    match pg.update_exploration_node_state(eid, iid, "intent", new_state, body["reason"].as_str()).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("intent not found"),
        Err(e) => db_err(e),
    }
}

async fn send_worker_message(State(state): State<AppState>, Path((id, iid)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let msg = body["message"].as_str().unwrap_or("");
    match pg.insert_activity_entry(eid, Some(iid), "operator", "user_message", None, msg, msg, None, None, false).await {
        Ok(aid) => json_created(json!({ "activity_id": aid, "ok": true })),
        Err(e) => db_err(e),
    }
}

async fn rerun_intent(State(state): State<AppState>, Path((id, iid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let res = pg.update_exploration_node_state(eid, iid, "intent", "open", Some("manual rerun")).await;
    if let Some(eng) = state.engine.engines.get(&id) { eng.notify_graph_dirty(); }
    match res { Ok(Some(v)) => json_ok(v), Ok(None) => not_found("intent not found"), Err(e) => db_err(e) }
}

async fn rerun_blocked(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(eid)) = pg.get_task_exploration_id(id).await else { return not_found("task not found"); };
    let res = sqlx::query("UPDATE exploration_nodes SET state = 'open', updated_at = now() WHERE exploration_id = $1 AND kind = 'intent' AND state = 'blocked'")
        .bind(eid).execute(pg.pool()).await;
    if let Some(eng) = state.engine.engines.get(&id) { eng.notify_graph_dirty(); }
    match res { Ok(r) => json_ok(json!({ "ok": true, "requeued": r.rows_affected() })), Err(e) => db_err(e) }
}

async fn task_chat_status(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    json_ok(json!({ "task_id": id, "running": state.engine.engines.contains_key(&id) }))
}

async fn stop_task_chat(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    state.engine.pause_task(id);
    json_ok(json!({ "ok": true, "task_id": id }))
}

async fn set_active(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    if let Some(tid) = body["task_id"].as_i64() {
        state.memory_settings.insert("ui.active_task_id".into(), tid.to_string());
    }
    json_ok(json!({ "ok": true }))
}
