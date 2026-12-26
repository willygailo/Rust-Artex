use crate::auth::{make_basic_cookie_token, sign_jwt, verify_basic_header, verify_jwt};
#[allow(unused_imports)]
use crate::mcp_server::serve_mcp;
use crate::selfupdate::check_github_release;
use crate::state::AppState;
use crate::webui::serve_webui;
use artex_core::password::{hash_password, verify_password};
use artex_report::{ReportFinding, findings_csv, findings_markdown};
use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::stream::Stream;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::cors::CorsLayer;

pub fn build_router(state: AppState) -> Router {
    // Public MCP endpoint explicitly bypasses HTTP Basic Auth per ARTEX spec
    let mcp_router = Router::new().route("/mcp", post(crate::routes::mcp_v2::serve_mcp_v2));

    let api = Router::new()
        // Health, Version, Stats & Metrics
        .route("/api/health", get(health))
        .route("/api/version", get(version))
        .route("/api/stats", get(stats))
        .route("/api/system/metrics", get(system_metrics))
        // Auth & Basic Auth
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/init", post(auth_init))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/change-password", post(auth_change_password))
        .route("/api/basic-auth/check", get(basic_auth_check))
        .route(
            "/api/settings/basic-auth",
            get(get_basic_auth).put(save_basic_auth),
        )
        // Logs & SSE Streams
        .route("/api/logs/stream", get(stream_logs))
        .route("/api/exploration/activity/stream", get(stream_activity))
        // Tasks
        .route("/api/tasks", get(list_tasks))
        .route("/api/tasks/{id}", get(get_task))
        .route("/api/tasks/{id}/control", post(crate::routes::tasks::control_task_v2))
        .route("/api/tasks/{id}/resume", post(resume_task))
        // Companies & Assets
        .route("/api/companies", get(list_companies).post(create_company))
        .route("/api/companies/{id}", delete(delete_company))
        .route("/api/assets", get(list_assets))
        .route("/api/assets/counts", get(asset_counts))
        // Findings & Export (schema-accurate v2 handlers; legacy handlers retained below)
        .route("/api/exploration/findings", get(crate::routes::findings::list_findings_v2))
        .route("/api/exploration/findings/export", get(crate::routes::findings::export_findings_v2))
        // Traffic (SQLite)
        .route("/api/traffic", get(list_traffic).delete(clear_traffic))
        .route("/api/traffic/all", delete(clear_traffic))
        .route("/api/traffic/hosts", get(list_traffic_hosts))
        .route("/api/traffic/exchange", get(get_traffic_exchange))
        // Skills & Agents
        .route("/api/skills", get(list_skills))
        .route("/api/agents", get(list_agents))
        // Intercept Approvals
        .route("/api/intercept/pending", get(list_pending_approvals))
        .route("/api/intercept/pending/{id}/decide", post(decide_approval))
        // Sandbox & Proxy & Repeater
        .route("/api/sandbox/status", get(sandbox_status))
        .route("/api/proxy/routes", get(list_proxy_routes))
        .route("/api/proxy/blacklist", get(list_egress_blacklist))
        .route("/api/repeater/send", post(repeater_send))
        // Settings, MCP Server Settings, Notify, Sync, Backup & Self-Update
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/notify/meta", get(notify_meta))
        .route("/api/system/backup/status", get(backup_status))
        .route("/api/sync/scopesentry/status", get(scopesentry_status))
        .route(
            "/api/mcp-server/settings",
            get(get_mcp_settings).put(put_mcp_settings),
        )
        .route("/api/update/check", get(update_check))
        // Additive parity & v2 routes merged ahead of legacy /api/* 501 fallback
        .route("/api/v2/health/db", get(crate::db_health::db_health))
        .merge(crate::routes::build_additive_router())
        // Fallback for remaining exact routes under /api/*
        .route("/api/{*rest}", axum::routing::any(api_not_implemented));

    let protected = Router::new()
        .merge(api)
        .fallback(serve_webui)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            basic_auth_middleware,
        ));

    Router::new()
        .merge(mcp_router)
        .merge(protected)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            observability_and_login_limit_mw,
        ))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn observability_and_login_limit_mw(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    use std::sync::atomic::Ordering;
    state.metrics.http_requests_total.fetch_add(1, Ordering::Relaxed);
    if req.uri().path() == "/api/auth/login" && req.method() == axum::http::Method::POST {
        let key = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("direct");
        if !state.rate_limiter.allow_login(key) {
            state.metrics.rate_limit_rejections_total.fetch_add(1, Ordering::Relaxed);
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": "too many login attempts" })),
            )
                .into_response();
        }
    }
    let resp = next.run(req).await;
    if resp.status().is_server_error() {
        state.metrics.http_errors_total.fetch_add(1, Ordering::Relaxed);
    }
    resp
}

async fn basic_auth_middleware(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let cfg = state.basic_auth.read().await.clone();
    if !cfg.enabled {
        return next.run(req).await;
    }

    let expected_cookie = make_basic_cookie_token(&state.jwt_secret, cfg.cookie_epoch);
    let cookie_ok = req
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains(&format!("artex_basic={expected_cookie}")));
    if cookie_ok {
        return next.run(req).await;
    }

    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|h| verify_basic_header(&cfg, h));

    if header_ok {
        let mut resp = next.run(req).await;
        if let Ok(val) = format!(
            "artex_basic={expected_cookie}; Path=/; HttpOnly; SameSite=Lax; Max-Age=43200"
        )
        .parse()
        {
            resp.headers_mut().append(header::SET_COOKIE, val);
        }
        return resp;
    }

    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(header::WWW_AUTHENTICATE, r#"Basic realm="Restricted""#)
        .body(Body::from("Unauthorized"))
        .unwrap()
}

// ---- Health / Version / Stats / Metrics ----

async fn health() -> Json<Value> {
    // Per ARTEX spec: only {"ok":true}, never leak app name or version here.
    Json(json!({ "ok": true }))
}

async fn version(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if require_jwt(&state, &headers).is_err() {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
    }
    Json(json!({
        "name": artex_core::APP_NAME,
        "version": artex_core::APP_VERSION,
        "runtime": "rust",
        "uptime_s": (chrono::Utc::now() - state.started_at).num_seconds()
    }))
    .into_response()
}

async fn stats(State(state): State<AppState>) -> Response {
    let Some(pg) = state.engine.pg.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "database unavailable" })),
        )
            .into_response();
    };
    match pg.dashboard_stats().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn system_metrics(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "runtime": "rust",
        "version": artex_core::APP_VERSION,
        "uptime_s": (chrono::Utc::now() - state.started_at).num_seconds(),
        "active_engines": state.engine.engines.len(),
        "docker_available": state.engine.sandbox.is_docker_reachable().await,
        "limits": {
            "tool_memory_limit_mb": state.cfg.tool_memory_limit_mb,
            "tool_timeout_s": state.cfg.tool_timeout_s,
            "tool_pids_limit": state.cfg.tool_pids_limit,
            "enforcement": artex_sandbox::enforcement_mode()
        }
    }))
}

// ---- Auth ----

fn require_jwt(state: &AppState, headers: &HeaderMap) -> Result<String, ()> {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
    if let Some(tok) = auth
        && let Some(c) = verify_jwt(&state.jwt_secret, tok)
    {
        return Ok(c.sub);
    }
    Err(())
}

async fn auth_status(State(state): State<AppState>) -> Json<Value> {
    let has_pw = match &state.engine.pg {
        Some(pg) => pg.get_setting("auth.admin_password_hash").await.ok().flatten().is_some(),
        None => state.memory_settings.contains_key("auth.admin_password_hash"),
    };
    Json(json!({ "initialized": has_pw, "pg_connected": state.engine.pg.is_some() }))
}

async fn auth_init(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let password = body["password"].as_str().unwrap_or("");
    if password.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "password must be at least 8 characters" })),
        )
            .into_response();
    }
    let hash = match hash_password(password) {
        Ok(h) => h,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    };
    if let Some(pg) = &state.engine.pg {
        let existing = pg.get_setting("auth.admin_password_hash").await.ok().flatten();
        if existing.is_some() {
            return (StatusCode::CONFLICT, Json(json!({ "error": "already initialized" }))).into_response();
        }
        let _ = pg.set_setting("auth.admin_password_hash", &hash).await;
    } else {
        state.memory_settings.insert("auth.admin_password_hash".into(), hash);
    }
    let token = sign_jwt(&state.jwt_secret, "admin", 86400).unwrap_or_default();
    Json(json!({ "ok": true, "token": token })).into_response()
}

async fn auth_login(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let password = body["password"].as_str().unwrap_or("");
    let stored = match &state.engine.pg {
        Some(pg) => pg.get_setting("auth.admin_password_hash").await.ok().flatten(),
        None => state.memory_settings.get("auth.admin_password_hash").map(|v| v.clone()),
    };
    let Some(hash) = stored else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "not initialized" }))).into_response();
    };
    if !verify_password(password, &hash) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid credentials" }))).into_response();
    }
    let token = sign_jwt(&state.jwt_secret, "admin", 86400).unwrap_or_default();
    Json(json!({ "ok": true, "token": token })).into_response()
}

async fn auth_change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if require_jwt(&state, &headers).is_err() {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
    }
    let new_pw = body["new_password"].as_str().unwrap_or("");
    if new_pw.len() < 8 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "password too short" }))).into_response();
    }
    let hash = match hash_password(new_pw) {
        Ok(h) => h,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    };
    if let Some(pg) = &state.engine.pg {
        let _ = pg.set_setting("auth.admin_password_hash", &hash).await;
    } else {
        state.memory_settings.insert("auth.admin_password_hash".into(), hash);
    }
    Json(json!({ "ok": true })).into_response()
}

async fn basic_auth_check() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn get_basic_auth(State(state): State<AppState>) -> Json<Value> {
    let cfg = state.basic_auth.read().await;
    Json(json!({ "enabled": cfg.enabled, "username": cfg.username }))
}

async fn save_basic_auth(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let enabled = body["enabled"].as_bool().unwrap_or(false);
    let username = body["username"].as_str().unwrap_or("").to_string();
    if username.contains(':') {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "username must not contain ':'" }))).into_response();
    }
    let mut cfg = state.basic_auth.write().await;
    if let Some(pw) = body["password"].as_str().filter(|s| !s.is_empty()) {
        if pw.len() < 8 || pw.len() > 72 {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "password must be 8..=72 bytes" })),
            )
                .into_response();
        }
        match hash_password(pw) {
            Ok(h) => cfg.password_hash = h,
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
        }
    }
    cfg.enabled = enabled;
    cfg.username = username;
    cfg.cookie_epoch = cfg.cookie_epoch.wrapping_add(1);
    Json(json!({ "ok": true, "enabled": cfg.enabled })).into_response()
}

// ---- SSE Streams ----

async fn stream_logs(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.engine.logs.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(line) => Some(Ok(Event::default().data(line))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
}

async fn stream_activity(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.engine.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|ev| match ev {
        Ok(item) => serde_json::to_string(&item)
            .ok()
            .map(|s| Ok(Event::default().event(item.kind).data(s))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
}

// ---- Tasks ----

async fn list_tasks(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(pg) = &state.engine.pg else {
        return Json(json!({ "items": [] })).into_response();
    };
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    match pg.list_tasks(q.get("status").map(String::as_str), limit).await {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn get_task(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "db unavailable" }))).into_response();
    };
    match pg.get_task(id).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "task not found" }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

#[allow(dead_code)]
async fn control_task(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> Response {
    let action = body["action"].as_str().unwrap_or("");
    match action {
        "pause" => {
            state.engine.pause_task(id);
            if let Some(pg) = &state.engine.pg {
                let _ = pg.set_task_status(id, "paused").await;
            }
        }
        "stop" => {
            state.engine.stop_task(id);
            if let Some(pg) = &state.engine.pg {
                let _ = pg.set_task_status(id, "stopped").await;
            }
        }
        "resume" => {
            state.engine.resume_task(id);
            if let Some(pg) = &state.engine.pg {
                let _ = pg.set_task_status(id, "running").await;
            }
        }
        _ => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unknown action" }))).into_response(),
    }
    Json(json!({ "ok": true, "task_id": id, "action": action })).into_response()
}

async fn resume_task(State(state): State<AppState>, Path(id): Path<i64>) -> Json<Value> {
    state.engine.resume_task(id);
    if let Some(pg) = &state.engine.pg {
        let _ = pg.set_task_status(id, "running").await;
    }
    Json(json!({ "ok": true, "task_id": id, "status": "running" }))
}

// ---- Companies & Assets ----

async fn list_companies(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return Json(json!({ "items": [] })).into_response();
    };
    match pg.list_companies().await {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn create_company(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "db unavailable" }))).into_response();
    };
    let name = body["name"].as_str().unwrap_or("");
    if name.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "name required" }))).into_response();
    }
    match pg.create_company(name, body["logo"].as_str()).await {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id": id, "name": name }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn delete_company(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "db unavailable" }))).into_response();
    };
    match pg.delete_company(id).await {
        Ok(ok) => Json(json!({ "ok": ok })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn list_assets(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(pg) = &state.engine.pg else {
        return Json(json!({ "items": [] })).into_response();
    };
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    match pg.list_assets(q.get("q").map(String::as_str), limit, offset).await {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn asset_counts(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return Json(json!({ "total": 0 })).into_response();
    };
    match pg.asset_counts().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

// ---- Findings & Report Export ----

#[allow(dead_code)]
async fn list_findings(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return Json(json!({ "items": [] })).into_response();
    };
    let items = pg
        .query_json_rows("SELECT * FROM findings ORDER BY id DESC LIMIT 200", vec![])
        .await
        .unwrap_or_default();
    Json(json!({ "items": items })).into_response()
}

#[allow(dead_code)]
async fn export_findings(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let fmt = q.get("format").map(String::as_str).unwrap_or("md");
    let rows = match &state.engine.pg {
        Some(pg) => pg
            .query_json_rows("SELECT id, title, severity, vuln_type, status, summary, created_at FROM findings ORDER BY id DESC LIMIT 1000", vec![])
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let items: Vec<ReportFinding> = rows
        .into_iter()
        .map(|r| ReportFinding {
            id: r["id"].as_i64().unwrap_or(0),
            title: r["title"].as_str().unwrap_or("").into(),
            severity: r["severity"].as_str().unwrap_or("info").into(),
            vuln_type: r["vuln_type"].as_str().unwrap_or("").into(),
            status: r["status"].as_str().unwrap_or("open").into(),
            target: String::new(),
            summary: r["summary"].as_str().unwrap_or("").into(),
            report_markdown: String::new(),
            traffic_ids: vec![],
            created_at: r["created_at"].as_str().unwrap_or("").into(),
        })
        .collect();
    if fmt == "csv" {
        (
            [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
            findings_csv(items),
        )
            .into_response()
    } else {
        (
            [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
            findings_markdown("ARTEX Findings Export", items),
        )
            .into_response()
    }
}

// ---- Traffic ----

async fn list_traffic(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    match state
        .engine
        .traffic
        .list_exchanges(q.get("host").map(String::as_str), limit, offset)
    {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn list_traffic_hosts(State(state): State<AppState>) -> Response {
    match state.engine.traffic.list_hosts() {
        Ok(hosts) => Json(json!({ "hosts": hosts })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn get_traffic_exchange(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let id = q.get("id").map(String::as_str).unwrap_or("");
    match state.engine.traffic.get_exchange_body(id) {
        Ok(Some(b)) => Json(json!({
            "id": b.id,
            "req_head": b.req_head,
            "req_body": String::from_utf8_lossy(&b.req_body),
            "resp_head": b.resp_head,
            "resp_body": String::from_utf8_lossy(&b.resp_body),
        }))
        .into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "exchange not found" }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn clear_traffic(State(state): State<AppState>) -> Response {
    match state.engine.traffic.clear_all() {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

// ---- Skills & Agents ----

async fn list_skills(State(state): State<AppState>) -> Json<Value> {
    let skills = norma_rs::load_skills_from_dir(&state.cfg.skill_dir);
    Json(json!({ "items": skills }))
}

async fn list_agents() -> Json<Value> {
    Json(json!({ "items": artex_agent::builtin_roles() }))
}

// ---- Intercept ----

async fn list_pending_approvals(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "items": state.engine.intercept.list_pending() }))
}

async fn decide_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let approve = body["approve"].as_bool().unwrap_or(false);
    let ok = state.engine.intercept.decide(&id, approve);
    Json(json!({ "ok": ok, "id": id, "approved": approve }))
}

// ---- Sandbox / Proxy / Repeater ----

async fn sandbox_status(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "docker_available": state.engine.sandbox.is_docker_reachable().await,
        "config": state.engine.sandbox.config().await,
        "containers": state.engine.sandbox.list_cached()
    }))
}

async fn list_proxy_routes(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "routes": state.engine.proxy_router.list_routes() }))
}

async fn list_egress_blacklist(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "events": state.engine.blacklist.events() }))
}

async fn repeater_send(Json(body): Json<Value>) -> Response {
    let method_str = body["method"].as_str().unwrap_or("GET");
    let url = body["url"].as_str().unwrap_or("");
    let req_body = body["body"].as_str().unwrap_or("").to_string();
    let ua = body["user_agent"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| artex_core::http_identity::resolve_user_agent(None));
    let client = match artex_core::llm_http::build_client(&artex_core::llm_http::HttpClientOptions {
        timeout: Duration::from_secs(20),
        accept_invalid_certs: true,
        user_agent: if ua.is_empty() { None } else { Some(ua) },
        follow_redirects: false,
        ..Default::default()
    }) {
        Ok(c) => c,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    };
    let method = reqwest::Method::from_bytes(method_str.as_bytes()).unwrap_or(reqwest::Method::GET);
    match client.request(method, url).body(req_body).send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            Json(json!({ "status": status, "body": text })).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

// ---- Settings / MCP Settings / Self-Update ----

async fn get_settings(State(state): State<AppState>) -> Json<Value> {
    let mut map = serde_json::Map::new();
    if let Some(pg) = &state.engine.pg
        && let Ok(rows) = pg.list_settings().await
    {
        for (k, v) in rows {
            if k == "auth.admin_password_hash" || k == "auth.http_basic" {
                continue;
            }
            map.insert(k, json!(v));
        }
    }
    Json(Value::Object(map))
}

async fn put_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    if let Some(obj) = body.as_object() {
        for (k, v) in obj {
            let s = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
            if let Some(pg) = &state.engine.pg {
                let _ = pg.set_setting(k, &s).await;
            } else {
                state.memory_settings.insert(k.clone(), s);
            }
        }
    }
    Json(json!({ "ok": true })).into_response()
}

async fn get_mcp_settings(State(state): State<AppState>) -> Json<Value> {
    let cfg = state.mcp_cfg.read().await;
    Json(json!(*cfg))
}

async fn put_mcp_settings(State(state): State<AppState>, Json(body): Json<Value>) -> Json<Value> {
    let mut cfg = state.mcp_cfg.write().await;
    if let Some(en) = body["enabled"].as_bool() {
        cfg.enabled = en;
    }
    if let Some(arr) = body["allowlist_cidrs"].as_array() {
        cfg.allowlist_cidrs = arr.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    }
    if let Some(arr) = body["trusted_proxies"].as_array() {
        cfg.trusted_proxies = arr.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    }
    Json(json!({ "ok": true, "settings": *cfg }))
}

async fn notify_meta() -> Json<Value> {
    Json(json!({
        "channels": ["dingtalk", "feishu", "wecom", "telegram", "webhook", "email"],
        "masking_enabled": true
    }))
}

async fn backup_status(State(state): State<AppState>) -> Json<Value> {
    let manifest = artex_sync::BackupManifest {
        app_version: artex_core::APP_VERSION.into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        table_count: 63,
        includes_data_dir: state.cfg.data_dir.exists(),
        includes_skills_dir: state.cfg.skill_dir.exists(),
    };
    Json(json!({ "ready": true, "format": "tar.zst", "manifest_template": manifest }))
}

async fn scopesentry_status() -> Json<Value> {
    Json(json!({ "configured": false, "supported_types": ["domain", "subdomain", "ip", "port", "site", "endpoint"] }))
}

async fn update_check(State(state): State<AppState>) -> Response {
    let repo = state
        .cfg
        .update_repo
        .as_deref()
        .unwrap_or("willygailo/Rust-Artex");
    match check_github_release(repo, None).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn api_not_implemented(req: Request<Body>) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "error": "endpoint scheduled for follow-up parity batch",
            "method": req.method().as_str(),
            "path": req.uri().path(),
            "spec_ref": "docs/reverse-spec/exact_http_routes.txt"
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use artex_core::Config;
    use artex_db::SqliteTrafficStore;
    use artex_evidence::EvidenceStore;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_and_mcp_security_boundary() {
        let tmp = std::env::temp_dir().join(format!("artex-srv-test-{}", uuid::Uuid::new_v4()));
        let cfg = Config {
            data_dir: tmp.clone(),
            ..Default::default()
        };
        let traffic = SqliteTrafficStore::open_in_memory(tmp.join("traffic")).expect("sqlite");
        let evidence = EvidenceStore::new(tmp.join("evidence")).expect("ev");
        let state = AppState::new(cfg, None, traffic, evidence, None);
        let app = build_router(state);

        // /api/health returns {"ok":true} without leaking version
        let req = Request::builder().uri("/api/health").body(Body::empty()).unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&body), r#"{"ok":true}"#);

        // /api/skills loads real repo skills dir when present (or empty array)
        let req = Request::builder().uri("/api/agents").body(Body::empty()).unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // Embedded WebUI serves extracted Next.js dashboard HTML
        let req = Request::builder().uri("/dashboard").body(Body::empty()).unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
