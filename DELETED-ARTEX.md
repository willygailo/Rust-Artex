# Full Uninstall & Wipe Guide (`Rust-Artex`)

Step-by-step instructions to completely remove **installed**, **extracted**, **Docker/GHCR**, or **source-built** copies of `Rust-Artex` (`artex-rs`) and its runtime state on **Linux**, **macOS**, and **Windows**.

Quick links: [Main README](README.md) · [Docs Hub](docs/README.md) · [Linux Setup](docs/setup/linux.md) · [macOS Setup](docs/setup/macos.md) · [Windows Setup](docs/setup/windows.md) · [Upgrade Guide](docs/UPGRADE_GUIDE.md)

## Choose Your Wipe Level

| Goal | What Gets Deleted | What Stays |
| :--- | :--- | :--- |
| **Reset Data Only** | Running process, `./data/`, optional `artex` PostgreSQL DB | Repo source, compiled binary, `config.json` |
| **Quick Wipe** *(keep repo)* | Running process, `target/`, `config.json`, `data/`, `artex-rs.old`, `node_modules/` | Tracked repo source (`web-dist/`, `scripts/`, `skills/`, `scopesentry-plugins/`) |
| **Full Wipe** *(everything)* | Entire `Rust-Artex/` folder + optional PostgreSQL DB/role, Docker images/volumes, CA cert, env vars | Nothing from `Rust-Artex` |

**One-block Quick Wipe (keeps repo source):**

```bash
# Linux / macOS (inside Rust-Artex/)
pkill -TERM -x artex-rs || true
rm -rf target config.json data artex-rs.old skills/api-recon/scripts/node_modules
```

```powershell
# Windows PowerShell (inside Rust-Artex/)
Stop-Process -Name 'artex-rs' -Force -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force target, config.json, data, artex-rs.old.exe, skills\api-recon\scripts\node_modules -ErrorAction SilentlyContinue
```

> [!CAUTION]
> **Destructive operation:** The full-wipe commands permanently delete `artex-rs` binaries, build artifacts (`target/`), local configuration (`config.json`), signing keys (`jwt.key`), MITM CA files (`artex-ca.crt` / `artex-ca.key`), recorded traffic (`traffic.db`), evidence snapshots, tasks, archives, and (if you run the optional database/Docker steps) your PostgreSQL `artex` database and `artex-sbx-*` containers.
>
> **Back up anything you need before deleting.** Review every path before running `rm -rf` or `Remove-Item -Recurse -Force`, and never target unrelated projects, databases, or containers.

---

## What `artex-rs` Creates on Disk & Externally

| Artifact | Default Location | Created By / Notes |
| :--- | :--- | :--- |
| Release / debug binary | `target/release/artex-rs` (`artex-rs.exe`), `target/debug/artex-rs`, or extracted `artex-rs-*` folder | `cargo build` or GitHub Release `.zip` |
| Backup binary (if swapped) | `artex-rs.old` (`artex-rs.old.exe`) | `selfupdate::backup_path` |
| Rust build cache | `target/` | Cargo build output (often several GB) |
| Configuration file | `./config.json` (or `--config <PATH>`) | User-created PostgreSQL & settings JSON |
| Runtime data directory | `./data/` (or `--data <PATH>` / `ARTEX_DATA_DIR`) | Contains `jwt.key`, `evidence/`, `tasks/`, `sessions/`, `archives/`, `traffic/`, `restored/` |
| Evidence store | `<data_dir>/evidence/blobs/`, `<data_dir>/evidence/snapshots/` | SHA-256 request/response snapshots & exported ZIP bundles |
| JWT signing key | `<data_dir>/jwt.key` (or `ARTEX_JWT_KEY_DIR/jwt.key`) | Auto-generated on startup (`0o600` on Unix) |
| SQLite traffic DB | `<data_dir>/traffic/traffic.db` (+ `-wal` / `-shm`) | MITM proxy traffic history (`5` tables) |
| Local MITM CA cert & key | `<data_dir>/traffic/ca/artex-ca.crt`, `artex-ca.key` | Common Name: `ARTEX Local Recording CA` (`0o600` key on Unix) |
| Exported backups | `artex-backup.tar.zst` (wherever saved) | Logical JSONL + `data/` + `skills/` archive (`jwt.key`, `*.tmp`, `llm_profiles`, and `api_tokens` excluded) |
| Skills directory | `./skills/` (or `ARTEX_SKILL_DIR`) | Bundled or custom `*/SKILL.md` directories |
| ScopeSentry plugins dir | `./scopesentry-plugins/` (or `ARTEX_PLUGINS_DIR`) | `32` staged plugin archives + `manifest.json` |
| Bundled static WebUI (`web-dist/`) | `./web-dist/` (or `<exe_dir>/web-dist` / `ARTEX_WEB_DIST_DIR`) | `450` pre-exported Next.js static UI files bundled in the repo, GHCR image, and release zips (served at runtime; falls back to API mode if absent) |
| OS setup scripts & guides | `scripts/setup-linux.sh`, `scripts/setup-macos.sh`, `scripts/setup-windows.ps1`, `docs/setup/` | Tracked in repo; matching OS pair is bundled in each release archive |
| Optional skill JS dependencies | `skills/api-recon/scripts/node_modules/`, global `@playwright/cli` | Created only if `--with-skills-deps` / `-WithSkillsDeps` or `--with-playwright` / `-WithPlaywright` was run |
| GHCR container image & volume | `ghcr.io/willygailo/rust-artex` (+ Docker volume `artex-data`) | Only if you pulled/ran the published container package |
| PostgreSQL DB **(required)** | Database `artex` (`63` tables) and role `artex` | Mandatory in `--allow-db` mode on self-hosted instances |
| Optional Docker sandboxes | Containers matching `artex-sbx-*`, image `ruoji6/artex-sandbox:latest` | Only if sandbox mode + Docker were used |
| Optional OS trust store entry | `ARTEX Local Recording CA` | Only if you manually trusted `artex-ca.crt` |
| Optional shell env vars | `ARTEX_*`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` | Only remove variables you set solely for `artex-rs` |

---

## Step 1: Stop Running `artex-rs` Processes

Always stop `artex-rs` first so SQLite files, sockets, and Windows `.exe` locks are released.

### Linux / macOS

```bash
# Preview matching processes first
pgrep -af 'artex-rs' || true

# Stop gracefully (SIGTERM), then force-stop only if still running
pkill -TERM -f 'artex-rs' || true
sleep 2
pkill -KILL -f 'artex-rs' || true
```

### Windows (PowerShell)

```powershell
# Preview matching processes first
Get-Process -Name 'artex-rs' -ErrorAction SilentlyContinue

# Stop running instances
Stop-Process -Name 'artex-rs' -Force -ErrorAction SilentlyContinue
```

---

## Step 2: Optional — Remove ARTEX-Only External Resources

Skip any subsection below that you did not use.

### A. Optional Backup Before Deleting (Recommended)

If you want to keep findings, evidence, or config before wiping:

```bash
# Linux / macOS — copy config and data outside the repo directory
mkdir -p ~/artex-final-backup
cp -a ./config.json ./data ~/artex-final-backup/ 2>/dev/null || true
```

```powershell
# Windows (PowerShell)
New-Item -ItemType Directory -Force -Path "$HOME\artex-final-backup" | Out-Null
Copy-Item -Recurse -Force .\config.json, .\data "$HOME\artex-final-backup\" -ErrorAction SilentlyContinue
```

*(If you also want a PostgreSQL dump, run `pg_dump -U artex -p 5432 artex > artex-backup.sql` or download `GET /api/system/backup/export` before dropping the database. Note: `.tar.zst` exports exclude `jwt.key`, `*.tmp`, `llm_profiles`, and `api_tokens`.)*

### B. Optional: Drop Dedicated PostgreSQL Database & Role

> [!WARNING]
> PostgreSQL is **required** to run `artex-rs` (`--allow-db`). Only drop the `artex` database (and `artex` role) if you are uninstalling ARTEX or resetting it, and confirm nothing else shares them via `psql -l`. If multiple PostgreSQL versions are installed (e.g. `17` on `5433` and `18` on `5432`), pass the matching `-p <PORT>`.

```bash
# List databases to double-check before dropping
psql -h 127.0.0.1 -p 5432 -U postgres -l

# Terminate active sessions and drop the database (and role, if dedicated)
psql -h 127.0.0.1 -p 5432 -U postgres -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'artex' AND pid <> pg_backend_pid();"
psql -h 127.0.0.1 -p 5432 -U postgres -c "DROP DATABASE IF EXISTS artex;"
psql -h 127.0.0.1 -p 5432 -U postgres -c "DROP ROLE IF EXISTS artex;"
```

*(On Linux systems using peer auth, use `sudo -u postgres psql -p 5432 ...` instead of `-h 127.0.0.1 -p 5432 -U postgres`. On Windows, if `psql` is not on `PATH`, run `& 'C:\Program Files\PostgreSQL\17\bin\psql.exe'` with the matching version folder. To stop PostgreSQL itself only if nothing else uses it: Debian/Ubuntu/Kali `sudo pg_ctlcluster 18 main stop` or `sudo systemctl stop postgresql`; macOS `brew services stop postgresql@17`; Windows `Stop-Service postgresql*`.)*

### C. Optional: Remove GHCR Container, Data Volume & Sandbox Containers/Image

```bash
# Preview ARTEX sandbox containers, running rust-artex containers, and local GHCR tags
docker ps -a --filter "name=^/artex-sbx-"
docker ps -a --filter "ancestor=ghcr.io/willygailo/rust-artex:latest"
docker images ghcr.io/willygailo/rust-artex

# Remove matching sandbox containers
docker ps -aq --filter "name=^/artex-sbx-" | xargs -r docker rm -f

# Remove GHCR image tags and named volume (only if you ran the Docker package)
docker volume rm artex-data 2>/dev/null || true
docker images -q ghcr.io/willygailo/rust-artex | xargs -r docker image rm

# Remove the sandbox image (only if nothing else uses it)
docker image rm ruoji6/artex-sandbox:latest || true
```

```powershell
# Windows (PowerShell)
$ids = docker ps -aq --filter "name=^/artex-sbx-"
if ($ids) { docker rm -f $ids }
docker volume rm artex-data
$imgs = docker images -q ghcr.io/willygailo/rust-artex
if ($imgs) { docker image rm $imgs }
docker image rm ruoji6/artex-sandbox:latest
```

### D. Optional: Remove Manually Trusted MITM CA Certificate

Only needed if you manually imported `<data_dir>/traffic/ca/artex-ca.crt` (`ARTEX Local Recording CA`) into your OS or browser trust store.

- **Linux (Debian / Ubuntu):**
  ```bash
  sudo rm -f /usr/local/share/ca-certificates/artex-ca.crt
  sudo update-ca-certificates --fresh
  ```
- **macOS:** Open **Keychain Access**, search for **`ARTEX Local Recording CA`**, and delete it (or remove it via `security delete-certificate -c "ARTEX Local Recording CA"` after confirming it is the right cert).
- **Windows (Administrator PowerShell):**
  ```powershell
  certutil -store Root "ARTEX Local Recording CA"
  certutil -delstore Root "ARTEX Local Recording CA"
  ```

### E. Optional: Remove Opt-In Skill Node Dependencies

Only needed if you ran `--with-skills-deps` / `-WithSkillsDeps` or `--with-playwright` / `-WithPlaywright`:

```bash
# Linux / macOS
rm -rf skills/api-recon/scripts/node_modules
npm uninstall -g @playwright/cli || true
```

```powershell
# Windows (PowerShell)
Remove-Item -Recurse -Force skills\api-recon\scripts\node_modules -ErrorAction SilentlyContinue
npm.cmd uninstall -g '@playwright/cli'
```

---

## Step 3: Choose What to Wipe on Disk

### Option 1 — Quick Wipe (Keep Source Code, Delete Build & Runtime Data)

Use this if you want to keep the cloned repo (`Rust-Artex/`, including tracked `web-dist/`, `skills/`, `scopesentry-plugins/`, and `scripts/`) and only wipe compiled binaries, `config.json`, and runtime state.

#### Linux / macOS (run inside your `Rust-Artex` directory)

```bash
# 1) Preview what will be deleted
ls -ld target config.json data artex-rs.old skills/api-recon/scripts/node_modules 2>/dev/null || true

# 2) Delete build output and runtime state (keeps tracked web-dist/ intact)
rm -rf target config.json data artex-rs.old skills/api-recon/scripts/node_modules

# Also delete custom paths if you used ARTEX_DATA_DIR / ARTEX_JWT_KEY_DIR / --config / custom ARTEX_WEB_DIST_DIR
# rm -rf /path/to/custom-data /path/to/custom-jwt-dir /path/to/custom-config.json /path/to/custom-web-dist
```

#### Windows PowerShell (run inside your `Rust-Artex` directory)

```powershell
# 1) Preview what will be deleted
Get-Item target, config.json, data, artex-rs.old.exe, skills\api-recon\scripts\node_modules -ErrorAction SilentlyContinue

# 2) Delete build output and runtime state (keeps tracked web-dist\ intact)
Remove-Item -Recurse -Force target, config.json, data, artex-rs.old.exe, skills\api-recon\scripts\node_modules -ErrorAction SilentlyContinue
```

---

### Option 2 — Full Wipe (Delete Everything: Installed Folder or Entire Repo)

Use this to completely erase an extracted release folder (`artex-rs-<version>-<os>-<arch>/`) **or** the entire cloned `Rust-Artex/` repository.

#### Linux / macOS

```bash
# Replace with the actual path where you cloned or extracted Rust-Artex
ARTEX_DIR="/path/to/Rust-Artex"

# 1) Preview the target directory first!
ls -la "$ARTEX_DIR"

# 2) Remove the entire directory (includes binary, target/, web-dist/, data/, config.json, scripts/, skills/, scopesentry-plugins/)
rm -rf "$ARTEX_DIR"

# 3) If you copied artex-rs into a bin directory or set custom dirs, remove them too:
# rm -f /usr/local/bin/artex-rs ~/.local/bin/artex-rs
# rm -rf /path/to/custom-ARTEX_DATA_DIR /path/to/custom-ARTEX_JWT_KEY_DIR /path/to/custom-ARTEX_SKILL_DIR /path/to/custom-ARTEX_PLUGINS_DIR /path/to/custom-ARTEX_WEB_DIST_DIR
```

*(If you also kept a legacy local `./artex` binary inside a different folder, delete that file explicitly as well.)*

#### Windows (PowerShell)

```powershell
# Replace with the actual path where you cloned or extracted Rust-Artex
$ArtexDir = "C:\path\to\Rust-Artex"

# 1) Preview the target directory first!
Get-ChildItem -Force $ArtexDir

# 2) Remove the entire directory
Remove-Item -Recurse -Force $ArtexDir

# 3) Also remove any custom ARTEX_DATA_DIR / ARTEX_JWT_KEY_DIR / copied artex-rs.exe if used
```

---

## Step 4: Clean Up Shell Environment Variables (Optional)

Remove only variables you configured specifically for `artex-rs` from your shell profile (`~/.bashrc`, `~/.zshrc`, `~/.profile`, or Windows System/User Environment Variables):

- `ARTEX_PG_DSN`
- `ARTEX_DATA_DIR`
- `ARTEX_SKILL_DIR`
- `ARTEX_PLUGINS_DIR`
- `ARTEX_WEB_DIST_DIR`
- `ARTEX_JWT_KEY_DIR`
- `ARTEX_GATEWAY_TOKEN`
- `ARTEX_LLM_PROVIDER`, `ARTEX_LLM_MODEL`, `ARTEX_LLM_BASE_URL`, `ARTEX_LLM_PROXY`
- `ARTEX_HTTP_USER_AGENT`
- `ARTEX_ALLOW_PRIVATE_TARGETS`
- `ARTEX_RATE_LIMIT_LOGIN_PER_MIN`, `ARTEX_RATE_LIMIT_REPEATER_PER_MIN`, `ARTEX_RATE_LIMIT_MCP_PER_MIN`
- `ARTEX_TOOL_MEMORY_LIMIT_MB`, `ARTEX_TOOL_TIMEOUT_S`, `ARTEX_TOOL_PIDS_LIMIT`, `ARTEX_TOOL_CGROUP_PARENT`
- `ARTEX_SHELL`, `ARTEX_UPDATE_REPO`
- `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` *(only if unused by other tools)*

In the current shell session:

```bash
# Linux / macOS
unset ARTEX_PG_DSN ARTEX_DATA_DIR ARTEX_SKILL_DIR ARTEX_PLUGINS_DIR ARTEX_WEB_DIST_DIR \
  ARTEX_JWT_KEY_DIR ARTEX_GATEWAY_TOKEN \
  ARTEX_LLM_PROVIDER ARTEX_LLM_MODEL ARTEX_LLM_BASE_URL ARTEX_LLM_PROXY \
  ARTEX_HTTP_USER_AGENT ARTEX_ALLOW_PRIVATE_TARGETS \
  ARTEX_RATE_LIMIT_LOGIN_PER_MIN ARTEX_RATE_LIMIT_REPEATER_PER_MIN ARTEX_RATE_LIMIT_MCP_PER_MIN \
  ARTEX_TOOL_MEMORY_LIMIT_MB ARTEX_TOOL_TIMEOUT_S \
  ARTEX_TOOL_PIDS_LIMIT ARTEX_TOOL_CGROUP_PARENT ARTEX_SHELL ARTEX_UPDATE_REPO
```

```powershell
# Windows (PowerShell) — current session only
Get-ChildItem Env:ARTEX_* | Remove-Item
```

---

## Step 5: Optional — Remove Global Cargo Cache (Only If You Don't Use Rust)

> [!NOTE]
> Skip this if you build other Rust projects. `~/.cargo` is shared across all Cargo projects.

- **Linux / macOS:** `rm -rf ~/.cargo/registry/cache` (safe to clear downloaded crate archives; Cargo re-downloads as needed) — or `rustup self uninstall` only if removing Rust completely.
- **Windows:** `Remove-Item -Recurse -Force "$HOME\.cargo\registry\cache"` — or `rustup self uninstall` only if removing Rust completely.

---

## Post-Wipe Verification

### Linux / macOS

```bash
pgrep -af 'artex-rs' || echo "OK: no artex-rs process running"
which artex-rs 2>/dev/null || echo "OK: artex-rs not on PATH"
test ! -d "/path/to/Rust-Artex" && echo "OK: directory removed"
env | grep '^ARTEX_' || echo "OK: no ARTEX_ env vars in current shell"
docker ps -a --filter "name=^/artex-sbx-" 2>/dev/null || true
docker images ghcr.io/willygailo/rust-artex 2>/dev/null || true
docker volume ls --filter "name=^artex-data$" 2>/dev/null || true
```

### Windows (PowerShell)

```powershell
Get-Process -Name 'artex-rs' -ErrorAction SilentlyContinue
Get-Command artex-rs -ErrorAction SilentlyContinue
Test-Path "C:\path\to\Rust-Artex"
Get-ChildItem Env:ARTEX_* -ErrorAction SilentlyContinue
docker ps -a --filter "name=^/artex-sbx-"
docker images ghcr.io/willygailo/rust-artex
docker volume ls --filter "name=^artex-data$"
```

Expected results: no running `artex-rs` processes, no binary on `PATH`, target directory returns missing/`False`, no leftover `ARTEX_*` variables in the shell, and no leftover `artex-sbx-*` containers.
