use crate::state::AppState;
use artex_db::PgStore;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

pub fn pg_or_503(state: &AppState) -> Result<PgStore, Response> {
    state.engine.pg.clone().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "database unavailable" })),
        )
            .into_response()
    })
}

pub fn json_ok(val: Value) -> Response {
    (StatusCode::OK, Json(val)).into_response()
}

pub fn json_created(val: Value) -> Response {
    (StatusCode::CREATED, Json(val)).into_response()
}

pub fn json_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

pub fn db_err(e: impl std::fmt::Display) -> Response {
    json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

pub fn bad_req(msg: impl Into<String>) -> Response {
    json_err(StatusCode::BAD_REQUEST, msg)
}

pub fn not_found(msg: impl Into<String>) -> Response {
    json_err(StatusCode::NOT_FOUND, msg)
}

/// Safely joins a relative path inside `base`, rejecting absolute paths and `..` traversal.
pub fn safe_rel_join(base: &Path, rel: &str) -> Result<PathBuf, Response> {
    let trimmed = rel.trim_start_matches('/');
    let p = Path::new(trimmed);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(json_err(StatusCode::FORBIDDEN, "path traversal rejected"));
    }
    Ok(base.join(p))
}

pub fn list_dir_entries(root: &Path, rel: &str) -> Result<Vec<Value>, Response> {
    let dir = safe_rel_join(root, rel)?;
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(&dir).map_err(|e| json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    for ent in rd.flatten() {
        let path = ent.path();
        let meta = ent.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        entries.push(json!({
            "name": ent.file_name().to_string_lossy(),
            "path": rel_path,
            "is_dir": is_dir,
            "size": size,
        }));
    }
    entries.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(entries)
}
