pub mod backup;
pub mod backup_pg;
pub mod plugins;
pub mod scopesentry;
pub mod task_archive;

pub use backup::{BackupManifest, create_dir_tar_zst, extract_tar_zst_safe};
pub use scopesentry::ScopeSentryClient;
pub use task_archive::{ARCHIVE_FORMAT_V4, TaskArchiveManifest};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_tar_zst_excludes_jwt_key_and_roundtrips() {
        let tmp = std::env::temp_dir().join(format!("artex-sync-test-{}", std::process::id()));
        let data_dir = tmp.join("data");
        let out_dir = tmp.join("out");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&data_dir).expect("mkdir");
        std::fs::write(data_dir.join("jwt.key"), b"secret").expect("jwt");
        std::fs::write(data_dir.join("note.txt"), b"hello-backup").expect("note");

        let archive = tmp.join("backup.tar.zst");
        let manifest = BackupManifest {
            app_version: artex_core::APP_VERSION.into(),
            created_at: "2026-12-26T00:00:00Z".into(),
            table_count: 63,
            includes_data_dir: true,
            includes_skills_dir: false,
        };
        create_dir_tar_zst(&archive, Some(&data_dir), None, &manifest).expect("pack");
        let files = extract_tar_zst_safe(&archive, &out_dir).expect("unpack");
        assert!(files.iter().any(|p| p.ends_with("manifest.json")));
        assert!(files.iter().any(|p| p.ends_with("note.txt")));
        assert!(!files.iter().any(|p| p.ends_with("jwt.key")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn task_archive_reads_v1_through_v4() {
        let v1 = br#"{"format_version":1,"task_id":7,"task_name":"demo","exported_at":"2026-01-01"}"#;
        let parsed = TaskArchiveManifest::from_json_compat(v1).expect("v1 compat");
        assert_eq!(parsed.task_id, 7);
        assert!(parsed.intelligence.is_empty());
        let bad = br#"{"format_version":99,"task_id":7,"task_name":"demo","exported_at":"2026-01-01"}"#;
        assert!(TaskArchiveManifest::from_json_compat(bad).is_err());
    }
}
