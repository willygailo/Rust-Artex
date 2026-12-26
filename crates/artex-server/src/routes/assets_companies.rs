use crate::routes::helpers::{bad_req, db_err, json_created, json_ok, not_found, pg_or_503};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        // POST/DELETE /api/assets (GET already in router.rs)
        .route("/api/assets", post(insert_assets).delete(delete_assets))
        // Companies extensions (GET/POST /api/companies and DELETE /api/companies/{id} in router.rs)
        .route("/api/companies/{id}", get(get_company))
        .route("/api/companies/{id}/scope", post(add_company_scope))
        .route("/api/companies/reattribute", post(reattribute))
        // Task & Asset Intelligence
        .route("/api/tasks/{id}/intelligence", get(list_task_intel))
        .route("/api/tasks/{id}/intelligence/{intel_id}", get(get_intel).patch(update_intel))
        .route("/api/tasks/{id}/intelligence/{intel_id}/credentials/retry", post(retry_credentials))
        .route("/api/tasks/{id}/intelligence/{intel_id}/traffic/{traffic_id}", get(intel_traffic_detail))
        .route("/api/assets/{id}/intelligence", get(list_asset_intel))
        .route("/api/assets/{id}/intelligence/{intel_id}", get(get_intel_by_id))
        .route("/api/assets/{id}/intelligence/{intel_id}/traffic/{traffic_id}", get(intel_traffic_detail_asset))
}

async fn insert_assets(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let atype = body["type"].as_str().unwrap_or("subdomain");
    let cid = body["company_id"].as_i64();
    let tid = body["task_id"].as_i64();
    let mut ids = Vec::new();
    if let Some(items) = body["items"].as_array() {
        for item in items {
            if let Some(d) = item["domain"].as_str()
                && let Ok(id) = pg.upsert_domain_asset(d, item["type"].as_str().unwrap_or(atype), cid, tid).await
            {
                ids.push(id);
            }
        }
    } else if let Some(d) = body["domain"].as_str()
        && let Ok(id) = pg.upsert_domain_asset(d, atype, cid, tid).await
    {
        ids.push(id);
    }
    json_created(json!({ "ok": true, "ids": ids }))
}

async fn delete_assets(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let ids: Vec<i64> = body["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if ids.is_empty() { return bad_req("ids required"); }
    match sqlx::query("DELETE FROM assets WHERE id = ANY($1)").bind(&ids).execute(pg.pool()).await {
        Ok(r) => json_ok(json!({ "ok": true, "deleted": r.rows_affected() })),
        Err(e) => db_err(e),
    }
}

async fn get_company(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM companies WHERE id = $1").bind(id).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => {
            let mut company = artex_db::pg::row_to_json(r);
            let scope = sqlx::query("SELECT * FROM company_scope WHERE company_id = $1 ORDER BY id ASC")
                .bind(id).fetch_all(pg.pool()).await.unwrap_or_default();
            company["scope"] = json!(scope.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>());
            json_ok(company)
        }
        Ok(None) => not_found("company not found"),
        Err(e) => db_err(e),
    }
}

async fn add_company_scope(State(state): State<AppState>, Path(id): Path<i64>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let kind = body["kind"].as_str().unwrap_or("domain");
    let raw = body["raw"].as_str().or_else(|| body["domain"].as_str()).or_else(|| body["value"].as_str()).unwrap_or("");
    if raw.is_empty() { return bad_req("raw/domain/value required"); }
    let res = match kind {
        "domain" => sqlx::query("INSERT INTO company_scope (company_id, kind, domain, raw, reason) VALUES ($1, 'domain', $2, $3, $4) RETURNING *")
            .bind(id).bind(raw.to_ascii_lowercase()).bind(raw).bind(body["reason"].as_str()).fetch_one(pg.pool()).await,
        "ip" | "cidr" => sqlx::query("INSERT INTO company_scope (company_id, kind, net, raw, reason) VALUES ($1, $2, $3::cidr, $4, $5) RETURNING *")
            .bind(id).bind(kind).bind(raw).bind(raw).bind(body["reason"].as_str()).fetch_one(pg.pool()).await,
        _ => sqlx::query("INSERT INTO company_scope (company_id, kind, value, raw, reason) VALUES ($1, $2, $3, $4, $5) RETURNING *")
            .bind(id).bind(kind).bind(raw).bind(raw).bind(body["reason"].as_str()).fetch_one(pg.pool()).await,
    };
    match res { Ok(r) => json_created(artex_db::pg::row_to_json(r)), Err(e) => db_err(e) }
}

async fn reattribute(State(state): State<AppState>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    let res = sqlx::query(
        "UPDATE assets a SET company_id = s.company_id, company_source = 'scope', updated_at = now()
         FROM company_scope s
         WHERE a.company_id IS NULL
           AND ((s.kind = 'domain' AND (a.root_domain = s.domain OR a.domain = s.domain))
                OR (s.kind IN ('ip','cidr') AND try_inet(a.ip) <<= s.net))",
    )
    .execute(pg.pool())
    .await;
    match res { Ok(r) => json_ok(json!({ "ok": true, "updated": r.rows_affected() })), Err(e) => db_err(e) }
}

async fn list_task_intel(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    match pg.list_task_intelligence(id).await { Ok(items) => json_ok(json!({ "items": items })), Err(e) => db_err(e) }
}

async fn list_asset_intel(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let Some(pg) = &state.engine.pg else { return json_ok(json!({ "items": [] })); };
    let filter = json!([id]);
    match sqlx::query("SELECT * FROM task_intelligence WHERE asset_ids @> $1 ORDER BY id DESC LIMIT 200")
        .bind(filter).fetch_all(pg.pool()).await
    {
        Ok(rows) => json_ok(json!({ "items": rows.into_iter().map(artex_db::pg::row_to_json).collect::<Vec<_>>() })),
        Err(e) => db_err(e),
    }
}

async fn get_intel(State(state): State<AppState>, Path((id, intel_id)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM task_intelligence WHERE task_id = $1 AND id = $2")
        .bind(id).bind(intel_id).fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("intelligence entry not found"),
        Err(e) => db_err(e),
    }
}

async fn get_intel_by_id(State(state): State<AppState>, Path((_aid, intel_id)): Path<(i64, i64)>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("SELECT * FROM task_intelligence WHERE id = $1").bind(intel_id).fetch_optional(pg.pool()).await {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("intelligence entry not found"),
        Err(e) => db_err(e),
    }
}

async fn update_intel(State(state): State<AppState>, Path((id, intel_id)): Path<(i64, i64)>, Json(body): Json<Value>) -> Response {
    let pg = match pg_or_503(&state) { Ok(p) => p, Err(r) => return r };
    match sqlx::query("UPDATE task_intelligence SET status = COALESCE($3, status), evidence = COALESCE($4, evidence), updated_at = now() WHERE task_id = $1 AND id = $2 RETURNING *")
        .bind(id).bind(intel_id).bind(body["status"].as_str()).bind(body["evidence"].as_str())
        .fetch_optional(pg.pool()).await
    {
        Ok(Some(r)) => json_ok(artex_db::pg::row_to_json(r)),
        Ok(None) => not_found("intelligence entry not found"),
        Err(e) => db_err(e),
    }
}

async fn retry_credentials(State(_state): State<AppState>, Path((id, intel_id)): Path<(i64, i64)>) -> Response {
    json_ok(json!({ "ok": true, "task_id": id, "intel_id": intel_id, "status": "queued" }))
}

async fn intel_traffic_detail(State(state): State<AppState>, Path((_id, _intel_id, traffic_id)): Path<(i64, i64, String)>) -> Response {
    match state.engine.traffic.get_exchange_body(&traffic_id) {
        Ok(Some(b)) => json_ok(json!({
            "id": b.id, "req_head": b.req_head, "req_body": String::from_utf8_lossy(&b.req_body),
            "resp_head": b.resp_head, "resp_body": String::from_utf8_lossy(&b.resp_body)
        })),
        Ok(None) => not_found("traffic exchange not found"),
        Err(e) => db_err(e),
    }
}

async fn intel_traffic_detail_asset(State(state): State<AppState>, Path((aid, iid, tid)): Path<(i64, i64, String)>) -> Response {
    intel_traffic_detail(State(state), Path((aid, iid, tid))).await
}
