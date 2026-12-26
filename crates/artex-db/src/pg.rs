use crate::PG_SCHEMA_SQL;
use crate::dsl::compile_asset_dsl;
use crate::nkey::{extract_root_domain, normalize_key};
use crate::sql_split::split_pg_statements;
use artex_core::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions, PgRow};
use sqlx::{Column, Row, TypeInfo};
use std::time::Duration;

#[derive(Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub async fn connect(dsn: &str, max_connections: u32) -> AppResult<Self> {
        Self::connect_with_timeout(dsn, max_connections, Duration::from_secs(15)).await
    }

    pub async fn connect_with_timeout(
        dsn: &str,
        max_connections: u32,
        acquire_timeout: Duration,
    ) -> AppResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections.max(4))
            .acquire_timeout(acquire_timeout)
            .connect(dsn)
            .await
            .map_err(|e| AppError::Database(format!("postgres connect failed: {e}")))?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn ping(&self) -> AppResult<()> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Database(format!("ping failed: {e}")))?;
        Ok(())
    }

    /// Idempotently applies the exact embedded `0001_schema.sql` (63 tables, triggers, indexes).
    pub async fn init_schema(&self) -> AppResult<usize> {
        let stmts = split_pg_statements(PG_SCHEMA_SQL);
        let mut applied = 0usize;
        for stmt in &stmts {
            sqlx::query(stmt).execute(&self.pool).await.map_err(|e| {
                let preview: String = stmt.chars().take(120).collect();
                AppError::Database(format!("schema init failed near '{preview}': {e}"))
            })?;
            applied += 1;
        }
        Ok(applied)
    }

    // ---- Generic JSON row helper for exact REST API parity ----

    pub async fn query_json_rows(
        &self,
        sql: &str,
        params: Vec<String>,
    ) -> AppResult<Vec<Value>> {
        let mut q = sqlx::query(sql);
        for p in params {
            q = q.bind(p);
        }
        let rows = q
            .fetch_all(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    // ---- Settings ----

    pub async fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM settings WHERE key = $1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(|r| r.0))
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub async fn list_settings(&self) -> AppResult<Vec<(String, String)>> {
        sqlx::query_as("SELECT key, value FROM settings ORDER BY key ASC")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))
    }

    // ---- Companies & Assets ----

    pub async fn list_companies(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT id, name, nkey, logo, created_at, updated_at FROM companies ORDER BY id DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn create_company(&self, name: &str, logo: Option<&str>) -> AppResult<i64> {
        let nkey = normalize_key(name);
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO companies (name, nkey, logo) VALUES ($1, $2, $3)
             ON CONFLICT (nkey) DO UPDATE SET name = EXCLUDED.name, updated_at = now()
             RETURNING id",
        )
        .bind(name.trim())
        .bind(nkey)
        .bind(logo)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.0)
    }

    pub async fn delete_company(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM companies WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_assets(
        &self,
        dsl_query: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> AppResult<Vec<Value>> {
        let compiled = compile_asset_dsl(dsl_query.unwrap_or(""), 1)?;
        let limit_idx = compiled.params.len() + 1;
        let offset_idx = compiled.params.len() + 2;
        let sql = format!(
            "SELECT id, type, company_id, company_source, task_ids, domain, root_domain, ip,
                    port, icp, url, service_type, service_name, status_code, content_length,
                    page_title, technologies, method, extra, created_at, last_seen, updated_at
             FROM assets
             WHERE {}
             ORDER BY last_seen DESC
             LIMIT ${limit_idx} OFFSET ${offset_idx}",
            compiled.sql
        );
        let mut q = sqlx::query(&sql);
        for p in compiled.params {
            q = q.bind(p);
        }
        q = q.bind(limit.clamp(1, 500)).bind(offset.max(0));
        let rows = q
            .fetch_all(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn asset_counts(&self) -> AppResult<Value> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT type, COUNT(*) FROM assets GROUP BY type")
                .fetch_all(&self.pool)
                .await
                .map_err(|e| AppError::Database(e.to_string()))?;
        let mut map = serde_json::Map::new();
        let mut total = 0i64;
        for (ty, cnt) in rows {
            total += cnt;
            map.insert(ty, json!(cnt));
        }
        map.insert("total".into(), json!(total));
        Ok(Value::Object(map))
    }

    pub async fn upsert_domain_asset(
        &self,
        domain: &str,
        asset_type: &str,
        company_id: Option<i64>,
        task_id: Option<i64>,
    ) -> AppResult<i64> {
        let root = extract_root_domain(domain);
        let task_ids: Vec<i64> = task_id.into_iter().collect();
        let sql = if asset_type == "root_domain" {
            "INSERT INTO assets (type, domain, root_domain, company_id, task_ids)
             VALUES ('root_domain', $1, $2, $3, $4)
             ON CONFLICT (domain) WHERE type = 'root_domain'
             DO UPDATE SET last_seen = now(), updated_at = now()
             RETURNING id"
        } else {
            "INSERT INTO assets (type, domain, root_domain, company_id, task_ids)
             VALUES ('subdomain', $1, $2, $3, $4)
             ON CONFLICT (domain, COALESCE(record_type,'')) WHERE type = 'subdomain'
             DO UPDATE SET last_seen = now(), updated_at = now()
             RETURNING id"
        };
        let row: (i64,) = sqlx::query_as(sql)
            .bind(domain.to_ascii_lowercase())
            .bind(root)
            .bind(company_id)
            .bind(task_ids)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.0)
    }

    // ---- Tasks & Explorations ----

    pub async fn list_tasks(&self, status: Option<&str>, limit: i64) -> AppResult<Vec<Value>> {
        let rows = if let Some(st) = status.filter(|s| !s.is_empty()) {
            sqlx::query(
                "SELECT * FROM tasks WHERE status = $1 ORDER BY id DESC LIMIT $2",
            )
            .bind(st)
            .bind(limit.clamp(1, 500))
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query("SELECT * FROM tasks ORDER BY id DESC LIMIT $1")
                .bind(limit.clamp(1, 500))
                .fetch_all(&self.pool)
                .await
        }
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn get_task(&self, id: i64) -> AppResult<Option<Value>> {
        let row = sqlx::query("SELECT * FROM tasks WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn set_task_status(&self, id: i64, status: &str) -> AppResult<bool> {
        let res = sqlx::query("UPDATE tasks SET status = $2, updated_at = now() WHERE id = $1")
            .bind(id)
            .bind(status)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    /// Atomically claims the next pending intent node for a worker via `FOR UPDATE SKIP LOCKED`.
    pub async fn claim_next_intent(
        &self,
        exploration_id: i64,
        worker_id: &str,
    ) -> AppResult<Option<Value>> {
        let row = sqlx::query(
            "WITH next_node AS (
                SELECT id FROM exploration_nodes
                WHERE exploration_id = $1 AND kind = 'intent' AND state = 'open'
                ORDER BY priority DESC, id ASC
                FOR UPDATE SKIP LOCKED
                LIMIT 1
            )
            UPDATE exploration_nodes n
            SET state = 'running', owner = $2, updated_at = now()
            FROM next_node
            WHERE n.id = next_node.id
            RETURNING n.*",
        )
        .bind(exploration_id)
        .bind(worker_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    // ---- Logs ----

    pub async fn insert_server_log(&self, level: &str, source: &str, message: &str) -> AppResult<()> {
        let _ = sqlx::query(
            "INSERT INTO server_logs (level, source, message) VALUES ($1, $2, $3)",
        )
        .bind(level)
        .bind(source)
        .bind(message)
        .execute(&self.pool)
        .await;
        Ok(())
    }

    // ---- Dashboard Stats ----

    pub async fn dashboard_stats(&self) -> AppResult<Value> {
        let tasks_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
            .fetch_one(&self.pool)
            .await
            .unwrap_or(0);
        let tasks_running: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE status = 'running'")
                .fetch_one(&self.pool)
                .await
                .unwrap_or(0);
        let assets_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assets")
            .fetch_one(&self.pool)
            .await
            .unwrap_or(0);
        let findings_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM findings")
            .fetch_one(&self.pool)
            .await
            .unwrap_or(0);
        let companies_total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM companies")
            .fetch_one(&self.pool)
            .await
            .unwrap_or(0);
        Ok(json!({
            "tasks_total": tasks_total,
            "tasks_running": tasks_running,
            "assets_total": assets_total,
            "findings_total": findings_total,
            "companies_total": companies_total,
        }))
    }
}

/// Converts any `PgRow` dynamically into a JSON object, supporting common PG column types.
pub fn row_to_json(row: PgRow) -> Value {
    let mut obj = serde_json::Map::new();
    for (i, col) in row.columns().iter().enumerate() {
        let name = col.name().to_string();
        let ty = col.type_info().name();
        let val = match ty {
            "INT2" => row
                .try_get::<Option<i16>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "INT4" => row
                .try_get::<Option<i32>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "INT8" => row
                .try_get::<Option<i64>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "FLOAT4" => row
                .try_get::<Option<f32>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "FLOAT8" => row
                .try_get::<Option<f64>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "BOOL" => row
                .try_get::<Option<bool>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "JSON" | "JSONB" => row
                .try_get::<Option<Value>, _>(i)
                .ok()
                .flatten()
                .unwrap_or(Value::Null),
            "TIMESTAMPTZ" => row
                .try_get::<Option<DateTime<Utc>>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v.to_rfc3339()))
                .unwrap_or(Value::Null),
            "INT8[]" => row
                .try_get::<Option<Vec<i64>>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            "TEXT[]" | "VARCHAR[]" => row
                .try_get::<Option<Vec<String>>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
            _ => row
                .try_get::<Option<String>, _>(i)
                .ok()
                .flatten()
                .map(|v| json!(v))
                .unwrap_or(Value::Null),
        };
        obj.insert(name, val);
    }
    Value::Object(obj)
}
