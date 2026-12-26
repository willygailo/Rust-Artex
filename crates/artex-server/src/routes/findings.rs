use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use artex_report::formats::{findings_html, findings_json, findings_sarif};
use artex_report::{ReportFinding, findings_csv, findings_markdown};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::Router;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        // DELETE /api/exploration/findings (GET mounted via router.rs -> list_findings_v2)
        .route("/api/exploration/findings", delete(delete_findings_batch))
        .route("/api/exploration/findings/stats", get(finding_stats))
        .route("/api/exploration/findings/groups", get(finding_groups))
        .route("/api/exploration/findings/asset-tree", get(finding_asset_tree))
        .route("/api/exploration/findings/retests/active", get(list_active_retests))
        .route("/api/exploration/findings/{id}", get(get_finding).patch(patch_finding).delete(delete_finding))
        .route("/api/exploration/findings/{id}/lineage", get(finding_lineage))
        .route("/api/exploration/findings/{id}/deepen", post(deepen_finding))
        .route("/api/exploration/findings/{id}/generate-report", post(generate_report))
        .route("/api/exploration/findings/{id}/retests", get(list_retests).post(start_retest))
        // Cases
        .route("/api/exploration/finding-cases", get(list_cases).post(merge_case))
        .route("/api/exploration/finding-cases/{id}", get(get_case))
        .route("/api/exploration/finding-cases/{id}/members", get(case_members))
        .route("/api/exploration/finding-cases/{id}/members/{fid}", delete(remove_case_member))
        .route("/api/exploration/finding-cases/{id}/report", put(update_case_report))
        .route("/api/exploration/finding-case-suggestions", get(list_suggestions))
        .route("/api/exploration/finding-case-suggestions/{id}", post(resolve_suggestion))
        .route("/api/exploration/finding-case-review", get(list_review_runs).post(start_review))
        // Enhanced export & evidence integrity endpoints (v2)
        .route("/api/v2/findings/export", get(export_findings_v2))
        .route("/api/v2/evidence/snapshots", get(list_evidence_snapshots))
        .route("/api/v2/evidence/snapshots/{id}/verify", get(verify_evidence_snapshot))
}

/// Schema-accurate handler for `GET /api/exploration/findings`.
pub async fn list_findings_v2(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let task_id = q.get("task_id").and_then(|s| s.parse().ok());
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(200);
    match pg
        .list_findings_v2(task_id, q.get("severity").map(String::as_str), q.get("status").map(String::as_str), limit)
        .await
    {
        Ok(items) => json_ok(json!({ "items": items })),
        Err(e) => db_err(e),
    }
}

/// Schema-accurate findings exporter supporting `md`, `csv`, `json`, `html`, and `sarif`.
pub async fn export_findings_v2(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let fmt = q.get("format").map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "md".into());
    let task_id = q.get("task_id").and_then(|s| s.parse().ok());
    let rows = match &state.engine.pg {
        Some(pg) => pg.list_findings_v2(task_id, q.get("severity").map(String::as_str), q.get("status").map(String::as_str), 1000).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let items: Vec<ReportFinding> = rows
        .into_iter()
        .map(|r| ReportFinding {
            id: r["id"].as_i64().unwrap_or(0),
            title: r["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| r["vulnclass"].as_str())
                .unwrap_or("Untitled Finding")
                .into(),
            severity: r["severity"].as_str().filter(|s| !s.is_empty()).unwrap_or("info").into(),
            vuln_type: r["vulnclass"].as_str().unwrap_or("").into(),
            status: r["status"].as_str().unwrap_or("pending").into(),
            target: r["worker"].as_str().unwrap_or("").into(),
            summary: r["summary"].as_str().unwrap_or("").into(),
            report_markdown: r["evidence"].as_str().unwrap_or("").into(),
            traffic_ids: vec![],
            created_at: r["created_at"].as_str().unwrap_or("").into(),
        })
        .collect();

    match fmt.as_str() {
        "csv" => ([(header::CONTENT_TYPE, "text/csv; charset=utf-8")], findings_csv(items)).into_response(),
        "json" => ([(header::CONTENT_TYPE, "application/json; charset=utf-8")], findings_json("ARTEX Findings Export", items)).into_response(),
        "sarif" => ([(header::CONTENT_TYPE, "application/sarif+json; charset=utf-8")], findings_sarif("ARTEX Findings Export", items)).into_response(),
        "html" => ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], findings_html("ARTEX Findings Export", items)).into_response(),
        _ => ([(header::CONTENT_TYPE, "text/markdown; charset=utf-8")], findings_markdown("ARTEX Findings Export", items)).into_response(),
    }
}

async fn get_finding(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.get_finding_v2(id).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("finding not found"),
        Err(e) => db_err(e),
    }
}

async fn patch_finding(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg
        .patch_finding_v2(
            id,
            body["status"].as_str(),
            body["severity"].as_str(),
            body["remark"].as_str(),
            body["report"].as_str(),
        )
        .await
    {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("finding not found"),
        Err(e) => bad_req(e.to_string()),
    }
}

async fn delete_finding(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.delete_finding_v2(id).await { Ok(ok) => json_ok(json!({ "ok": ok })), Err(e) => db_err(e) }
}

async fn delete_findings_batch(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if ids.is_empty() { return bad_req("ids required"); }
    match sqlx::query("DELETE FROM findings WHERE id = ANY($1)").bind(&ids).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": true, "deleted": r.rows_affected() })),
        Err(e) => db_err(e),
    }
}

async fn finding_stats(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "total": 0, "by_severity": {}, "by_status": {} })); };
    match pg.finding_stats_v2().await { Ok(v) => json_ok(v), Err(e) => db_err(e) }
}

async fn finding_groups(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "groups": [] })); };
    match sqlx::query("SELECT COALESCE(NULLIF(vulnclass,''),'uncategorized') AS vulnclass, COUNT(*)::bigint AS count FROM findings GROUP BY 1 ORDER BY 2 DESC")
        .fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "groups": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn finding_asset_tree(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT task_id, COUNT(*)::bigint AS finding_count FROM findings GROUP BY task_id ORDER BY 2 DESC")
        .fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn finding_lineage(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.get_finding_v2(id).await {
        Ok(Some(f)) => json_ok(json!({ "finding_id": id, "node_id": f["node_id"], "task_id": f["task_id"], "edges": [] })),
        Ok(None) => not_found("finding not found"),
        Err(e) => db_err(e),
    }
}

async fn deepen_finding(Path(id): Path<i64>) -> Response {
    json_ok(json!({ "ok": true, "finding_id": id, "status": "queued" }))
}

async fn generate_report(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(f)) = pg.get_finding_v2(id).await else { return not_found("finding not found"); };
    let rf = ReportFinding {
        id,
        title: f["name"].as_str().unwrap_or("Finding").into(),
        severity: f["severity"].as_str().unwrap_or("info").into(),
        vuln_type: f["vulnclass"].as_str().unwrap_or("").into(),
        status: f["status"].as_str().unwrap_or("pending").into(),
        target: String::new(),
        summary: f["summary"].as_str().unwrap_or("").into(),
        report_markdown: f["evidence"].as_str().unwrap_or("").into(),
        traffic_ids: vec![],
        created_at: f["created_at"].as_str().unwrap_or("").into(),
    };
    let md = artex_report::single_finding_markdown(&rf);
    let _ = pg.patch_finding_v2(id, None, None, None, Some(&md)).await;
    json_ok(json!({ "ok": true, "finding_id": id, "report": md }))
}

async fn list_retests(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.list_finding_retests(Some(id), false).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn list_active_retests(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_finding_retests(None, true).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn start_retest(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let Ok(Some(f)) = pg.get_finding_v2(id).await else { return not_found("finding not found"); };
    match pg.create_finding_retest(id, body["notes"].as_str().unwrap_or(""), f).await {
        Ok(v) => json_created(v),
        Err(e) => db_err(e),
    }
}

async fn list_cases(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_finding_cases().await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn merge_case(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let title = body["title"].as_str().unwrap_or("").trim();
    if title.is_empty() { return bad_req("title required"); }
    let origin_task_id = body["origin_task_id"].as_i64().unwrap_or(0);
    let reason = body["reason"].as_str().unwrap_or("manual merge");
    let severity = body["severity"].as_str().unwrap_or("");
    match sqlx::query("INSERT INTO finding_cases (task_id, origin_task_id, title, reason, severity) VALUES ($1, $2, $3, $4, $5) RETURNING *")
        .bind(body["task_id"].as_i64()).bind(origin_task_id).bind(title).bind(reason).bind(severity)
        .fetch_one(pg.pool()).await
    {
        Ok(r) => {
            let case = artex_db::pg::row_to_json(r);
            let cid = case["id"].as_i64().unwrap_or(0);
            for fid in body["finding_ids"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
                let _ = sqlx::query("INSERT INTO finding_case_members (finding_id, case_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(fid).bind(cid).execute(pg.pool()).await;
            }
            json_created(case)
        }
        Err(e) => db_err(e),
    }
}

async fn get_case(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.get_finding_case(id).await {
        Ok(Some(v)) => json_ok(v),
        Ok(None) => not_found("case not found"),
        Err(e) => db_err(e),
    }
}

async fn case_members(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match pg.list_finding_case_members(id).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn remove_case_member(State(state): State<AppState>, Path((id, fid)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("DELETE FROM finding_case_members WHERE case_id = $1 AND finding_id = $2").bind(id).bind(fid).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": r.rows_affected() > 0 })),
        Err(e) => db_err(e),
    }
}

async fn update_case_report(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE finding_cases SET report = $2, report_version = report_version + 1 WHERE id = $1 RETURNING *")
        .bind(id).bind(body["report"].as_str().unwrap_or("")).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("case not found"),
        Err(e) => db_err(e),
    }
}

async fn list_suggestions(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM finding_case_suggestions ORDER BY id DESC LIMIT 100").fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn resolve_suggestion(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let new_state = body["state"].as_str().unwrap_or("rejected");
    match sqlx::query("UPDATE finding_case_suggestions SET state = $2 WHERE id = $1 RETURNING *")
        .bind(id).bind(new_state).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("suggestion not found"),
        Err(e) => db_err(e),
    }
}

async fn list_review_runs(State(state): State<AppState>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match sqlx::query("SELECT * FROM finding_case_review_runs ORDER BY conversation_id DESC LIMIT 100").fetch_all(pg.pool()).await {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn start_review(Json(body): Json<Value>) -> Response {
    json_ok(json!({ "ok": true, "task_id": body["task_id"], "state": "queued" }))
}

async fn list_evidence_snapshots(State(state): State<AppState>) -> Response {
    match state.engine.evidence.list_snapshots() { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn verify_evidence_snapshot(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.engine.evidence.verify_snapshot(&id) { Ok(v) => json_ok(serde_json::to_value(v).unwrap_or_default()), Err(e) => not_found(e.to_string()) }
}
