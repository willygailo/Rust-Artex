use crate::PgStore;
use crate::pg::row_to_json;
use artex_core::error::{AppError, AppResult};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const VALID_FINDING_STATUSES: &[&str] = &[
    "pending",
    "in_progress",
    "confirmed",
    "resolved",
    "fixed",
    "false_positive",
    "ignored",
    "duplicate",
    "risk_accepted",
];

pub fn validate_finding_status(status: &str) -> AppResult<&str> {
    if VALID_FINDING_STATUSES.contains(&status) {
        Ok(status)
    } else {
        Err(AppError::BadRequest(format!(
            "invalid finding status '{status}'"
        )))
    }
}

pub fn intel_fingerprint(kind: &str, title: &str, content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b":");
    hasher.update(title.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b":");
    hasher.update(content.trim().as_bytes());
    hex::encode(hasher.finalize())
}

impl PgStore {
    /// Lists findings using the exact `0001_schema.sql` columns (`vulnclass`, `name`, `evidence`, etc.).
    pub async fn list_findings_v2(
        &self,
        task_id: Option<i64>,
        severity: Option<&str>,
        status: Option<&str>,
        limit: i64,
    ) -> AppResult<Vec<Value>> {
        let mut clauses = Vec::new();
        let mut params_i64 = Vec::<i64>::new();
        let mut params_str = Vec::<String>::new();
        let mut idx = 1usize;

        if let Some(tid) = task_id {
            clauses.push(format!("task_id = ${idx}"));
            params_i64.push(tid);
            idx += 1;
        }
        if let Some(sev) = severity.filter(|s| !s.is_empty()) {
            clauses.push(format!("severity = ${idx}"));
            params_str.push(sev.to_string());
            idx += 1;
        }
        if let Some(st) = status.filter(|s| !s.is_empty()) {
            clauses.push(format!("status = ${idx}"));
            params_str.push(st.to_string());
            idx += 1;
        }
        let where_sql = if clauses.is_empty() {
            "TRUE".to_string()
        } else {
            clauses.join(" AND ")
        };
        let sql = format!(
            "SELECT id, task_id, node_id, vulnclass, name, severity, summary, evidence, worker, asset_ids, status, remark, created_at
             FROM findings WHERE {where_sql} ORDER BY id DESC LIMIT ${idx}"
        );
        let mut q = sqlx::query(&sql);
        for v in params_i64 {
            q = q.bind(v);
        }
        for s in params_str {
            q = q.bind(s);
        }
        q = q.bind(limit.clamp(1, 1000));
        let rows = q
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn get_finding_v2(&self, id: i64) -> AppResult<Option<Value>> {
        let row = sqlx::query("SELECT * FROM findings WHERE id = $1")
            .bind(id)
            .fetch_optional(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    /// Inserts a finding and atomically enqueues a `notification_events` row in the same transaction,
    /// preserving the schema's blast-radius isolation guarantee.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_finding_with_event(
        &self,
        task_id: Option<i64>,
        node_id: Option<i64>,
        vulnclass: &str,
        name: &str,
        severity: &str,
        summary: &str,
        evidence: &str,
        worker: &str,
        asset_ids: Value,
    ) -> AppResult<Value> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        let row = sqlx::query(
            "INSERT INTO findings (task_id, node_id, vulnclass, name, severity, summary, evidence, worker, asset_ids, status)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'pending')
             RETURNING *",
        )
        .bind(task_id)
        .bind(node_id)
        .bind(vulnclass)
        .bind(name)
        .bind(severity)
        .bind(summary)
        .bind(evidence)
        .bind(worker)
        .bind(asset_ids)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let finding = row_to_json(row);
        let fid = finding["id"].as_i64().unwrap_or(0);
        let _ = sqlx::query(
            "INSERT INTO notification_events (kind, finding_id, snapshot, fanned_out)
             VALUES ('finding_created', $1, $2, false)",
        )
        .bind(fid)
        .bind(&finding)
        .execute(&mut *tx)
        .await;
        tx.commit()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(finding)
    }

    pub async fn patch_finding_v2(
        &self,
        id: i64,
        status: Option<&str>,
        severity: Option<&str>,
        remark: Option<&str>,
        report: Option<&str>,
    ) -> AppResult<Option<Value>> {
        if let Some(st) = status {
            validate_finding_status(st)?;
        }
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        let row = sqlx::query(
            "UPDATE findings SET
                status = COALESCE($2, status),
                severity = COALESCE($3, severity),
                remark = COALESCE($4, remark),
                report = COALESCE($5, report)
             WHERE id = $1
             RETURNING *",
        )
        .bind(id)
        .bind(status)
        .bind(severity)
        .bind(remark)
        .bind(report)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let out = row.map(row_to_json);
        if let (Some(st), Some(f)) = (status, out.as_ref()) {
            let _ = sqlx::query(
                "INSERT INTO notification_events (kind, finding_id, snapshot, fanned_out)
                 VALUES ('finding_status_changed', $1, $2, false)",
            )
            .bind(id)
            .bind(json!({ "finding": f, "new_status": st }))
            .execute(&mut *tx)
            .await;
        }
        tx.commit()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(out)
    }

    pub async fn delete_finding_v2(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM findings WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn finding_stats_v2(&self) -> AppResult<Value> {
        let by_sev: Vec<(String, i64)> = sqlx::query_as(
            "SELECT COALESCE(NULLIF(severity,''), 'info'), COUNT(*) FROM findings GROUP BY 1",
        )
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let by_status: Vec<(String, i64)> =
            sqlx::query_as("SELECT status, COUNT(*) FROM findings GROUP BY 1")
                .fetch_all(self.pool())
                .await
                .map_err(|e| AppError::Database(e.to_string()))?;
        let mut sev_map = serde_json::Map::new();
        let mut total = 0i64;
        for (k, c) in by_sev {
            total += c;
            sev_map.insert(k, json!(c));
        }
        let mut st_map = serde_json::Map::new();
        for (k, c) in by_status {
            st_map.insert(k, json!(c));
        }
        Ok(json!({
            "total": total,
            "by_severity": sev_map,
            "by_status": st_map,
        }))
    }

    // ---- Finding Cases & Retests ----

    pub async fn list_finding_cases(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM finding_cases ORDER BY id DESC LIMIT 200")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn get_finding_case(&self, id: i64) -> AppResult<Option<Value>> {
        let row = sqlx::query("SELECT * FROM finding_cases WHERE id = $1")
            .bind(id)
            .fetch_optional(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn list_finding_case_members(&self, case_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT f.* FROM finding_case_members m JOIN findings f ON f.id = m.finding_id WHERE m.case_id = $1 ORDER BY f.id DESC",
        )
        .bind(case_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_finding_retests(&self, finding_id: Option<i64>, active_only: bool) -> AppResult<Vec<Value>> {
        let sql = match (finding_id.is_some(), active_only) {
            (true, true) => "SELECT * FROM finding_retests WHERE finding_id = $1 AND status IN ('pending','running') ORDER BY id DESC",
            (true, false) => "SELECT * FROM finding_retests WHERE finding_id = $1 ORDER BY id DESC LIMIT 100",
            (false, true) => "SELECT * FROM finding_retests WHERE status IN ('pending','running') ORDER BY id DESC",
            (false, false) => "SELECT * FROM finding_retests ORDER BY id DESC LIMIT 100",
        };
        let mut q = sqlx::query(sql);
        if let Some(fid) = finding_id {
            q = q.bind(fid);
        }
        let rows = q
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn create_finding_retest(
        &self,
        finding_id: i64,
        notes: &str,
        snapshot: Value,
    ) -> AppResult<Value> {
        let row = sqlx::query(
            "INSERT INTO finding_retests (finding_id, status, notes, snapshot)
             VALUES ($1, 'pending', $2, $3) RETURNING *",
        )
        .bind(finding_id)
        .bind(notes)
        .bind(snapshot)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    // ---- Task Intelligence (exact schema) ----

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_intelligence_v2(
        &self,
        task_id: i64,
        node_id: Option<i64>,
        kind: &str,
        title: &str,
        content: &str,
        evidence: &str,
        confidence: &str,
        status: &str,
        worker: &str,
        asset_ids: Value,
    ) -> AppResult<Value> {
        let k = match kind {
            "credential" | "lead" | "sensitive_data" => kind,
            _ => "lead",
        };
        let conf = if confidence == "inferred" {
            "inferred"
        } else {
            "observed"
        };
        let fp = intel_fingerprint(k, title, content);
        let row = sqlx::query(
            "INSERT INTO task_intelligence (task_id, node_id, kind, title, content, evidence, confidence, status, asset_ids, worker, fingerprint)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             ON CONFLICT (task_id, kind, fingerprint) DO UPDATE SET
                evidence = COALESCE(NULLIF(EXCLUDED.evidence,''), task_intelligence.evidence),
                updated_at = now()
             RETURNING *",
        )
        .bind(task_id)
        .bind(node_id)
        .bind(k)
        .bind(title)
        .bind(content)
        .bind(evidence)
        .bind(conf)
        .bind(status)
        .bind(asset_ids)
        .bind(worker)
        .bind(fp)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn list_task_intelligence(&self, task_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM task_intelligence WHERE task_id = $1 ORDER BY id DESC LIMIT 200",
        )
        .bind(task_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_intel_deterministically_and_checks_status() {
        assert_eq!(
            intel_fingerprint("credential", "Admin Key", "abc"),
            intel_fingerprint("CREDENTIAL", "admin key", "abc")
        );
        assert!(validate_finding_status("confirmed").is_ok());
        assert!(validate_finding_status("bogus_state").is_err());
    }
}
