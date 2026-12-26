use crate::state::AppState;
use artex_db::{PG_SCHEMA_SQL, SQLITE_TRAFFIC_SCHEMA_SQL};
use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Extracts table names declared via `CREATE TABLE IF NOT EXISTS <name>` in embedded SQL.
pub fn expected_tables_from_sql(sql: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in sql.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("CREATE TABLE IF NOT EXISTS ")
            && let Some(name) = rest.split_whitespace().next()
        {
            out.insert(name.trim_matches('(').to_string());
        }
    }
    out
}

pub async fn schema_health(State(state): State<AppState>) -> Json<Value> {
    let expected_pg = expected_tables_from_sql(PG_SCHEMA_SQL);
    let expected_sq = expected_tables_from_sql(SQLITE_TRAFFIC_SCHEMA_SQL);

    let actual_sq: BTreeSet<String> = state
        .engine
        .traffic
        .table_names()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let missing_sq: Vec<String> = expected_sq.difference(&actual_sq).cloned().collect();

    let (pg_connected, pg_present, pg_missing) = match &state.engine.pg {
        Some(pg) => match pg.schema_table_names().await {
            Ok(list) => {
                let actual: BTreeSet<String> = list.into_iter().collect();
                let missing: Vec<String> = expected_pg.difference(&actual).cloned().collect();
                (true, actual.len(), missing)
            }
            Err(_) => (false, 0, expected_pg.iter().cloned().collect()),
        },
        None => (false, 0, vec![]),
    };

    Json(json!({
        "ok": missing_sq.is_empty() && (!pg_connected || pg_missing.is_empty()),
        "postgres": {
            "connected": pg_connected,
            "expected_tables": expected_pg.len(),
            "present_tables": pg_present,
            "missing_tables": pg_missing,
        },
        "sqlite_traffic": {
            "expected_tables": expected_sq.len(),
            "present_tables": actual_sq.len(),
            "missing_tables": missing_sq,
        },
        "legacy_compat_notes": [
            "mcp_v2 writes exact mcp_audit_log (tool, args, ok, result, remote_addr, duration_ms)",
            "findings v2 uses exact findings (vulnclass, name, evidence, remark, report)",
            "dual_graph_v2 uses exact exploration_nodes.payload and CHECK states",
            "control_task normalizes 'stop' -> 'done' via pg_tasks::set_task_status_checked",
            "pg_ops::insert_server_log_v2 writes exact server_logs (level, tag, text)"
        ]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_63_pg_and_5_sqlite_tables() {
        assert_eq!(expected_tables_from_sql(PG_SCHEMA_SQL).len(), 63);
        assert_eq!(expected_tables_from_sql(SQLITE_TRAFFIC_SCHEMA_SQL).len(), 5);
    }
}
