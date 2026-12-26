# Rust-Artex Setup Guide — Windows

Dedicated setup instructions for **Windows** (`amd64`, Windows PowerShell 5.1 or PowerShell 7+). For other operating systems, see [Linux](linux.md) or [macOS](macos.md).

## Automated Setup (`scripts\setup-windows.ps1`)

```powershell
# 1. Read-only audit (makes no changes)
.\scripts\setup-windows.ps1 -CheckOnly

# 2. Install missing packages via winget, start PostgreSQL, write restricted config.json, build, verify
.\scripts\setup-windows.ps1 -AutoInstall

# Optional: also install api-recon puppeteer-core deps and/or @playwright/cli
.\scripts\setup-windows.ps1 -AutoInstall -WithSkillsDeps -WithPlaywright
```

Parameters: `-CheckOnly`, `-AutoInstall`, `-Yes`, `-SkipBuild`, `-WithSkillsDeps`, `-WithPlaywright`, `-PgPort`, `-PgDb`, `-PgUser`.

## Prerequisites & MSVC C++ Build Tools

- **winget** (App Installer from Microsoft Store) is required for `-AutoInstall`.
- Building from source requires **MSVC C++ Build Tools**:
  ```powershell
  winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
    --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
  ```
  Open a new PowerShell window after installation before re-running `setup-windows.ps1`.
- **PostgreSQL role/DB creation:** If `$env:PGPASSWORD` is set for the `postgres` superuser when running `setup-windows.ps1`, the script creates the `artex` role and database automatically without prompting. Otherwise it writes `config.json` (with user-restricted `icacls` permissions) and prints the two `psql.exe` commands to run once.

## Prebuilt Release Archive

Download `artex-rs-<version>-windows-amd64.zip` from GitHub Releases, extract it, and run:

```powershell
.\scripts\setup-windows.ps1 -SkipBuild -AutoInstall
```

## Manual Verification

```powershell
.\target\release\artex-rs.exe --check-deps
.\target\release\artex-rs.exe --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788
curl.exe -sS http://127.0.0.1:8787/api/v2/health/db
```

## Notes

- **Shell detection:** `artex-rs.exe` picks `pwsh.exe` → `powershell.exe` → `%COMSPEC%` (`cmd.exe`); override with `ARTEX_SHELL`.
- **Process guard backend:** `windows_job_object_memory_limit` (Windows Job Object with `KILL_ON_JOB_CLOSE` + `JOB_MEMORY`).
- **Config security:** `config.json` ACL is restricted to the current Windows user via `icacls`.
- **Not auto-downloaded:** Third-party scanner binaries (`masscan`, `RustScan`, `nuclei`, etc.) are never downloaded automatically.
- **Transparent proxy:** `SO_ORIGINAL_DST` is Linux-only; Windows returns `Unsupported`.
