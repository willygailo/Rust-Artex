# Rust-Artex Setup Guide — Windows

Copy-paste, step-by-step setup for **Windows** (`amd64`, Windows PowerShell 5.1 or PowerShell 7+). Other OSes: [Linux](linux.md) · [macOS](macos.md) · [Docs Hub](../README.md).

> **Note on `v0.3.35` Release Zips:** Prebuilt `v0.3.35` zip archives were built before `web-dist/` and the latest setup-script fixes were merged into `main`. Clone `main` below (or use the GHCR Docker image) to get the bundled WebUI immediately until `v0.3.36` is released.

---

## Step 1: Allow Local Scripts & Install MSVC Build Tools *(One-Time)*

If PowerShell blocks `.ps1` scripts, allow locally signed/created scripts for your user:

```powershell
Set-ExecutionPolicy -Scope CurrentUser RemoteSigned
```

Building from source requires **MSVC C++ Build Tools** (skip if using a prebuilt release zip):

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
  --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Open a **new** PowerShell window after Build Tools finishes installing.

## Step 2: Clone the Repository

```powershell
git clone https://github.com/willygailo/Rust-Artex.git
cd Rust-Artex
```

## Step 3: Run the Windows Setup Script

Installs missing packages via `winget` (`Git.Git`, `Rustlang.Rustup`, `PostgreSQL.PostgreSQL.17`), starts the `postgresql*` service, writes user-restricted `config.json` (`icacls`), builds `artex-rs.exe`, and runs `--check-deps`:

```powershell
.\scripts\setup-windows.ps1 -AutoInstall
```

*(If you already set the `postgres` superuser password during PostgreSQL install, setting `$env:PGPASSWORD` first lets the script create the `artex` role and database automatically without prompting:)*

```powershell
$env:PGPASSWORD = "<YOUR_POSTGRES_SUPERUSER_PASSWORD>"
.\scripts\setup-windows.ps1 -AutoInstall
Remove-Item Env:PGPASSWORD
```

*(Optional read-only check before installing: `.\scripts\setup-windows.ps1 -CheckOnly`.)*

*(Optional skill helpers — only run if you need headless browser harvesting or Playwright CLI:)*

```powershell
.\scripts\setup-windows.ps1 -SkipBuild -WithSkillsDeps -WithPlaywright
```

If you skipped `$env:PGPASSWORD`, run the two `psql.exe` commands printed by the script once (using the password written to `config.json`, or run with `-PgPort` if not on `5432`):

```powershell
& 'C:\Program Files\PostgreSQL\17\bin\psql.exe' -U postgres -h 127.0.0.1 -p 5432 -c "CREATE ROLE artex WITH LOGIN PASSWORD '<password-from-config.json>';"
& 'C:\Program Files\PostgreSQL\17\bin\psql.exe' -U postgres -h 127.0.0.1 -p 5432 -c "CREATE DATABASE artex OWNER artex;"
```

## Step 4: Set an LLM API Key *(Optional)* & Start Rust-Artex

```powershell
# Optional for UI; required for agent runs (replace <YOUR_KEY>)
$env:ANTHROPIC_API_KEY = "<YOUR_KEY>"
# or: $env:OPENAI_API_KEY = "<YOUR_KEY>"

.\target\release\artex-rs.exe --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

## Step 5: Open the WebUI & Verify

Open **`http://127.0.0.1:8787`** in your browser *(do **not** open `0.0.0.0:8787`)* and create your admin password on the initial setup screen.

Or open and verify from a second PowerShell window:

```powershell
Start-Process "http://127.0.0.1:8787"
curl.exe -sS http://127.0.0.1:8787/api/health
curl.exe -sS http://127.0.0.1:8787/api/v2/health/db
curl.exe -sS http://127.0.0.1:8787/api/v2/system/schema-health
```

Expected: `/api/v2/health/db` returns `"ok":true,"status":"connected"` and `/api/v2/system/schema-health` reports `63` PostgreSQL tables and `5` SQLite traffic tables.

---

## Alternative A: Docker Desktop (GHCR)

If PostgreSQL runs on your Windows host, Docker Desktop resolves it via `host.docker.internal`:

```powershell
docker pull ghcr.io/willygailo/rust-artex:latest
docker run --rm -p 8787:8787 -v artex-data:/data `
  -e ARTEX_PG_DSN="postgres://artex:<STRONG_PASS>@host.docker.internal:5432/artex?sslmode=disable" `
  ghcr.io/willygailo/rust-artex:latest
```

Then open **`http://127.0.0.1:8787`**.

## Alternative B: Prebuilt Release Zip

Download `artex-rs-<version>-windows-amd64.zip` from GitHub Releases, extract it, `cd` into the extracted folder, and run:

```powershell
.\scripts\setup-windows.ps1 -SkipBuild -AutoInstall
.\artex-rs.exe --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
```

*(Parameters supported by [`scripts/setup-windows.ps1`](../../scripts/setup-windows.ps1): `-CheckOnly`, `-AutoInstall`, `-Yes`, `-SkipBuild`, `-WithSkillsDeps`, `-WithPlaywright`, `-PgPort`, `-PgDb`, `-PgUser`.)*

---

## Daily Operations

- **Check dependencies anytime:**
  ```powershell
  .\target\release\artex-rs.exe --check-deps
  ```
- **Stop the server:** Press `Ctrl+C` in the PowerShell window running `artex-rs.exe`, or:
  ```powershell
  Stop-Process -Name 'artex-rs' -Force -ErrorAction SilentlyContinue
  ```
- **Update after `git pull`:** See [Upgrade Guide](../UPGRADE_GUIDE.md).
- **Uninstall / wipe data:** See [DELETED-ARTEX.md](../../DELETED-ARTEX.md).

---

## Troubleshooting

| Symptom | Fix |
| :--- | :--- |
| `running scripts is disabled on this system` | Run `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned` (Step 1). |
| `linker 'link.exe' not found` | Install MSVC C++ Build Tools (Step 1), open a new PowerShell window, and re-run `setup-windows.ps1`. |
| `Access is denied` starting `postgresql*` service | Run PowerShell **as Administrator** once to start the service: `Start-Service postgresql*`. |
| `psql.exe` not found | Pass full path `& 'C:\Program Files\PostgreSQL\17\bin\psql.exe'` (adjust version number if `16` or `18`). |
| `password authentication failed for user "artex"` | Match the `"password"` in `config.json` with PostgreSQL via `ALTER ROLE artex WITH LOGIN PASSWORD '<password>';`. |
| `address already in use` on `:8787` or `:8788` | Run `Stop-Process -Name 'artex-rs' -Force` or pass a different `--addr` / `--proxy`. |
| Browser fails to open `0.0.0.0:8787` | Open **`http://127.0.0.1:8787`** instead (`0.0.0.0` is only the server bind address). |

---

## Notes

- **Shell detection:** `artex-rs.exe` picks `pwsh.exe` → `powershell.exe` → `%COMSPEC%` (`cmd.exe`); override with `ARTEX_SHELL`.
- **Process guard backend:** `windows_job_object_memory_limit` (Windows Job Object with `KILL_ON_JOB_CLOSE` + `JOB_MEMORY`).
- **Config security:** `config.json` ACL is restricted to the current Windows user via `icacls`.
- **Not auto-downloaded:** Third-party scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) are never downloaded automatically.
- **Transparent proxy:** `SO_ORIGINAL_DST` is Linux-only; Windows returns `Unsupported`.
