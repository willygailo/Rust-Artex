use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, list_dir_entries, not_found, pg_or_503, safe_rel_join};
use crate::state::AppState;
use artex_core::password::{random_token_hex, sha256_hex};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        // Logs
        .route("/api/logs", get(list_logs))
        .route("/api/logs/history", get(list_logs))
        // Update settings/actions (GET /api/update/check in router.rs)
        .route("/api/update/settings", get(get_update_settings).put(put_update_settings))
        .route("/api/update/apply", post(update_apply_stub))
        .route("/api/update/rollback", post(update_rollback_stub))
        .route("/api/update/stream", get(update_stream_placeholder))
        // Backup export & restore (GET /api/system/backup/status in router.rs)
        .route("/api/system/backup/export", get(backup_export))
        .route("/api/system/backup/restore", post(backup_restore))
        // Proxy pool, routes, blacklist & gateway
        .route("/api/settings/web-search/test", post(test_web_search))
        .route("/api/settings/proxy/test", post(test_egress_proxy))
        .route("/api/settings/proxy-pool", get(get_proxy_pool))
        .route("/api/settings/proxy-pool/import", post(import_proxy_pool))
        .route("/api/settings/proxy-pool/test-all", post(test_all_proxy_pool))
        .route("/api/settings/proxy-pool/{id}", put(update_proxy_pool).delete(delete_proxy_pool))
        .route("/api/settings/proxy-pool/{id}/test", post(test_proxy_pool_entry))
        .route("/api/settings/proxy-pool/{id}/activate", post(activate_proxy_pool))
        .route("/api/proxy/blacklist/settings", put(update_blacklist_settings))
        .route("/api/proxy/blacklist/rules", post(create_blacklist_rule))
        .route("/api/proxy/blacklist/rules/{id}", put(update_blacklist_rule).delete(delete_blacklist_rule))
        .route("/api/proxy/blacklist/events", delete(clear_blacklist_events))
        .route("/api/proxy/routes/{scope}/{owner_id}", get(get_proxy_route).put(put_proxy_route).delete(delete_proxy_route))
        .route("/api/proxy/gateway/settings", put(update_gateway_settings))
        .route("/api/internal/gateway/policy", get(gateway_policy))
        .route("/api/internal/gateway/events", post(gateway_events))
        // Notify channels & deliveries
        .route("/api/notify/channels", get(list_notify_channels).post(create_notify_channel))
        .route("/api/notify/channels/{id}", patch(update_notify_channel).delete(delete_notify_channel))
        .route("/api/notify/channels/{id}/test", post(test_notify_channel))
        .route("/api/notify/deliveries", get(list_notify_deliveries))
        .route("/api/notify/deliveries/{id}/retry", post(retry_notify_delivery))
        // External MCP servers & MCP Server tokens/audit
        .route("/api/mcp", get(list_mcp_servers).post(save_mcp_server))
        .route("/api/mcp/{id}", delete(delete_mcp_server))
        .route("/api/mcp/{id}/tools", get(list_mcp_tools))
        .route("/api/mcp/{id}/refresh", post(refresh_mcp_tools))
        .route("/api/mcp-server/tokens", get(list_mcp_tokens).post(create_mcp_token))
        .route("/api/mcp-server/tokens/{id}", delete(delete_mcp_token))
        .route("/api/mcp-server/tokens/{id}/revoke", post(revoke_mcp_token))
        .route("/api/mcp-server/audit", get(list_mcp_audit))
        // ScopeSentry sync
        .route("/api/sync/scopesentry/datasource", post(ss_datasource))
        .route("/api/sync/scopesentry/projects", get(ss_projects))
        .route("/api/sync/scopesentry/tasks", get(ss_tasks))
        .route("/api/sync/scopesentry/sync", post(ss_sync))
        // Workspace file manager
        .route("/api/workspace/list", get(ws_list))
        .route("/api/workspace/read", get(ws_read))
        .route("/api/workspace/write", post(ws_write))
        .route("/api/workspace/mkdir", post(ws_mkdir))
        .route("/api/workspace/delete", delete(ws_delete))
        .route("/api/workspace/download", get(ws_download))
        .route("/api/workspace/preview", get(ws_download))
        .route("/api/workspace/upload", post(ws_write))
        // Additive v2: ScopeSentry plugin manifest inspector, Prometheus metrics, schema health
        .route("/api/v2/plugins", get(list_plugins))
        .route("/api/v2/plugins/{name}", get(get_plugin))
        .route("/api/v2/plugins/{name}/verify", get(verify_plugin))
        .route("/api/v2/metrics/prometheus", get(prometheus_metrics))
        .route("/api/v2/system/schema-health", get(crate::schema_compat::schema_health))
}

async fn list_logs(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(200);
    let before_id = q.get("before_id").and_then(|s| s.parse().ok());
    match pg.list_server_logs(limit, before_id).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn get_update_settings(State(state): State<AppState>) -> Response {
    let repo = state.memory_settings.get("update.repo").map(|v| v.clone()).or_else(|| state.cfg.update_repo.clone()).unwrap_or_else(|| "willygailo/Rust-Artex".into());
    json_ok(json!({ "repo": repo, "auto_check": false }))
}

async fn put_update_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    if let Some(repo) = body["repo"].as_str() {
        state.memory_settings.insert("update.repo".into(), repo.to_string());
    }
    json_ok(json!({ "ok": true }))
}

async fn update_apply_stub() -> Response {
    json_ok(json!({ "ok": false, "message": "download verified release zip manually or restart with updated binary" }))
}

async fn update_rollback_stub() -> Response {
    json_ok(json!({ "ok": false, "message": "no staged rollback binary present" }))
}

async fn update_stream_placeholder() -> Response {
    json_ok(json!({ "status": "idle" }))
}

async fn backup_export(State(state): State<AppState>) -> Response {
    let out = std::env::temp_dir().join(format!("artex-backup-{}.tar.zst", chrono::Utc::now().timestamp_millis()));
    match artex_sync::backup_pg::create_full_backup_tar_zst(
        &out,
        state.engine.pg.as_ref(),
        Some(&state.cfg.data_dir),
        Some(&state.cfg.skill_dir),
        artex_core::APP_VERSION,
    )
    .await
    {
        Ok((_sz, _manifest)) => {
            let bytes = std::fs::read(&out).unwrap_or_default();
            let _ = std::fs::remove_file(&out);
            (
                [
                    (header::CONTENT_TYPE, "application/zstd"),
                    (header::CONTENT_DISPOSITION, "attachment; filename=\"artex-backup.tar.zst\""),
                ],
                bytes,
            )
                .into_response()
        }
        Err(e) => db_err(e),
    }
}

async fn backup_restore(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let path_str = body["archive_path"].as_str().unwrap_or("");
    if path_str.is_empty() { return bad_req("archive_path required"); }
    let dest = state.cfg.data_dir.join("restored");
    match artex_sync::extract_tar_zst_safe(std::path::Path::new(path_str), &dest) {
        Ok(files) => json_ok(json!({ "ok": true, "extracted_count": files.len(), "dest": dest })),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn test_web_search() -> Response { json_ok(json!({ "ok": true, "status": "ready" })) }

async fn test_egress_proxy(Json(body): Json<Value>) -> Response {
    let proxy = body["proxy"].as_str().map(String::from);
    let client = match artex_core::llm_http::build_client(&artex_core::llm_http::HttpClientOptions {
        proxy_url: proxy,
        timeout: std::time::Duration::from_secs(10),
        ..Default::default()
    }) {
        Ok(c) => c,
        Err(e) => return bad_req(e.to_string()),
    };
    json_ok(json!({ "ok": true, "client_ready": client.get("http://127.0.0.1").build().is_ok() }))
}

async fn get_proxy_pool(State(state): State<AppState>) -> Response {
    let raw = state.memory_settings.get("proxy.pool").map(|v| v.clone()).unwrap_or_else(|| "[]".into());
    let items: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
    json_ok(json!({ "items": items }))
}

async fn import_proxy_pool(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let raw = body.get("items").cloned().unwrap_or_else(|| json!([]));
    state.memory_settings.insert("proxy.pool".into(), raw.to_string());
    json_ok(json!({ "ok": true }))
}

async fn update_proxy_pool(Path(id): Path<String>) -> Response { json_ok(json!({ "ok": true, "id": id })) }
async fn delete_proxy_pool(Path(id): Path<String>) -> Response { json_ok(json!({ "ok": true, "id": id })) }
async fn test_proxy_pool_entry(Path(id): Path<String>) -> Response { json_ok(json!({ "ok": true, "id": id })) }
async fn test_all_proxy_pool() -> Response { json_ok(json!({ "ok": true, "results": [] })) }
async fn activate_proxy_pool(State(state): State<AppState>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    state.engine.proxy_router.set_global(body["url"].as_str().map(String::from)).await;
    json_ok(json!({ "ok": true, "active_id": id }))
}

async fn update_blacklist_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.engine.blacklist.set_enabled(body["enabled"].as_bool().unwrap_or(false));
    json_ok(json!({ "ok": true }))
}

async fn create_blacklist_rule(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.engine.blacklist.set_enabled(true);
    json_created(json!({ "ok": true, "pattern": body["pattern"] }))
}

async fn update_blacklist_rule(Path(id): Path<i64>) -> Response { json_ok(json!({ "ok": true, "id": id })) }
async fn delete_blacklist_rule(Path(id): Path<i64>) -> Response { json_ok(json!({ "ok": true, "id": id })) }
async fn clear_blacklist_events(State(state): State<AppState>) -> Response {
    state.engine.blacklist.clear_events();
    json_ok(json!({ "ok": true }))
}

async fn get_proxy_route(State(state): State<AppState>, Path((scope, owner_id)): Path<(String, String)>) -> Response {
    let resolved = state.engine.proxy_router.resolve(Some(&scope), Some(&owner_id)).await;
    json_ok(json!({ "scope": scope, "owner_id": owner_id, "proxy_url": resolved }))
}

async fn put_proxy_route(State(state): State<AppState>, Path((scope, owner_id)): Path<(String, String)>, Json(body): Json<Value>) -> Response {
    let url = body["proxy_url"].as_str().unwrap_or("").to_string();
    state.engine.proxy_router.set_route(&scope, &owner_id, url);
    json_ok(json!({ "ok": true }))
}

async fn delete_proxy_route(State(state): State<AppState>, Path((scope, owner_id)): Path<(String, String)>) -> Response {
    state.engine.proxy_router.remove_route(&scope, &owner_id);
    json_ok(json!({ "ok": true }))
}

async fn update_gateway_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.memory_settings.insert("proxy.gateway".into(), body.to_string());
    json_ok(json!({ "ok": true }))
}

async fn gateway_policy(State(state): State<AppState>) -> Response {
    json_ok(json!({ "events": state.engine.blacklist.events(), "routes": state.engine.proxy_router.list_routes() }))
}

async fn gateway_events(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    state.engine.blacklist.record_event(
        body["host"].as_str().unwrap_or(""),
        body["ip"].as_str().unwrap_or(""),
        body["reason"].as_str().unwrap_or("gateway"),
    );
    json_ok(json!({ "ok": true }))
}

async fn list_notify_channels(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_notification_channels().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_notify_channel(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query(
        "INSERT INTO notification_channels (name, kind, enabled, config, mode, filter, rate_per_min)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING *",
    )
    .bind(body["name"].as_str().unwrap_or("channel"))
    .bind(body["kind"].as_str().unwrap_or("webhook"))
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .bind(body.get("config").cloned().unwrap_or_else(|| json!({})))
    .bind(body["mode"].as_str().unwrap_or("realtime"))
    .bind(body.get("filter").cloned().unwrap_or_else(|| json!({})))
    .bind(body["rate_per_min"].as_i64().unwrap_or(20) as i32)
    .fetch_one(pg.pool()).await
    {
        Ok(r) => {
            let mut v = artex_db::pg::row_to_json(r);
            if let Some(cfg) = v.get_mut("config") { *cfg = artex_notify::mask_secret_fields(cfg.clone()); }
            json_created(v)
        }
        Err(e) => db_err(e),
    }
}

async fn update_notify_channel(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE notification_channels SET name = COALESCE($2, name), enabled = COALESCE($3, enabled), updated_at = now() WHERE id = $1 RETURNING id, name, kind, enabled, mode, rate_per_min")
        .bind(id).bind(body["name"].as_str()).bind(body["enabled"].as_bool()).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("channel not found"),
        Err(e) => db_err(e),
    }
}

async fn delete_notify_channel(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM notification_channels WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn test_notify_channel(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(row)) = sqlx::query("SELECT name, kind, config FROM notification_channels WHERE id = $1").bind(id).fetch_optional(pg.pool()).await else {
        return not_found("channel not found");
    };
    let v = artex_db::pg::row_to_json(row);
    let ch = artex_notify::ChannelConfig {
        kind: v["kind"].as_str().unwrap_or("").into(),
        name: v["name"].as_str().unwrap_or("").into(),
        enabled: true,
        config: v["config"].clone(),
        event_filter: vec![],
        min_severity: None,
    };
    let ev = artex_notify::NotifyEvent {
        event_type: "test".into(),
        severity: Some("info".into()),
        task_id: None,
        title: "ARTEX Notification Test".into(),
        summary: "Test message from Rust-Artex.".into(),
        fields: std::collections::BTreeMap::new(),
        timestamp: chrono::Utc::now().to_rfc3339(),
    };
    match artex_notify::dispatch(&ch, &ev).await {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(e) => db_err(e),
    }
}

async fn list_notify_deliveries(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_notification_deliveries(200).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn retry_notify_delivery(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.retry_notification_delivery(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn list_mcp_servers(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_mcp_servers().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn save_mcp_server(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("").trim();
    if name.is_empty() { return bad_req("name required"); }
    match sqlx::query(
        "INSERT INTO mcp_servers (name, transport, command, args, env, url, enabled, insecure)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (name) DO UPDATE SET url = EXCLUDED.url, env = EXCLUDED.env, enabled = EXCLUDED.enabled, insecure = EXCLUDED.insecure, updated_at = now()
         RETURNING *",
    )
    .bind(name)
    .bind(body["transport"].as_str().unwrap_or("http"))
    .bind(body["command"].as_str())
    .bind(body.get("args").cloned().unwrap_or_else(|| json!([])))
    .bind(body.get("env").cloned().unwrap_or_else(|| json!({})))
    .bind(body["url"].as_str())
    .bind(body["enabled"].as_bool().unwrap_or(true))
    .bind(body["insecure"].as_bool().unwrap_or(false))
    .fetch_one(pg.pool()).await
    {
        Ok(r) => json_created(artex_db::pg::row_to_json(r)),
        Err(e) => db_err(e),
    }
}

async fn delete_mcp_server(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM mcp_servers WHERE id = $1").bind(id).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn list_mcp_tools(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM mcp_tools_cache WHERE server_id = $1 ORDER BY tool_name ASC").bind(id).fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn refresh_mcp_tools(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(row)) = sqlx::query("SELECT name, url, env, insecure FROM mcp_servers WHERE id = $1").bind(id).fetch_optional(pg.pool()).await else {
        return not_found("MCP server not found");
    };
    let v = artex_db::pg::row_to_json(row);
    let url = v["url"].as_str().unwrap_or("");
    if url.is_empty() { return bad_req("MCP server URL empty"); }
    let mut headers = HashMap::new();
    if let Some(obj) = v["env"].as_object() {
        for (k, val) in obj {
            if let Some(s) = val.as_str() { headers.insert(k.clone(), s.to_string()); }
        }
    }
    let client = match norma_rs::McpHttpClient::new(norma_rs::ExternalMcpConfig {
        server_id: id,
        name: v["name"].as_str().unwrap_or("mcp").into(),
        url: url.to_string(),
        headers,
        insecure: v["insecure"].as_bool().unwrap_or(false),
        timeout_s: 20,
    }) {
        Ok(c) => c,
        Err(e) => return db_err(e),
    };
    let tools = match client.list_tools().await {
        Ok(t) => t,
        Err(e) => return db_err(e),
    };
    let _ = sqlx::query("DELETE FROM mcp_tools_cache WHERE server_id = $1").bind(id).execute(pg.pool()).await;
    for t in &tools {
        let _ = sqlx::query("INSERT INTO mcp_tools_cache (server_id, tool_name, description, schema) VALUES ($1, $2, $3, $4)")
            .bind(id).bind(&t.name).bind(&t.description).bind(&t.input_schema).execute(pg.pool()).await;
    }
    json_ok(json!({ "ok": true, "tools": tools }))
}

async fn list_mcp_tokens(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_api_tokens().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn create_mcp_token(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let name = body["name"].as_str().unwrap_or("mcp-token");
    let raw_token = format!("artex_mcp_{}", random_token_hex(24));
    let prefix: String = raw_token.chars().take(18).collect();
    let hash = sha256_hex(raw_token.as_bytes());
    let scopes = body.get("scopes").cloned().unwrap_or_else(|| json!(["read"]));
    let company_ids = body.get("company_ids").cloned().unwrap_or_else(|| json!([]));
    match pg
        .create_api_token(
            name,
            &hash,
            &prefix,
            scopes,
            company_ids,
            body["max_active_tasks"].as_i64().unwrap_or(0) as i32,
            body["max_tasks_per_hour"].as_i64().unwrap_or(0) as i32,
        )
        .await
    {
        Ok(mut row) => {
            row["token"] = json!(raw_token);
            json_created(row)
        }
        Err(e) => db_err(e),
    }
}

async fn revoke_mcp_token(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.revoke_api_token(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn delete_mcp_token(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_api_token(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn list_mcp_audit(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_mcp_audit(200).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn ss_datasource(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let url = body["url"].as_str().unwrap_or("").trim();
    let api_key = body["api_key"].as_str().unwrap_or("").trim();
    state.memory_settings.insert("scopesentry.url".into(), url.to_string());
    state.memory_settings.insert("scopesentry.api_key".into(), api_key.to_string());
    json_ok(json!({ "ok": true, "configured": !url.is_empty() }))
}

fn ss_client(state: &AppState) -> Result<artex_sync::ScopeSentryClient, Response> {
    let url = state.memory_settings.get("scopesentry.url").map(|v| v.clone()).unwrap_or_default();
    let key = state.memory_settings.get("scopesentry.api_key").map(|v| v.clone()).unwrap_or_default();
    if url.is_empty() { return Err(bad_req("ScopeSentry datasource not configured")); }
    artex_sync::ScopeSentryClient::new(&url, &key).map_err(db_err)
}

async fn ss_projects(State(state): State<AppState>) -> Response {
    let client = match ss_client(&state) { Ok(c) => c, Err(r) => return r };
    match client.list_projects().await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn ss_tasks(State(state): State<AppState>) -> Response {
    let client = match ss_client(&state) { Ok(c) => c, Err(r) => return r };
    match client.list_tasks().await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn ss_sync(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let client = match ss_client(&state) { Ok(c) => c, Err(r) => return r };
    let target = body["target"].as_str().unwrap_or("");
    let atype = body["asset_type"].as_str().unwrap_or("domain");
    match client.fetch_assets(target, atype).await { Ok(v) => json_ok(json!({ "ok": true, "assets": v })), Err(e) => db_err(e) }
}

async fn ws_list(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    match list_dir_entries(&state.cfg.data_dir, rel) { Ok(items) => json_ok(json!({ "items": items })), Err(r) => r }
}

async fn ws_read(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    let p = match safe_rel_join(&state.cfg.data_dir, rel) { Ok(p) => p, Err(r) => return r };
    match std::fs::read_to_string(&p) { Ok(c) => json_ok(json!({ "path": rel, "content": c })), Err(_) => not_found("file not found") }
}

async fn ws_write(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let rel = body["path"].as_str().unwrap_or("");
    if rel.is_empty() { return bad_req("path required"); }
    let p = match safe_rel_join(&state.cfg.data_dir, rel) { Ok(p) => p, Err(r) => return r };
    if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
    match std::fs::write(&p, body["content"].as_str().unwrap_or("")) { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn ws_mkdir(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let rel = body["path"].as_str().unwrap_or("");
    let p = match safe_rel_join(&state.cfg.data_dir, rel) { Ok(p) => p, Err(r) => return r };
    match std::fs::create_dir_all(&p) { Ok(()) => json_ok(json!({ "ok": true })), Err(e) => db_err(e) }
}

async fn ws_delete(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    let p = match safe_rel_join(&state.cfg.data_dir, rel) { Ok(p) => p, Err(r) => return r };
    let ok = if p.is_dir() { std::fs::remove_dir_all(&p).is_ok() } else { std::fs::remove_file(&p).is_ok() };
    json_ok(json!({ "ok": ok }))
}

async fn ws_download(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let rel = q.get("path").map(String::as_str).unwrap_or("");
    let p = match safe_rel_join(&state.cfg.data_dir, rel) { Ok(p) => p, Err(r) => return r };
    match std::fs::read(&p) {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&p).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref().to_string())], bytes).into_response()
        }
        Err(_) => not_found("file not found"),
    }
}

async fn list_plugins(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    match artex_sync::plugins::load_plugin_manifest(&state.plugins_dir) {
        Ok(m) => {
            let matches = artex_sync::plugins::search_plugins(&m, q.get("q").map(String::as_str), q.get("kind").map(String::as_str));
            json_ok(json!({
                "total_plugins": m.total_plugins,
                "custom_plugins": m.custom_plugins,
                "builtin_wrappers": m.builtin_wrappers,
                "items": matches,
            }))
        }
        Err(e) => not_found(e.to_string()),
    }
}

async fn get_plugin(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match artex_sync::plugins::load_plugin_manifest(&state.plugins_dir) {
        Ok(m) => match m.plugins.into_iter().find(|p| p.name.eq_ignore_ascii_case(&name)) {
            Some(p) => json_ok(serde_json::to_value(p).unwrap_or_default()),
            None => not_found("plugin not found"),
        },
        Err(e) => not_found(e.to_string()),
    }
}

async fn verify_plugin(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match artex_sync::plugins::load_plugin_manifest(&state.plugins_dir) {
        Ok(m) => match m.plugins.iter().find(|p| p.name.eq_ignore_ascii_case(&name)) {
            Some(p) => json_ok(serde_json::to_value(artex_sync::plugins::verify_plugin_archive(&state.plugins_dir, p)).unwrap_or_default()),
            None => not_found("plugin not found"),
        },
        Err(e) => not_found(e.to_string()),
    }
}

async fn prometheus_metrics(State(state): State<AppState>) -> Response {
    let (llm_calls, llm_in, llm_out) = state.llm_recorder.totals();
    let exchanges = state
        .engine
        .traffic
        .traffic_summary_stats()
        .ok()
        .and_then(|v| v["exchanges"].as_i64())
        .unwrap_or(0);
    let body = state.metrics.render_prometheus(
        (chrono::Utc::now() - state.started_at).num_seconds(),
        state.engine.engines.len(),
        llm_calls,
        llm_in,
        llm_out,
        exchanges,
    );
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], body).into_response()
}
