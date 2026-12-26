use crate::PgStore;
use crate::nkey::normalize_key;
use crate::pg::row_to_json;
use artex_core::error::{AppError, AppResult};
use serde_json::{Value, json};

pub const VALID_TASK_STATUSES: &[&str] = &["created", "running", "paused", "done", "failed", "timeout"];
pub const VALID_SCOPE_KINDS: &[&str] = &["company", "root_domain", "subdomain", "ip", "cidr", "icp", "keyword"];

pub fn normalize_task_status(action_or_status: &str) -> &'static str {
    match action_or_status.to_ascii_lowercase().as_str() {
        "created" | "pending" | "queued" => "created",
        "running" | "resume" | "start" => "running",
        "paused" | "pause" => "paused",
        "done" | "completed" | "stop" | "stopped" => "done",
        "failed" | "fail" | "error" => "failed",
        "timeout" => "timeout",
        _ => "created",
    }
}

pub fn validate_task_status(status: &str) -> AppResult<&str> {
    if VALID_TASK_STATUSES.contains(&status) {
        Ok(status)
    } else {
        Err(AppError::BadRequest(format!(
            "invalid task status '{status}'; allowed: {}",
            VALID_TASK_STATUSES.join(", ")
        )))
    }
}

pub fn validate_node_state(kind: &str, state: &str) -> bool {
    match kind {
        "begin" => state == "open",
        "intent" => matches!(state, "open" | "running" | "paused" | "done" | "blocked" | "exhausted" | "stopped" | "deleted"),
        "goal" => matches!(state, "open" | "met" | "abandoned"),
        "fact" => matches!(state, "confirmed" | "dismissed" | "origin"),
        "finding" => matches!(state, "confirmed" | "dismissed"),
        "hint" => matches!(state, "active" | "consumed"),
        "digest" => matches!(state, "active" | "superseded"),
        _ => false,
    }
}

impl PgStore {
    #[allow(clippy::too_many_arguments)]
    pub async fn create_task_with_exploration(
        &self,
        name: &str,
        description: &str,
        goal: &str,
        company_id: Option<i64>,
        category_id: Option<i64>,
        timeout_seconds: i32,
        worker_count: i32,
    ) -> AppResult<Value> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;

        let exp: (i64,) = sqlx::query_as(
            "INSERT INTO explorations (description, goal, status) VALUES ($1, $2, 'open') RETURNING id",
        )
        .bind(description)
        .bind(goal)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;

        sqlx::query(
            "INSERT INTO exploration_nodes (exploration_id, kind, payload, state, origin)
             VALUES ($1, 'begin', $2, 'open', 'system')",
        )
        .bind(exp.0)
        .bind(json!({ "title": "Start", "description": description }))
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;

        sqlx::query(
            "INSERT INTO exploration_nodes (exploration_id, kind, payload, state, origin)
             VALUES ($1, 'goal', $2, 'open', 'operator')",
        )
        .bind(exp.0)
        .bind(json!({ "title": goal, "summary": goal }))
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;

        let task_row = sqlx::query(
            "INSERT INTO tasks (name, category_id, description, goal, exploration_id, status, company_id, timeout_seconds, worker_count)
             VALUES ($1, $2, $3, $4, $5, 'created', $6, $7, $8)
             RETURNING *",
        )
        .bind(name)
        .bind(category_id)
        .bind(description)
        .bind(goal)
        .bind(exp.0)
        .bind(company_id)
        .bind(timeout_seconds.max(0))
        .bind(worker_count.max(0))
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(task_row))
    }

    pub async fn update_task_metadata(
        &self,
        id: i64,
        name: Option<&str>,
        description: Option<&str>,
        goal: Option<&str>,
        remark: Option<&str>,
        pinned: Option<bool>,
    ) -> AppResult<Option<Value>> {
        let row = sqlx::query(
            "UPDATE tasks SET
                name = COALESCE($2, name),
                description = COALESCE($3, description),
                goal = COALESCE($4, goal),
                remark = COALESCE($5, remark),
                pinned_at = CASE WHEN $6 IS TRUE THEN COALESCE(pinned_at, now()) WHEN $6 IS FALSE THEN NULL ELSE pinned_at END,
                updated_at = now()
             WHERE id = $1 AND deleted_at IS NULL
             RETURNING *",
        )
        .bind(id)
        .bind(name)
        .bind(description)
        .bind(goal)
        .bind(remark)
        .bind(pinned)
        .fetch_optional(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn update_task_category(&self, id: i64, category_id: Option<i64>) -> AppResult<bool> {
        let res = sqlx::query(
            "UPDATE tasks SET category_id = $2, updated_at = now() WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(id)
        .bind(category_id)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn batch_update_task_category(
        &self,
        ids: &[i64],
        category_id: Option<i64>,
    ) -> AppResult<u64> {
        let res = sqlx::query(
            "UPDATE tasks SET category_id = $2, updated_at = now() WHERE id = ANY($1) AND deleted_at IS NULL",
        )
        .bind(ids)
        .bind(category_id)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected())
    }

    pub async fn soft_delete_task(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query(
            "UPDATE tasks SET deleted_at = now(), updated_at = now() WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(id)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn set_task_status_checked(&self, id: i64, status: &str, reason: &str) -> AppResult<bool> {
        let normalized = validate_task_status(normalize_task_status(status))?;
        let paused = normalized == "paused";
        let res = sqlx::query(
            "UPDATE tasks SET
                status = $2,
                paused = $3,
                pause_reason = CASE WHEN $3 THEN $4 ELSE '' END,
                stop_reason = CASE WHEN $2 IN ('done','failed','timeout') THEN $4 ELSE stop_reason END,
                completed_at = CASE WHEN $2 IN ('done','failed','timeout') THEN COALESCE(completed_at, now()) ELSE completed_at END,
                updated_at = now()
             WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(id)
        .bind(normalized)
        .bind(paused)
        .bind(reason)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_tasks_alive(&self, status: Option<&str>, limit: i64) -> AppResult<Vec<Value>> {
        let rows = if let Some(st) = status.filter(|s| !s.is_empty()) {
            sqlx::query(
                "SELECT * FROM tasks WHERE deleted_at IS NULL AND status = $1 ORDER BY pinned_at DESC NULLS LAST, id DESC LIMIT $2",
            )
            .bind(st)
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
        } else {
            sqlx::query(
                "SELECT * FROM tasks WHERE deleted_at IS NULL ORDER BY pinned_at DESC NULLS LAST, id DESC LIMIT $1",
            )
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
        }
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    // ---- Categories & Templates ----

    pub async fn list_task_categories(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_categories ORDER BY name ASC, id ASC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn create_task_category(&self, name: &str) -> AppResult<Value> {
        let nkey = normalize_key(name);
        let row = sqlx::query(
            "INSERT INTO task_categories (name, nkey) VALUES ($1, $2)
             ON CONFLICT (nkey) DO UPDATE SET name = EXCLUDED.name, updated_at = now()
             RETURNING *",
        )
        .bind(name.trim())
        .bind(nkey)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn rename_task_category(&self, id: i64, name: &str) -> AppResult<Option<Value>> {
        let nkey = normalize_key(name);
        let row = sqlx::query(
            "UPDATE task_categories SET name = $2, nkey = $3, updated_at = now() WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(name.trim())
        .bind(nkey)
        .fetch_optional(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn delete_task_category(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_categories WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_task_templates(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_templates ORDER BY updated_at DESC, id DESC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_task_template(
        &self,
        name: &str,
        description: &str,
        goal: &str,
        remark: &str,
        category_id: Option<i64>,
        intercept_rules: Value,
        worker_count: i32,
    ) -> AppResult<Value> {
        let nkey = normalize_key(name);
        let row = sqlx::query(
            "INSERT INTO task_templates (name, nkey, description, goal, remark, category_id, intercept_rules, worker_count)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (nkey) DO UPDATE SET description = EXCLUDED.description, goal = EXCLUDED.goal, remark = EXCLUDED.remark, updated_at = now()
             RETURNING *",
        )
        .bind(name.trim())
        .bind(nkey)
        .bind(description)
        .bind(goal)
        .bind(remark)
        .bind(category_id)
        .bind(intercept_rules)
        .bind(worker_count.max(0))
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn delete_task_template(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_templates WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // ---- Scope, Constraints & Exploration Graph ----

    pub async fn get_task_exploration_id(&self, task_id: i64) -> AppResult<Option<i64>> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT exploration_id FROM tasks WHERE id = $1 AND deleted_at IS NULL")
                .bind(task_id)
                .fetch_optional(self.pool())
                .await
                .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(|r| r.0))
    }

    pub async fn list_task_scope(&self, task_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_scope WHERE task_id = $1 ORDER BY id ASC")
            .bind(task_id)
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn add_task_scope_item(
        &self,
        task_id: i64,
        kind: &str,
        domain: Option<&str>,
        value: Option<&str>,
        source: &str,
        reason: Option<&str>,
    ) -> AppResult<Value> {
        if !VALID_SCOPE_KINDS.contains(&kind) {
            return Err(AppError::BadRequest(format!("invalid scope kind '{kind}'")));
        }
        let src = match source {
            "auto" | "agent" | "manual" => source,
            _ => "manual",
        };
        let row = sqlx::query(
            "INSERT INTO task_scope (task_id, kind, domain, value, source, reason)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING *",
        )
        .bind(task_id)
        .bind(kind)
        .bind(domain)
        .bind(value)
        .bind(src)
        .bind(reason)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn delete_task_scope_item(&self, task_id: i64, sid: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_scope WHERE task_id = $1 AND id = $2")
            .bind(task_id)
            .bind(sid)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_constraints(&self, exploration_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM task_constraints WHERE exploration_id = $1 ORDER BY id ASC",
        )
        .bind(exploration_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn add_constraint(
        &self,
        exploration_id: i64,
        kind: &str,
        text: &str,
        origin: &str,
    ) -> AppResult<Value> {
        if !matches!(kind, "allow" | "deny") {
            return Err(AppError::BadRequest("constraint kind must be allow or deny".into()));
        }
        let row = sqlx::query(
            "INSERT INTO task_constraints (exploration_id, kind, text, origin) VALUES ($1, $2, $3, $4) RETURNING *",
        )
        .bind(exploration_id)
        .bind(kind)
        .bind(text)
        .bind(origin)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn delete_constraint(&self, exploration_id: i64, cid: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_constraints WHERE exploration_id = $1 AND id = $2")
            .bind(exploration_id)
            .bind(cid)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn insert_exploration_node(
        &self,
        exploration_id: i64,
        kind: &str,
        payload: Value,
        state: &str,
        priority: i32,
        origin: &str,
    ) -> AppResult<Value> {
        if !validate_node_state(kind, state) {
            return Err(AppError::BadRequest(format!(
                "invalid exploration node state '{state}' for kind '{kind}'"
            )));
        }
        let row = sqlx::query(
            "INSERT INTO exploration_nodes (exploration_id, kind, payload, state, priority, origin)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
        )
        .bind(exploration_id)
        .bind(kind)
        .bind(payload)
        .bind(state)
        .bind(priority)
        .bind(origin)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn update_exploration_node_state(
        &self,
        exploration_id: i64,
        node_id: i64,
        kind: &str,
        new_state: &str,
        reason: Option<&str>,
    ) -> AppResult<Option<Value>> {
        if !validate_node_state(kind, new_state) {
            return Err(AppError::BadRequest(format!(
                "invalid state '{new_state}' for kind '{kind}'"
            )));
        }
        let row = sqlx::query(
            "UPDATE exploration_nodes SET
                state = $3,
                blocked_reason = CASE WHEN $3 = 'blocked' THEN $4 ELSE blocked_reason END,
                delete_reason = CASE WHEN $3 = 'deleted' THEN $4 ELSE delete_reason END,
                completed_at = CASE WHEN $3 IN ('done','met','confirmed','abandoned') THEN COALESCE(completed_at, now()) ELSE completed_at END,
                content_version = content_version + 1,
                updated_at = now()
             WHERE id = $1 AND exploration_id = $2
             RETURNING *",
        )
        .bind(node_id)
        .bind(exploration_id)
        .bind(new_state)
        .bind(reason)
        .fetch_optional(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn get_exploration_graph(&self, exploration_id: i64) -> AppResult<Value> {
        let nodes = sqlx::query(
            "SELECT * FROM exploration_nodes WHERE exploration_id = $1 ORDER BY id ASC LIMIT 1000",
        )
        .bind(exploration_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let edges = sqlx::query(
            "SELECT * FROM exploration_edges WHERE exploration_id = $1 ORDER BY created_at ASC LIMIT 2000",
        )
        .bind(exploration_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(json!({
            "exploration_id": exploration_id,
            "nodes": nodes.into_iter().map(row_to_json).collect::<Vec<_>>(),
            "edges": edges.into_iter().map(row_to_json).collect::<Vec<_>>(),
        }))
    }

    pub async fn list_exploration_nodes(
        &self,
        exploration_id: i64,
        kind: Option<&str>,
        limit: i64,
    ) -> AppResult<Vec<Value>> {
        let rows = if let Some(k) = kind.filter(|s| !s.is_empty()) {
            sqlx::query(
                "SELECT * FROM exploration_nodes WHERE exploration_id = $1 AND kind = $2 ORDER BY priority DESC, id DESC LIMIT $3",
            )
            .bind(exploration_id)
            .bind(k)
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
        } else {
            sqlx::query(
                "SELECT * FROM exploration_nodes WHERE exploration_id = $1 ORDER BY priority DESC, id DESC LIMIT $2",
            )
            .bind(exploration_id)
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
        }
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_activity_entry(
        &self,
        exploration_id: i64,
        node_id: Option<i64>,
        worker: &str,
        kind: &str,
        tool: Option<&str>,
        summary: &str,
        detail: &str,
        input_tokens: Option<i32>,
        output_tokens: Option<i32>,
        is_error: bool,
    ) -> AppResult<i64> {
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO activity (exploration_id, node_id, worker, kind, tool, is_error, summary, detail, input_tokens, output_tokens)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
        )
        .bind(exploration_id)
        .bind(node_id)
        .bind(worker)
        .bind(kind)
        .bind(tool)
        .bind(is_error)
        .bind(summary)
        .bind(detail)
        .bind(input_tokens)
        .bind(output_tokens)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.0)
    }

    pub async fn list_activity(
        &self,
        exploration_id: Option<i64>,
        limit: i64,
    ) -> AppResult<Vec<Value>> {
        let rows = if let Some(eid) = exploration_id {
            sqlx::query("SELECT * FROM activity WHERE exploration_id = $1 ORDER BY id DESC LIMIT $2")
                .bind(eid)
                .bind(limit.clamp(1, 500))
                .fetch_all(self.pool())
                .await
        } else {
            sqlx::query("SELECT * FROM activity ORDER BY id DESC LIMIT $1")
                .bind(limit.clamp(1, 500))
                .fetch_all(self.pool())
                .await
        }
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_task_archives(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_archives ORDER BY requested_at DESC, id DESC LIMIT 200")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn queue_task_archive(&self, task_id: i64, state: &str) -> AppResult<Value> {
        let row = sqlx::query(
            "INSERT INTO task_archives (task_id, state, phase, progress, requested_at)
             VALUES ($1, $2, 'queued', 0, now())
             ON CONFLICT (task_id) DO UPDATE SET state = EXCLUDED.state, phase = 'queued', error = '', requested_at = now(), updated_at = now()
             RETURNING *",
        )
        .bind(task_id)
        .bind(state)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn list_task_llm_chain(&self, task_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT tlp.*, lp.name, lp.format, lp.model, lp.api_key_hint
             FROM task_llm_profiles tlp
             JOIN llm_profiles lp ON lp.id = tlp.profile_id
             WHERE tlp.task_id = $1
             ORDER BY tlp.position ASC",
        )
        .bind(task_id)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn replace_task_llm_chain(&self, task_id: i64, profile_ids: &[i64]) -> AppResult<()> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        sqlx::query("DELETE FROM task_llm_profiles WHERE task_id = $1")
            .bind(task_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        for (idx, pid) in profile_ids.iter().enumerate() {
            sqlx::query(
                "INSERT INTO task_llm_profiles (task_id, profile_id, position, status) VALUES ($1, $2, $3, 'ready')",
            )
            .bind(task_id)
            .bind(*pid)
            .bind(idx as i32)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        }
        let first = profile_ids.first().copied();
        sqlx::query(
            "UPDATE tasks SET llm_profile_id = $2, active_llm_profile_id = $2, llm_chain_revision = llm_chain_revision + 1, updated_at = now() WHERE id = $1",
        )
        .bind(task_id)
        .bind(first)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        tx.commit()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub async fn attach_task_asset(
        &self,
        task_id: i64,
        asset_id: i64,
        source: &str,
        summary: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO task_asset_links (task_id, asset_id, source, source_summary)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (task_id, asset_id) DO UPDATE SET source = EXCLUDED.source, source_summary = EXCLUDED.source_summary, updated_at = now()",
        )
        .bind(task_id)
        .bind(asset_id)
        .bind(source)
        .bind(summary)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub async fn detach_task_asset(&self, task_id: i64, asset_id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_asset_links WHERE task_id = $1 AND asset_id = $2")
            .bind(task_id)
            .bind(asset_id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn task_coverage_summary(&self, task_id: i64) -> AppResult<Value> {
        let total_assets: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM task_asset_links WHERE task_id = $1",
        )
        .bind(task_id)
        .fetch_one(self.pool())
        .await
        .unwrap_or(0);
        let anchored_assets: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT ea.asset_id)
             FROM exploration_anchors ea
             JOIN exploration_nodes en ON en.id = ea.node_id
             JOIN tasks t ON t.exploration_id = en.exploration_id
             WHERE t.id = $1 AND en.kind = 'fact'",
        )
        .bind(task_id)
        .fetch_one(self.pool())
        .await
        .unwrap_or(0);
        let pct = if total_assets > 0 {
            (anchored_assets as f64 / total_assets as f64) * 100.0
        } else {
            0.0
        };
        Ok(json!({
            "task_id": task_id,
            "total_assets": total_assets,
            "tested_assets": anchored_assets,
            "coverage_pct": pct,
        }))
    }

    pub async fn create_main_session(&self, exploration_id: i64) -> AppResult<i32> {
        let next: (i32,) = sqlx::query_as(
            "INSERT INTO main_sessions (exploration_id, seq)
             SELECT $1, COALESCE(MAX(seq), 0) + 1 FROM main_sessions WHERE exploration_id = $1
             RETURNING seq",
        )
        .bind(exploration_id)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(next.0)
    }

    pub async fn list_main_sessions(&self, exploration_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM main_sessions WHERE exploration_id = $1 ORDER BY seq DESC",
        )
        .bind(exploration_id)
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
    fn validates_schema_status_and_node_state_checks() {
        assert_eq!(normalize_task_status("stop"), "done");
        assert_eq!(normalize_task_status("resume"), "running");
        assert!(validate_task_status("running").is_ok());
        assert!(validate_task_status("stopped").is_err());
        assert!(validate_node_state("goal", "met"));
        assert!(!validate_node_state("goal", "done"));
        assert!(validate_node_state("fact", "confirmed"));
        assert!(validate_node_state("finding", "confirmed"));
        assert!(validate_node_state("intent", "paused"));
    }
}
