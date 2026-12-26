-- Extracted verbatim from artex traffic/traffic.go & traffic/netflow_store.go

CREATE TABLE IF NOT EXISTS exchanges (
  id               TEXT PRIMARY KEY,
  ts               INTEGER,
  host             TEXT,
  method           TEXT,
  url_template     TEXT,
  url              TEXT,
  status           INTEGER,
  content_type     TEXT,
  req_len          INTEGER,
  resp_len         INTEGER,
  path             TEXT,
  sandbox_scope    TEXT NOT NULL DEFAULT '',
  sandbox_owner_id TEXT NOT NULL DEFAULT '',
  container_id     TEXT NOT NULL DEFAULT '',
  session_id       TEXT NOT NULL DEFAULT '',
  intent_id        INTEGER NOT NULL DEFAULT 0,
  src_ip           TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_ex_host   ON exchanges(host);
CREATE INDEX IF NOT EXISTS idx_ex_tmpl   ON exchanges(host, url_template);
CREATE INDEX IF NOT EXISTS idx_ex_ts     ON exchanges(ts);
CREATE INDEX IF NOT EXISTS idx_ex_status ON exchanges(status);
CREATE INDEX IF NOT EXISTS idx_ex_resp   ON exchanges(resp_len);

CREATE TABLE IF NOT EXISTS exchange_bodies (
  id        TEXT PRIMARY KEY,
  req_head  TEXT NOT NULL DEFAULT '',
  req_body  BLOB,
  req_blob  TEXT,
  resp_head TEXT NOT NULL DEFAULT '',
  resp_body BLOB,
  resp_blob TEXT
);

CREATE TABLE IF NOT EXISTS blob_refs (
  hash        TEXT NOT NULL,
  exchange_id TEXT NOT NULL,
  PRIMARY KEY (hash, exchange_id)
);
CREATE INDEX IF NOT EXISTS idx_blob_refs_ex ON blob_refs(exchange_id);

CREATE TABLE IF NOT EXISTS net_flows (
  id               TEXT PRIMARY KEY,
  ts               INTEGER NOT NULL,
  ended_at         INTEGER NOT NULL DEFAULT 0,
  duration_ms      INTEGER NOT NULL DEFAULT 0,
  protocol         TEXT NOT NULL,
  dst_ip           TEXT NOT NULL DEFAULT '',
  dst_port         INTEGER NOT NULL DEFAULT 0,
  dst_host         TEXT NOT NULL DEFAULT '',
  sni              TEXT NOT NULL DEFAULT '',
  action           TEXT NOT NULL DEFAULT 'allow',
  block_reason     TEXT NOT NULL DEFAULT '',
  upstream_proxy   TEXT NOT NULL DEFAULT '',
  bytes_tx         INTEGER NOT NULL DEFAULT 0,
  bytes_rx         INTEGER NOT NULL DEFAULT 0,
  tx_preview       BLOB,
  rx_preview       BLOB,
  sandbox_scope    TEXT NOT NULL DEFAULT '',
  sandbox_owner_id TEXT NOT NULL DEFAULT '',
  container_id     TEXT NOT NULL DEFAULT '',
  session_id       TEXT NOT NULL DEFAULT '',
  intent_id        INTEGER NOT NULL DEFAULT 0,
  src_ip           TEXT NOT NULL DEFAULT '',
  src_port         INTEGER NOT NULL DEFAULT 0,
  error            TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_nf_ts     ON net_flows(ts);
CREATE INDEX IF NOT EXISTS idx_nf_proto  ON net_flows(protocol, ts);
CREATE INDEX IF NOT EXISTS idx_nf_owner  ON net_flows(sandbox_scope, sandbox_owner_id, ts);
CREATE INDEX IF NOT EXISTS idx_nf_dst    ON net_flows(dst_host, dst_ip, dst_port);
CREATE INDEX IF NOT EXISTS idx_nf_action ON net_flows(action, ts);

CREATE TABLE IF NOT EXISTS dns_queries (
  id               TEXT PRIMARY KEY,
  ts               INTEGER NOT NULL,
  duration_ms      INTEGER NOT NULL DEFAULT 0,
  qname            TEXT NOT NULL,
  qtype            TEXT NOT NULL DEFAULT 'A',
  rcode            TEXT NOT NULL DEFAULT 'NOERROR',
  answers_json     TEXT NOT NULL DEFAULT '[]',
  action           TEXT NOT NULL DEFAULT 'allow',
  block_reason     TEXT NOT NULL DEFAULT '',
  upstream         TEXT NOT NULL DEFAULT '',
  sandbox_scope    TEXT NOT NULL DEFAULT '',
  sandbox_owner_id TEXT NOT NULL DEFAULT '',
  container_id     TEXT NOT NULL DEFAULT '',
  session_id       TEXT NOT NULL DEFAULT '',
  intent_id        INTEGER NOT NULL DEFAULT 0,
  src_ip           TEXT NOT NULL DEFAULT '',
  error            TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_dns_ts     ON dns_queries(ts);
CREATE INDEX IF NOT EXISTS idx_dns_qname  ON dns_queries(qname, ts);
CREATE INDEX IF NOT EXISTS idx_dns_owner  ON dns_queries(sandbox_scope, sandbox_owner_id, ts);
CREATE INDEX IF NOT EXISTS idx_dns_action ON dns_queries(action, ts);
