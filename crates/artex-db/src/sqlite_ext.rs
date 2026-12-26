use crate::sqlite::{DnsQueryRow, ExchangeRow, NetFlowRow, SqliteTrafficStore};
use artex_core::error::{AppError, AppResult};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl SqliteTrafficStore {
    pub fn delete_exchanges_by_ids(&self, ids: &[String]) -> AppResult<usize> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut deleted = 0usize;
        for id in ids {
            let _ = conn.execute("DELETE FROM blob_refs WHERE exchange_id = ?1", params![id]);
            let _ = conn.execute("DELETE FROM exchange_bodies WHERE id = ?1", params![id]);
            deleted += conn
                .execute("DELETE FROM exchanges WHERE id = ?1", params![id])
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        Ok(deleted)
    }

    pub fn delete_exchanges_by_hosts(&self, hosts: &[String]) -> AppResult<usize> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut deleted = 0usize;
        for host in hosts {
            let _ = conn.execute(
                "DELETE FROM blob_refs WHERE exchange_id IN (SELECT id FROM exchanges WHERE host = ?1)",
                params![host],
            );
            let _ = conn.execute(
                "DELETE FROM exchange_bodies WHERE id IN (SELECT id FROM exchanges WHERE host = ?1)",
                params![host],
            );
            deleted += conn
                .execute("DELETE FROM exchanges WHERE host = ?1", params![host])
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        Ok(deleted)
    }

    pub fn search_exchanges(
        &self,
        host: Option<&str>,
        method: Option<&str>,
        status: Option<i32>,
        path_contains: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> AppResult<Vec<ExchangeRow>> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, ts, host, method, url_template, url, status, content_type, req_len, resp_len, path,
                        sandbox_scope, sandbox_owner_id, container_id, session_id, intent_id, src_ip
                 FROM exchanges
                 WHERE (?1 = '' OR host = ?1)
                   AND (?2 = '' OR UPPER(method) = UPPER(?2))
                   AND (?3 = 0 OR status = ?3)
                   AND (?4 = '' OR path LIKE '%' || ?4 || '%')
                 ORDER BY ts DESC
                 LIMIT ?5 OFFSET ?6",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(
                params![
                    host.unwrap_or(""),
                    method.unwrap_or(""),
                    status.unwrap_or(0),
                    path_contains.unwrap_or(""),
                    limit.clamp(1, 500),
                    offset.max(0),
                ],
                |r| {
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
                },
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn list_net_flows(&self, limit: i64, offset: i64) -> AppResult<Vec<NetFlowRow>> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, ts, ended_at, duration_ms, protocol, dst_ip, dst_port, dst_host, sni,
                        action, block_reason, upstream_proxy, bytes_tx, bytes_rx, sandbox_scope,
                        sandbox_owner_id, container_id, session_id, intent_id, src_ip, src_port, error
                 FROM net_flows ORDER BY ts DESC LIMIT ?1 OFFSET ?2",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500), offset.max(0)], |r| {
                Ok(NetFlowRow {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    ended_at: r.get(2)?,
                    duration_ms: r.get(3)?,
                    protocol: r.get(4)?,
                    dst_ip: r.get(5)?,
                    dst_port: r.get(6)?,
                    dst_host: r.get(7)?,
                    sni: r.get(8)?,
                    action: r.get(9)?,
                    block_reason: r.get(10)?,
                    upstream_proxy: r.get(11)?,
                    bytes_tx: r.get(12)?,
                    bytes_rx: r.get(13)?,
                    sandbox_scope: r.get(14)?,
                    sandbox_owner_id: r.get(15)?,
                    container_id: r.get(16)?,
                    session_id: r.get(17)?,
                    intent_id: r.get(18)?,
                    src_ip: r.get(19)?,
                    src_port: r.get(20)?,
                    error: r.get(21)?,
                })
            })
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn delete_net_flows(&self) -> AppResult<usize> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute("DELETE FROM net_flows", [])
            .map_err(|e| AppError::Database(e.to_string()))
    }

    pub fn list_dns_queries(&self, limit: i64, offset: i64) -> AppResult<Vec<DnsQueryRow>> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, ts, duration_ms, qname, qtype, rcode, answers_json, action, block_reason,
                        upstream, sandbox_scope, sandbox_owner_id, container_id, session_id,
                        intent_id, src_ip, error
                 FROM dns_queries ORDER BY ts DESC LIMIT ?1 OFFSET ?2",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500), offset.max(0)], |r| {
                Ok(DnsQueryRow {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    duration_ms: r.get(2)?,
                    qname: r.get(3)?,
                    qtype: r.get(4)?,
                    rcode: r.get(5)?,
                    answers_json: r.get(6)?,
                    action: r.get(7)?,
                    block_reason: r.get(8)?,
                    upstream: r.get(9)?,
                    sandbox_scope: r.get(10)?,
                    sandbox_owner_id: r.get(11)?,
                    container_id: r.get(12)?,
                    session_id: r.get(13)?,
                    intent_id: r.get(14)?,
                    src_ip: r.get(15)?,
                    error: r.get(16)?,
                })
            })
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn delete_dns_queries(&self) -> AppResult<usize> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        conn.execute("DELETE FROM dns_queries", [])
            .map_err(|e| AppError::Database(e.to_string()))
    }

    pub fn traffic_summary_stats(&self) -> AppResult<Value> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let exchanges: i64 = conn
            .query_row("SELECT COUNT(*) FROM exchanges", [], |r| r.get(0))
            .unwrap_or(0);
        let flows: i64 = conn
            .query_row("SELECT COUNT(*) FROM net_flows", [], |r| r.get(0))
            .unwrap_or(0);
        let dns: i64 = conn
            .query_row("SELECT COUNT(*) FROM dns_queries", [], |r| r.get(0))
            .unwrap_or(0);
        let blobs: i64 = conn
            .query_row("SELECT COUNT(DISTINCT hash) FROM blob_refs", [], |r| r.get(0))
            .unwrap_or(0);
        let hosts: i64 = conn
            .query_row("SELECT COUNT(DISTINCT host) FROM exchanges", [], |r| r.get(0))
            .unwrap_or(0);
        Ok(json!({
            "exchanges": exchanges,
            "hosts": hosts,
            "net_flows": flows,
            "dns_queries": dns,
            "blobs": blobs,
        }))
    }

    pub fn table_names(&self) -> AppResult<Vec<String>> {
        let conn = self
            .conn()
            .lock()
            .map_err(|_| AppError::Internal("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name ASC")
            .map_err(|e| AppError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AppError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn read_blob_verified(&self, hash: &str) -> AppResult<Vec<u8>> {
        let bytes = self.read_blob(hash)?;
        let mut h = Sha256::new();
        h.update(&bytes);
        let actual = hex::encode(h.finalize());
        if !actual.eq_ignore_ascii_case(hash) {
            return Err(AppError::Internal(format!(
                "blob integrity mismatch for {hash}: got {actual}"
            )));
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_ext_search_flows_dns_and_delete() {
        let tmp = std::env::temp_dir().join(format!("artex-sqlite-ext-{}", uuid::Uuid::new_v4()));
        let store = SqliteTrafficStore::open_in_memory(tmp.clone()).expect("open");
        let ex = ExchangeRow {
            id: "ex-10".into(),
            ts: 1700000010,
            host: "api.lab".into(),
            method: "POST".into(),
            url_template: "/v1/login".into(),
            url: "https://api.lab/v1/login".into(),
            status: 401,
            content_type: "application/json".into(),
            req_len: 2,
            resp_len: 2,
            path: "/v1/login".into(),
            sandbox_scope: String::new(),
            sandbox_owner_id: String::new(),
            container_id: String::new(),
            session_id: String::new(),
            intent_id: 1,
            src_ip: "127.0.0.1".into(),
        };
        store
            .insert_exchange(&ex, "POST /v1/login HTTP/1.1", b"{}", "HTTP/1.1 401", b"{}")
            .expect("insert");
        store
            .insert_net_flow(&NetFlowRow {
                id: "fl-1".into(),
                ts: 1700000011,
                ended_at: 1700000012,
                duration_ms: 10,
                protocol: "tcp".into(),
                dst_ip: "93.184.216.34".into(),
                dst_port: 443,
                dst_host: "api.lab".into(),
                sni: "api.lab".into(),
                action: "allow".into(),
                block_reason: String::new(),
                upstream_proxy: String::new(),
                bytes_tx: 100,
                bytes_rx: 200,
                sandbox_scope: String::new(),
                sandbox_owner_id: String::new(),
                container_id: String::new(),
                session_id: String::new(),
                intent_id: 1,
                src_ip: "127.0.0.1".into(),
                src_port: 55555,
                error: String::new(),
            })
            .expect("flow");
        store
            .insert_dns_query(&DnsQueryRow {
                id: "dn-1".into(),
                ts: 1700000011,
                duration_ms: 3,
                qname: "api.lab".into(),
                qtype: "A".into(),
                rcode: "NOERROR".into(),
                answers_json: r#"["93.184.216.34"]"#.into(),
                action: "allow".into(),
                block_reason: String::new(),
                upstream: "system".into(),
                sandbox_scope: String::new(),
                sandbox_owner_id: String::new(),
                container_id: String::new(),
                session_id: String::new(),
                intent_id: 1,
                src_ip: "127.0.0.1".into(),
                error: String::new(),
            })
            .expect("dns");

        assert_eq!(store.search_exchanges(Some("api.lab"), Some("post"), Some(401), Some("login"), 10, 0).expect("search").len(), 1);
        assert_eq!(store.list_net_flows(10, 0).expect("flows").len(), 1);
        assert_eq!(store.list_dns_queries(10, 0).expect("dns").len(), 1);
        assert_eq!(store.table_names().expect("tables").len(), 5);
        assert_eq!(store.traffic_summary_stats().expect("stats")["exchanges"], 1);
        assert_eq!(store.delete_exchanges_by_hosts(&["api.lab".into()]).expect("del"), 1);
        assert_eq!(store.delete_net_flows().expect("delf"), 1);
        assert_eq!(store.delete_dns_queries().expect("deld"), 1);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
