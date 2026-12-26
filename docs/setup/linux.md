# Rust-Artex Setup Guide — Linux

Copy-paste, step-by-step setup for **Linux** (`amd64` / `arm64`). Other OSes: [macOS](macos.md) · [Windows](windows.md) · [Docs Hub](../README.md).

> **Note on `v0.3.35` Release Zips:** Prebuilt `v0.3.35` zip archives were built before `web-dist/` and the latest setup-script fixes were merged into `main`. Clone `main` below (or use the GHCR Docker image) to get the bundled WebUI immediately until `v0.3.36` is released.

---

## Step 1: Clone the Repository

```bash
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex
```

## Step 2: Run the Linux Setup Script

Installs missing build tools (`git`, `curl`, C compiler, `openssl`, `rustup` if `< 1.85`) and PostgreSQL (`apt-get` on Debian/Ubuntu/Kali, `dnf` on Fedora/RHEL, `pacman` on Arch), starts PostgreSQL, creates the `artex` role/database + `config.json` (`0600`), builds `artex-rs`, and runs `--check-deps`:

```bash
./scripts/setup-linux.sh --auto-install
```

*(Optional read-only check before installing: `./scripts/setup-linux.sh --check-only`.)*

*(Optional skill helpers — only run if you need headless browser harvesting or Playwright CLI:)*

```bash
./scripts/setup-linux.sh --skip-build --with-skills-deps --with-playwright
```

## Step 3: Set an LLM API Key *(Optional for UI, Required for Agents)*

Skip this step if you only want to explore the WebUI and configure profiles in the browser. Replace `<YOUR_KEY>` with your own key (do not commit keys):

```bash
export ANTHROPIC_API_KEY="<YOUR_KEY>"
# or: export OPENAI_API_KEY="<YOUR_KEY>"
```

## Step 4: Start Rust-Artex

```bash
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

## Step 5: Open the WebUI & Verify

Open **`http://127.0.0.1:8787`** in your browser *(do **not** open `0.0.0.0:8787`)* and create your admin password on the initial setup screen.

Or open from the terminal and verify API health in a second terminal:

```bash
xdg-open http://127.0.0.1:8787
```

```bash
curl -sS http://127.0.0.1:8787/api/health
curl -sS http://127.0.0.1:8787/api/v2/health/db
curl -sS http://127.0.0.1:8787/api/v2/system/schema-health
```

Expected: `/api/v2/health/db` returns `"ok":true,"status":"connected"` and `/api/v2/system/schema-health` reports `63` PostgreSQL tables and `5` SQLite traffic tables.

---

## Alternative A: Docker (GHCR)

No Rust toolchain needed — the published image (`ghcr.io/willygailo/rust-artex:latest`) includes the bundled WebUI, `skills/`, and `scopesentry-plugins/`. You still need a reachable PostgreSQL instance.

**If PostgreSQL runs on the same Linux host** (`--network host` lets the container reach `127.0.0.1:5432`):

```bash
docker pull ghcr.io/willygailo/rust-artex:latest
docker run --rm --network host -v artex-data:/data \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@127.0.0.1:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

**If PostgreSQL runs on another host or Docker bridge network** (replace `<PG_HOST>`):

```bash
docker run --rm -p 8787:8787 -v artex-data:/data \
  --add-host=host.docker.internal:host-gateway \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@<PG_HOST>:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

Then open **`http://127.0.0.1:8787`**.

## Alternative B: Prebuilt Release Zip

Download `artex-rs-<version>-linux-amd64.zip` or `artex-rs-<version>-linux-arm64.zip` from GitHub Releases, extract it, `cd` into the extracted folder, and run:

```bash
./scripts/setup-linux.sh --skip-build --auto-install
./artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

*(Flags supported by [`scripts/setup-linux.sh`](../../scripts/setup-linux.sh): `--check-only`, `--auto-install`, `-y`/`--yes`, `--skip-build`, `--with-skills-deps`, `--with-playwright`, `--pg-port`, `--pg-db`, `--pg-user`.)*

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
| `template database "template1" has a collation version mismatch` (Kali Rolling / Arch / Debian Testing) | `setup-linux.sh` detects this and offers to refresh it. Manual fix below. |
| Multiple PostgreSQL clusters (`17` on `5433`, `18` on `5432`) | Inspect ports with `grep -rn "^port" /etc/postgresql/*/*/postgresql.conf`, start cluster (`sudo pg_ctlcluster 18 main start`), or pass `--pg-port 5433`. |
| `password authentication failed for user "artex"` | Ensure `"password"` in `config.json` matches PostgreSQL, or delete `config.json` and re-run `./scripts/setup-linux.sh --skip-build` (updates the role password via `ALTER ROLE`). |
| `Fedora` / `Arch` PostgreSQL stopped | Start once with `sudo systemctl enable --now postgresql` (re-run `setup-linux.sh` if `initdb` was needed). |
| `pool timed out while waiting for an open connection` | Verify PostgreSQL is running: `pg_isready -h 127.0.0.1 -p 5432`. |
| `address already in use` on `:8787` or `:8788` | Stop the existing `artex-rs` process or pass a different `--addr` / `--proxy`. |
| Browser fails to open `0.0.0.0:8787` | Open **`http://127.0.0.1:8787`** instead (`0.0.0.0` is only the server bind address). |

Manual glibc collation refresh (run each database separately):

```bash
sudo -u postgres psql -d postgres -p 5432 -v ON_ERROR_STOP=1 \
  -c "REINDEX DATABASE postgres;" \
  -c "ALTER DATABASE postgres REFRESH COLLATION VERSION;"
sudo -u postgres psql -d template1 -p 5432 -v ON_ERROR_STOP=1 \
  -c "REINDEX DATABASE template1;" \
  -c "ALTER DATABASE template1 REFRESH COLLATION VERSION;"
```

*(If a previous interrupted run created an empty orphaned `artex` role and you have no data owned by it yet, run `sudo -u postgres psql -d postgres -p 5432 -c "DROP ROLE IF EXISTS artex;"` before re-running `./scripts/setup-linux.sh --skip-build`.)*

---

## Notes

- **Optional runtime deps:** Docker (`SandboxManager`), Python 3 (stdlib only for `skills/api-recon/scripts/*.py`), Node.js + `puppeteer-core` (`--with-skills-deps`) + Chromium, `@playwright/cli` (`--with-playwright`).
- **Not auto-downloaded:** Third-party scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) referenced in `skills/scopesentry-*` are never downloaded automatically.
- **Process guard backend:** `proc_tree_rss_sampling` (`/proc` RSS + swap, `killpg`).
