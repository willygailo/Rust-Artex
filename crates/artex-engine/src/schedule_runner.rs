use crate::engine::StreamEvent;
use artex_db::PgStore;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveTime, Timelike, Utc};
use serde_json::json;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Pure calendar-window matcher for `task_schedules` (`once` and `weekly` modes).
#[allow(clippy::too_many_arguments)]
pub fn is_within_schedule_window(
    schedule_type: &str,
    run_date: Option<NaiveDate>,
    end_date: Option<NaiveDate>,
    weekdays: &str,
    start_time: NaiveTime,
    end_time: Option<NaiveTime>,
    timezone_mode: &str,
    now_utc: DateTime<Utc>,
) -> bool {
    let (local_date, local_time, iso_weekday) = if timezone_mode == "beijing" {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let dt = now_utc.with_timezone(&offset);
        (dt.date_naive(), dt.time(), dt.weekday().number_from_monday())
    } else {
        let dt = now_utc.naive_utc();
        (dt.date(), dt.time(), dt.weekday().number_from_monday())
    };

    if let Some(ed) = end_date
        && local_date > ed
    {
        return false;
    }

    match schedule_type {
        "once" => {
            if run_date != Some(local_date) {
                return false;
            }
        }
        "weekly" => {
            let allowed = weekdays
                .split(',')
                .filter_map(|s| s.trim().parse::<u32>().ok())
                .any(|d| d == iso_weekday);
            if !allowed {
                return false;
            }
        }
        _ => return false,
    }

    let now_hms = NaiveTime::from_hms_opt(local_time.hour(), local_time.minute(), local_time.second())
        .unwrap_or(local_time);
    match end_time {
        Some(et) if et >= start_time => now_hms >= start_time && now_hms <= et,
        Some(et) => now_hms >= start_time || now_hms <= et,
        None => now_hms >= start_time,
    }
}

/// Spawns the periodic background evaluator for `task_schedules`.
pub fn spawn_schedule_runner(
    db: PgStore,
    events: broadcast::Sender<StreamEvent>,
    cancel: CancellationToken,
    interval: Duration,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval.max(Duration::from_secs(10)));
        info!("schedule runner started");
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    info!("schedule runner stopped");
                    break;
                }
                _ = ticker.tick() => {
                    if let Err(e) = evaluate_schedules_once(&db, &events, Utc::now()).await {
                        warn!(error = %e, "schedule tick failed");
                    }
                }
            }
        }
    });
}

pub async fn evaluate_schedules_once(
    db: &PgStore,
    events: &broadcast::Sender<StreamEvent>,
    now_utc: DateTime<Utc>,
) -> Result<usize, String> {
    let rows = db.list_task_schedules().await.map_err(|e| e.to_string())?;
    let mut transitions = 0usize;
    for s in rows {
        if s["enabled"].as_bool() != Some(true) {
            continue;
        }
        let sid = s["id"].as_i64().unwrap_or(0);
        let stype = s["schedule_type"].as_str().unwrap_or("weekly");
        let tz = s["timezone_mode"].as_str().unwrap_or("beijing");
        let weekdays = s["weekdays"].as_str().unwrap_or("");
        let run_date = s["run_date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let end_date = s["end_date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let start_time = s["start_time"]
            .as_str()
            .and_then(|t| NaiveTime::parse_from_str(t, "%H:%M:%S").or_else(|_| NaiveTime::parse_from_str(t, "%H:%M")).ok())
            .unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
        let end_time = s["end_time"]
            .as_str()
            .and_then(|t| NaiveTime::parse_from_str(t, "%H:%M:%S").or_else(|_| NaiveTime::parse_from_str(t, "%H:%M")).ok());

        let active = is_within_schedule_window(stype, run_date, end_date, weekdays, start_time, end_time, tz, now_utc);
        let current = s["status"].as_str().unwrap_or("waiting");
        let desired = if active { "running" } else { "outside" };
        if current != desired && current != "paused" && current != "completed" {
            let _ = db.set_task_schedule_enabled(sid, true, desired).await;
            let _ = db
                .record_schedule_history(sid, None, desired, true, "window transition")
                .await;
            let _ = events.send(StreamEvent {
                kind: "schedule_transition".into(),
                task_id: None,
                ts: now_utc.to_rfc3339(),
                payload: json!({ "schedule_id": sid, "from": current, "to": desired }),
            });
            transitions += 1;
        }
    }
    Ok(transitions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_weekly_and_once_windows() {
        // 2026-12-28 is Monday (ISO weekday 1); 02:00 UTC == 10:00 Beijing
        let now = DateTime::parse_from_rfc3339("2026-12-28T02:00:00Z").unwrap().with_timezone(&Utc);
        let st = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
        let et = NaiveTime::from_hms_opt(18, 0, 0).unwrap();
        assert!(is_within_schedule_window("weekly", None, None, "1,2,3", st, Some(et), "beijing", now));
        assert!(!is_within_schedule_window("weekly", None, None, "2,3", st, Some(et), "beijing", now));
        let date = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        assert!(is_within_schedule_window("once", Some(date), None, "", st, Some(et), "beijing", now));
    }
}
