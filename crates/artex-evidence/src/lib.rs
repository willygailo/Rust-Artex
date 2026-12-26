pub mod bundle;

use artex_core::error::{AppError, AppResult};
use artex_core::password::sha256_hex;
use artex_db::SqliteTrafficStore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSnapshot {
    pub snapshot_id: String,
    pub exchange_id: String,
    pub req_sha256: String,
    pub resp_sha256: String,
    pub req_len: usize,
    pub resp_len: usize,
    pub req_head: String,
    pub resp_head: String,
    pub created_at: String,
}

#[derive(Clone)]
pub struct EvidenceStore {
    root_dir: PathBuf,
}

impl EvidenceStore {
    pub(crate) fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn new(root_dir: impl AsRef<Path>) -> AppResult<Self> {
        let p = root_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(p.join("blobs"))?;
        std::fs::create_dir_all(p.join("snapshots"))?;
        Ok(Self { root_dir: p })
    }

    pub fn collect_from_traffic(
        &self,
        traffic: &SqliteTrafficStore,
        exchange_id: &str,
    ) -> AppResult<EvidenceSnapshot> {
        let body = traffic
            .get_exchange_body(exchange_id)?
            .ok_or_else(|| AppError::NotFound(format!("traffic exchange {exchange_id} not found")))?;
        let req_sha = self.put_blob(&body.req_body)?;
        let resp_sha = self.put_blob(&body.resp_body)?;
        let snap = EvidenceSnapshot {
            snapshot_id: uuid::Uuid::new_v4().to_string(),
            exchange_id: exchange_id.to_string(),
            req_sha256: req_sha,
            resp_sha256: resp_sha,
            req_len: body.req_body.len(),
            resp_len: body.resp_body.len(),
            req_head: body.req_head,
            resp_head: body.resp_head,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let meta_path = self
            .root_dir
            .join("snapshots")
            .join(format!("{}.json", snap.snapshot_id));
        std::fs::write(meta_path, serde_json::to_vec_pretty(&snap)?)?;
        Ok(snap)
    }

    pub fn put_blob(&self, data: &[u8]) -> AppResult<String> {
        let hash = sha256_hex(data);
        let target = self.root_dir.join("blobs").join(&hash);
        if !target.exists() {
            std::fs::write(target, data)?;
        }
        Ok(hash)
    }

    pub fn open_blob(&self, hash: &str) -> AppResult<Vec<u8>> {
        if !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::BadRequest("invalid evidence hash".into()));
        }
        Ok(std::fs::read(self.root_dir.join("blobs").join(hash))?)
    }

    pub fn load_snapshot(&self, snapshot_id: &str) -> AppResult<EvidenceSnapshot> {
        let safe = Path::new(snapshot_id)
            .file_name()
            .ok_or_else(|| AppError::BadRequest("invalid snapshot_id".into()))?;
        let raw = std::fs::read(self.root_dir.join("snapshots").join(format!("{}.json", safe.to_string_lossy())))?;
        Ok(serde_json::from_slice(&raw)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artex_db::ExchangeRow;

    #[test]
    fn collects_and_reloads_traffic_evidence_snapshot() {
        let tmp = std::env::temp_dir().join(format!("artex-ev-test-{}", uuid::Uuid::new_v4()));
        let traffic = SqliteTrafficStore::open_in_memory(tmp.join("traffic")).expect("sqlite");
        traffic
            .insert_exchange(
                &ExchangeRow {
                    id: "tx-9".into(),
                    ts: 1700000000,
                    host: "lab.local".into(),
                    method: "GET".into(),
                    url_template: "/health".into(),
                    url: "http://lab.local/health".into(),
                    status: 200,
                    content_type: "application/json".into(),
                    req_len: 0,
                    resp_len: 11,
                    path: "/health".into(),
                    sandbox_scope: String::new(),
                    sandbox_owner_id: String::new(),
                    container_id: String::new(),
                    session_id: String::new(),
                    intent_id: 0,
                    src_ip: "127.0.0.1".into(),
                },
                "GET /health HTTP/1.1",
                b"",
                "HTTP/1.1 200 OK",
                br#"{"ok":true}"#,
            )
            .expect("insert");
        let store = EvidenceStore::new(tmp.join("ev")).expect("ev");
        let snap = store.collect_from_traffic(&traffic, "tx-9").expect("collect");
        let loaded = store.load_snapshot(&snap.snapshot_id).expect("reload");
        assert_eq!(loaded.req_sha256, snap.req_sha256);
        assert_eq!(store.open_blob(&loaded.resp_sha256).expect("blob"), br#"{"ok":true}"#);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
