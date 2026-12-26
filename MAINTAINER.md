<div align="center">

# Maintainer

<a href="https://github.com/willygailo">
  <img src="https://github.com/willygailo.png?size=150" width="150" height="150" alt="willygailo GitHub Avatar" style="border-radius: 50%;" />
</a>

## **[@willygailo](https://github.com/willygailo)**

**Rust Workspace Maintainer** · **Cross-Platform Runtime & CI** · **Skills & ScopeSentry Plugins** · **Authorized Security Workflows**

[![GitHub Profile](https://img.shields.io/badge/GitHub-willygailo-181717?style=for-the-badge&logo=github)](https://github.com/willygailo)
[![Facebook](https://img.shields.io/badge/Facebook-willy.jr.carnasa.gailo-1877F2?style=for-the-badge&logo=facebook&logoColor=white)](https://web.facebook.com/https.willy.jr.carnasa.gailo2026.2027)
[![CI](https://img.shields.io/github/actions/workflow/status/willygailo/Rust-Artex/ci.yml?branch=main&style=for-the-badge&logo=githubactions&label=CI)](https://github.com/willygailo/Rust-Artex/actions/workflows/ci.yml)
[![Releases](https://img.shields.io/badge/Releases-Rust--Artex-0969DA?style=for-the-badge&logo=github)](https://github.com/willygailo/Rust-Artex/releases)
[![Issues](https://img.shields.io/badge/Issues-Report%20Bug-D73A4A?style=for-the-badge&logo=github)](https://github.com/willygailo/Rust-Artex/issues)

</div>

---

## About This Maintainership

**`willygailo/Rust-Artex`** is maintained by **[@willygailo](https://github.com/willygailo)** as a **14-crate Rust workspace (`0.3.35`, Rust Edition 2024, `AGPL-3.0-only`)** built with pure `rustls` and an embedded Next.js static UI (`web-dist/`, 450 files via `rust-embed`). It targets **Linux (`amd64`, `arm64`)**, **macOS (`arm64`, `amd64`)**, and **Windows (`amd64`)**, bundling PostgreSQL (`63` tables) and SQLite traffic storage (`5` tables), a MITM recording proxy, stateless `/mcp` server support, `9` bundled skills (`skills/`), and `32` staged ScopeSentry plugins (`scopesentry-plugins/`).

Maintenance focuses on cross-platform reliability, clean CI/release automation, strict secret and backup hygiene, accurate documentation, and authorized, non-destructive assessment workflows.

---

## Maintained Components

| Component | Path | What Is Maintained |
| :--- | :--- | :--- |
| **Workspace & Config** | [`Cargo.toml`](Cargo.toml), [`Cargo.lock`](Cargo.lock), [`config.example.json`](config.example.json) | Edition 2024 workspace manifest (`0.3.35`, `AGPL-3.0-only`), locked dependency graph (pure `rustls`, cached `windows-sys` Job Objects), and sample PostgreSQL config |
| **Binary & HTTP / MCP Server** | [`crates/artex-bin`](crates/artex-bin), [`crates/artex-server`](crates/artex-server) | `artex-rs` CLI entrypoint, Axum router, JWT & HTTP Basic Auth, SSE streams, `POST /mcp` token-scoped endpoint, embedded `web-dist/` serving, `0o600` Unix `jwt.key`, and `willygailo/Rust-Artex` update check (`ARTEX_UPDATE_REPO`) |
| **Core & Persistence** | [`crates/artex-core`](crates/artex-core), [`crates/artex-db`](crates/artex-db) | Config & env overrides (`ARTEX_SHELL`, `ARTEX_UPDATE_REPO`, `ARTEX_PG_DSN`, etc.), secret/DSN redaction, 20-UA browser pool, 63-table PostgreSQL schema (`sqlx`), and 5-table SQLite traffic store (`rusqlite` bundled) |
| **Engine, Agent & LLM SDK** | [`crates/artex-engine`](crates/artex-engine), [`crates/artex-agent`](crates/artex-agent), [`crates/norma-rs`](crates/norma-rs) | `TaskEngine`, `EngineManager`, cron scheduler, built-in roles, dual-graph tool registration, Anthropic/OpenAI/Gemini providers, NOA compression, and `SKILL.md` loader |
| **Sandbox, Traffic & Intercept** | [`crates/artex-sandbox`](crates/artex-sandbox), [`crates/artex-traffic`](crates/artex-traffic), [`crates/artex-intercept`](crates/artex-intercept) | Cross-platform shell resolver (`bash`/`sh` on Unix; `pwsh`/`powershell`/`cmd` on Windows), Unix `killpg`, Linux `/proc` & macOS `ps` RSS sampling, Windows Job Objects, `DOCKER_HOST`-aware `bollard` client, MITM CA (`0o600` Unix key perms), SSRF guard, and approval/static checks |
| **Evidence, Notify, Report & Sync** | [`crates/artex-evidence`](crates/artex-evidence), [`crates/artex-notify`](crates/artex-notify), [`crates/artex-report`](crates/artex-report), [`crates/artex-sync`](crates/artex-sync) | SHA-256 evidence snapshots, webhook/HMAC & SMTP notifications, Markdown/CSV finding exports, POSIX `/` normalized `.tar.zst` backups (excluding `jwt.key` & `*.tmp` at any depth), and ScopeSentry client |
| **Embedded WebUI** | [`web-dist/`](web-dist/) | 450 pre-exported Next.js static files embedded at compile time by [`crates/artex-server/src/webui.rs`](crates/artex-server/src/webui.rs) |
| **Branding & Parity Specs** | [`docs/assets/`](docs/assets/), [`docs/reverse-spec/`](docs/reverse-spec/) | README hero banner (`rust-artex-banner.jpg`) and reverse-engineered route/symbol references (`348` routes in [`exact_http_routes.txt`](docs/reverse-spec/exact_http_routes.txt)) |
| **Skills Library (9 Skills)** | [`skills/`](skills/) | 9 `*/SKILL.md` agent skill packs loaded dynamically via `ARTEX_SKILL_DIR` (default `./skills`) |
| **ScopeSentry Plugins (32)** | [`scopesentry-plugins/`](scopesentry-plugins/) | 17 custom Go plugins (`custom/`) + 15 built-in wrapper stubs (`builtin-wrappers/`) indexed in [`manifest.json`](scopesentry-plugins/manifest.json) |
| **Cross-Platform CI & Releases** | [`.github/workflows/ci.yml`](.github/workflows/ci.yml), [`.github/workflows/release.yml`](.github/workflows/release.yml) | `actions/checkout@v7` (SHA-256 repo compatible), CI matrix (`linux-amd64`, `linux-arm64`, `macos-arm64`, `windows-amd64`), and 5-target release `.zip` packaging (`+ macos-amd64`) with `SHA256SUMS` |
| **Documentation & Policy** | [`README.md`](README.md), [`SECURITY.md`](SECURITY.md), [`CONTRIBUTORS.md`](CONTRIBUTORS.md), [`LICENSE`](LICENSE) | English-only setup/CLI/API reference, vulnerability disclosure policy, contributor credits, and `AGPL-3.0-only` license |

---

## Stability & Maintenance Standards

- **Reproducible locked builds:** Release workflows build with `cargo build --release --locked -p artex-bin` and pure `rustls` (zero OpenSSL dependency).
- **Cross-platform verification:** Every push and PR to `main` runs `cargo check --workspace`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets` on Linux (`amd64`, `arm64`), macOS (`arm64`), and Windows (`amd64`).
- **SHA-256 repository compatibility:** Workflows pin `actions/checkout@v7` so runners initialize repositories with `--object-format=sha256` cleanly.
- **Secret, key & backup hygiene:** `config.json`, `.env*`, `data/`, `keys/`, `backups/`, `target/`, and `/artex` remain gitignored; Unix creates `jwt.key` and `artex-ca.key` with mode `0o600`; `.tar.zst` backups normalize paths to `/` and exclude `jwt.key` and `*.tmp` at any depth.
- **Release integrity:** Tagged releases (`v*.*.*`) bundle `artex-rs` (or `artex-rs.exe`), `config.example.json`, `skills/`, `LICENSE`, `README.md`, and `SECURITY.md` into `artex-rs-<version>-<os>-<arch>.zip` alongside `SHA256SUMS`.
- **Authorized use only:** All code, skills, and staged plugins are intended strictly for owned systems, isolated labs, or explicitly authorized security testing.

---

## Recent Milestones (`main`)

| Commit / Run | Highlights |
| :--- | :--- |
| **`adf81d6`** ([CI Run #51884936773](https://github.com/willygailo/Rust-Artex/actions/runs/51884936773)) | Upgraded `actions/checkout@v4` to `@v7` for SHA-256 repo support — all 4 CI matrix jobs green (`linux-amd64`, `linux-arm64`, `macos-arm64`, `windows-amd64`) |
| **`93e5e17`** | Added cross-platform Linux, macOS, and Windows runtime support (`detect_shell`, Unix `killpg`, macOS `ps` RSS sampling, Windows Job Objects, POSIX backup normalization, `DOCKER_HOST` support, `ARTEX_SHELL`/`ARTEX_UPDATE_REPO`, `.exe`-safe self-update backup path, `0o600` Unix keys, `config.example.json`, `ci.yml`, `release.yml`) |
| **`ccda262`** | Rewrote `README.md` in English aligned with the Rust workspace and added `docs/assets/rust-artex-banner.jpg` |
| **`9e6f203` / `046a06a`** | Published the 14-crate Rust workspace, embedded `web-dist/`, and `docs/reverse-spec/` to `willygailo/Rust-Artex` (`AGPL-3.0-only`, SHA-256 Git repo) |
| **`c624590`** | Staged initial skills library and ScopeSentry plugin archives (`scopesentry-plugins/`) |

---

## SHA-256 Commit Links (IDE Graph 404 Workaround)

`willygailo/Rust-Artex` uses **SHA-256 Git object format** (`extensions.objectformat=sha256`, **64-character** commit IDs). Some IDE Source Control Graph / GitLens versions still assume SHA-1 (**40 characters**) and slice off the first 24 characters when building GitHub URLs, causing `404 Not Found` on click even though the commits exist on GitHub.

- **Browse commits directly:** [https://github.com/willygailo/Rust-Artex/commits/main](https://github.com/willygailo/Rust-Artex/commits/main)
- **Print valid full 64-char commit URLs:**
  ```bash
  ./scripts/gh-commits.sh 15
  # or without the script:
  git log -n 15 --format="https://github.com/willygailo/Rust-Artex/commit/%H  %s"
  ```
- **Short prefixes work too:** e.g. `https://github.com/willygailo/Rust-Artex/commit/c4cd2fa` returns `HTTP 200`. Keep your IDE and GitLens updated for full SHA-256 support.

---

## Bug Reports & Contact

Found a bug, platform-specific build issue, or want to suggest an improvement?

- **Issues & Bug Reports:** [github.com/willygailo/Rust-Artex/issues](https://github.com/willygailo/Rust-Artex/issues)
- **GitHub:** [https://github.com/willygailo](https://github.com/willygailo)
- **Facebook:** [https://web.facebook.com/https.willy.jr.carnasa.gailo2026.2027](https://web.facebook.com/https.willy.jr.carnasa.gailo2026.2027)

When reporting a bug, please include your OS/architecture (`linux`/`macos`/`windows`, `amd64`/`arm64`), `artex-rs --print-version` output, and redacted logs — **never share `config.json`, `.env`, API keys, `jwt.key`, `artex-ca.key`, or real target credentials**.

---

## Credits & License

- **Original ARTEX:** [Autumn-27](https://github.com/Autumn-27)
- **Community Forks / References:** [RuoJi6/ARTEX](https://github.com/RuoJi6/ARTEX) · [BaaRai/ARTEX](https://github.com/BaaRai/ARTEX)
- **Agent SDK & Asset Sync References:** [Autumn-27/norma](https://github.com/Autumn-27/norma) · [Autumn-27/ScopeSentry](https://github.com/Autumn-27/ScopeSentry)
- **License:** Distributed under **GNU Affero General Public License v3.0 (`AGPL-3.0-only`)** — see [LICENSE](LICENSE).
- **Disclaimer:** Intended strictly for owned systems, isolated labs, or explicitly authorized security testing.
