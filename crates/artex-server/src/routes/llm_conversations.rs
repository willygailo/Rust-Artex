use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use norma_rs::LlmRecorder;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/llm", get(get_llm).post(set_llm))
        .route("/api/llm/test", post(test_llm))
        .route("/api/llm/profiles", get(list_profiles).post(save_profile))
        .route("/api/llm/profiles/{id}", delete(delete_profile))
        .route("/api/llm/profiles/active", post(activate_profile))
        .route("/api/llm/retry-policy", get(get_retry_policy).post(save_retry_policy))
        .route("/api/llm/pool", get(pool_status))
        .route("/api/llm/pool/reset", post(pool_reset))
        .route("/api/llm/models", post(list_models))
        .route("/api/llm/records", get(list_llm_records).delete(clear_llm_records))
        .route("/api/llm/records/tasks", get(llm_record_tasks))
        .route("/api/llm/records/by-model", get(llm_records_by_model))
        .route("/api/llm/records/{id}", get(get_llm_record))
        // Conversations & Chat
        .route("/api/conversations", get(list_conversations).post(create_conversation))
        .route("/api/conversations/delete/batch", post(delete_conversations_batch))
        .route("/api/conversations/{id}", patch(rename_conversation).delete(delete_conversation))
        .route("/api/conversations/{id}/profile", patch(update_conversation_profile))
        .route("/api/conversations/{id}/messages", get(list_messages).post(send_message))
        .route("/api/conversations/{id}/messages/{seq}", get(get_message_detail))
        .route("/api/conversations/{id}/stop", post(stop_conversation))
        .route("/api/chat", post(chat))
        .route("/api/chat/mentions", get(chat_mentions))
        .route("/api/chat/upload", post(chat_upload))
}

async fn get_llm(State(state): State<AppState>) -> Response {
    let provider = state.memory_settings.get("llm.provider").map(|v| v.clone()).or_else(|| std::env::var("ARTEX_LLM_PROVIDER").ok()).unwrap_or_default();
    let model = state.memory_settings.get("llm.model").map(|v| v.clone()).or_else(|| std::env::var("ARTEX_LLM_MODEL").ok()).unwrap_or_default();
    json_ok(json!({ "provider": provider, "model": model }))
}

async fn set_llm(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    for k in ["provider", "model", "base_url", "proxy"] {
        if let Some(v) = body[k].as_str() {
            state.memory_settings.insert(format!("llm.{k}"), v.to_string());
        }
    }
    json_ok(json!({ "ok": true }))
}

async fn test_llm(State(state): State<AppState>) -> Response {
    let rec: Arc<dyn LlmRecorder> = state.llm_recorder.clone();
    let (pool, model) = artex_engine::worker_runner::build_llm_pool_from_db(state.engine.pg.as_ref(), Some(rec), None).await;
    if pool.status().is_empty() {
        return json_ok(json!({ "ok": false, "error": "no LLM profile or API key configured" }));
    }
    let req = norma_rs::LlmRequest {
        model: model.clone(),
        system: None,
        messages: vec![norma_rs::LlmMessage::user("Reply with ok")],
        tools: vec![],
        max_tokens: Some(16),
        temperature: Some(0.0),
    };
    match pool.complete_with_failover(&req).await {
        Ok(resp) => json_ok(json!({ "ok": true, "model": model, "reply": resp.content })),
        Err(e) => json_ok(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn list_profiles(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_llm_profiles_redacted().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn save_profile(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    let format = body["format"].as_str().unwrap_or("openai");
    let model = body["model"].as_str().unwrap_or("").trim();
    if name.is_empty() || model.is_empty() { return bad_req("name and model required"); }
    let api_key = body["api_key"].as_str().unwrap_or("");
    let hint = if api_key.is_empty() { String::new() } else { artex_core::config::redact_secret(api_key) };
    match sqlx::query(
        "INSERT INTO llm_profiles (name, format, base_url, proxy, model, api_key, api_key_hint, priority, pool_exclude, streaming, max_tokens)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         ON CONFLICT (name) DO UPDATE SET
            format = EXCLUDED.format, base_url = EXCLUDED.base_url, proxy = EXCLUDED.proxy,
            model = EXCLUDED.model,
            api_key = CASE WHEN EXCLUDED.api_key <> '' THEN EXCLUDED.api_key ELSE llm_profiles.api_key END,
            api_key_hint = CASE WHEN EXCLUDED.api_key_hint <> '' THEN EXCLUDED.api_key_hint ELSE llm_profiles.api_key_hint END,
            updated_at = now()
         RETURNING id, name, format, base_url, proxy, model, api_key_hint, is_default, priority, pool_exclude",
    )
    .bind(name).bind(format).bind(body["base_url"].as_str()).bind(body["proxy"].as_str())
    .bind(model).bind(api_key).bind(hint)
    .bind(body["priority"].as_i64().unwrap_or(0) as i32)
    .bind(body["pool_exclude"].as_bool().unwrap_or(false))
    .bind(body["streaming"].as_bool().unwrap_or(true))
    .bind(body["max_tokens"].as_i64().unwrap_or(0) as i32)
    .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn delete_profile(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_llm_profile(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn activate_profile(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let id = body["id"].as_i64().unwrap_or(0);
    match pg.activate_llm_profile(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn get_retry_policy(State(state): State<AppState>) -> Response {
    let raw = state.memory_settings.get("llm.retry_policy").map(|v| v.clone());
    let policy: norma_rs::RetryPolicy = raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    json_ok(serde_json::to_value(policy).unwrap_or_default())
}

async fn save_retry_policy(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    if let Some(pg) = &state.engine.pg {
        let _ = pg.set_setting("llm.retry_policy", &body.to_string()).await;
    }
    state.memory_settings.insert("llm.retry_policy".into(), body.to_string());
    json_ok(json!({ "ok": true }))
}

async fn pool_status(State(state): State<AppState>) -> Response {
    let (pool, _) = artex_engine::worker_runner::build_llm_pool_from_db(state.engine.pg.as_ref(), None, None).await;
    json_ok(json!({ "profiles": pool.status() }))
}

async fn pool_reset(State(state): State<AppState>) -> Response {
    if let Some(pg) = &state.engine.pg {
        let _ = sqlx::query("DELETE FROM llm_profile_health").execute(pg.pool()).await;
    }
    json_ok(json!({ "ok": true }))
}

async fn list_models() -> Response {
    json_ok(json!({
        "models": [
            "claude-sonnet-4-20250514",
            "claude-opus-4-20250514",
            "gpt-4.1",
            "gpt-4.1-mini",
            "gemini-2.5-pro",
            "gemini-2.5-flash"
        ]
    }))
}

async fn list_llm_records(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let task_id = q.get("task_id").and_then(|s| s.parse().ok());
    let items = state.llm_recorder.list(limit, q.get("model").map(String::as_str), task_id);
    json_ok(json!({ "items": items }))
}

async fn clear_llm_records(State(state): State<AppState>) -> Response {
    state.llm_recorder.clear();
    json_ok(json!({ "ok": true }))
}

async fn llm_record_tasks(State(state): State<AppState>) -> Response {
    let mut ids = std::collections::BTreeSet::new();
    for r in state.llm_recorder.list(500, None, None) {
        if let Some(tid) = r.task_id { ids.insert(tid); }
    }
    json_ok(json!({ "task_ids": ids }))
}

async fn llm_records_by_model(State(state): State<AppState>) -> Response {
    json_ok(json!({ "items": state.llm_recorder.by_model() }))
}

async fn get_llm_record(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.llm_recorder.get(&id) {
        Some(rec) => json_ok(serde_json::to_value(rec).unwrap_or_default()),
        None => not_found("llm record not found"),
    }
}

async fn list_conversations(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_conversations().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_conversation(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.create_conversation(body["agent_key"].as_str().unwrap_or("mainagent"), body["title"].as_str().unwrap_or("New conversation"), body["llm_profile_id"].as_i64()).await {
        Ok(v) => json_created(v),
        Err(e) => db_err(e),
    }
}

async fn delete_conversations_batch(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    match sqlx::query("DELETE FROM conversations WHERE id = ANY($1)").bind(&ids).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": true, "deleted": r.rows_affected() })),
        Err(e) => db_err(e),
    }
}

async fn rename_conversation(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE conversations SET title = COALESCE($2, title), updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(body["title"].as_str()).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("conversation not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_conversation(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM conversations WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn update_conversation_profile(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE conversations SET llm_profile_id = $2, updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(body["llm_profile_id"].as_i64()).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("conversation not found"),
        Err(e) => db_err(e),
    }
}

async fn list_messages(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.list_conversation_messages(id, 200).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn get_message_detail(State(state): State<AppState>, Path((id, seq)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM conversation_activities WHERE conversation_id = $1 AND id = $2")
        .bind(id).bind(seq).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("message not found"),
        Err(e) => db_err(e),
    }
}

async fn send_message(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let msg = body["message"].as_str().or_else(|| body["content"].as_str()).unwrap_or("");
    if msg.trim().is_empty() { return bad_req("message required"); }
    match sqlx::query("INSERT INTO conversation_activities (conversation_id, worker, kind, summary, detail) VALUES ($1, 'user', 'user_message', $2, $2) RETURNING *")
        .bind(id).bind(msg).fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn stop_conversation(Path(id): Path<i64>) -> Response {
    json_ok(json!({ "ok": true, "conversation_id": id }))
}

async fn chat(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let prompt = body["message"].as_str().unwrap_or("");
    if prompt.trim().is_empty() { return bad_req("message required"); }
    let rec: Arc<dyn LlmRecorder> = state.llm_recorder.clone();
    let (pool, model) = artex_engine::worker_runner::build_llm_pool_from_db(state.engine.pg.as_ref(), Some(rec), body["task_id"].as_i64()).await;
    if pool.status().is_empty() {
        return json_ok(json!({ "ok": false, "error": "no LLM profile or API key configured" }));
    }
    let req = norma_rs::LlmRequest {
        model,
        system: Some("You are the ARTEX Main Operator. Answer concisely from factual context.".into()),
        messages: vec![norma_rs::LlmMessage::user(prompt)],
        tools: vec![],
        max_tokens: Some(1024),
        temperature: None,
    };
    match pool.complete_with_failover(&req).await {
        Ok(resp) => json_ok(json!({ "ok": true, "reply": resp.content, "usage": resp.usage })),
        Err(e) => db_err(e),
    }
}

async fn chat_mentions(State(state): State<AppState>) -> Response {
    let skills = norma_rs::load_skills_from_dir(&state.cfg.skill_dir);
    let items: Vec<Value> = skills.into_iter().map(|s| json!({ "kind": "skill", "name": s.name })).collect();
    json_ok(json!({ "items": items }))
}

async fn chat_upload() -> Response {
    json_ok(json!({ "ok": true }))
}
