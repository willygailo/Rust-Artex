use crate::routes::helpers::{db_err, json_ok, not_found};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/traffic/hosts", delete(delete_hosts))
        .route("/api/traffic/blob", get(get_blob))
        .route("/api/traffic/flows", get(list_flows).delete(delete_flows))
        .route("/api/traffic/flows/{id}", get(get_flow_detail))
        .route("/api/traffic/dns", get(list_dns).delete(delete_dns))
        .route("/api/v2/traffic/stats", get(traffic_stats))
        .route("/api/v2/traffic/search", get(search_traffic))
        .route("/api/v2/repeater/send", post(crate::repeater_v2::handle_repeater_v2_send))
        .route("/api/v2/repeater/batch", post(crate::repeater_v2::handle_repeater_v2_batch))
        .route("/api/v2/repeater/diff", post(crate::repeater_v2::handle_repeater_v2_diff))
}

async fn delete_hosts(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let hosts: Vec<String> = body["hosts"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    match state.engine.traffic.delete_exchanges_by_hosts(&hosts) {
        Ok(deleted) => json_ok(json!({ "ok": true, "deleted": deleted })),
        Err(e) => db_err(e),
    }
}

async fn get_blob(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let hash = q.get("hash").map(String::as_str).unwrap_or("");
    match state.engine.traffic.read_blob_verified(hash) {
        Ok(bytes) => ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response(),
        Err(_) => not_found("blob not found or integrity mismatch"),
    }
}

async fn list_flows(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    match state.engine.traffic.list_net_flows(limit, offset) {
        Ok(items) => json_ok(json!({ "items": items })),
        Err(e) => db_err(e),
    }
}

async fn get_flow_detail(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.engine.traffic.list_net_flows(500, 0) {
        Ok(items) => match items.into_iter().find(|f| f.id == id) {
            Some(f) => json_ok(serde_json::to_value(f).unwrap_or_default()),
            None => not_found("flow not found"),
        },
        Err(e) => db_err(e),
    }
}

async fn delete_flows(State(state): State<AppState>) -> Response {
    match state.engine.traffic.delete_net_flows() {
        Ok(n) => json_ok(json!({ "ok": true, "deleted": n })),
        Err(e) => db_err(e),
    }
}

async fn list_dns(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    match state.engine.traffic.list_dns_queries(limit, offset) {
        Ok(items) => json_ok(json!({ "items": items })),
        Err(e) => db_err(e),
    }
}

async fn delete_dns(State(state): State<AppState>) -> Response {
    match state.engine.traffic.delete_dns_queries() {
        Ok(n) => json_ok(json!({ "ok": true, "deleted": n })),
        Err(e) => db_err(e),
    }
}

async fn traffic_stats(State(state): State<AppState>) -> Response {
    match state.engine.traffic.traffic_summary_stats() {
        Ok(v) => json_ok(v),
        Err(e) => db_err(e),
    }
}

async fn search_traffic(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let status = q.get("status").and_then(|s| s.parse::<i32>().ok());
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    match state.engine.traffic.search_exchanges(
        q.get("host").map(String::as_str),
        q.get("method").map(String::as_str),
        status,
        q.get("path").map(String::as_str),
        limit,
        offset,
    ) {
        Ok(items) => json_ok(json!({ "items": items })),
        Err(e) => db_err(e),
    }
}
