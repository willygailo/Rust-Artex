# Rust-Artex Setup Guide — macOS

Copy-paste, step-by-step setup for **macOS** (`arm64` Apple Silicon and `amd64` Intel). Other OSes: [Linux](linux.md) · [Windows](windows.md) · [Docs Hub](../README.md).

> **Note on `v0.3.35` Release Zips:** Prebuilt `v0.3.35` zip archives were built before `web-dist/` and the latest setup-script fixes were merged into `main`. Clone `main` below (or use the GHCR Docker image) to get the bundled WebUI immediately until `v0.3.36` is released.

---

## Step 1: Install Prerequisites (Homebrew & Xcode CLT)

Skip any command for tools you already have installed:

```bash
# Xcode Command Line Tools (C compiler / linker)
xcode-select --install

# Homebrew (if missing)
/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
```

## Step 2: Clone the Repository

```bash
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex
```

## Step 3: Run the macOS Setup Script

Installs `postgresql@17` via Homebrew (and `rustup` if Rust `< 1.85`), starts PostgreSQL, creates the `artex` role/database + `config.json` (`0600`), builds `artex-rs`, and runs `--check-deps`:

```bash
./scripts/setup-macos.sh --auto-install
```

*(Optional read-only check before installing: `./scripts/setup-macos.sh --check-only`.)*

*(Optional — add Homebrew's keg-only `postgresql@17` tools to your permanent shell `PATH`:)*

```bash
echo 'export PATH="$(brew --prefix postgresql@17)/bin:$PATH"' >> ~/.zshrc && source ~/.zshrc
```

*(Optional skill helpers — only run if you need headless browser harvesting or Playwright CLI:)*

```bash
./scripts/setup-macos.sh --skip-build --with-skills-deps --with-playwright
```

## Step 4: Set an LLM API Key *(Optional)* & Start Rust-Artex

```bash
# Optional for UI; required for agent runs (replace <YOUR_KEY>)
export ANTHROPIC_API_KEY="<YOUR_KEY>"
# or: export OPENAI_API_KEY="<YOUR_KEY>"

./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

## Step 5: Open the WebUI & Verify

Open **`http://127.0.0.1:8787`** in your browser *(do **not** open `0.0.0.0:8787`)* and create your admin password on the initial setup screen.

Or open and verify from a second terminal:

```bash
open http://127.0.0.1:8787
curl -sS http://127.0.0.1:8787/api/health
curl -sS http://127.0.0.1:8787/api/v2/health/db
curl -sS http://127.0.0.1:8787/api/v2/system/schema-health
```

Expected: `/api/v2/health/db` returns `"ok":true,"status":"connected"` and `/api/v2/system/schema-health` reports `63` PostgreSQL tables and `5` SQLite traffic tables.

---

## Alternative A: Docker Desktop (GHCR)

If PostgreSQL is running on your Mac host, Docker Desktop resolves it via `host.docker.internal`:

```bash
docker pull ghcr.io/willygailo/rust-artex:latest
docker run --rm -p 8787:8787 -v artex-data:/data \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@host.docker.internal:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

Then open **`http://127.0.0.1:8787`**.

## Alternative B: Prebuilt Release Zip

Download `artex-rs-<version>-macos-arm64.zip` or `artex-rs-<version>-macos-amd64.zip` from GitHub Releases, extract it, `cd` into the extracted folder, and run:

```bash
xattr -d com.apple.quarantine ./artex-rs 2>/dev/null || true
./scripts/setup-macos.sh --skip-build --auto-install
./artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

*(Flags supported by [`scripts/setup-macos.sh`](../../scripts/setup-macos.sh): `--check-only`, `--auto-install`, `-y`/`--yes`, `--skip-build`, `--with-skills-deps`, `--with-playwright`, `--pg-port`, `--pg-db`, `--pg-user`.)*

---

## Daily Operations

- **Check dependencies anytime:**
  ```bash
  ./target/release/artex-rs --check-deps
  ```
- **Stop the server:** Press `Ctrl+C` in the terminal running `artex-rs`, or:
  ```bash
  pkill -TERM -x artex-rs || true
  ```
- **Update after `git pull`:** See [Upgrade Guide](../UPGRADE_GUIDE.md).
- **Uninstall / wipe data:** See [DELETED-ARTEX.md](../../DELETED-ARTEX.md).

---

## Troubleshooting

| Symptom | Fix |
| :--- | :--- |
| `Homebrew is required` | Install Homebrew using Step 1; Apple Silicon uses `/opt/homebrew`, Intel uses `/usr/local`. |
| `psql: command not found` | Add `"$(brew --prefix postgresql@17)/bin"` to `~/.zshrc` (see Step 3). |
| `"artex-rs" cannot be opened because the developer cannot be verified` | Clear Gatekeeper quarantine: `xattr -d com.apple.quarantine ./artex-rs`. |
| `pool timed out while waiting for an open connection` | Start/restart PostgreSQL: `brew services restart postgresql@17` and check `pg_isready -h 127.0.0.1 -p 5432`. |
| `password authentication failed for user "artex"` | Delete `config.json` and re-run `./scripts/setup-macos.sh --skip-build` (updates role password via `ALTER ROLE`). |
| `address already in use` on `:8787` or `:8788` | Stop the existing `artex-rs` process or pass a different `--addr` / `--proxy`. |
| Browser fails to open `0.0.0.0:8787` | Open **`http://127.0.0.1:8787`** instead (`0.0.0.0` is only the server bind address). |

---

## Notes

- **Optional runtime deps:** Docker Desktop (`SandboxManager`), Python 3 (stdlib only for `skills/api-recon/scripts/*.py`), Node.js + `puppeteer-core` (`--with-skills-deps`) + Chrome/Chromium, `@playwright/cli` (`--with-playwright`).
- **Not auto-downloaded:** Third-party scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) are never downloaded automatically.
- **Process guard backend:** `ps_tree_rss_sampling` (`ps` process-tree RSS, `killpg`).
- **Transparent proxy:** `SO_ORIGINAL_DST` is Linux-only; macOS returns `Unsupported`.
