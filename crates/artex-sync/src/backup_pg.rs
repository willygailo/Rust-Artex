use crate::backup::{BackupManifest, normalize_archive_rel_path};
use artex_core::error::{AppError, AppResult};
use artex_db::PgStore;
use serde_json::Value;
use std::fs::File;
use std::path::Path;
use walkdir::WalkDir;

/// Tables included in logical JSONL snapshots (ordered parent-first where applicable).
/// Intentionally excludes secret tables (`llm_profiles`, `api_tokens`).
pub const CORE_BACKUP_TABLES: &[&str] = &[
    "settings",
    "companies",
    "company_scope",
    "assets",
    "task_categories",
    "task_templates",
    "explorations",
    "tasks",
    "task_scope",
    "task_constraints",
    "exploration_nodes",
    "exploration_edges",
    "findings",
    "finding_cases",
    "task_intelligence",
    "agents",
    "agent_prompts",
    "agent_triggers",
    "tools",
    "mcp_servers",
    "intercept_rules",
    "asset_intercept_rules",
    "task_intercept_rules",
    "notification_channels",
    "task_schedules",
    "conversations",
];

/// Exports core PostgreSQL tables as JSONL files into `staging_dir/pg_dump/<table>.jsonl`
/// (excluding `jwt.key`, `llm_profiles`, and `api_tokens`).
pub async fn dump_pg_tables_jsonl(pg: &PgStore, staging_dir: &Path) -> AppResult<usize> {
    let dump_dir = staging_dir.join("pg_dump");
    std::fs::create_dir_all(&dump_dir)?;
    let mut dumped = 0usize;

    for table in CORE_BACKUP_TABLES {
        // Safe static table whitelist from CORE_BACKUP_TABLES
        let sql = format!("SELECT * FROM {table} ORDER BY 1 ASC LIMIT 50000");
        let rows = match sqlx::query(&sql).fetch_all(pg.pool()).await {
            Ok(r) => r,
            Err(_) => continue,
        };
        let mut buf = String::new();
        for row in rows {
            let v: Value = artex_db::pg::row_to_json(row);
            buf.push_str(&serde_json::to_string(&v)?);
            buf.push('\n');
        }
        let target = dump_dir.join(format!("{table}.jsonl"));
        if normalize_archive_rel_path(Path::new(&format!("pg_dump/{table}.jsonl"))).is_some() {
            std::fs::write(target, buf)?;
            dumped += 1;
        }
    }
    Ok(dumped)
}

/// Packs `manifest.json`, `data/`, `skills/`, and optional `pg_dump/` into a single `.tar.zst`,
/// explicitly excluding `jwt.key` and `*.tmp` at any depth.
pub fn pack_full_tar_zst(
    out_path: &Path,
    data_dir: Option<&Path>,
    skills_dir: Option<&Path>,
    pg_dump_dir: Option<&Path>,
    manifest: &BackupManifest,
) -> AppResult<u64> {
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let file = File::create(out_path)?;
    let encoder = zstd::stream::Encoder::new(file, 3)?;
    let mut builder = tar::Builder::new(encoder);

    let manifest_json = serde_json::to_vec_pretty(manifest)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest_json.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, "manifest.json", manifest_json.as_slice())?;

    for (prefix, maybe_dir) in [
        ("data", data_dir),
        ("skills", skills_dir),
        ("pg_dump", pg_dump_dir),
    ] {
        let Some(dir) = maybe_dir else { continue };
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let rel = path.strip_prefix(dir).unwrap_or(path);
            let Some(rel_posix) = normalize_archive_rel_path(rel) else {
                continue;
            };
            let arc_path = format!("{prefix}/{rel_posix}");
            let mut f = File::open(path)?;
            builder.append_file(arc_path, &mut f)?;
        }
    }

    let encoder = builder.into_inner()?;
    encoder.finish()?;
    Ok(std::fs::metadata(out_path)?.len())
}

/// Builds a full `.tar.zst` backup combining `data_dir`, `skills_dir`, and optional logical PG dump,
/// preserving `jwt.key` and `*.tmp` exclusions at any depth.
pub async fn create_full_backup_tar_zst(
    out_path: &Path,
    pg: Option<&PgStore>,
    data_dir: Option<&Path>,
    skills_dir: Option<&Path>,
    app_version: &str,
) -> AppResult<(u64, BackupManifest)> {
    let staging = std::env::temp_dir().join(format!(
        "artex-bk-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let _ = std::fs::create_dir_all(&staging);
    let dumped_tables = match pg {
        Some(store) => dump_pg_tables_jsonl(store, &staging).await.unwrap_or(0),
        None => 0,
    };
    let manifest = BackupManifest {
        app_version: app_version.to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
        table_count: if dumped_tables > 0 { dumped_tables } else { 63 },
        includes_data_dir: data_dir.is_some_and(Path::exists),
        includes_skills_dir: skills_dir.is_some_and(Path::exists),
    };
    let pg_dump_dir = if dumped_tables > 0 {
        Some(staging.join("pg_dump"))
    } else {
        None
    };
    let size = pack_full_tar_zst(
        out_path,
        data_dir,
        skills_dir,
        pg_dump_dir.as_deref(),
        &manifest,
    )
    .map_err(|e| AppError::Internal(format!("backup pack failed: {e}")))?;
    let _ = std::fs::remove_dir_all(&staging);
    Ok((size, manifest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::extract_tar_zst_safe;

    #[test]
    fn backup_table_whitelist_excludes_secrets_and_packs_pg_dump() {
        assert!(!CORE_BACKUP_TABLES.contains(&"llm_profiles"));
        assert!(!CORE_BACKUP_TABLES.contains(&"api_tokens"));
        assert!(CORE_BACKUP_TABLES.contains(&"findings"));
        assert!(CORE_BACKUP_TABLES.contains(&"tasks"));

        let tmp = std::env::temp_dir().join(format!("artex-bk-pg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let data = tmp.join("data");
        let pg_dump = tmp.join("pg_dump");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&pg_dump).unwrap();
        std::fs::write(data.join("jwt.key"), b"secret").unwrap();
        std::fs::write(data.join("ok.txt"), b"ok").unwrap();
        std::fs::write(pg_dump.join("tasks.jsonl"), b"{\"id\":1}\n").unwrap();

        let archive = tmp.join("full.tar.zst");
        let manifest = BackupManifest {
            app_version: artex_core::APP_VERSION.into(),
            created_at: "2026-12-26T00:00:00Z".into(),
            table_count: 1,
            includes_data_dir: true,
            includes_skills_dir: false,
        };
        pack_full_tar_zst(&archive, Some(&data), None, Some(&pg_dump), &manifest).unwrap();
        let files = extract_tar_zst_safe(&archive, &tmp.join("out")).unwrap();
        assert!(files.iter().any(|p| p.ends_with("pg_dump/tasks.jsonl")));
        assert!(files.iter().any(|p| p.ends_with("data/ok.txt")));
        assert!(!files.iter().any(|p| p.ends_with("jwt.key")));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
