# Rust-Artex Setup Guide — macOS

Dedicated setup instructions for **macOS** (`arm64` Apple Silicon and `amd64` Intel). For other operating systems, see [Linux](linux.md) or [Windows](windows.md).

## 4-Step Quickstart

```bash
# 1. Clone
git clone https://github.com/willygailo/Rust-Artex.git && cd Rust-Artex

# 2. Audit only (optional) or install PostgreSQL@17 (Homebrew) + Rust (rustup), create role/DB + config.json (0600), build, verify
./scripts/setup-macos.sh --check-only
./scripts/setup-macos.sh --auto-install

# Optional: also install api-recon puppeteer-core deps and/or @playwright/cli
./scripts/setup-macos.sh --auto-install --with-skills-deps --with-playwright

# 3. Start Rust-Artex (set ANTHROPIC_API_KEY or OPENAI_API_KEY for agent runs)
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788

# 4. Open the WebUI in your browser (do NOT use 0.0.0.0:8787):
#    http://127.0.0.1:8787
```

First launch shows the initial setup screen to create your admin password (stored in PostgreSQL). `web-dist/` is bundled in the repo, Docker image, and release zips and served automatically at runtime.

Flags: `--check-only`, `--auto-install`, `-y`/`--yes`, `--skip-build` (for prebuilt release archives), `--with-skills-deps`, `--with-playwright`, `--pg-port`, `--pg-db`, `--pg-user`.

## Prerequisites & Homebrew Paths

- **Homebrew** is required for `--auto-install` (https://brew.sh).
  - Apple Silicon (`arm64`): `/opt/homebrew`
  - Intel (`x86_64`): `/usr/local`
- **Xcode Command Line Tools** (`xcode-select --install`) are required for building from source.
- `postgresql@17` is keg-only on Homebrew; add it to your shell profile if you want `psql` / `pg_isready` on `PATH` permanently:
  ```bash
  echo 'export PATH="$(brew --prefix postgresql@17)/bin:$PATH"' >> ~/.zshrc
  ```

## Prebuilt Release Archive (Gatekeeper Quarantine)

Download `artex-rs-<version>-macos-arm64.zip` or `artex-rs-<version>-macos-amd64.zip` from GitHub Releases, extract it, and run:

```bash
./scripts/setup-macos.sh --skip-build --auto-install
```

If running an unsigned downloaded binary manually, clear the quarantine attribute first:

```bash
xattr -d com.apple.quarantine ./artex-rs
```

## Manual Verification

```bash
./target/release/artex-rs --check-deps
./target/release/artex-rs --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
curl -sS http://127.0.0.1:8787/api/v2/health/db
```

## Notes

- **Optional runtime deps:** Docker Desktop (`SandboxManager`), Python 3 (stdlib only for `skills/api-recon/scripts/*.py`), Node.js + `puppeteer-core` (`--with-skills-deps`) + Chrome/Chromium, and `@playwright/cli` (`--with-playwright`).
- **Not auto-downloaded:** Third-party scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) are never downloaded automatically.
- **Process guard backend:** `ps_tree_rss_sampling` (`ps` process-tree RSS, `killpg`).
- **Transparent proxy:** `SO_ORIGINAL_DST` is Linux-only; macOS returns `Unsupported`.
