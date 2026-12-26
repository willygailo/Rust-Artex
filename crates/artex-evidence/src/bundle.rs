use crate::{EvidenceSnapshot, EvidenceStore};
use artex_core::error::{AppError, AppResult};
use artex_core::password::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotVerification {
    pub snapshot_id: String,
    pub exchange_id: String,
    pub req_ok: bool,
    pub resp_ok: bool,
    pub valid: bool,
    pub error: Option<String>,
}

impl EvidenceStore {
    /// Lists all persisted evidence snapshots (newest first by `created_at`).
    pub fn list_snapshots(&self) -> AppResult<Vec<EvidenceSnapshot>> {
        let dir = self.root_dir().join("snapshots");
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for ent in std::fs::read_dir(dir)? {
            let ent = ent?;
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = std::fs::read(&p)
                && let Ok(snap) = serde_json::from_slice::<EvidenceSnapshot>(&raw)
            {
                out.push(snap);
            }
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(out)
    }

    /// Re-hashes stored request and response blobs and checks them against snapshot metadata.
    pub fn verify_snapshot(&self, snapshot_id: &str) -> AppResult<SnapshotVerification> {
        let snap = self.load_snapshot(snapshot_id)?;
        let req_check = self
            .open_blob(&snap.req_sha256)
            .map(|b| sha256_hex(&b).eq_ignore_ascii_case(&snap.req_sha256));
        let resp_check = self
            .open_blob(&snap.resp_sha256)
            .map(|b| sha256_hex(&b).eq_ignore_ascii_case(&snap.resp_sha256));
        let req_ok = req_check.as_ref().copied().unwrap_or(false);
        let resp_ok = resp_check.as_ref().copied().unwrap_or(false);
        let mut errs = Vec::new();
        if let Err(e) = req_check {
            errs.push(format!("req blob: {e}"));
        } else if !req_ok {
            errs.push("req blob SHA-256 mismatch".into());
        }
        if let Err(e) = resp_check {
            errs.push(format!("resp blob: {e}"));
        } else if !resp_ok {
            errs.push("resp blob SHA-256 mismatch".into());
        }
        Ok(SnapshotVerification {
            snapshot_id: snap.snapshot_id,
            exchange_id: snap.exchange_id,
            req_ok,
            resp_ok,
            valid: req_ok && resp_ok,
            error: if errs.is_empty() {
                None
            } else {
                Some(errs.join("; "))
            },
        })
    }

    /// Bundles the requested snapshots and their referenced blobs into a portable ZIP archive.
    pub fn export_bundle_zip(&self, snapshot_ids: &[String], out_path: &Path) -> AppResult<u64> {
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = File::create(out_path)?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut manifest = Vec::new();

        for sid in snapshot_ids {
            let snap = self.load_snapshot(sid)?;
            let meta_bytes = serde_json::to_vec_pretty(&snap)?;
            zip.start_file(format!("snapshots/{}.json", snap.snapshot_id), opts)
                .map_err(|e| AppError::Internal(format!("zip write failed: {e}")))?;
            zip.write_all(&meta_bytes)?;

            for hash in [&snap.req_sha256, &snap.resp_sha256] {
                if let Ok(bytes) = self.open_blob(hash) {
                    zip.start_file(format!("blobs/{hash}"), opts)
                        .map_err(|e| AppError::Internal(format!("zip blob failed: {e}")))?;
                    zip.write_all(&bytes)?;
                }
            }
            manifest.push(snap.snapshot_id);
        }

        let manifest_bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "format": "artex-evidence-bundle-v1",
            "created_at": chrono::Utc::now().to_rfc3339(),
            "snapshots": manifest
        }))?;
        zip.start_file("manifest.json", opts)
            .map_err(|e| AppError::Internal(format!("zip manifest failed: {e}")))?;
        zip.write_all(&manifest_bytes)?;

        zip.finish()
            .map_err(|e| AppError::Internal(format!("zip finish failed: {e}")))?;
        Ok(std::fs::metadata(out_path)?.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artex_db::{ExchangeRow, SqliteTrafficStore};

    #[test]
    fn verifies_intact_and_tampered_evidence_and_exports_zip() {
        let tmp = std::env::temp_dir().join(format!("artex-ev-bundle-{}", uuid::Uuid::new_v4()));
        let traffic = SqliteTrafficStore::open_in_memory(tmp.join("traffic")).expect("sqlite");
        traffic
            .insert_exchange(
                &ExchangeRow {
                    id: "tx-b".into(),
                    ts: 1700000000,
                    host: "lab.local".into(),
                    method: "GET".into(),
                    url_template: "/".into(),
                    url: "http://lab.local/".into(),
                    status: 200,
                    content_type: "text/plain".into(),
                    req_len: 0,
                    resp_len: 5,
                    path: "/".into(),
                    sandbox_scope: String::new(),
                    sandbox_owner_id: String::new(),
                    container_id: String::new(),
                    session_id: String::new(),
                    intent_id: 0,
                    src_ip: "127.0.0.1".into(),
                },
                "GET / HTTP/1.1",
                b"",
                "HTTP/1.1 200 OK",
                b"hello",
            )
            .expect("insert");
        let store = EvidenceStore::new(tmp.join("ev")).expect("ev");
        let snap = store.collect_from_traffic(&traffic, "tx-b").expect("snap");
        assert_eq!(store.list_snapshots().expect("list").len(), 1);
        assert!(store.verify_snapshot(&snap.snapshot_id).expect("verify").valid);

        let zip_path = tmp.join("bundle.zip");
        assert!(store.export_bundle_zip(std::slice::from_ref(&snap.snapshot_id), &zip_path).expect("zip") > 0);

        // Tamper response blob and verify failure detection
        std::fs::write(tmp.join("ev").join("blobs").join(&snap.resp_sha256), b"tampered").expect("tamper");
        let bad = store.verify_snapshot(&snap.snapshot_id).expect("verify bad");
        assert!(!bad.valid);
        assert!(!bad.resp_ok);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
