use artex_db::PgStore;
use artex_notify::{ChannelConfig, NotifyEvent, dispatch, event_matches_filter};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Exponential retry backoff (in seconds) capped at 1 hour.
pub fn retry_backoff_secs(attempts: i32) -> i64 {
    let shift = attempts.clamp(0, 6) as u32;
    (15i64.saturating_mul(1i64 << shift)).min(3600)
}

/// Spawns the outbox worker draining `notification_events` into `notification_deliveries`
/// and dispatching due deliveries via `artex-notify`.
pub fn spawn_notify_dispatcher(db: PgStore, cancel: CancellationToken, interval: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval.max(Duration::from_secs(5)));
        info!("notification dispatcher started");
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    info!("notification dispatcher stopped");
                    break;
                }
                _ = ticker.tick() => {
                    if let Err(e) = fan_out_events(&db).await {
                        warn!(error = %e, "notify fan-out error");
                    }
                    if let Err(e) = deliver_due(&db).await {
                        warn!(error = %e, "notify delivery error");
                    }
                }
            }
        }
    });
}

async fn fan_out_events(db: &PgStore) -> Result<usize, String> {
    let events = sqlx::query(
        "SELECT id, kind, finding_id, snapshot FROM notification_events WHERE fanned_out = false ORDER BY id ASC LIMIT 50",
    )
    .fetch_all(db.pool())
    .await
    .map_err(|e| e.to_string())?;
    if events.is_empty() {
        return Ok(0);
    }

    let channels = sqlx::query(
        "SELECT id, name, kind, enabled, config, filter FROM notification_channels WHERE enabled = true",
    )
    .fetch_all(db.pool())
    .await
    .map_err(|e| e.to_string())?;
    let ch_rows: Vec<Value> = channels.into_iter().map(artex_db::pg::row_to_json).collect();

    let mut queued = 0usize;
    for ev_row in events {
        let ev_v = artex_db::pg::row_to_json(ev_row);
        let eid = ev_v["id"].as_i64().unwrap_or(0);
        let ev_kind = ev_v["kind"].as_str().unwrap_or("finding_created");
        let snap = &ev_v["snapshot"];
        let notify_ev = NotifyEvent {
            event_type: ev_kind.to_string(),
            severity: snap["severity"].as_str().map(String::from),
            task_id: snap["task_id"].as_i64(),
            title: snap["name"]
                .as_str()
                .or_else(|| snap["title"].as_str())
                .unwrap_or("Finding notification")
                .to_string(),
            summary: snap["summary"].as_str().unwrap_or("").to_string(),
            fields: BTreeMap::new(),
            timestamp: chrono::Utc::now().to_rfc3339(),
        };

        for ch in &ch_rows {
            let cid = ch["id"].as_i64().unwrap_or(0);
            let min_sev = ch["filter"]["min_severity"].as_str().map(String::from);
            let cfg = ChannelConfig {
                kind: ch["kind"].as_str().unwrap_or("").to_string(),
                name: ch["name"].as_str().unwrap_or("").to_string(),
                enabled: true,
                config: ch["config"].clone(),
                event_filter: vec![],
                min_severity: min_sev,
            };
            if event_matches_filter(&cfg, &notify_ev) {
                let _ = sqlx::query(
                    "INSERT INTO notification_deliveries (event_id, channel_id, state) VALUES ($1, $2, 'pending')",
                )
                .bind(eid)
                .bind(cid)
                .execute(db.pool())
                .await;
                queued += 1;
            }
        }
        let _ = sqlx::query("UPDATE notification_events SET fanned_out = true WHERE id = $1")
            .bind(eid)
            .execute(db.pool())
            .await;
    }
    Ok(queued)
}

async fn deliver_due(db: &PgStore) -> Result<usize, String> {
    let due = sqlx::query(
        "SELECT d.id, d.attempts, e.kind AS event_kind, e.snapshot,
                c.name AS ch_name, c.kind AS ch_kind, c.config AS ch_config, c.enabled AS ch_enabled
         FROM notification_deliveries d
         JOIN notification_events e ON e.id = d.event_id
         JOIN notification_channels c ON c.id = d.channel_id
         WHERE d.state = 'pending' AND d.next_attempt_at <= now()
         ORDER BY d.id ASC LIMIT 20",
    )
    .fetch_all(db.pool())
    .await
    .map_err(|e| e.to_string())?;

    let mut sent = 0usize;
    for row in due {
        let v = artex_db::pg::row_to_json(row);
        let did = v["id"].as_i64().unwrap_or(0);
        let attempts = v["attempts"].as_i64().unwrap_or(0) as i32;
        if v["ch_enabled"].as_bool() != Some(true) {
            let _ = sqlx::query("UPDATE notification_deliveries SET state = 'skipped' WHERE id = $1")
                .bind(did)
                .execute(db.pool())
                .await;
            continue;
        }
        let snap = &v["snapshot"];
        let ev = NotifyEvent {
            event_type: v["event_kind"].as_str().unwrap_or("finding_created").to_string(),
            severity: snap["severity"].as_str().map(String::from),
            task_id: snap["task_id"].as_i64(),
            title: snap["name"].as_str().unwrap_or("ARTEX Alert").to_string(),
            summary: snap["summary"].as_str().unwrap_or("").to_string(),
            fields: BTreeMap::new(),
            timestamp: chrono::Utc::now().to_rfc3339(),
        };
        let ch = ChannelConfig {
            kind: v["ch_kind"].as_str().unwrap_or("").to_string(),
            name: v["ch_name"].as_str().unwrap_or("").to_string(),
            enabled: true,
            config: v["ch_config"].clone(),
            event_filter: vec![],
            min_severity: None,
        };
        match dispatch(&ch, &ev).await {
            Ok(()) => {
                let _ = sqlx::query(
                    "UPDATE notification_deliveries SET state = 'sent', attempts = $2, sent_at = now(), last_error = '' WHERE id = $1",
                )
                .bind(did)
                .bind(attempts + 1)
                .execute(db.pool())
                .await;
                sent += 1;
            }
            Err(e) => {
                let next_attempts = attempts + 1;
                if next_attempts >= 5 {
                    let _ = sqlx::query(
                        "UPDATE notification_deliveries SET state = 'failed', attempts = $2, last_error = $3 WHERE id = $1",
                    )
                    .bind(did)
                    .bind(next_attempts)
                    .bind(e.to_string())
                    .execute(db.pool())
                    .await;
                } else {
                    let backoff = retry_backoff_secs(next_attempts);
                    let _ = sqlx::query(
                        "UPDATE notification_deliveries SET state = 'pending', attempts = $2, last_error = $3, next_attempt_at = now() + make_interval(secs => $4::int) WHERE id = $1",
                    )
                    .bind(did)
                    .bind(next_attempts)
                    .bind(e.to_string())
                    .bind(backoff as i32)
                    .execute(db.pool())
                    .await;
                }
            }
        }
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_exponential_backoff() {
        assert_eq!(retry_backoff_secs(0), 15);
        assert_eq!(retry_backoff_secs(1), 30);
        assert_eq!(retry_backoff_secs(2), 60);
        assert_eq!(retry_backoff_secs(10), 960);
    }
}
