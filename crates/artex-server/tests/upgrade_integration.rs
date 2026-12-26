use artex_core::Config;
use artex_db::SqliteTrafficStore;
use artex_evidence::EvidenceStore;
use artex_server::{AppState, build_router};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::Value;
use std::path::PathBuf;
use tower::ServiceExt;

fn test_app() -> (axum::Router, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("artex-upg-int-{}", uuid::Uuid::new_v4()));
    let cfg = Config {
        data_dir: tmp.clone(),
        ..Default::default()
    };
    let traffic = SqliteTrafficStore::open_in_memory(tmp.join("traffic")).expect("sqlite");
    let evidence = EvidenceStore::new(tmp.join("evidence")).expect("ev");
    let mut state = AppState::new(cfg, None, traffic, evidence, None);
    state.plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("scopesentry-plugins");
    state.allow_private_targets = false;
    (build_router(state), tmp)
}

#[tokio::test]
async fn upgraded_router_builds_without_route_conflicts_and_serves_v2_endpoints() {
    let (app, tmp) = test_app();

    // 1. Legacy /api/health regression check
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    assert_eq!(String::from_utf8_lossy(&body), r#"{"ok":true}"#);

    // 2. Schema health reports 63 PG expected + 5 SQLite present
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v2/system/schema-health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let v: Value = serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(v["postgres"]["expected_tables"], 63);
    assert_eq!(v["sqlite_traffic"]["expected_tables"], 5);
    assert_eq!(v["sqlite_traffic"]["present_tables"], 5);

    // 3. Prometheus metrics endpoint
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v2/metrics/prometheus")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let prom = String::from_utf8_lossy(&axum::body::to_bytes(resp.into_body(), 16384).await.unwrap()).into_owned();
    assert!(prom.contains("artex_http_requests_total"));

    // 4. Staged ScopeSentry plugins manifest endpoint (32 plugins)
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/api/v2/plugins").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let pv: Value = serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(pv["total_plugins"], 32);

    // 5. Repeater v2 SSRF guard blocks cloud metadata endpoint
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v2/repeater/send")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"method":"GET","url":"http://169.254.169.254/latest/meta-data/"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 6. Repeater v2 diff works offline
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v2/repeater/diff")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"left":"a\nb","right":"a\nc"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let dv: Value = serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(dv["diff_count"], 1);

    // 7. SARIF 2.1.0 & HTML export endpoints work cleanly in degraded mode
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v2/findings/export?format=sarif")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let sv: Value = serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(sv["version"], "2.1.0");

    // 8. Traffic stats & new parity route POST /api/tasks returns 503 (not 501!) without PG
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/tasks")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"goal":"test"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    let _ = std::fs::remove_dir_all(tmp);
}
