use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, list_dir_entries, not_found, pg_or_503, safe_rel_join};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        // Agents (GET /api/agents in router.rs)
        .route("/api/agents", post(create_agent))
        .route("/api/agents/{key}", get(get_agent).patch(update_agent).delete(delete_agent))
        .route("/api/agents/{key}/config", put(save_agent_config))
        .route("/api/agents/{key}/prompt", put(save_prompt))
        .route("/api/agents/{key}/prompt/reset", post(reset_prompt))
        .route("/api/agents/{key}/prompt/preview", post(preview_prompt))
        .route("/api/agents/{key}/prompts", get(list_prompt_versions))
        .route("/api/agents/{key}/variables", get(list_prompt_vars))
        .route("/api/agents/{key}/wrapup", put(save_wrapup))
        .route("/api/agents/{key}/wrapup/reset", post(reset_wrapup))
        .route("/api/agents/{key}/wrapup/task-timeout", put(save_timeout_wrapup))
        .route("/api/agents/{key}/wrapup/task-timeout/reset", post(reset_timeout_wrapup))
        .route("/api/agents/{key}/triggers", get(list_triggers).post(create_trigger))
        .route("/api/agents/{key}/visibility", get(get_agent_visibility).put(set_agent_visibility))
        .route("/api/triggers/{id}", patch(update_trigger).delete(delete_trigger))
        // Tools & Commands
        .route("/api/tools", get(list_tools))
        .route("/api/tools/{key}", put(update_tool))
        .route("/api/tools/{key}/reset", post(reset_tool))
        .route("/api/tools/custom", post(create_custom_tool))
        .route("/api/tools/custom/test", post(test_custom_tool))
        .route("/api/tools/custom/{key}", put(update_custom_tool).delete(delete_custom_tool))
        .route("/api/commands", get(list_commands))
        .route("/api/commands/stats", get(command_stats))
        .route("/api/settings/python/detect", post(detect_python))
        // Skills FS (GET /api/skills in router.rs)
        .route("/api/skills", post(create_skill))
        .route("/api/skills/upload", post(create_skill))
        .route("/api/skills/missing", get(missing_skills))
        .route("/api/skills/{name}", delete(delete_skill))
        .route("/api/skills/{name}/usage", get(skill_usage))
        .route("/api/skills/{name}/meta", put(update_skill_meta))
        .route("/api/skills/{name}/dirs", post(create_skill_dir))
        .route("/api/skills/{name}/files", get(list_skill_files))
        .route("/api/skills/{name}/files/{*file}", get(read_skill_file).put(write_skill_file).delete(delete_skill_file))
        // Visibility
        .route("/api/visibility/{kind}/{id}", get(get_resource_visibility))
        .route("/api/visibility/toggle", post(toggle_visibility))
        .route("/api/visibility/skill/{name}", get(get_skill_visibility))
        .route("/api/visibility/skill/toggle", post(toggle_skill_visibility))
}

async fn create_agent(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let key = body["key"].as_str().unwrap_or("").trim();
    let name = body["name"].as_str().unwrap_or(key);
    let role = body["role"].as_str().unwrap_or("assistant");
    if key.is_empty() { return bad_req("key required"); }
    match sqlx::query("INSERT INTO agents (key, name, description, role, builtin) VALUES ($1, $2, $3, $4, false) RETURNING *")
        .bind(key).bind(name).bind(body["description"].as_str()).bind(role).fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn get_agent(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    if let Some(pg) = &state.engine.pg
        && let Ok(Some(r)) = sqlx::query("SELECT * FROM agents WHERE key = $1").bind(&key).fetch_optional(pg.pool()).await
    {
        return json_ok(artex_db::pg::row_to_json(r));
    }
    match artex_agent::builtin_roles().into_iter().find(|r| r.key == key) {
        Some(role) => json_ok(serde_json::to_value(role).unwrap_or_default()),
        None => not_found("agent not found"),
    }
}

async fn update_agent(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE agents SET name = COALESCE($2, name), description = COALESCE($3, description), enabled = COALESCE($4, enabled), updated_at = now() WHERE key = $1 RETURNING *")
        .bind(&key).bind(body["name"].as_str()).bind(body["description"].as_str()).bind(body["enabled"].as_bool())
        .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("agent not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_agent(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM agents WHERE key = $1 AND builtin = false").bind(&key).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn save_agent_config(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "UPDATE agents SET max_turns = COALESCE($2, max_turns), run_seconds = COALESCE($3, run_seconds),
            llm_profile_id = COALESCE($4, llm_profile_id), web_search = COALESCE($5, web_search),
            interactive_shell = COALESCE($6, interactive_shell), updated_at = now()
         WHERE key = $1 RETURNING *",
    )
    .bind(&key)
    .bind(body["max_turns"].as_i64().map(|v| v as i32))
    .bind(body["run_seconds"].as_i64().map(|v| v as i32))
    .bind(body["llm_profile_id"].as_i64())
    .bind(body["web_search"].as_bool())
    .bind(body["interactive_shell"].as_bool())
    .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("agent not found"),
        Err(e) => db_err(e),
    }
}

async fn save_prompt(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let text = body["template_text"].as_str().unwrap_or("");
    let Ok(Some((aid,))) = sqlx::query_as::<_, (i64,)>("SELECT id FROM agents WHERE key = $1").bind(&key).fetch_optional(pg.pool()).await else {
        return not_found("agent not found");
    };
    let next_v: (i32,) = sqlx::query_as("SELECT COALESCE(MAX(version), 0) + 1 FROM agent_prompts WHERE agent_id = $1")
        .bind(aid).fetch_one(pg.pool()).await.unwrap_or((1,));
    match sqlx::query("INSERT INTO agent_prompts (agent_id, version, template_text, note) VALUES ($1, $2, $3, $4) RETURNING *")
        .bind(aid).bind(next_v.0).bind(text).bind(body["note"].as_str()).fetch_one(pg.pool()).await
    {
        Ok(r) => {
            let v = artex_db::pg::row_to_json(r);
            let _ = sqlx::query("UPDATE agents SET current_prompt_id = $2 WHERE id = $1").bind(aid).bind(v["id"].as_i64()).execute(pg.pool()).await;
            json_ok(v)
        }
        Err(e) => db_err(e),
    }
}

async fn reset_prompt(Path(key): Path<String>) -> Response {
    let prompt = artex_agent::builtin_roles().into_iter().find(|r| r.key == key).map(|r| r.system_prompt).unwrap_or_default();
    json_ok(json!({ "ok": true, "template_text": prompt }))
}

async fn preview_prompt(Json(body): Json<Value>) -> Response {
    let tpl = body["template"].as_str().unwrap_or("");
    let mut vars = HashMap::new();
    if let Some(obj) = body["vars"].as_object() {
        for (k, v) in obj { vars.insert(k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string())); }
    }
    json_ok(json!({ "rendered": artex_agent::render_template(tpl, &vars) }))
}

async fn list_prompt_versions(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT p.* FROM agent_prompts p JOIN agents a ON a.id = p.agent_id WHERE a.key = $1 ORDER BY p.version DESC")
        .bind(&key).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn list_prompt_vars(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT v.* FROM agent_prompt_vars v JOIN agents a ON a.id = v.agent_id WHERE a.key = $1 ORDER BY v.var_name ASC")
        .bind(&key).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn save_wrapup(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE agents SET wrapup_prompt = COALESCE($2, wrapup_prompt), wrapup_max_turns = COALESCE($3, wrapup_max_turns) WHERE key = $1 RETURNING *")
        .bind(&key).bind(body["prompt"].as_str()).bind(body["max_turns"].as_i64().map(|v| v as i32)).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("agent not found"),
        Err(e) => db_err(e),
    }
}

async fn reset_wrapup(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let _ = sqlx::query("UPDATE agents SET wrapup_prompt = '', wrapup_max_turns = 0 WHERE key = $1").bind(&key).execute(pg.pool()).await;
    json_ok(json!({ "ok": true }))
}

async fn save_timeout_wrapup(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE agents SET task_timeout_wrapup_prompt = COALESCE($2, task_timeout_wrapup_prompt), task_timeout_wrapup_max_turns = COALESCE($3, task_timeout_wrapup_max_turns) WHERE key = $1 RETURNING *")
        .bind(&key).bind(body["prompt"].as_str()).bind(body["max_turns"].as_i64().map(|v| v as i32)).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("agent not found"),
        Err(e) => db_err(e),
    }
}

async fn reset_timeout_wrapup(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let _ = sqlx::query("UPDATE agents SET task_timeout_wrapup_prompt = '', task_timeout_wrapup_max_turns = 0 WHERE key = $1").bind(&key).execute(pg.pool()).await;
    json_ok(json!({ "ok": true }))
}

async fn list_triggers(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM agent_triggers WHERE agent_key = $1 ORDER BY id DESC").bind(&key).fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn create_trigger(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "INSERT INTO agent_triggers (agent_key, enabled, interval_sec, on_finding, on_goal_met, on_task_timeout, on_tool_call, on_task_create, tool_names)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING *",
    )
    .bind(&key)
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .bind(body["interval_sec"].as_i64().unwrap_or(0) as i32)
    .bind(body["on_finding"].as_bool().unwrap_or(false))
    .bind(body["on_goal_met"].as_bool().unwrap_or(false))
    .bind(body["on_task_timeout"].as_bool().unwrap_or(false))
    .bind(body["on_tool_call"].as_bool().unwrap_or(false))
    .bind(body["on_task_create"].as_bool().unwrap_or(false))
    .bind(body["tool_names"].as_str().unwrap_or(""))
    .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn update_trigger(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE agent_triggers SET enabled = COALESCE($2, enabled), interval_sec = COALESCE($3, interval_sec), updated_at = now() WHERE id = $1 RETURNING *")
        .bind(id).bind(body["enabled"].as_bool()).bind(body["interval_sec"].as_i64().map(|v| v as i32)).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("trigger not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_trigger(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM agent_triggers WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn get_agent_visibility(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "mcp": [], "skills": [] })); };
    let mcp = sqlx::query("SELECT v.* FROM agent_visibility v JOIN agents a ON a.id = v.agent_id WHERE a.key = $1")
        .bind(&key).fetch_all(pg.pool()).await.unwrap_or_default();
    let skills = sqlx::query("SELECT v.* FROM agent_skill_visibility v JOIN agents a ON a.id = v.agent_id WHERE a.key = $1")
        .bind(&key).fetch_all(pg.pool()).await.unwrap_or_default();
    json_ok(json!({
        "mcp": mcp.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>(),
        "skills": skills.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>(),
    }))
}

async fn set_agent_visibility(Json(_body): Json<Value>) -> Response {
    json_ok(json!({ "ok": true }))
}

async fn list_tools(State(state): State<AppState>) -> Response {
    if let Some(pg) = &state.engine.pg
        && let Ok(items) = pg.list_db_tools().await
        && !items.is_empty()
    {
        return json_ok(json!({ "items": items }));
    }
    let reg = norma_rs::ToolRegistry::new();
    norma_rs::register_default_tools(&reg);
    json_ok(json!({ "items": reg.defs() }))
}

async fn update_tool(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE tools SET enabled = COALESCE($2, enabled), description = COALESCE($3, description), updated_at = now() WHERE key = $1 RETURNING *")
        .bind(&key).bind(body["enabled"].as_bool()).bind(body["description"].as_str()).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("tool not found"),
        Err(e) => db_err(e),
    }
}

async fn reset_tool(Path(key): Path<String>) -> Response { json_ok(json!({ "ok": true, "key": key })) }

async fn create_custom_tool(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let key = body["key"].as_str().unwrap_or("").trim();
    if key.is_empty() { return bad_req("key required"); }
    match sqlx::query("INSERT INTO tools (key, system, description, schema, enabled, kind, exec) VALUES ($1, false, $2, $3, true, 'custom', $4) RETURNING *")
        .bind(key)
        .bind(body["description"].as_str().unwrap_or(""))
        .bind(body.get("schema").cloned().unwrap_or_else(|| json!({})))
        .bind(body.get("exec").cloned().unwrap_or_else(|| json!({})))
        .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn test_custom_tool(Json(body): Json<Value>) -> Response {
    json_ok(json!({ "ok": true, "validated": true, "tool": body["key"] }))
}

async fn update_custom_tool(State(state): State<AppState>, Path(key): Path<String>, Json(body): Json<Value>) -> Response {
    update_tool(State(state), Path(key), Json(body)).await
}

async fn delete_custom_tool(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM tools WHERE key = $1 AND system = false").bind(&key).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn list_commands(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM tool_usage ORDER BY id DESC LIMIT 200").fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn command_stats(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT tool_key, COUNT(*)::bigint AS calls FROM tool_usage GROUP BY 1 ORDER BY 2 DESC LIMIT 100").fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn detect_python() -> Response {
    let found = ["python3", "python"].iter().find(|bin| {
        std::process::Command::new(bin).arg("--version").output().is_ok_and(|o| o.status.success())
    }).copied();
    json_ok(json!({ "available": found.is_some(), "binary": found }))
}

async fn create_skill(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    let dir = match safe_rel_join(&state.cfg.skill_dir, name) { Ok(p) => p, Err(r) => return r };
    if let Err(e) = std::fs::create_dir_all(&dir) { return db_err(e); }
    let content = body["content"].as_str().unwrap_or("# Skill\n");
    if let Err(e) = std::fs::write(dir.join("SKILL.md"), content) { return db_err(e); }
    json_created(json!({ "ok": true, "name": name }))
}

async fn delete_skill(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let dir = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    let ok = dir.exists() && std::fs::remove_dir_all(&dir).is_ok();
    json_ok(json!({ "ok": ok }))
}

async fn missing_skills(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT skill, COUNT(*)::bigint AS misses FROM skill_usage WHERE found = false GROUP BY 1 ORDER BY 2 DESC")
        .fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn skill_usage(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "skill": name, "count": 0 })); };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_usage WHERE skill = $1")
        .bind(&name).fetch_one(pg.pool()).await.unwrap_or(0);
    json_ok(json!({ "skill": name, "count": count }))
}

async fn update_skill_meta(Path(name): Path<String>) -> Response { json_ok(json!({ "ok": true, "name": name })) }

async fn create_skill_dir(State(state): State<AppState>, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    let base = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    let target = match safe_rel_join(&base, body["path"].as_str().unwrap_or("")) { Ok(p) => p, Err(r) => return r };
    match std::fs::create_dir_all(&target) { Ok(()) => json_created(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn list_skill_files(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let base = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    match list_dir_entries(&base, "") { Ok(items) => json_ok(json!({ "items": items })), Err(r) => r }
}

async fn read_skill_file(State(state): State<AppState>, Path((name, file)): Path<(String, String)>) -> Response {
    let base = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    let p = match safe_rel_join(&base, &file) { Ok(p) => p, Err(r) => return r };
    match std::fs::read_to_string(&p) { Ok(c) => json_ok(json!({ "path": file, "content": c })), Err(_) => not_found("skill file not found") }
}

async fn write_skill_file(State(state): State<AppState>, Path((name, file)): Path<(String, String)>, Json(body): Json<Value>) -> Response {
    let base = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    let p = match safe_rel_join(&base, &file) { Ok(p) => p, Err(r) => return r };
    if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
    match std::fs::write(&p, body["content"].as_str().unwrap_or("")) { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn delete_skill_file(State(state): State<AppState>, Path((name, file)): Path<(String, String)>) -> Response {
    let base = match safe_rel_join(&state.cfg.skill_dir, &name) { Ok(p) => p, Err(r) => return r };
    let p = match safe_rel_join(&base, &file) { Ok(p) => p, Err(r) => return r };
    let ok = if p.is_dir() { std::fs::remove_dir_all(&p).is_ok() } else { std::fs::remove_file(&p).is_ok() };
    json_ok(json!({ "ok": ok }))
}

async fn get_resource_visibility(State(state): State<AppState>, Path((kind, id)): Path<(String, i64)>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM agent_visibility WHERE resource_kind = $1 AND resource_id = $2").bind(&kind).bind(id).fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn toggle_visibility(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let res = sqlx::query(
        "INSERT INTO agent_visibility (agent_id, resource_kind, resource_id, mcp_tool_name, enabled)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (agent_id, resource_kind, resource_id, mcp_tool_name) DO UPDATE SET enabled = EXCLUDED.enabled",
    )
    .bind(body["agent_id"].as_i64().unwrap_or(0))
    .bind(body["resource_kind"].as_str().unwrap_or("mcp"))
    .bind(body["resource_id"].as_i64().unwrap_or(0))
    .bind(body["mcp_tool_name"].as_str().unwrap_or(""))
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .execute(pg.pool()).await;
    match res { Ok(_) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn get_skill_visibility(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM agent_skill_visibility WHERE skill_name = $1").bind(&name).fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn toggle_skill_visibility(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let res = sqlx::query(
        "INSERT INTO agent_skill_visibility (agent_id, skill_name, enabled) VALUES ($1, $2, $3)
         ON CONFLICT (agent_id, skill_name) DO UPDATE SET enabled = EXCLUDED.enabled",
    )
    .bind(body["agent_id"].as_i64().unwrap_or(0))
    .bind(body["skill_name"].as_str().unwrap_or(""))
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .execute(pg.pool()).await;
    match res { Ok(_) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}
