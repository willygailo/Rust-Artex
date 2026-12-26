use chrono::{DateTime, Utc};
use cron::Schedule;
use std::str::FromStr;

/// Parses a 6-field or 7-field cron expression (prepending `0 ` for standard 5-field expressions).
pub fn parse_cron(expr: &str) -> Result<Schedule, String> {
    let trimmed = expr.trim();
    let normalized = if trimmed.split_whitespace().count() == 5 {
        format!("0 {trimmed}")
    } else {
        trimmed.to_string()
    };
    Schedule::from_str(&normalized).map_err(|e| format!("invalid cron '{expr}': {e}"))
}

pub fn next_run_after(expr: &str, after: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, String> {
    let sched = parse_cron(expr)?;
    Ok(sched.after(&after).next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_5_and_6_field_cron() {
        let now = Utc::now();
        let next5 = next_run_after("*/15 * * * *", now).expect("5-field");
        assert!(next5.is_some_and(|t| t > now));
        let next6 = next_run_after("0 30 2 * * *", now).expect("6-field");
        assert!(next6.is_some_and(|t| t > now));
        assert!(parse_cron("not a cron").is_err());
    }
}
