use crate::ssrf_guard_mw::validate_outbound_url;
use crate::state::AppState;
use artex_db::ExchangeRow;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Deserialize)]
pub struct RepeaterV2Request {
    #[serde(default = "default_method")]
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub follow_redirects: bool,
    #[serde(default)]
    pub record_traffic: bool,
    #[serde(default = "default_timeout_s")]
    pub timeout_s: u64,
    #[serde(default)]
    pub accept_invalid_certs: bool,
}

fn default_method() -> String {
    "GET".into()
}
fn default_timeout_s() -> u64 {
    20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepeaterV2Response {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub body_len: usize,
    pub elapsed_ms: u64,
    pub recorded_exchange_id: Option<String>,
}

pub async fn send_one(state: &AppState, req: &RepeaterV2Request) -> Result<RepeaterV2Response, (StatusCode, String)> {
    let parsed_url = validate_outbound_url(&req.url, state.allow_private_targets)
        .await
        .map_err(|e| {
            state.metrics.ssrf_blocks_total.fetch_add(1, Ordering::Relaxed);
            (StatusCode::FORBIDDEN, e)
        })?;

    let ua = req
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| artex_core::http_identity::resolve_user_agent(None));

    let client = artex_core::llm_http::build_client(&artex_core::llm_http::HttpClientOptions {
        timeout: Duration::from_secs(req.timeout_s.clamp(1, 120)),
        accept_invalid_certs: req.accept_invalid_certs,
        user_agent: if ua.is_empty() { None } else { Some(ua) },
        follow_redirects: req.follow_redirects,
        ..Default::default()
    })
    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    let method = reqwest::Method::from_bytes(req.method.as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut builder = client.request(method, parsed_url.as_str()).body(req.body.clone());
    for (k, v) in &req.headers {
        if k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        builder = builder.header(k.as_str(), v.as_str());
    }

    let started = Instant::now();
    let resp = builder
        .send()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let status = resp.status().as_u16();
    let mut resp_headers = BTreeMap::new();
    for (k, v) in resp.headers() {
        resp_headers.insert(k.to_string(), v.to_str().unwrap_or("").to_string());
    }
    let body_bytes = resp.bytes().await.unwrap_or_default();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let body_text = String::from_utf8_lossy(&body_bytes).into_owned();

    let mut recorded_exchange_id = None;
    if req.record_traffic {
        let ex_id = uuid::Uuid::new_v4().to_string();
        let host = parsed_url.host_str().unwrap_or("").to_string();
        let path = parsed_url.path().to_string();
        let req_head = format!("{} {} HTTP/1.1\r\n", req.method, parsed_url.as_str());
        let resp_head = format!("HTTP/1.1 {status}\r\n");
        let row = ExchangeRow {
            id: ex_id.clone(),
            ts: chrono::Utc::now().timestamp_millis(),
            host,
            method: req.method.to_ascii_uppercase(),
            url_template: path.clone(),
            url: parsed_url.to_string(),
            status: i32::from(status),
            content_type: resp_headers.get("content-type").cloned().unwrap_or_default(),
            req_len: req.body.len() as i64,
            resp_len: body_bytes.len() as i64,
            path,
            sandbox_scope: "repeater_v2".into(),
            sandbox_owner_id: String::new(),
            container_id: String::new(),
            session_id: String::new(),
            intent_id: 0,
            src_ip: "127.0.0.1".into(),
        };
        if state
            .engine
            .traffic
            .insert_exchange(&row, &req_head, req.body.as_bytes(), &resp_head, &body_bytes)
            .is_ok()
        {
            recorded_exchange_id = Some(ex_id);
        }
    }

    state
        .metrics
        .repeater_v2_requests_total
        .fetch_add(1, Ordering::Relaxed);

    Ok(RepeaterV2Response {
        status,
        headers: resp_headers,
        body_len: body_bytes.len(),
        body: body_text,
        elapsed_ms,
        recorded_exchange_id,
    })
}

pub async fn handle_repeater_v2_send(
    State(state): State<AppState>,
    Json(req): Json<RepeaterV2Request>,
) -> Response {
    if !state.rate_limiter.allow_repeater("global") {
        state
            .metrics
            .rate_limit_rejections_total
            .fetch_add(1, Ordering::Relaxed);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "repeater rate limit exceeded" })),
        )
            .into_response();
    }
    match send_one(&state, &req).await {
        Ok(res) => Json(res).into_response(),
        Err((code, msg)) => (code, Json(json!({ "error": msg }))).into_response(),
    }
}

pub async fn handle_repeater_v2_batch(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let Some(items) = body["requests"].as_array() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "requests array required" })),
        )
            .into_response();
    };
    if items.len() > 20 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "batch limit is 20 requests" })),
        )
            .into_response();
    }
    let mut results = Vec::with_capacity(items.len());
    for raw in items {
        match serde_json::from_value::<RepeaterV2Request>(raw.clone()) {
            Ok(req) => match send_one(&state, &req).await {
                Ok(res) => results.push(json!({ "ok": true, "response": res })),
                Err((code, msg)) => results.push(json!({ "ok": false, "status": code.as_u16(), "error": msg })),
            },
            Err(e) => results.push(json!({ "ok": false, "error": e.to_string() })),
        }
    }
    Json(json!({ "results": results })).into_response()
}

/// Computes a structured line diff between two texts or two stored SQLite traffic exchanges.
pub fn compute_line_diff(left: &str, right: &str) -> Value {
    let l_lines: Vec<&str> = left.lines().collect();
    let r_lines: Vec<&str> = right.lines().collect();
    let max_len = l_lines.len().max(r_lines.len());
    let mut changes = Vec::new();
    for i in 0..max_len {
        let l = l_lines.get(i).copied();
        let r = r_lines.get(i).copied();
        if l != r {
            changes.push(json!({
                "line": i + 1,
                "left": l,
                "right": r,
            }));
        }
    }
    json!({
        "left_lines": l_lines.len(),
        "right_lines": r_lines.len(),
        "left_bytes": left.len(),
        "right_bytes": right.len(),
        "diff_count": changes.len(),
        "identical": changes.is_empty(),
        "changes": changes,
    })
}

pub async fn handle_repeater_v2_diff(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let left_text = if let Some(id) = body["left_exchange_id"].as_str() {
        state
            .engine
            .traffic
            .get_exchange_body(id)
            .ok()
            .flatten()
            .map(|b| String::from_utf8_lossy(&b.resp_body).into_owned())
            .unwrap_or_default()
    } else {
        body["left"].as_str().unwrap_or("").to_string()
    };
    let right_text = if let Some(id) = body["right_exchange_id"].as_str() {
        state
            .engine
            .traffic
            .get_exchange_body(id)
            .ok()
            .flatten()
            .map(|b| String::from_utf8_lossy(&b.resp_body).into_owned())
            .unwrap_or_default()
    } else {
        body["right"].as_str().unwrap_or("").to_string()
    };
    Json(compute_line_diff(&left_text, &right_text)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_structured_line_diff() {
        let d = compute_line_diff("a\nb\nc", "a\nB\nc\nd");
        assert_eq!(d["identical"], false);
        assert_eq!(d["diff_count"], 2);
        assert_eq!(d["changes"][0]["line"], 2);
        assert_eq!(d["changes"][0]["right"], "B");
        assert_eq!(compute_line_diff("same", "same")["identical"], true);
    }
}
