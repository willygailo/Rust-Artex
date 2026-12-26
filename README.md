<p align="center">
  <img src="docs/assets/rust-artex-banner.jpg" alt="Rust-Artex — Autonomous Security Assessment Engine" width="100%" />
</p>

# Rust-Artex

Full Rust workspace port (`0.3.35`, Rust Edition 2024) of **ARTEX** — an AI-driven autonomous security assessment platform with the bundled Next.js static WebUI (`web-dist/`, 450 files served at runtime; override via `ARTEX_WEB_DIST_DIR`).

**License:** [AGPL-3.0-only](LICENSE) · **Docs:** [docs/README.md](docs/README.md) · **Upgrade:** [docs/UPGRADE_GUIDE.md](docs/UPGRADE_GUIDE.md) · **Uninstall:** [DELETED-ARTEX.md](DELETED-ARTEX.md) · **Security:** [SECURITY.md](SECURITY.md) · **Maintainer:** [MAINTAINER.md](MAINTAINER.md) · **Contributors:** [CONTRIBUTORS.md](CONTRIBUTORS.md)

> **Authorized Use Only:** Intended strictly for owned systems or explicitly authorized, non-destructive security testing and local research. See [SECURITY.md](SECURITY.md) for responsible disclosure guidance.

---

## Status & Scope Notes

- This repository contains the **14-crate Rust workspace** (`crates/`), the **bundled static WebUI** (`web-dist/`, 450 files served automatically at runtime), reverse-engineered parity specifications (`docs/reverse-spec/`), bundled agent skills (`skills/`), and staged ScopeSentry plugins (`scopesentry-plugins/`). Override the UI folder anytime with `ARTEX_WEB_DIST_DIR` (if absent, `/` falls back to an API-mode status page).

- **Go/Docker source files are not in this repository** (`install.sh`, `build.sh`, `dev.sh`, `update.sh`, `start.sh`, `docker-compose.yml`, `source-artex/`, and `web/` are not present here). Build and run using Cargo and the `artex-rs` binary described below.
- **HTTP route parity:** Core routes and additive domain routers under [`crates/artex-server/src/routes/`](crates/artex-server/src/routes/) are wired in [`crates/artex-server/src/router.rs`](crates/artex-server/src/router.rs) (`300` `.route()` definitions total, plus `/api/v2/*` endpoints). Any remaining unmatched `/api/*` paths fall through to HTTP `501 Not Implemented` with `"spec_ref": "docs/reverse-spec/exact_http_routes.txt"` (348 routes cataloged).
- **Runtime behaviors to note:**
  - `GET /api/system/metrics` reports the active OS enforcement backend dynamically: `proc_tree_rss_sampling` (Linux), `ps_tree_rss_sampling` (macOS), or `windows_job_object_memory_limit` (Windows).
  - `GET /api/update/check` queries `willygailo/Rust-Artex` releases by default (override via `ARTEX_UPDATE_REPO`), expecting `artex-rs-{version}-{os}-{arch}.zip`.
  - `GET /api/sync/scopesentry/status` currently returns a static unconfigured placeholder (`"configured": false`).
  - `GET /api/system/backup/status` reports readiness and a `tar.zst` manifest template (`table_count: 63`).

---

## Repository Layout

| Path | Description |
| :--- | :--- |
| [`Cargo.toml`](Cargo.toml) / [`Cargo.lock`](Cargo.lock) | Rust workspace manifest (Edition 2024, version `0.3.35`, `AGPL-3.0-only`) |
| [`config.example.json`](config.example.json) | Sample PostgreSQL configuration file (copy to `config.json`) |
| [`.github/workflows/`](.github/workflows/) | Cross-platform CI ([`ci.yml`](.github/workflows/ci.yml)), manual macOS CI ([`ci-macos.yml`](.github/workflows/ci-macos.yml)), 5-target release packaging ([`release.yml`](.github/workflows/release.yml)), and GHCR publish ([`publish-package.yml`](.github/workflows/publish-package.yml)) |
| [`scripts/`](scripts/) | Dedicated OS setup scripts ([`setup-linux.sh`](scripts/setup-linux.sh), [`setup-macos.sh`](scripts/setup-macos.sh), [`setup-windows.ps1`](scripts/setup-windows.ps1)) and SHA-256 commit URL helper ([`gh-commits.sh`](scripts/gh-commits.sh)) |
| [`docs/`](docs/README.md) | Docs hub, per-OS setup guides ([`docs/setup/`](docs/setup/linux.md)), [upgrade guide](docs/UPGRADE_GUIDE.md), assets, and parity specs (`docs/reverse-spec/`) |
| [`DELETED-ARTEX.md`](DELETED-ARTEX.md) | Full uninstall, reset, and wipe guide for Linux, macOS, and Windows |
| [`crates/`](crates/) | 14 workspace crates (binary `artex-rs` is in `crates/artex-bin`) |
| [`web-dist/`](web-dist/) | 450 pre-exported Next.js static UI files served at runtime by [`crates/artex-server/src/webui.rs`](crates/artex-server/src/webui.rs) (override via `ARTEX_WEB_DIST_DIR`; also checks beside the executable) |
| [`docs/assets/`](docs/assets/) | Project branding assets (README hero banner) |
| [`docs/reverse-spec/`](docs/reverse-spec/) | Parity reference files (`artex_go_files.txt`, `artex_symbols.txt`, `exact_http_routes.txt`, `webui_manifest.json`) |
| [`skills/`](skills/) | 9 agent skill definitions (`*/SKILL.md`) loaded dynamically from `ARTEX_SKILL_DIR` (default `./skills`) |
| [`scopesentry-plugins/`](scopesentry-plugins/) | 32 deduplicated ScopeSentry plugin archives (`17` custom Go plugins + `15` built-in wrapper stubs); see [`scopesentry-plugins/README.md`](scopesentry-plugins/README.md) |

---

## Architecture

```mermaid
flowchart TB
  UI["Bundled Static WebUI (web-dist/ | ARTEX_WEB_DIST_DIR)"] --> SRV["artex-server (axum HTTP, SSE, JWT, Basic Auth)"]
  MCP["External MCP Clients (POST /mcp)"] --> SRV
  SRV --> ENG["artex-engine (TaskEngine, EngineManager, Cron)"]
  ENG --> AG["artex-agent (roles and dual-graph toolset)"]
  AG --> NRM["norma-rs (Anthropic, OpenAI, Gemini, NOA, Skills)"]
  SRV --> PG["PostgreSQL (artex-db: 63 tables)"]
  SRV --> SQ["SQLite Traffic Store (artex-db: 5 tables)"]
  SRV --> EV["artex-evidence (SHA-256 snapshots)"]
  ENG --> SBX["artex-sandbox (Docker/bollard, tool guard)"]
  ENG --> INT["artex-intercept (approval guard, static checks)"]
  PX["artex-traffic (MITM proxy, CA, SSRF guard)"] --> SQ
  SRV --> NOT["artex-notify (SMTP / webhook)"]
  SRV --> REP["artex-report (Markdown / CSV export)"]
  SRV --> SYN["artex-sync (tar.zst backup, archives, ScopeSentry)"]
```

### Workspace Crates

| Crate | Path | Responsibility |
| :--- | :--- | :--- |
| `artex-bin` | [`crates/artex-bin`](crates/artex-bin) | CLI entrypoint producing the `artex-rs` binary |
| `artex-server` | [`crates/artex-server`](crates/artex-server) | Axum router, JWT & HTTP Basic Auth, SSE streams, `/mcp` server, GitHub release check, runtime `web-dist/` serving |
| `artex-core` | [`crates/artex-core`](crates/artex-core) | Configuration & env overrides, secret/DSN redaction, HTTP User-Agent pool (20 browser UAs), password hashing, WebFetch, enrichment, shared types |
| `artex-db` | [`crates/artex-db`](crates/artex-db) | PostgreSQL (`sqlx`, 63-table idempotent schema) and SQLite traffic store (`rusqlite`, 5 tables), scope matching, DSL & SQL splitting |
| `artex-engine` | [`crates/artex-engine`](crates/artex-engine) | `TaskEngine`, `EngineManager`, stream events, and cron scheduler |
| `artex-agent` | [`crates/artex-agent`](crates/artex-agent) | Built-in role specs, prompt templates, and dual-graph tool registration |
| `norma-rs` | [`crates/norma-rs`](crates/norma-rs) | Agent runtime, Anthropic/OpenAI/Gemini providers, LLM pool/circuit breaker, message compression (`noa`), tool registry, `SKILL.md` loader |
| `artex-traffic` | [`crates/artex-traffic`](crates/artex-traffic) | MITM recording proxy, CA authority, egress blacklist, proxy routing, SSRF IP validation, transparent proxy helpers |
| `artex-intercept` | [`crates/artex-intercept`](crates/artex-intercept) | Intercept rules, approval guard, and static shell command risk inspection |
| `artex-sandbox` | [`crates/artex-sandbox`](crates/artex-sandbox) | Sandbox container management (`bollard`), path helpers, and guarded command execution |
| `artex-evidence` | [`crates/artex-evidence`](crates/artex-evidence) | SHA-256 request/response evidence snapshot storage |
| `artex-notify` | [`crates/artex-notify`](crates/artex-notify) | Notification events (webhook/HMAC and SMTP via `lettre`) |
| `artex-report` | [`crates/artex-report`](crates/artex-report) | Severity ranking, Markdown, and CSV finding export |
| `artex-sync` | [`crates/artex-sync`](crates/artex-sync) | `tar.zst` backup creation/extraction (excluding `jwt.key`), task archive (`v4`) manifest, and ScopeSentry HTTP client |

---

## Quick Start

### Supported Platforms

| OS | Architectures | Shell Default (`ARTEX_SHELL` overrides) | Process & Memory Guard |
| :--- | :--- | :--- | :--- |
| **Linux** | `amd64`, `arm64` | `bash -lc` (fallback `sh -c`) | `killpg` + `/proc` RSS+swap sampling |
| **macOS** | `arm64`, `amd64` | `bash -lc` (fallback `sh -c`) | `killpg` + `ps` process-tree RSS sampling |
| **Windows** | `amd64` | `pwsh.exe` → `powershell.exe` → `cmd.exe` | Windows Job Object (`KILL_ON_JOB_CLOSE` + `JOB_MEMORY`) |

Pure `rustls` is used across the workspace (no OpenSSL dependency). `SO_ORIGINAL_DST` transparent proxy redirection is Linux-only; other OSes return `Unsupported`. `jwt.key` and `artex-ca.key` are written with `0o600` permissions on Unix.

### Dependencies (Auto-Install vs Optional)

Core networking, TLS (`rustls` + `ring`), SQLite (`rusqlite` `bundled`), `zstd`, `tar`, `zip`, SMTP, and Docker API client are compiled into `artex-rs` — **no system OpenSSL, `libsqlite3`, or `libzstd` libraries are needed**.

| Category | Dependency | Auto-Install Policy |
| :--- | :--- | :--- |
| **Build-time (source builds)** | `git`, Rust (`>= 1.85`, Edition 2024), C compiler (`build-essential` / Xcode CLT / MSVC Build Tools) | Installed via OS script (`--auto-install` / `-AutoInstall`); skip with `--skip-build` for release zips |
| **Runtime (mandatory)** | **PostgreSQL** (`>= 14`, tested `17`/`18`) + `pg_isready`/`psql` | Opt-in via OS script only (never run privileged installs inside `artex-rs`) |
| **Runtime (agents)** | `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` (or custom `ARTEX_LLM_*`) | Presence check only (`--check-deps`) |
| **Runtime (optional)** | Docker Engine/Desktop, Python 3 (stdlib only for `skills/api-recon/scripts/*.py`), static `web-dist/` | Checked only (`--check-deps`) |
| **Runtime (optional skills)** | Node.js + `puppeteer-core` (`skills/api-recon/scripts/`), `@playwright/cli`, Chromium/Chrome | Opt-in flags: `--with-skills-deps`, `--with-playwright` |
| **Out of scope** | External scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) | **Never auto-downloaded** (supply-chain / authorized-use safety) |

### Dedicated Setup by OS

Each operating system has its own idempotent setup script and guide (never overwrites an existing `config.json`, restricts credentials with `0600` / `icacls`, and runs `artex-rs --check-deps`):

| OS | Script | Guide |
| :--- | :--- | :--- |
| **Linux** (`amd64`, `arm64`) | [`scripts/setup-linux.sh`](scripts/setup-linux.sh) (`--check-only` / `--auto-install`) | [`docs/setup/linux.md`](docs/setup/linux.md) |
| **macOS** (`arm64`, `amd64`) | [`scripts/setup-macos.sh`](scripts/setup-macos.sh) (`--check-only` / `--auto-install`) | [`docs/setup/macos.md`](docs/setup/macos.md) |
| **Windows** (`amd64`) | [`scripts/setup-windows.ps1`](scripts/setup-windows.ps1) (`-CheckOnly` / `-AutoInstall`) | [`docs/setup/windows.md`](docs/setup/windows.md) |
| **Container (GHCR)** | `docker pull ghcr.io/willygailo/rust-artex:latest` | See [`docs/setup/linux.md`](docs/setup/linux.md#alternative-a-docker-ghcr) |

### Copy-Paste Quickstart (Step 1 → Step 4)

> **Release zip note:** Prebuilt `v0.3.35` zips were built before `web-dist/` and setup-script fixes were merged into `main`. Clone `main` below (or use Docker `ghcr.io/willygailo/rust-artex:latest`) to get the bundled WebUI immediately until `v0.3.36` is released.

**Linux (`amd64` / `arm64`)** — full guide: [`docs/setup/linux.md`](docs/setup/linux.md)

```bash
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex
./scripts/setup-linux.sh --auto-install
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

**macOS (`arm64` / `amd64`)** — full guide: [`docs/setup/macos.md`](docs/setup/macos.md)

```bash
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex
./scripts/setup-macos.sh --auto-install
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

**Windows (`amd64`, PowerShell)** — full guide: [`docs/setup/windows.md`](docs/setup/windows.md)

```powershell
git clone https://github.com/willygailo/Rust-Artex.git
cd Rust-Artex
.\scripts\setup-windows.ps1 -AutoInstall
.\target\release\artex-rs.exe --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

**Docker (GHCR, requires a reachable PostgreSQL)**

```bash
docker pull ghcr.io/willygailo/rust-artex:latest
docker run --rm --network host -v artex-data:/data \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@127.0.0.1:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

**Open the WebUI & verify** *(always use `127.0.0.1`, **not** `0.0.0.0`)*:

- Browser: **`http://127.0.0.1:8787`** (first launch opens the admin setup screen)
- Diagnostics: `./target/release/artex-rs --check-deps` *(add `--doctor-json` for JSON)*
- Health check:
  ```bash
  curl -sS http://127.0.0.1:8787/api/health
  curl -sS http://127.0.0.1:8787/api/v2/health/db
  curl -sS http://127.0.0.1:8787/api/v2/system/schema-health
  ```

For updating after `git pull`, see [`docs/UPGRADE_GUIDE.md`](docs/UPGRADE_GUIDE.md). For resetting or uninstalling, see [`DELETED-ARTEX.md`](DELETED-ARTEX.md).

### Troubleshooting Common Errors

| Symptom | Fix |
| :--- | :--- |
| `pool timed out while waiting for an open connection` | PostgreSQL is stopped or on another port. Run `pg_isready -h 127.0.0.1 -p 5432` and verify `"port"` in `config.json`. |
| `password authentication failed for user "artex"` | `"password"` in `config.json` (or `ARTEX_PG_DSN`) does not match PostgreSQL. Delete `config.json` and re-run your OS setup script with `--skip-build` / `-SkipBuild` (resets password via `ALTER ROLE`), or update it manually. |
| `database "artex" does not exist` | Re-run your OS setup script (`./scripts/setup-linux.sh --skip-build`, `./scripts/setup-macos.sh --skip-build`, or `.\scripts\setup-windows.ps1 -SkipBuild`). |
| `template database "template1" has a collation version mismatch` | Common after Kali Rolling / Arch glibc upgrades — see [`docs/setup/linux.md`](docs/setup/linux.md#troubleshooting). |
| Old error message / missing flags after `git pull` | Rebuild with `cargo build --release --locked -p artex-bin` (see [`docs/UPGRADE_GUIDE.md`](docs/UPGRADE_GUIDE.md)). |
| WebUI shows API Mode instead of dashboard | Confirm `./web-dist/index.html` exists (or set `ARTEX_WEB_DIST_DIR=/path/to/dist`). Open **`http://127.0.0.1:8787`**, not `0.0.0.0:8787`. |
| `address already in use` on `:8787` or `:8788` | Stop the existing `artex-rs` instance or pass a different `--addr` / `--proxy`. |

### Test

```bash
cargo test --workspace
```

---

## CLI Options

Defined in [`crates/artex-bin/src/main.rs`](crates/artex-bin/src/main.rs):

| Flag | Default | Description |
| :--- | :--- | :--- |
| `-a`, `--addr <ADDR>` | `0.0.0.0:8787` | HTTP server bind address (bundled WebUI + API + SSE) |
| `-p`, `--proxy <PROXY>` | `127.0.0.1:8788` | Traffic-recording MITM proxy bind address (empty string disables proxy spawn) |
| `-c`, `--config <PATH>` | `./config.json` | Path to JSON config file |
| `-d`, `--data <PATH>` | `./data` | Data directory override (SQLite traffic DB, CA certs, `jwt.key`, evidence, tasks) |
| `--print-version` | `false` | Print `artex 0.3.35 (rust)` and exit |
| `--check-deps` (`--doctor`) | `false` | Run read-only dependency diagnostics (`0` = ready, `1` = missing required) |
| `--doctor-json` | `false` | Emit dependency diagnostics as JSON (implies `--check-deps`) |
| `--allow-db` (`--require-db`) | `true` | Enable and require PostgreSQL on startup (mandatory-DB mode) |
| `--pg-connect-retries <N>` | `3` | PostgreSQL startup connection retry attempts (`15s` timeout each, `2s` delay) |
| `-h`, `--help` | — | Print CLI help (`clap`) |
| `-V`, `--version` | — | Print package version (`clap`) |

---

## Environment Variables

Verified in [`crates/artex-core/src/config.rs`](crates/artex-core/src/config.rs) and [`crates/artex-core/src/http_identity.rs`](crates/artex-core/src/http_identity.rs):

| Variable | Default | Description |
| :--- | :--- | :--- |
| `ARTEX_PG_DSN` | Built from `database.*` | Full PostgreSQL connection URI override |
| `ARTEX_DATA_DIR` | `./data` | Runtime data directory (overridden by `--data`) |
| `ARTEX_SKILL_DIR` | `./skills` | Directory scanned for `*/SKILL.md` skills |
| `ARTEX_PLUGINS_DIR` | `./scopesentry-plugins` | Directory containing `manifest.json` and staged ScopeSentry plugins |
| `ARTEX_WEB_DIST_DIR` | `./web-dist` (or `<exe_dir>/web-dist`) | Static WebUI directory served at runtime (falls back to API mode when absent) |
| `ARTEX_ALLOW_PRIVATE_TARGETS` | `false` | Set `1`/`true` to allow RFC1918/loopback targets on `POST /api/v2/repeater/*` (link-local metadata stays blocked) |
| `ARTEX_RATE_LIMIT_LOGIN_PER_MIN` | `20` | Token-bucket rate limit on `POST /api/auth/login` |
| `ARTEX_RATE_LIMIT_REPEATER_PER_MIN` | `120` | Token-bucket rate limit on `POST /api/v2/repeater/*` |
| `ARTEX_RATE_LIMIT_MCP_PER_MIN` | `120` | Token-bucket rate limit per source IP on `POST /mcp` |
| `ARTEX_JWT_KEY_DIR` | `<data_dir>` | Directory holding `jwt.key` |
| `ARTEX_GATEWAY_TOKEN` | — | Optional gateway authentication token |
| `ARTEX_LLM_PROVIDER` | — | Default LLM provider name |
| `ARTEX_LLM_MODEL` | — | Default LLM model ID |
| `ARTEX_LLM_BASE_URL` | — | Custom LLM API base URL |
| `ARTEX_LLM_PROXY` | — | Proxy URL for LLM requests |
| `ANTHROPIC_API_KEY` | — | Anthropic API key |
| `OPENAI_API_KEY` | — | OpenAI API key |
| `ARTEX_HTTP_USER_AGENT` | Random from 20 browser UAs | Fixed printable-ASCII `User-Agent` override (blank or invalid falls back to random selection) |
| `ARTEX_TOOL_MEMORY_LIMIT_MB` | `2048` | Per-command memory limit in MiB (`0` disables) |
| `ARTEX_TOOL_TIMEOUT_S` | `120` | Per-command timeout in seconds (must be `> 0`) |
| `ARTEX_TOOL_PIDS_LIMIT` | `256` | Per-command PID limit |
| `ARTEX_TOOL_CGROUP_PARENT` | — | Optional cgroup parent path |
| `ARTEX_SHELL` | OS default | Override command shell (e.g., `bash`, `sh`, `pwsh.exe`, `powershell.exe`, `cmd.exe`) |
| `ARTEX_UPDATE_REPO` | `willygailo/Rust-Artex` | GitHub `owner/repo` queried by `GET /api/update/check` |
| `DOCKER_HOST` | Local socket / pipe | Docker daemon endpoint used by `bollard` (`SandboxManager`) |
| `RUST_LOG` | `info,artex=debug,tower_http=info` | Tracing filter (`EnvFilter` in [`main.rs`](crates/artex-bin/src/main.rs)) |

---

## Implemented Endpoints

Defined in [`crates/artex-server/src/router.rs`](crates/artex-server/src/router.rs) and [`crates/artex-server/src/mcp_server.rs`](crates/artex-server/src/mcp_server.rs). When HTTP Basic Auth is enabled, all routes except `POST /mcp` require either a valid Basic Auth header or the `artex_basic` `HttpOnly` cookie (12-hour `Max-Age=43200`, realm `Restricted`).

| Group | Method & Path | Notes |
| :--- | :--- | :--- |
| Health & Metrics | `GET /api/health`, `GET /api/v2/health/db` | `/api/health` returns `{"ok":true}` without leaking version; `/api/v2/health/db` verifies live PostgreSQL (`ping`) |
| Health & Metrics | `GET /api/version` | Requires admin Bearer JWT (`401` otherwise) |
| Health & Metrics | `GET /api/stats` | Dashboard stats (`503` if PostgreSQL unavailable) |
| Health & Metrics | `GET /api/system/metrics` | Runtime, uptime, active engines, Docker availability, tool limits |
| Auth | `GET /api/auth/status`, `POST /api/auth/init`, `POST /api/auth/login`, `POST /api/auth/change-password` | Admin password bootstrap (min 8 chars) and JWT auth |
| Basic Auth | `GET /api/basic-auth/check`, `GET`/`PUT /api/settings/basic-auth` | Optional HTTP Basic Auth settings |
| Streams | `GET /api/logs/stream`, `GET /api/exploration/activity/stream` | Server-Sent Events (SSE); disable buffering on reverse proxies |
| Tasks | `GET /api/tasks`, `GET /api/tasks/{id}`, `POST /api/tasks/{id}/control`, `POST /api/tasks/{id}/resume` | Task listing, inspection, and lifecycle control |
| Companies & Assets | `GET`/`POST /api/companies`, `DELETE /api/companies/{id}`, `GET /api/assets`, `GET /api/assets/counts` | Asset graph and company management |
| Findings | `GET /api/exploration/findings`, `GET /api/exploration/findings/export`, `GET /api/v2/findings/export` | Finding list plus `md`, `csv`, `json`, `html`, and `sarif` (2.1.0) exports |
| Traffic | `GET`/`DELETE /api/traffic`, `DELETE /api/traffic/all`, `GET /api/traffic/hosts`, `GET /api/traffic/exchange` | SQLite-backed MITM traffic inspection |
| Skills & Agents | `GET /api/skills`, `GET /api/agents` | Loads `SKILL.md` entries from `ARTEX_SKILL_DIR` and built-in agent roles |
| Intercept | `GET /api/intercept/pending`, `POST /api/intercept/pending/{id}/decide` | Approval queue and decisions |
| Sandbox, Proxy & Repeater | `GET /api/sandbox/status`, `GET /api/proxy/routes`, `GET /api/proxy/blacklist`, `POST /api/repeater/send` | Runtime sandbox, proxy routing/egress rules, HTTP repeater |
| Settings & Ops | `GET`/`PUT /api/settings`, `GET /api/notify/meta`, `GET /api/system/backup/status`, `GET /api/sync/scopesentry/status`, `GET`/`PUT /api/mcp-server/settings`, `GET /api/update/check` | Configuration, status metadata, and release check |
| Ops & V2 Extensions | `GET /api/v2/system/schema-health`, `GET /api/v2/metrics/prometheus`, `GET /api/v2/plugins`, `GET /api/v2/evidence/snapshots`, `GET /api/v2/traffic/stats`, `POST /api/v2/repeater/{send,batch,diff}` | Schema health (`63` PG / `5` SQLite), Prometheus metrics, plugin manifest & SHA-256 verification, evidence checks, SSRF-guarded Repeater v2 |
| MCP Server | `POST /mcp` | Stateless Streamable HTTP JSON-RPC (`initialize`, `tools/list`, `tools/call`; `11/11` advertised tools) |
| Fallback | `/api/{*rest}` | Returns HTTP `501 Not Implemented` referencing `docs/reverse-spec/exact_http_routes.txt` |

### MCP Server (`POST /mcp`)

`POST /mcp` explicitly bypasses HTTP Basic Auth and accepts only `Authorization: Bearer artex_mcp_<token>` tokens stored in PostgreSQL (`api_tokens`), returning `404` when disabled, `403` on any request carrying an `Origin` header, `403` when the source IP falls outside `allowlist_cidrs` (evaluating `X-Forwarded-For` only for `trusted_proxies`), `401` on missing/invalid/revoked tokens, and `503` when PostgreSQL is unavailable.

```bash
curl -sS http://127.0.0.1:8787/mcp \
  -H 'Authorization: Bearer artex_mcp_YOUR_TOKEN' \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

| Token Scope | Exposed Tools |
| :--- | :--- |
| `read` | `list_tasks`, `get_task`, `get_task_graph`, `list_task_findings`, `list_companies`, `list_task_categories`, `list_llm_profiles` |
| `task:create` | `spawn_task` |
| `task:control` | `pause_task`, `resume_task`, `add_task_hint` |

Every `tools/call` invocation is recorded in `mcp_audit_log`.

### Reverse Proxy Notes (SSE)

Both the UI and `/api/*` + SSE streams are served from the same port (`:8787`). When placing Nginx in front of `artex-rs`, disable response buffering for SSE:

```nginx
location / {
    proxy_pass http://127.0.0.1:8787;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;

    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 3600s;
    proxy_http_version 1.1;
    proxy_set_header Connection "";
}
```

---

## Bundled Skills & ScopeSentry Plugins

### Skills (`skills/`)

Loaded by `norma_rs::load_skills_from_dir` from `ARTEX_SKILL_DIR` (default `./skills`):

| Directory | Purpose |
| :--- | :--- |
| [`skills/api-recon/`](skills/api-recon/SKILL.md) | Web API endpoint discovery and static/runtime harvesting scripts |
| [`skills/playwright-cli/`](skills/playwright-cli/SKILL.md) | Browser automation, interaction testing, and Playwright workflows |
| [`skills/scopesentry/`](skills/scopesentry/SKILL.md) | ScopeSentry MCP management (projects, tasks, templates, assets, nodes) |
| [`skills/scopesentry-asset-intel/`](skills/scopesentry-asset-intel/SKILL.md) | Asset mapping and target intelligence (`ENScan`, `ICPAPPMP`, `fofa`, `hunter`, `quake`, `APKHandler`) |
| [`skills/scopesentry-plugins/`](skills/scopesentry-plugins/SKILL.md) | Index of the 32 staged ScopeSentry plugins, hashes, and default parameters |
| [`skills/scopesentry-port-edge/`](skills/scopesentry-port-edge/SKILL.md) | Port preparation, scanning, and fingerprinting (`SkipCdn`, `SkipSameIP`, `WafIpCheck`, `masscan`, `RustScan`, `fingerprintx`) |
| [`skills/scopesentry-subdomain-recon/`](skills/scopesentry-subdomain-recon/SKILL.md) | Subdomain discovery, takeover detection, and monitoring |
| [`skills/scopesentry-vuln-passive/`](skills/scopesentry-vuln-passive/SKILL.md) | Vulnerability, AI infrastructure, passive proxy, and template-monitoring plugins |
| [`skills/scopesentry-web-url-scan/`](skills/scopesentry-web-url-scan/SKILL.md) | HTTP probing, crawling, historical URLs, directory discovery, and secret scanning |

### ScopeSentry Plugins (`scopesentry-plugins/`)

See [`scopesentry-plugins/README.md`](scopesentry-plugins/README.md) and [`scopesentry-plugins/manifest.json`](scopesentry-plugins/manifest.json) for hashes and parameters (`17` custom Go plugins under `custom/` and `15` built-in wrapper stubs under `builtin-wrappers/`). Review plugin source code (`plugin.go`) before enabling any third-party plugin on a scan node.

---

## Credits, Compliance & License

- **Original ARTEX:** [Autumn-27](https://github.com/Autumn-27)
- **Community Forks / References:** [RuoJi6/ARTEX](https://github.com/RuoJi6/ARTEX) · [BaaRai/ARTEX](https://github.com/BaaRai/ARTEX)
- **Agent SDK & Asset Sync References:** [Autumn-27/norma](https://github.com/Autumn-27/norma) · [Autumn-27/ScopeSentry](https://github.com/Autumn-27/ScopeSentry)
- **Maintainer:** [@willygailo](https://github.com/willygailo) — see [MAINTAINER.md](MAINTAINER.md) and [CONTRIBUTORS.md](CONTRIBUTORS.md)

### Terms & Disclaimer

- Use this software only on **owned systems**, isolated labs, or targets for which you hold **explicit written authorization**.
- You are solely responsible for complying with all applicable cybersecurity, privacy, and computer-crime laws in your jurisdiction.
- Distributed under the **GNU Affero General Public License v3.0 (`AGPL-3.0-only`)** — see [LICENSE](LICENSE). Provided **AS IS**, without warranty of any kind.
