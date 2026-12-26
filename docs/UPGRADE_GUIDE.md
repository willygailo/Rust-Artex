# Rust-Artex Upgrade Guide

Quick links: [Docs Hub](README.md) · [Linux Setup](setup/linux.md) · [macOS Setup](setup/macos.md) · [Windows Setup](setup/windows.md) · [Uninstall / Wipe](../DELETED-ARTEX.md)

## How to Upgrade (Step 1 → End)

Your `config.json`, `data/`, and PostgreSQL database stay intact — schema updates run idempotently on startup (`63` PostgreSQL tables, `5` SQLite traffic tables). Always back up `config.json` and `data/` before major upgrades.

### Linux / macOS (Source Build)

```bash
# 1. Stop running server
pkill -TERM -x artex-rs || true

# 2. Pull latest code & rebuild with locked dependencies
git pull --ff-only
cargo build --release --locked -p artex-bin

# 3. Verify dependencies (read-only)
./target/release/artex-rs --check-deps

# 4. Start server and open http://127.0.0.1:8787
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

### Windows (PowerShell, Source Build)

```powershell
# 1. Stop running server
Stop-Process -Name 'artex-rs' -Force -ErrorAction SilentlyContinue

# 2. Pull latest code & rebuild with locked dependencies
git pull --ff-only
cargo build --release --locked -p artex-bin

# 3. Verify dependencies (read-only)
.\target\release\artex-rs.exe --check-deps

# 4. Start server and open http://127.0.0.1:8787
.\target\release\artex-rs.exe --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

### Docker (GHCR)

```bash
docker pull ghcr.io/willygailo/rust-artex:latest
# Stop your old container, then start a new one reusing the same `-v artex-data:/data` volume
docker run --rm --network host -v artex-data:/data \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@127.0.0.1:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

*(On macOS / Windows Docker Desktop, replace `--network host` and `127.0.0.1` with `-p 8787:8787` and `host.docker.internal`.)*

### Prebuilt Release Zip

1. Stop the running `artex-rs` process.
2. Download and extract the newer `artex-rs-<version>-<os>-<arch>.zip` from GitHub Releases.
3. Copy your existing `config.json` and `data/` into the new folder (or pass `--config` / `--data`).
4. Run `./artex-rs --check-deps`, then start `artex-rs` and open **`http://127.0.0.1:8787`**.

---

## Additive Major Upgrade Reference

This upgrade is **100% additive**: zero existing files were deleted, zero existing public structs/functions/CLI flags/tests were removed, and the bundled `web-dist/` WebUI is served at runtime (`ARTEX_WEB_DIST_DIR`, `./web-dist`, or `<exe_dir>/web-dist`). Zero new external crates were added (reusing only dependencies already locked in `Cargo.toml` / `Cargo.lock`).

## New Modules by Crate

| Crate | Added Modules | Capabilities |
| :--- | :--- | :--- |
| `norma-rs` | `gemini_tools`, `retry`, `recorder`, `mcp_client` | Gemini `functionDeclarations`/`functionCall`/`functionResponse` tool-calling, `RetryPolicy` (`retry_*` DB parity), `InMemoryLlmRecorder` with secret redaction, external HTTP MCP JSON-RPC client & `McpToolAdapter` |
| `artex-db` | `pg_tasks`, `pg_findings`, `pg_ops`, `sqlite_ext` | Schema-accurate PostgreSQL repositories matching `0001_schema.sql` across tasks/categories/templates/archives/scope/constraints/graph/findings/cases/retests/intelligence/LLM/agents/triggers/tools/MCP/tokens/notifications/schedules/logs, plus SQLite traffic delete/search/flow/DNS/stats/verified-blob extensions |
| `artex-agent` | `dual_graph_v2` | Schema-accurate dual-graph toolset (`exploration_nodes.payload`, CHECK-valid `goal='met'`, `fact='confirmed'`, `finding='confirmed'`, atomic `notification_events`, fingerprint-deduped `task_intelligence`) |
| `artex-engine` | `worker_runner`, `schedule_runner`, `trigger_runner`, `notify_dispatcher` | Autonomous `AgentRunner` intent loop, calendar `task_schedules` evaluator (`once`/`weekly`/`timezone_mode`), interval/event `agent_triggers` matcher, and lease/retry `notification_events` outbox dispatcher |
| `artex-report` | `formats` | **SARIF 2.1.0**, structured **JSON** (with severity breakdown), and sanitized offline **HTML** (`ammonia` + CSP) alongside Markdown & CSV |
| `artex-evidence` | `bundle` | Snapshot listing, SHA-256 tamper verification, and portable ZIP evidence bundle export |
| `artex-sync` | `plugins`, `backup_pg` | Read-only `scopesentry-plugins/manifest.json` loader & SHA-256 verifier (32 plugins), and logical PostgreSQL JSONL + `.tar.zst` backup packer excluding `jwt.key`, `*.tmp`, `llm_profiles`, and `api_tokens` |
| `artex-server` | `routes/*` (11 domain routers + `mcp_v2`), `metrics`, `rate_limit`, `ssrf_guard_mw`, `repeater_v2`, `schema_compat` | Modular HTTP API parity ahead of legacy `/api/*` fallback, complete `11/11` MCP tool dispatcher with token quotas and exact `mcp_audit_log` writes, Prometheus metrics, token-bucket rate limiter, SSRF-guarded Repeater v2 (with batch & diff), and live 63 PG / 5 SQLite schema health endpoint |

## New Environment Variables

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `ARTEX_ALLOW_PRIVATE_TARGETS` | `false` | Set `1`/`true` to permit RFC1918 & loopback targets on `POST /api/v2/repeater/*` for authorized lab environments (cloud metadata link-local `169.254.169.254` stays blocked) |
| `ARTEX_RATE_LIMIT_LOGIN_PER_MIN` | `20` | Token-bucket rate limit per client key on `POST /api/auth/login` |
| `ARTEX_RATE_LIMIT_REPEATER_PER_MIN` | `120` | Token-bucket rate limit on `POST /api/v2/repeater/*` |
| `ARTEX_RATE_LIMIT_MCP_PER_MIN` | `120` | Token-bucket rate limit per source IP on `POST /mcp` |
| `ARTEX_PLUGINS_DIR` | `./scopesentry-plugins` | Directory containing `manifest.json` and staged ScopeSentry plugin archives |

## Additive `/api/v2/*` Endpoints

- `GET /api/v2/metrics/prometheus` — Prometheus exposition format (`0.0.4`)
- `GET /api/v2/system/schema-health` — Checks all 63 PostgreSQL + 5 SQLite tables and lists legacy compatibility notes
- `GET /api/v2/findings/export?format=md|csv|json|html|sarif` — Multi-format finding exporter
- `GET /api/v2/evidence/snapshots` & `GET /api/v2/evidence/snapshots/{id}/verify` — Evidence listing & SHA-256 verification
- `GET /api/v2/traffic/stats` & `GET /api/v2/traffic/search` — Traffic metrics & multi-field filter
- `POST /api/v2/repeater/send`, `POST /api/v2/repeater/batch`, `POST /api/v2/repeater/diff` — SSRF-guarded HTTP repeater v2 (max 20 batch) & line diff
- `GET /api/v2/plugins`, `GET /api/v2/plugins/{name}`, `GET /api/v2/plugins/{name}/verify` — Staged ScopeSentry plugin catalog & SHA-256 verification
- `GET /api/v2/schedules/{id}/history` — Schedule transition history

## Legacy Schema Mismatches Handled Safely

All 5 pre-existing functions/handlers remain in source code for additive safety while the router serves schema-accurate replacements:
1. `POST /mcp` -> `routes::mcp_v2::serve_mcp_v2` (writes exact `mcp_audit_log (tool, args, ok, result, remote_addr, duration_ms)` and serves all 11 advertised tools)
2. `GET /api/exploration/findings` & `/export` -> `routes::findings::list_findings_v2` / `export_findings_v2` (uses `vulnclass`, `name`, `evidence`, `remark`, `report`)
3. `POST /api/tasks/{id}/control` -> `routes::tasks::control_task_v2` (normalizes `"stop"` -> `"done"` to satisfy `tasks.status` CHECK)
4. `artex_agent::dual_graph_v2` (uses `exploration_nodes.payload`, CHECK-valid states, `activity.node_id`, and `task_intelligence.(kind, fingerprint, confidence, evidence)`)
5. `PgStore::insert_server_log_v2` (uses `server_logs (level, tag, text)`)

## Mandatory PostgreSQL Mode

- PostgreSQL is **always required** when starting `artex-rs` (self-hosted safety; no silent `pg = None` degraded mode).
- `--allow-db` (alias `--require-db`, default `true`) and `--pg-connect-retries` (default `3`, `15s` per attempt, `2s` pause) control startup connection behavior via `crates/artex-bin/src/db_guard.rs` with password-redacted DSN logs (`redact_dsn`). The legacy `allow_no_db` field is kept hidden internally (`hide = true`) only so old invocations warn and still enforce PostgreSQL.
- `GET /api/v2/health/db` checks live PostgreSQL readiness via `pg.ping()` (`200` when connected, `503` if unavailable), leaving legacy `GET /api/health` returning `{"ok":true}` untouched.
- Existing `Option<PgStore>` signatures in `AppState` and handlers remain intact so architecture and offline `cargo test` runs stay unchanged.
