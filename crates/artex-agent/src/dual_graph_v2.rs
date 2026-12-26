use artex_core::error::{AppError, AppResult};
use artex_db::PgStore;
use async_trait::async_trait;
use norma_rs::{Tool, ToolContext, ToolDef, ToolRegistry};
use serde_json::{Value, json};
use std::sync::Arc;

/// Registers the schema-accurate Dual-Graph & intelligence toolset (`0001_schema.sql`)
/// alongside the legacy `toolset::register_dual_graph_tools` without removing it.
pub fn register_dual_graph_tools_v2(reg: &ToolRegistry, db: PgStore, exploration_id: i64) {
    reg.register(Arc::new(GraphOverviewV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(AddIntentV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordFactV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordFindingV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(ProveGoalV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(InsertAssetsV2 { db: db.clone() }));
    reg.register(Arc::new(AddTaskScopeV2 { db: db.clone() }));
    reg.register(Arc::new(ListUntestedAssetsV2 { db: db.clone() }));
    reg.register(Arc::new(SearchWorkerTracesV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(ListWorkerTracesV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(GetWorkerTraceV2 { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordIntelligenceV2 { db }));
}

struct GraphOverviewV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for GraphOverviewV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "graph_overview".into(),
            description: "Return counts and recent nodes of the current exploration graph.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> AppResult<String> {
        let nodes = self.db.list_exploration_nodes(self.exploration_id, None, 100).await?;
        Ok(serde_json::to_string_pretty(&json!({
            "exploration_id": self.exploration_id,
            "count": nodes.len(),
            "nodes": nodes
        }))?)
    }
}

struct AddIntentV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for AddIntentV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "add_intent".into(),
            description: "Enqueue a new exploration intent node into the frontier.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "priority": { "type": "integer" }
                },
                "required": ["title"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let title = args["title"].as_str().ok_or_else(|| AppError::BadRequest("missing title".into()))?;
        let body = args["body"].as_str().unwrap_or("");
        let priority = args["priority"].as_i64().unwrap_or(0) as i32;
        let payload = json!({ "title": title, "body": body });
        let node = self
            .db
            .insert_exploration_node(self.exploration_id, "intent", payload, "open", priority, "planner")
            .await?;
        Ok(json!({ "intent_id": node["id"], "state": "open" }).to_string())
    }
}

struct RecordFactV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for RecordFactV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_fact".into(),
            description: "Record an observed fact node (state='confirmed') in the exploration graph.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string" }
                },
                "required": ["title", "body"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let title = args["title"].as_str().ok_or_else(|| AppError::BadRequest("missing title".into()))?;
        let body = args["body"].as_str().unwrap_or("");
        let node = self
            .db
            .insert_exploration_node(
                self.exploration_id,
                "fact",
                json!({ "title": title, "body": body }),
                "confirmed",
                0,
                "worker",
            )
            .await?;
        Ok(json!({ "fact_id": node["id"], "state": "confirmed" }).to_string())
    }
}

struct RecordFindingV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for RecordFindingV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_finding".into(),
            description: "Record a verified security finding node and emit an atomic notification event.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "severity": { "type": "string" },
                    "vuln_type": { "type": "string" },
                    "summary": { "type": "string" },
                    "evidence": { "type": "string" }
                },
                "required": ["title", "severity"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let title = args["title"].as_str().ok_or_else(|| AppError::BadRequest("missing title".into()))?;
        let sev = args["severity"].as_str().unwrap_or("medium");
        let vtype = args["vuln_type"].as_str().unwrap_or("generic");
        let summary = args["summary"].as_str().unwrap_or("");
        let evidence = args["evidence"].as_str().unwrap_or("");
        let node = self
            .db
            .insert_exploration_node(
                self.exploration_id,
                "finding",
                json!({ "name": title, "severity": sev, "vulnclass": vtype, "summary": summary }),
                "confirmed",
                0,
                "worker",
            )
            .await?;
        let node_id = node["id"].as_i64();
        let finding = self
            .db
            .record_finding_with_event(
                ctx.task_id,
                node_id,
                vtype,
                title,
                sev,
                summary,
                evidence,
                "worker",
                json!([]),
            )
            .await?;
        Ok(json!({
            "finding_id": finding["id"],
            "finding_node_id": node_id,
            "severity": sev,
            "status": "pending"
        })
        .to_string())
    }
}

struct ProveGoalV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for ProveGoalV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "prove_goal".into(),
            description: "Mark an exploration goal node as met with supporting reason.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "goal_id": { "type": "integer" },
                    "reason": { "type": "string" }
                },
                "required": ["goal_id", "reason"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let gid = args["goal_id"].as_i64().ok_or_else(|| AppError::BadRequest("missing goal_id".into()))?;
        let reason = args["reason"].as_str().unwrap_or("");
        let updated = self
            .db
            .update_exploration_node_state(self.exploration_id, gid, "goal", "met", Some(reason))
            .await?;
        Ok(json!({ "goal_id": gid, "status": "met", "updated": updated.is_some() }).to_string())
    }
}

struct InsertAssetsV2 {
    db: PgStore,
}
#[async_trait]
impl Tool for InsertAssetsV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "insert_assets".into(),
            description: "Upsert discovered domains/subdomains into the global Asset Graph.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "domains": { "type": "array", "items": { "type": "string" } },
                    "asset_type": { "type": "string" }
                },
                "required": ["domains"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let atype = args["asset_type"].as_str().unwrap_or("subdomain");
        let mut ids = Vec::new();
        if let Some(arr) = args["domains"].as_array() {
            for d in arr.iter().filter_map(Value::as_str) {
                if let Ok(id) = self.db.upsert_domain_asset(d, atype, None, ctx.task_id).await {
                    ids.push(id);
                }
            }
        }
        Ok(json!({ "upserted_ids": ids }).to_string())
    }
}

struct AddTaskScopeV2 {
    db: PgStore,
}
#[async_trait]
impl Tool for AddTaskScopeV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "add_task_scope".into(),
            description: "Add an authorized scope entry for the active task.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string" },
                    "domain": { "type": "string" },
                    "value": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["kind"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let task_id = ctx.task_id.ok_or_else(|| AppError::BadRequest("no active task_id".into()))?;
        let kind = args["kind"].as_str().unwrap_or("subdomain");
        let row = self
            .db
            .add_task_scope_item(
                task_id,
                kind,
                args["domain"].as_str(),
                args["value"].as_str(),
                "agent",
                args["reason"].as_str(),
            )
            .await?;
        Ok(row.to_string())
    }
}

struct ListUntestedAssetsV2 {
    db: PgStore,
}
#[async_trait]
impl Tool for ListUntestedAssetsV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "list_untested_assets".into(),
            description: "List assets linked to the current task not yet anchored by a fact node.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, _args: Value) -> AppResult<String> {
        let task_id = ctx.task_id.ok_or_else(|| AppError::BadRequest("no active task_id".into()))?;
        let rows = sqlx::query(
            "SELECT a.id, a.type, a.domain, a.ip, a.url
             FROM task_asset_links l
             JOIN assets a ON a.id = l.asset_id
             WHERE l.task_id = $1
               AND NOT EXISTS (
                   SELECT 1 FROM exploration_anchors ea
                   JOIN exploration_nodes en ON en.id = ea.node_id
                   JOIN tasks t ON t.exploration_id = en.exploration_id
                   WHERE t.id = $1 AND ea.asset_id = a.id AND en.kind = 'fact'
               )
             ORDER BY a.id DESC LIMIT 100",
        )
        .bind(task_id)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let out: Vec<Value> = rows.into_iter().map(artex_db::pg::row_to_json).collect();
        Ok(serde_json::to_string_pretty(&out)?)
    }
}

struct SearchWorkerTracesV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for SearchWorkerTracesV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "search_all_worker_traces".into(),
            description: "Search step activity traces recorded by other workers in this task.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "q": { "type": "string" } },
                "required": ["q"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let q = args["q"].as_str().unwrap_or("");
        let pattern = format!("%{q}%");
        let rows = sqlx::query(
            "SELECT id, node_id, worker, kind, tool, summary FROM activity
             WHERE exploration_id = $1 AND (summary ILIKE $2 OR detail ILIKE $2)
             ORDER BY id DESC LIMIT 50",
        )
        .bind(self.exploration_id)
        .bind(pattern)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let out: Vec<Value> = rows.into_iter().map(artex_db::pg::row_to_json).collect();
        Ok(serde_json::to_string_pretty(&out)?)
    }
}

struct ListWorkerTracesV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for ListWorkerTracesV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "list_worker_traces".into(),
            description: "List worker node traces available in the current exploration.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> AppResult<String> {
        let rows = sqlx::query(
            "SELECT node_id, COUNT(*) AS steps, MAX(id) AS last_id FROM activity
             WHERE exploration_id = $1 AND node_id IS NOT NULL
             GROUP BY node_id ORDER BY last_id DESC LIMIT 50",
        )
        .bind(self.exploration_id)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let out: Vec<Value> = rows.into_iter().map(artex_db::pg::row_to_json).collect();
        Ok(serde_json::to_string_pretty(&out)?)
    }
}

struct GetWorkerTraceV2 {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for GetWorkerTraceV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "get_worker_trace".into(),
            description: "Fetch detailed activity steps for a given worker node_id/intent_id.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "intent_id": { "type": "integer" } },
                "required": ["intent_id"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let nid = args["intent_id"].as_i64().unwrap_or(0);
        let rows = sqlx::query(
            "SELECT id, kind, tool, summary, detail FROM activity
             WHERE exploration_id = $1 AND node_id = $2 ORDER BY id ASC LIMIT 100",
        )
        .bind(self.exploration_id)
        .bind(nid)
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let out: Vec<Value> = rows.into_iter().map(artex_db::pg::row_to_json).collect();
        Ok(serde_json::to_string_pretty(&out)?)
    }
}

struct RecordIntelligenceV2 {
    db: PgStore,
}
#[async_trait]
impl Tool for RecordIntelligenceV2 {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_intelligence".into(),
            description: "Record task intelligence (credential, lead, sensitive_data) with fingerprint deduplication.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string" },
                    "title": { "type": "string" },
                    "content": { "type": "string" },
                    "evidence": { "type": "string" },
                    "confidence": { "type": "string" }
                },
                "required": ["title", "content"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let task_id = ctx.task_id.ok_or_else(|| AppError::BadRequest("no active task_id".into()))?;
        let kind = args["kind"].as_str().unwrap_or("lead");
        let title = args["title"].as_str().unwrap_or("");
        let content = args["content"].as_str().unwrap_or("");
        let evidence = args["evidence"].as_str().unwrap_or("");
        let confidence = args["confidence"].as_str().unwrap_or("observed");
        let row = self
            .db
            .upsert_intelligence_v2(
                task_id,
                None,
                kind,
                title,
                content,
                evidence,
                confidence,
                "unverified",
                "worker",
                json!([]),
            )
            .await?;
        Ok(json!({ "intel_id": row["id"], "kind": row["kind"] }).to_string())
    }
}

#[cfg(test)]
mod tests {
    use artex_db::PG_SCHEMA_SQL;

    #[test]
    fn dual_graph_v2_matches_embedded_schema_columns() {
        assert!(PG_SCHEMA_SQL.contains("payload        JSONB NOT NULL DEFAULT '{}'"));
        assert!(PG_SCHEMA_SQL.contains("kind='goal'    AND state IN ('open','met','abandoned')"));
        assert!(PG_SCHEMA_SQL.contains("kind='fact'    AND state IN ('confirmed','dismissed','origin')"));
        assert!(PG_SCHEMA_SQL.contains("kind='finding' AND state IN ('confirmed','dismissed')"));
        assert!(PG_SCHEMA_SQL.contains("fingerprint TEXT NOT NULL"));
    }
}
