use artex_core::config::redact_dsn;
use artex_db::PgStore;
use std::time::Duration;
use tracing::{info, warn};

/// Enforces mandatory PostgreSQL mode while keeping legacy `--allow-no-db` flag parsing intact.
///
/// Even when `--allow-no-db` is passed by an older script, degraded no-DB startup is disallowed
/// so self-hosted Rust-Artex instances always run with a verified PostgreSQL database.
pub fn enforce_mandatory_pg_policy(allow_no_db: bool, require_db: bool) {
    if allow_no_db {
        warn!(
            "--allow-no-db is disabled: PostgreSQL is strictly required for Rust-Artex; continuing in mandatory-DB mode"
        );
    }
    if !require_db {
        warn!(
            "--require-db=false ignored: PostgreSQL is strictly required for Rust-Artex; continuing in mandatory-DB mode"
        );
    }
}

/// Returns actionable, redacted remediation guidance for self-hosted PostgreSQL startups.
pub fn format_pg_remediation_hint(redacted_dsn: &str) -> String {
    format!(
        "PostgreSQL is required for Rust-Artex (target: {redacted_dsn}).\n\
         1. Ensure PostgreSQL is running (Linux: `sudo systemctl start postgresql`; \
         macOS: `brew services start postgresql`; Windows: `Start-Service postgresql*`).\n\
         2. Verify readiness: `pg_isready -h 127.0.0.1 -p 5432`.\n\
         3. Copy config.example.json to config.json (or set ARTEX_PG_DSN) with valid credentials."
    )
}

/// Connects to PostgreSQL with bounded retries, applies the 63-table schema idempotently,
/// and verifies connectivity with `ping()`. Passwords are always masked via `redact_dsn`.
pub async fn connect_postgres_mandatory(
    dsn: &str,
    max_attempts: u32,
    per_attempt_timeout: Duration,
    retry_delay: Duration,
) -> anyhow::Result<PgStore> {
    let attempts = max_attempts.max(1);
    let safe_dsn = redact_dsn(dsn);
    let mut last_err = String::new();

    for attempt in 1..=attempts {
        match PgStore::connect_with_timeout(dsn, 20, per_attempt_timeout).await {
            Ok(store) => {
                let applied = store.init_schema().await?;
                store.ping().await?;
                info!(
                    attempt,
                    statements = applied,
                    target = %safe_dsn,
                    "PostgreSQL connected, verified, and schema initialized (63 tables idempotent)"
                );
                return Ok(store);
            }
            Err(e) => {
                last_err = e.to_string();
                warn!(
                    attempt,
                    max_attempts = attempts,
                    target = %safe_dsn,
                    error = %last_err,
                    "PostgreSQL connection attempt failed"
                );
                if attempt < attempts {
                    tokio::time::sleep(retry_delay).await;
                }
            }
        }
    }

    let hint = format_pg_remediation_hint(&safe_dsn);
    Err(anyhow::anyhow!(
        "failed to connect PostgreSQL after {attempts} attempt(s): {last_err}\n{hint}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remediation_hint_never_exposes_passwords() {
        let safe = redact_dsn("postgres://artex:super-secret-pass@127.0.0.1:5432/artex");
        let hint = format_pg_remediation_hint(&safe);
        assert!(!hint.contains("super-secret-pass"));
        assert!(hint.contains("postgres://artex:***@127.0.0.1:5432/artex"));
        assert!(hint.contains("pg_isready"));
        assert!(hint.contains("config.example.json"));
    }

    #[test]
    fn policy_accepts_legacy_flags_without_panicking() {
        enforce_mandatory_pg_policy(true, false);
        enforce_mandatory_pg_policy(false, true);
    }

    #[tokio::test]
    async fn mandatory_connect_fails_with_redacted_hint_when_unreachable() {
        // Bind then drop an ephemeral port so connect fails immediately without waiting on DNS.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let dsn = format!("postgres://artex:topsecretpw@127.0.0.1:{port}/artex?sslmode=disable");
        let err = connect_postgres_mandatory(
            &dsn,
            2,
            Duration::from_millis(400),
            Duration::from_millis(10),
        )
        .await
        .err()
        .expect("must fail when PostgreSQL is unreachable");
        let msg = err.to_string();
        assert!(msg.contains("after 2 attempt(s)"));
        assert!(!msg.contains("topsecretpw"));
        assert!(msg.contains("PostgreSQL is required for Rust-Artex"));
    }
}
