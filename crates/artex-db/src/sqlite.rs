use crate::SQLITE_TRAFFIC_SCHEMA_SQL;
use artex_core::error::{AppError, AppResult};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const INLINE_BODY_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExchangeRow {
    pub id: String,
    pub ts: i64,
    pub host: String,
    pub method: String,
    pub url_template: String,
    pub url: String,
    pub status: i32,
    pub content_type: String,
    pub req_len: i64,
    pub resp_len: i64,
    pub path: String,
    pub sandbox_scope: String,
    pub sandbox_owner_id: String,
    pub container_id: String,
    pub session_id: String,
    pub intent_id: i64,
    pub src_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExchangeBodyRow {
    pub id: String,
    pub req_head: String,
    pub req_body: Vec<u8>,
    pub req_blob: Option<String>,
    pub resp_head: String,
    pub resp_body: Vec<u8>,
    pub resp_blob: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetFlowRow {
    pub id: String,
    pub ts: i64,
    pub ended_at: i64,
    pub duration_ms: i64,
    pub protocol: String,
    pub dst_ip: String,
    pub dst_port: i32,
    pub dst_host: String,
    pub sni: String,
    pub action: String,
    pub block_reason: String,
    pub upstream_proxy: String,
    pub bytes_tx: i64,
    pub bytes_rx: i64,
    pub sandbox_scope: String,
    pub sandbox_owner_id: String,
    pub container_id: String,
    pub session_id: String,
    pub intent_id: i64,
    pub src_ip: String,
    pub src_port: i32,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsQueryRow {
    pub id: String,
    pub ts: i64,
    pub duration_ms: i64,
    pub qname: String,
    pub qtype: String,
    pub rcode: String,
    pub answers_json: String,
    pub action: String,
    pub block_reason: String,
    pub upstream: String,
    pub sandbox_scope: String,
    pub sandbox_owner_id: String,
    pub container_id: String,
    pub session_id: String,
    pub intent_id: i64,
    pub src_ip: String,
    pub error: String,
}

#[derive(Clone)]
pub struct SqliteTrafficStore {
    conn: Arc<Mutex<Connection>>,
    blob_dir: PathBuf,
}

impl SqliteTrafficStore {
    pub fn open(dir: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(dir)?;
        let blob_dir = dir.join("blobs");
        std::fs::create_dir_all(&blob_dir)?;
        let db_path = dir.join("traffic.db");
        let conn = Connection::open(db_path)
            .map_err(|e| AppError::Database(format!("sqlite open failed: {e}")))?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            blob_dir,
        })
    }

    pub fn open_in_memory(blob_dir: PathBuf) -> AppResult<Self> {
        std::fs::create_dir_all(&blob_dir)?;
        let conn = Connection::open_in_memory()
            .map_err(|e| AppError::Database(format!("sqlite memory open failed: {e}")))?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            blob_dir,
        })
    }

    fn init_conn(conn: &Connection) -> AppResult<()> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")
            .map_err(|e| AppError::Database(format!("sqlite pragma failed: {e}")))?;
        conn.execute_batch(SQLITE_TRAFFIC_SCHEMA_SQL)
            .map_err(|e| AppError::Database(format!("sqlite schema init failed: {e}")))?;
        Ok(())
    }

    pub fn blob_dir(&self) -> &Path {
        &self.blob_dir
    }

    pub(crate) fn conn(&self) -> &Arc<Mutex<Connection>> {
        &self.conn
    }

    fn store_blob_if_large(&self, data: &[u8]) -> AppResult<(Option<Vec<u8>>, Option<String>)> {
        if data.len() <= INLINE_BODY_LIMIT {
            return Ok((Some(data.to_vec()), None));
        }
        let mut h = Sha256::new();
        h.update(data);
        let hash = hex::encode(h.finalize());
        let p = self.blob_dir.join(&hash);
        if !p.exists() {
            std::fs::write(&p, data)?;
        }
        Ok((None, Some(hash)))
    }

    pub fn insert_exchange(
        &self,
        ex: &ExchangeRow,
        req_head: &str,
        req_body: &[u8],
        resp_head: &str,
        resp_body: &[u8],
    ) -> AppResult<()> {
        let (req_inline, req_blob) = self.store_blob_if_large(req_body)?;
        let (resp_inline, resp_blob) = self.store_blob_if_large(resp_body)?;

        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute(
            "INSERT OR REPLACE INTO exchanges (
                id, ts, host, method, url_template, url, status, content_type,
                req_len, resp_len, path, sandbox_scope, sandbox_owner_id,
                container_id, session_id, intent_id, src_ip
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                ex.id, ex.ts, ex.host, ex.method, ex.url_template, ex.url, ex.status,
                ex.content_type, ex.req_len, ex.resp_len, ex.path, ex.sandbox_scope,
                ex.sandbox_owner_id, ex.container_id, ex.session_id, ex.intent_id, ex.src_ip
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;

        conn.execute(
            "INSERT OR REPLACE INTO exchange_bodies (
                id, req_head, req_body, req_blob, resp_head, resp_body, resp_blob
            ) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                ex.id, req_head, req_inline, req_blob, resp_head, resp_inline, resp_blob
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;

        for h in [req_blob.as_deref(), resp_blob.as_deref()].into_iter().flatten() {
            conn.execute(
                "INSERT OR IGNORE INTO blob_refs (hash, exchange_id) VALUES (?1, ?2)",
                params![h, ex.id],
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        }
        Ok(())
    }

    pub fn list_exchanges(&self, host: Option<&str>, limit: i64, offset: i64) -> AppResult<Vec<ExchangeRow>> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut out = Vec::new();
        let sql = if host.is_some_and(|h| !h.is_empty()) {
            "SELECT id, ts, host, method, url_template, url, status, content_type, req_len, resp_len, path, sandbox_scope, sandbox_owner_id, container_id, session_id, intent_id, src_ip
             FROM exchanges WHERE host = ?1 ORDER BY ts DESC LIMIT ?2 OFFSET ?3"
        } else {
            "SELECT id, ts, host, method, url_template, url, status, content_type, req_len, resp_len, path, sandbox_scope, sandbox_owner_id, container_id, session_id, intent_id, src_ip
             FROM exchanges ORDER BY ts DESC LIMIT ?1 OFFSET ?2"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| AppError::Database(e.to_string()))?;
        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<ExchangeRow> {
            Ok(ExchangeRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                host: r.get(2)?,
                method: r.get(3)?,
                url_template: r.get(4)?,
                url: r.get(5)?,
                status: r.get(6)?,
                content_type: r.get(7)?,
                req_len: r.get(8)?,
                resp_len: r.get(9)?,
                path: r.get(10)?,
                sandbox_scope: r.get(11)?,
                sandbox_owner_id: r.get(12)?,
                container_id: r.get(13)?,
                session_id: r.get(14)?,
                intent_id: r.get(15)?,
                src_ip: r.get(16)?,
            })
        };
        if let Some(h) = host.filter(|h| !h.is_empty()) {
            let rows = stmt
                .query_map(params![h, limit.clamp(1, 500), offset.max(0)], map_row)
                .map_err(|e| AppError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
            }
        } else {
            let rows = stmt
                .query_map(params![limit.clamp(1, 500), offset.max(0)], map_row)
                .map_err(|e| AppError::Database(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
            }
        }
        Ok(out)
    }

    pub fn get_exchange_body(&self, id: &str) -> AppResult<Option<ExchangeBodyRow>> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let res = conn.query_row(
            "SELECT id, req_head, req_body, req_blob, resp_head, resp_body, resp_blob
             FROM exchange_bodies WHERE id = ?1",
            params![id],
            |r| {
                let req_body: Option<Vec<u8>> = r.get(2)?;
                let req_blob: Option<String> = r.get(3)?;
                let resp_body: Option<Vec<u8>> = r.get(5)?;
                let resp_blob: Option<String> = r.get(6)?;
                Ok(ExchangeBodyRow {
                    id: r.get(0)?,
                    req_head: r.get(1)?,
                    req_body: req_body.unwrap_or_default(),
                    req_blob,
                    resp_head: r.get(4)?,
                    resp_body: resp_body.unwrap_or_default(),
                    resp_blob,
                })
            },
        );
        match res {
            Ok(mut row) => {
                if row.req_body.is_empty()
                    && let Some(ref h) = row.req_blob
                {
                    row.req_body = self.read_blob(h)?;
                }
                if row.resp_body.is_empty()
                    && let Some(ref h) = row.resp_blob
                {
                    row.resp_body = self.read_blob(h)?;
                }
                Ok(Some(row))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(AppError::Database(e.to_string())),
        }
    }

    pub fn read_blob(&self, hash: &str) -> AppResult<Vec<u8>> {
        if !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::BadRequest("invalid blob hash".into()));
        }
        Ok(std::fs::read(self.blob_dir.join(hash))?)
    }

    pub fn list_hosts(&self) -> AppResult<Vec<(String, i64)>> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT host, COUNT(*) FROM exchanges GROUP BY host ORDER BY COUNT(*) DESC LIMIT 500")
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn insert_net_flow(&self, f: &NetFlowRow) -> AppResult<()> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute(
            "INSERT OR REPLACE INTO net_flows (
                id, ts, ended_at, duration_ms, protocol, dst_ip, dst_port, dst_host, sni,
                action, block_reason, upstream_proxy, bytes_tx, bytes_rx, sandbox_scope,
                sandbox_owner_id, container_id, session_id, intent_id, src_ip, src_port, error
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
            params![
                f.id, f.ts, f.ended_at, f.duration_ms, f.protocol, f.dst_ip, f.dst_port,
                f.dst_host, f.sni, f.action, f.block_reason, f.upstream_proxy, f.bytes_tx,
                f.bytes_rx, f.sandbox_scope, f.sandbox_owner_id, f.container_id, f.session_id,
                f.intent_id, f.src_ip, f.src_port, f.error
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn insert_dns_query(&self, d: &DnsQueryRow) -> AppResult<()> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute(
            "INSERT OR REPLACE INTO dns_queries (
                id, ts, duration_ms, qname, qtype, rcode, answers_json, action, block_reason,
                upstream, sandbox_scope, sandbox_owner_id, container_id, session_id,
                intent_id, src_ip, error
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                d.id, d.ts, d.duration_ms, d.qname, d.qtype, d.rcode, d.answers_json,
                d.action, d.block_reason, d.upstream, d.sandbox_scope, d.sandbox_owner_id,
                d.container_id, d.session_id, d.intent_id, d.src_ip, d.error
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn clear_all(&self) -> AppResult<()> {
        let conn = self.conn.lock().map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute_batch(
            "DELETE FROM blob_refs; DELETE FROM exchange_bodies; DELETE FROM exchanges; DELETE FROM net_flows; DELETE FROM dns_queries;",
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_exchange_roundtrip_inline_and_blob() {
        let tmp = std::env::temp_dir().join(format!("artex-sqlite-test-{}", uuid::Uuid::new_v4()));
        let store = SqliteTrafficStore::open_in_memory(tmp.clone()).expect("open");
        let big = vec![b'A'; INLINE_BODY_LIMIT + 1024];
        let ex = ExchangeRow {
            id: "ex-1".into(),
            ts: 1700000000,
            host: "localhost".into(),
            method: "POST".into(),
            url_template: "/api/test".into(),
            url: "http://localhost/api/test".into(),
            status: 200,
            content_type: "text/plain".into(),
            req_len: 4,
            resp_len: big.len() as i64,
            path: "/api/test".into(),
            sandbox_scope: String::new(),
            sandbox_owner_id: String::new(),
            container_id: String::new(),
            session_id: String::new(),
            intent_id: 0,
            src_ip: "127.0.0.1".into(),
        };
        store
            .insert_exchange(&ex, "POST /api/test HTTP/1.1", b"ping", "HTTP/1.1 200 OK", &big)
            .expect("insert");
        let list = store.list_exchanges(Some("localhost"), 10, 0).expect("list");
        assert_eq!(list.len(), 1);
        let body = store.get_exchange_body("ex-1").expect("get").expect("some");
        assert_eq!(body.req_body, b"ping");
        assert_eq!(body.resp_body.len(), big.len());
        assert!(body.resp_blob.is_some());
        let _ = std::fs::remove_dir_all(tmp);
    }
}
