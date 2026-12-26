use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::routing::{get, patch, post};
use axum::Router;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/schedules", get(list_schedules).post(create_schedule))
        .route("/api/schedules/{id}", get(get_schedule).patch(update_schedule).delete(delete_schedule))
        .route("/api/schedules/{id}/remark", patch(update_metadata))
        .route("/api/schedules/{id}/metadata", patch(update_metadata))
        .route("/api/schedules/{id}/pause", post(pause_schedule))
        .route("/api/schedules/{id}/resume", post(resume_schedule))
        .route("/api/schedules/{id}/run-now", post(run_now))
        .route("/api/v2/schedules/{id}/history", get(schedule_history))
}

async fn list_schedules(State(state): State<AppState>) -> ResponseOrJson {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_schedules().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

type ResponseOrJson = axum::response::Response;

async fn create_schedule(State(state): State<AppState>, Json(body): Json<Value>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    let schedule_type = body["schedule_type"].as_str().unwrap_or("weekly");
    let tz = body["timezone_mode"].as_str().unwrap_or("beijing");
    let weekdays = body["weekdays"].as_str().unwrap_or(if schedule_type == "weekly" { "1,2,3,4,5" } else { "" });
    let start_time = body["start_time"].as_str().unwrap_or("09:00:00");
    let run_date = body["run_date"].as_str();
    let end_date = body["end_date"].as_str();
    let end_time = body["end_time"].as_str();
    let remark = body["remark"].as_str().unwrap_or("");
    let enabled = body["enabled"].as_bool().unwrap_or(true);
    let start_immediately = body["start_immediately"].as_bool().unwrap_or(false);

    match sqlx::query(
        "INSERT INTO task_schedules (name, enabled, timezone_mode, schedule_type, run_date, end_date, weekdays, start_time, end_time, start_immediately, remark)
         VALUES ($1, $2, $3, $4, $5::date, $6::date, $7, $8::time, $9::time, $10, $11) RETURNING *",
    )
    .bind(name).bind(enabled).bind(tz).bind(schedule_type).bind(run_date).bind(end_date)
    .bind(weekdays).bind(start_time).bind(end_time).bind(start_immediately).bind(remark)
    .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn get_schedule(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.get_task_schedule(id).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("schedule not found"),
        Err(e) => db_err(e),
    }
}

async fn update_schedule(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "UPDATE task_schedules SET
            name = COALESCE($2, name),
            enabled = COALESCE($3, enabled),
            weekdays = COALESCE($4, weekdays),
            remark = COALESCE($5, remark),
            updated_at = now()
         WHERE id = $1 RETURNING *",
    )
    .bind(id).bind(body["name"].as_str()).bind(body["enabled"].as_bool())
    .bind(body["weekdays"].as_str()).bind(body["remark"].as_str())
    .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("schedule not found"),
        Err(e) => db_err(e),
    }
}

async fn update_metadata(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let remark = body["remark"].as_str().unwrap_or("");
    match sqlx::query("UPDATE task_schedules SET remark = $2, updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(remark).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("schedule not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_schedule(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_task_schedule(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn pause_schedule(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ok = pg.set_task_schedule_enabled(id, false, "paused").await.unwrap_or(false);
    let _ = pg.record_schedule_history(id, None, "pause", ok, "manual pause").await;
    json_ok(json!({ "ok": ok, "status": "paused" }))
}

async fn resume_schedule(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ok = pg.set_task_schedule_enabled(id, true, "waiting").await.unwrap_or(false);
    let _ = pg.record_schedule_history(id, None, "resume", ok, "manual resume").await;
    json_ok(json!({ "ok": ok, "status": "waiting" }))
}

async fn run_now(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let _ = pg.set_task_schedule_enabled(id, true, "running").await;
    let _ = pg.record_schedule_history(id, None, "run_now", true, "triggered manually").await;
    let _ = state.engine.events.send(artex_engine::StreamEvent {
        kind: "schedule_run_now".into(),
        task_id: None,
        ts: chrono::Utc::now().to_rfc3339(),
        payload: json!({ "schedule_id": id }),
    });
    json_ok(json!({ "ok": true, "schedule_id": id, "status": "running" }))
}

async fn schedule_history(State(state): State<AppState>, Path(id): Path<i64>) -> ResponseOrJson {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM task_schedule_history WHERE schedule_id = $1 ORDER BY id DESC LIMIT 100")
        .bind(id).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}
