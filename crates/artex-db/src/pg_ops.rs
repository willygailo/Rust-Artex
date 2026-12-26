use crate::PgStore;
use crate::pg::row_to_json;
use artex_core::error::{AppError, AppResult};
use serde_json::{Value, json};

impl PgStore {
    // ---- Server Logs (exact schema: level, tag, text) ----

    pub async fn insert_server_log_v2(&self, level: &str, tag: &str, text: &str) -> AppResult<()> {
        sqlx::query("INSERT INTO server_logs (level, tag, text) VALUES ($1, $2, $3)")
            .bind(level)
            .bind(tag)
            .bind(text)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub async fn list_server_logs(&self, limit: i64, before_id: Option<i64>) -> AppResult<Vec<Value>> {
        let rows = if let Some(bid) = before_id {
            sqlx::query("SELECT * FROM server_logs WHERE id < $1 ORDER BY id DESC LIMIT $2")
                .bind(bid)
                .bind(limit.clamp(1, 500))
                .fetch_all(self.pool())
                .await
        } else {
            sqlx::query("SELECT * FROM server_logs ORDER BY id DESC LIMIT $1")
                .bind(limit.clamp(1, 500))
                .fetch_all(self.pool())
                .await
        }
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    // ---- MCP Audit Log & API Tokens (exact schema) ----

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_mcp_audit_v2(
        &self,
        token_id: i64,
        token_name: &str,
        tool: &str,
        args: &str,
        ok: bool,
        result: &str,
        remote_addr: &str,
        duration_ms: i64,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO mcp_audit_log (token_id, token_name, tool, args, ok, result, remote_addr, duration_ms)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(token_id)
        .bind(token_name)
        .bind(tool)
        .bind(args)
        .bind(ok)
        .bind(result)
        .bind(remote_addr)
        .bind(duration_ms)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub async fn list_api_tokens(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT id, name, token_prefix, scopes, company_ids, max_active_tasks, max_tasks_per_hour,
                    expires_at, last_used_at, revoked_at, created_at
             FROM api_tokens ORDER BY id DESC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_api_token(
        &self,
        name: &str,
        token_hash: &str,
        token_prefix: &str,
        scopes: Value,
        company_ids: Value,
        max_active_tasks: i32,
        max_tasks_per_hour: i32,
    ) -> AppResult<Value> {
        let row = sqlx::query(
            "INSERT INTO api_tokens (name, token_hash, token_prefix, scopes, company_ids, max_active_tasks, max_tasks_per_hour)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING id, name, token_prefix, scopes, company_ids, max_active_tasks, max_tasks_per_hour, expires_at, created_at",
        )
        .bind(name)
        .bind(token_hash)
        .bind(token_prefix)
        .bind(scopes)
        .bind(company_ids)
        .bind(max_active_tasks.max(0))
        .bind(max_tasks_per_hour.max(0))
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn revoke_api_token(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn delete_api_token(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM api_tokens WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_mcp_audit(&self, limit: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM mcp_audit_log ORDER BY id DESC LIMIT $1")
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn count_token_tasks_recent(&self, token_id: i64) -> AppResult<(i64, i64)> {
        let active: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM api_token_tasks att
             JOIN tasks t ON t.id = att.task_id
             WHERE att.token_id = $1 AND t.deleted_at IS NULL AND t.status IN ('created','running','paused')",
        )
        .bind(token_id)
        .fetch_one(self.pool())
        .await
        .unwrap_or(0);
        let last_hour: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM api_token_tasks
             WHERE token_id = $1 AND created_at > now() - interval '1 hour'",
        )
        .bind(token_id)
        .fetch_one(self.pool())
        .await
        .unwrap_or(0);
        Ok((active, last_hour))
    }

    pub async fn record_token_task(&self, token_id: i64, task_id: i64) -> AppResult<()> {
        let _ = sqlx::query(
            "INSERT INTO api_token_tasks (token_id, task_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(token_id)
        .bind(task_id)
        .execute(self.pool())
        .await;
        Ok(())
    }

    // ---- LLM Profiles (redacted API key) ----

    pub async fn list_llm_profiles_redacted(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT id, name, format, base_url, proxy, model, api_key_hint, rate_per_second, rate_per_minute,
                    context_window_k, reasoning_effort, thinking_type, is_default, priority, pool_exclude,
                    streaming, max_tokens, max_tokens_field, session_header_key,
                    retry_connect_attempts, retry_connect_interval_ms, retry_empty_attempts,
                    retry_empty_interval_ms, retry_stream_attempts, retry_stream_interval_ms,
                    created_at, updated_at
             FROM llm_profiles ORDER BY is_default DESC, priority DESC, id ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn delete_llm_profile(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM llm_profiles WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn activate_llm_profile(&self, id: i64) -> AppResult<bool> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        sqlx::query("UPDATE llm_profiles SET is_default = false WHERE is_default")
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        let res = sqlx::query("UPDATE llm_profiles SET is_default = true WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        tx.commit()
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // ---- Schedules ----

    pub async fn list_task_schedules(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_schedules ORDER BY id DESC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn get_task_schedule(&self, id: i64) -> AppResult<Option<Value>> {
        let row = sqlx::query("SELECT * FROM task_schedules WHERE id = $1")
            .bind(id)
            .fetch_optional(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_json))
    }

    pub async fn delete_task_schedule(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query("DELETE FROM task_schedules WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn set_task_schedule_enabled(&self, id: i64, enabled: bool, status: &str) -> AppResult<bool> {
        let res = sqlx::query(
            "UPDATE task_schedules SET enabled = $2, status = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(enabled)
        .bind(status)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn record_schedule_history(
        &self,
        schedule_id: i64,
        task_id: Option<i64>,
        action: &str,
        success: bool,
        message: &str,
    ) -> AppResult<()> {
        let _ = sqlx::query(
            "INSERT INTO task_schedule_history (schedule_id, task_id, action, success, message)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(schedule_id)
        .bind(task_id)
        .bind(action)
        .bind(success)
        .bind(message)
        .execute(self.pool())
        .await;
        Ok(())
    }

    // ---- Notifications ----

    pub async fn list_notification_channels(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM notification_channels ORDER BY id DESC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let mut v = row_to_json(r);
                if let Some(cfg) = v.get_mut("config") {
                    *cfg = redact_notify_json(cfg.clone());
                }
                v
            })
            .collect())
    }

    pub async fn list_notification_deliveries(&self, limit: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM notification_deliveries ORDER BY id DESC LIMIT $1",
        )
        .bind(limit.clamp(1, 500))
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn retry_notification_delivery(&self, id: i64) -> AppResult<bool> {
        let res = sqlx::query(
            "UPDATE notification_deliveries SET state = 'pending', next_attempt_at = now(), last_error = '' WHERE id = $1",
        )
        .bind(id)
        .execute(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // ---- Conversations & Agents & Tools & Intercept & MCP Servers ----

    pub async fn list_conversations(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM conversations ORDER BY pinned_at DESC NULLS LAST, updated_at DESC, id DESC LIMIT 200",
        )
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn create_conversation(
        &self,
        agent_key: &str,
        title: &str,
        llm_profile_id: Option<i64>,
    ) -> AppResult<Value> {
        let row = sqlx::query(
            "INSERT INTO conversations (agent_key, title, llm_profile_id) VALUES ($1, $2, $3) RETURNING *",
        )
        .bind(agent_key)
        .bind(title)
        .bind(llm_profile_id)
        .fetch_one(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row_to_json(row))
    }

    pub async fn list_conversation_messages(&self, conv_id: i64, limit: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT * FROM conversation_activities WHERE conversation_id = $1 ORDER BY id ASC LIMIT $2",
        )
        .bind(conv_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_db_agents(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM agents ORDER BY builtin DESC, key ASC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_db_tools(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM tools ORDER BY system DESC, key ASC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_mcp_servers(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM mcp_servers ORDER BY id ASC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_intercept_rules_db(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM intercept_rules ORDER BY priority DESC, id ASC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_asset_intercept_rules_db(&self) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM asset_intercept_rules ORDER BY id DESC")
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_task_intercept_rules_db(&self, task_id: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM task_intercept_rules WHERE task_id = $1 ORDER BY id DESC")
            .bind(task_id)
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn list_intercept_history(&self, limit: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query("SELECT * FROM intercept_pending ORDER BY id DESC LIMIT $1")
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn token_usage_daily(&self, days: i64) -> AppResult<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT date_trunc('day', created_at)::text AS day,
                    COALESCE(SUM(input_tokens), 0)::bigint AS input_tokens,
                    COALESCE(SUM(output_tokens), 0)::bigint AS output_tokens,
                    COALESCE(SUM(cache_read_tokens), 0)::bigint AS cache_read_tokens
             FROM activity
             WHERE created_at >= now() - make_interval(days => $1::int)
             GROUP BY 1 ORDER BY 1 DESC",
        )
        .bind(days.clamp(1, 365) as i32)
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_json).collect())
    }

    pub async fn schema_table_names(&self) -> AppResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }
}

fn redact_notify_json(mut val: Value) -> Value {
    if let Some(obj) = val.as_object_mut() {
        for key in ["secret", "token", "bot_token", "password", "auth_header", "webhook_secret"] {
            if let Some(v) = obj.get_mut(key)
                && let Some(s) = v.as_str()
                && !s.is_empty()
            {
                *v = json!(artex_core::config::redact_secret(s));
            }
        }
    }
    val
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_notification_secrets() {
        let out = redact_notify_json(json!({ "webhook": "https://x", "secret": "SUPERSECRET1234" }));
        assert_eq!(out["secret"], "SU***34");
        assert_eq!(out["webhook"], "https://x");
    }
}
