use artex_core::error::{AppError, AppResult};
use artex_db::PgStore;
use async_trait::async_trait;
use norma_rs::{Tool, ToolContext, ToolDef, ToolRegistry};
use serde_json::{Value, json};
use std::sync::Arc;

/// Registers ARTEX's Dual-Graph & worker-trace exchange tools into a `norma-rs` registry.
pub fn register_dual_graph_tools(reg: &ToolRegistry, db: PgStore, exploration_id: i64) {
    reg.register(Arc::new(GraphOverviewTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(AddIntentTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordFactTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordFindingTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(ProveGoalTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(InsertAssetsTool { db: db.clone() }));
    reg.register(Arc::new(SearchWorkerTracesTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(ListWorkerTracesTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(GetWorkerTraceTool { db: db.clone(), exploration_id }));
    reg.register(Arc::new(RecordIntelligenceTool { db }));
}

struct GraphOverviewTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for GraphOverviewTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "graph_overview".into(),
            description: "Return counts and recent nodes of the current exploration graph.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> AppResult<String> {
        let rows = self
            .db
            .query_json_rows(
                "SELECT id, kind, title, state, priority FROM exploration_nodes WHERE exploration_id = $1 ORDER BY id DESC LIMIT 100",
                vec![self.exploration_id.to_string()],
            )
            .await
            .unwrap_or_default();
        Ok(serde_json::to_string_pretty(&json!({ "exploration_id": self.exploration_id, "nodes": rows }))?)
    }
}

struct AddIntentTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for AddIntentTool {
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
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO exploration_nodes (exploration_id, kind, state, title, body, priority)
             VALUES ($1, 'intent', 'open', $2, $3, $4) RETURNING id",
        )
        .bind(self.exploration_id)
        .bind(title)
        .bind(body)
        .bind(priority)
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(json!({ "intent_id": row.0, "state": "open" }).to_string())
    }
}

struct RecordFactTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for RecordFactTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_fact".into(),
            description: "Record an observed fact node in the exploration graph.".into(),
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
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO exploration_nodes (exploration_id, kind, state, title, body)
             VALUES ($1, 'fact', 'done', $2, $3) RETURNING id",
        )
        .bind(self.exploration_id)
        .bind(title)
        .bind(body)
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(json!({ "fact_id": row.0 }).to_string())
    }
}

struct RecordFindingTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for RecordFindingTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_finding".into(),
            description: "Record a verified security finding node with severity and evidence.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "severity": { "type": "string" },
                    "vuln_type": { "type": "string" },
                    "summary": { "type": "string" }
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
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO exploration_nodes (exploration_id, kind, state, title, body)
             VALUES ($1, 'finding', 'done', $2, $3) RETURNING id",
        )
        .bind(self.exploration_id)
        .bind(title)
        .bind(summary)
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        let _ = sqlx::query(
            "INSERT INTO findings (task_id, node_id, title, severity, vuln_type, summary, status)
             VALUES ($1, $2, $3, $4, $5, $6, 'open')",
        )
        .bind(ctx.task_id)
        .bind(row.0)
        .bind(title)
        .bind(sev)
        .bind(vtype)
        .bind(summary)
        .execute(self.db.pool())
        .await;
        Ok(json!({ "finding_node_id": row.0, "severity": sev }).to_string())
    }
}

struct ProveGoalTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for ProveGoalTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "prove_goal".into(),
            description: "Mark an exploration goal node as proven with supporting summary.".into(),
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
        sqlx::query(
            "UPDATE exploration_nodes SET state = 'done', body = $3, updated_at = now()
             WHERE id = $1 AND exploration_id = $2 AND kind = 'goal'",
        )
        .bind(gid)
        .bind(self.exploration_id)
        .bind(reason)
        .execute(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(json!({ "goal_id": gid, "status": "proven" }).to_string())
    }
}

struct InsertAssetsTool {
    db: PgStore,
}
#[async_trait]
impl Tool for InsertAssetsTool {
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
            for d in arr.iter().filter_map(|v| v.as_str()) {
                if let Ok(id) = self.db.upsert_domain_asset(d, atype, None, ctx.task_id).await {
                    ids.push(id);
                }
            }
        }
        Ok(json!({ "upserted_ids": ids }).to_string())
    }
}

struct SearchWorkerTracesTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for SearchWorkerTracesTool {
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
        let rows = self
            .db
            .query_json_rows(
                "SELECT seq, intent_id, kind, summary FROM activity
                 WHERE exploration_id = $1 AND (summary ILIKE $2 OR detail ILIKE $2)
                 ORDER BY seq DESC LIMIT 50",
                vec![self.exploration_id.to_string(), pattern],
            )
            .await
            .unwrap_or_default();
        Ok(serde_json::to_string_pretty(&rows)?)
    }
}

struct ListWorkerTracesTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for ListWorkerTracesTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "list_worker_traces".into(),
            description: "List worker intent traces available in the current exploration.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> AppResult<String> {
        let rows = self
            .db
            .query_json_rows(
                "SELECT intent_id, COUNT(*) AS steps, MAX(seq) AS last_seq FROM activity
                 WHERE exploration_id = $1 GROUP BY intent_id ORDER BY last_seq DESC LIMIT 50",
                vec![self.exploration_id.to_string()],
            )
            .await
            .unwrap_or_default();
        Ok(serde_json::to_string_pretty(&rows)?)
    }
}

struct GetWorkerTraceTool {
    db: PgStore,
    exploration_id: i64,
}
#[async_trait]
impl Tool for GetWorkerTraceTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "get_worker_trace".into(),
            description: "Fetch detailed activity steps for a given worker intent_id.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "intent_id": { "type": "integer" } },
                "required": ["intent_id"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let iid = args["intent_id"].as_i64().unwrap_or(0);
        let rows = self
            .db
            .query_json_rows(
                "SELECT seq, kind, summary, detail FROM activity
                 WHERE exploration_id = $1 AND intent_id = $2 ORDER BY seq ASC LIMIT 100",
                vec![self.exploration_id.to_string(), iid.to_string()],
            )
            .await
            .unwrap_or_default();
        Ok(serde_json::to_string_pretty(&rows)?)
    }
}

struct RecordIntelligenceTool {
    db: PgStore,
}
#[async_trait]
impl Tool for RecordIntelligenceTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "record_intelligence".into(),
            description: "Record task intelligence (credentials, sensitive data, clues) with evidence.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "category": { "type": "string" },
                    "title": { "type": "string" },
                    "content": { "type": "string" },
                    "source_evidence": { "type": "string" }
                },
                "required": ["category", "title", "content"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let task_id = ctx.task_id.ok_or_else(|| AppError::BadRequest("no active task_id".into()))?;
        let cat = args["category"].as_str().unwrap_or("clue");
        let title = args["title"].as_str().unwrap_or("");
        let content = args["content"].as_str().unwrap_or("");
        let ev = args["source_evidence"].as_str().unwrap_or("");
        let row: (i64,) = sqlx::query_as(
            "INSERT INTO task_intelligence (task_id, category, title, content, source_evidence, status)
             VALUES ($1, $2, $3, $4, $5, 'unverified') RETURNING id",
        )
        .bind(task_id)
        .bind(cat)
        .bind(title)
        .bind(content)
        .bind(ev)
        .fetch_one(self.db.pool())
        .await
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(json!({ "intel_id": row.0 }).to_string())
    }
}
