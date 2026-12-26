# Rust-Artex Setup Guide — Linux

Dedicated setup instructions for **Linux** (`amd64` / `arm64`). For other operating systems, see [macOS](macos.md) or [Windows](windows.md).

## 4-Step Quickstart

```bash
# 1. Clone
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex

# 2. Audit only (optional) or install build tools + PostgreSQL, create role/DB + config.json (0600), build, verify
./scripts/setup-linux.sh --check-only
./scripts/setup-linux.sh --auto-install

# Optional: also install api-recon puppeteer-core deps and/or @playwright/cli
./scripts/setup-linux.sh --auto-install --with-skills-deps --with-playwright

# 3. Start Rust-Artex (set ANTHROPIC_API_KEY or OPENAI_API_KEY for agent runs)
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788

# 4. Open the WebUI in your browser (do NOT use 0.0.0.0:8787):
#    http://127.0.0.1:8787
```

First launch shows the initial setup screen to create your admin password (stored in PostgreSQL). `web-dist/` is bundled in the repo, Docker image, and release zips and served automatically at runtime.

Flags: `--check-only`, `--auto-install`, `-y`/`--yes`, `--skip-build` (for prebuilt release archives), `--with-skills-deps`, `--with-playwright`, `--pg-port`, `--pg-db`, `--pg-user`.

Supported package managers for `--auto-install`:
- **Debian / Ubuntu:** `apt-get` (`ca-certificates`, `curl`, `git`, `build-essential`, `openssl`, `postgresql`, `postgresql-client`)
- **Fedora / RHEL:** `dnf` (`gcc`, `gcc-c++`, `make`, `openssl`, `postgresql-server`, `postgresql`)
- **Arch Linux:** `pacman` (`base-devel`, `openssl`, `postgresql`)

Rust (`>= 1.85` for Edition 2024) is installed via official `rustup` only when missing or too old and `--skip-build` is not set.

## Prebuilt Release Archive

Download `artex-rs-<version>-linux-amd64.zip` or `artex-rs-<version>-linux-arm64.zip` from GitHub Releases, extract it, and run:

```bash
./scripts/setup-linux.sh --skip-build --auto-install
```

## Container Option (GHCR)

```bash
docker pull ghcr.io/willygailo/rust-artex:latest
docker run --rm -p 8787:8787 -v artex-data:/data \
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@<PG_HOST>:5432/artex?sslmode=disable" \
  ghcr.io/willygailo/rust-artex:latest
```

## Multi-Cluster PostgreSQL Note (Debian / Ubuntu)

If multiple PostgreSQL versions are installed (e.g., `17` on `5433` and `18` on `5432`), check active ports:

```bash
grep -rn "^port" /etc/postgresql/*/*/postgresql.conf
sudo pg_ctlcluster 18 main start   # adjust version to match your target port
```

Pass `--pg-port 5433` to `setup-linux.sh` if using a non-default port.

## Troubleshooting: glibc Collation Version Mismatch (Kali Rolling / Arch / Debian Testing)

After an OS glibc upgrade, PostgreSQL may refuse `CREATE DATABASE` with `template database "template1" has a collation version mismatch`. `scripts/setup-linux.sh` detects this and offers to refresh it, or you can run manually:

```bash
sudo -u postgres psql -d postgres -p 5432 -v ON_ERROR_STOP=1 \
  -c "REINDEX DATABASE postgres;" \
  -c "ALTER DATABASE postgres REFRESH COLLATION VERSION;"
sudo -u postgres psql -d template1 -p 5432 -v ON_ERROR_STOP=1 \
  -c "REINDEX DATABASE template1;" \
  -c "ALTER DATABASE template1 REFRESH COLLATION VERSION;"
```

## Manual Verification

```bash
./target/release/artex-rs --check-deps
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
curl -sS http://127.0.0.1:8787/api/v2/health/db
```

## Notes

- **Optional runtime deps:** Docker (`SandboxManager`), Python 3 (stdlib only for `skills/api-recon/scripts/*.py`), Node.js + `puppeteer-core` (`--with-skills-deps`) + Chromium, and `@playwright/cli` (`--with-playwright`).
- **Not auto-downloaded:** Third-party offensive scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) referenced in `skills/scopesentry-*` are never downloaded automatically.
- **Process guard backend:** `proc_tree_rss_sampling` (`/proc` RSS + swap, `killpg`).
