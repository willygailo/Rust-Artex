use crate::engine::StreamEvent;
use artex_db::PgStore;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerEvent {
    pub kind: String, // finding | goal_met | task_timeout | tool_call | task_create | interval
    pub task_id: Option<i64>,
    pub tool_name: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerRule {
    pub id: i64,
    pub agent_key: String,
    pub enabled: bool,
    pub interval_sec: i32,
    pub on_finding: bool,
    pub on_goal_met: bool,
    pub on_task_timeout: bool,
    pub on_tool_call: bool,
    pub on_task_create: bool,
    pub tool_names: String,
}

pub fn trigger_matches(rule: &TriggerRule, ev: &TriggerEvent) -> bool {
    if !rule.enabled {
        return false;
    }
    match ev.kind.as_str() {
        "finding" => rule.on_finding,
        "goal_met" => rule.on_goal_met,
        "task_timeout" => rule.on_task_timeout,
        "task_create" => rule.on_task_create,
        "tool_call" => {
            if !rule.on_tool_call {
                return false;
            }
            if rule.tool_names.trim().is_empty() {
                return true;
            }
            let Some(tn) = ev.tool_name.as_deref() else {
                return false;
            };
            rule.tool_names
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case(tn))
        }
        "interval" => rule.interval_sec > 0,
        _ => false,
    }
}

pub fn interval_is_due(interval_sec: i32, last_fire: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    if interval_sec <= 0 {
        return false;
    }
    match last_fire {
        None => true,
        Some(prev) => (now - prev).num_seconds() >= i64::from(interval_sec),
    }
}

/// Spawns a background interval trigger poller updating `agent_triggers.last_fire`.
pub fn spawn_trigger_runner(
    db: PgStore,
    events: broadcast::Sender<StreamEvent>,
    cancel: CancellationToken,
    poll_interval: Duration,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(poll_interval.max(Duration::from_secs(15)));
        info!("trigger runner started");
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    info!("trigger runner stopped");
                    break;
                }
                _ = ticker.tick() => {
                    if let Err(e) = poll_interval_triggers_once(&db, &events, Utc::now()).await {
                        warn!(error = %e, "trigger poll failed");
                    }
                }
            }
        }
    });
}

async fn poll_interval_triggers_once(
    db: &PgStore,
    events: &broadcast::Sender<StreamEvent>,
    now: DateTime<Utc>,
) -> Result<usize, String> {
    let rows = sqlx::query(
        "SELECT id, agent_key, interval_sec, last_fire FROM agent_triggers WHERE enabled = true AND interval_sec > 0",
    )
    .fetch_all(db.pool())
    .await
    .map_err(|e| e.to_string())?;

    let mut fired = 0usize;
    for r in rows {
        let v = artex_db::pg::row_to_json(r);
        let id = v["id"].as_i64().unwrap_or(0);
        let agent_key = v["agent_key"].as_str().unwrap_or("");
        let interval_sec = v["interval_sec"].as_i64().unwrap_or(0) as i32;
        let last_fire = v["last_fire"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));
        if interval_is_due(interval_sec, last_fire, now) {
            let _ = sqlx::query("UPDATE agent_triggers SET last_fire = now(), updated_at = now() WHERE id = $1")
                .bind(id)
                .execute(db.pool())
                .await;
            let _ = events.send(StreamEvent {
                kind: "agent_trigger_fired".into(),
                task_id: None,
                ts: now.to_rfc3339(),
                payload: json!({ "trigger_id": id, "agent_key": agent_key, "kind": "interval" }),
            });
            fired += 1;
        }
    }
    Ok(fired)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_trigger_events_and_interval_due() {
        let rule = TriggerRule {
            id: 1,
            agent_key: "reporter".into(),
            enabled: true,
            interval_sec: 60,
            on_finding: true,
            on_goal_met: false,
            on_task_timeout: false,
            on_tool_call: true,
            on_task_create: false,
            tool_names: "bash, webfetch".into(),
        };
        assert!(trigger_matches(&rule, &TriggerEvent {
            kind: "finding".into(), task_id: Some(1), tool_name: None, summary: "sqli".into()
        }));
        assert!(trigger_matches(&rule, &TriggerEvent {
            kind: "tool_call".into(), task_id: Some(1), tool_name: Some("bash".into()), summary: "ok".into()
        }));
        assert!(!trigger_matches(&rule, &TriggerEvent {
            kind: "tool_call".into(), task_id: Some(1), tool_name: Some("ls".into()), summary: "no".into()
        }));
        let now = Utc::now();
        assert!(interval_is_due(60, None, now));
        assert!(!interval_is_due(60, Some(now - chrono::Duration::seconds(30)), now));
        assert!(interval_is_due(60, Some(now - chrono::Duration::seconds(65)), now));
    }
}
