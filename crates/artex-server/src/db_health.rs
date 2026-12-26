use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Additive PostgreSQL readiness endpoint (`GET /api/v2/health/db`).
/// Leaves legacy `GET /api/health` returning `{"ok":true}` untouched per spec.
pub async fn db_health(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "database": "postgresql",
                "status": "unavailable",
                "error": "PostgreSQL connection not configured"
            })),
        )
            .into_response();
    };

    match pg.ping().await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "database": "postgresql",
                "status": "connected",
                "tables_expected": 63
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "database": "postgresql",
                "status": "unavailable",
                "error": e.to_string()
            })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artex_core::Config;
    use artex_db::SqliteTrafficStore;
    use artex_evidence::EvidenceStore;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn db_health_reports_503_when_pg_missing() {
        let tmp = std::env::temp_dir().join(format!("artex-db-health-{}", uuid::Uuid::new_v4()));
        let cfg = Config {
            data_dir: tmp.clone(),
            ..Default::default()
        };
        let traffic = SqliteTrafficStore::open_in_memory(tmp.join("traffic")).expect("sqlite");
        let evidence = EvidenceStore::new(tmp.join("evidence")).expect("ev");
        let state = AppState::new(cfg, None, traffic, evidence, None);
        let app = crate::build_router(state);

        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v2/health/db")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["database"], "postgresql");
        assert_eq!(v["status"], "unavailable");
        let _ = std::fs::remove_dir_all(tmp);
    }
}
