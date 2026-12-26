<#
.SYNOPSIS
  Rust-Artex dedicated Windows setup script (idempotent, secret-safe).
  Compatible with Windows PowerShell 5.1 and PowerShell 7+.

.EXAMPLE
  .\scripts\setup-windows.ps1 -CheckOnly
  .\scripts\setup-windows.ps1 -AutoInstall
  .\scripts\setup-windows.ps1 -AutoInstall -WithSkillsDeps -Yes
#>
[CmdletBinding()]
param(
  [switch]$CheckOnly,
  [switch]$AutoInstall,
  [switch]$Yes,
  [switch]$SkipBuild,
  [switch]$WithSkillsDeps,
  [switch]$WithPlaywright,
  [ValidateRange(1, 65535)]
  [int]$PgPort = 5432,
  [ValidatePattern('^[a-zA-Z_][a-zA-Z0-9_]*$')]
  [string]$PgDb = 'artex',
  [ValidatePattern('^[a-zA-Z_][a-zA-Z0-9_]*$')]
  [string]$PgUser = 'artex'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
Set-Location $RepoRoot

if (-not (Test-Path 'Cargo.toml') -and (Test-Path '.\artex-rs.exe')) {
  $SkipBuild = $true
}

function Refresh-ProcessPath {
  $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
  $user = [Environment]::GetEnvironmentVariable('Path', 'User')
  $env:PATH = "$machine;$user"
}

function Test-CommandExists {
  param([string]$Name)
  return $null -ne (Get-Command $Name -ErrorAction SilentlyContinue)
}

function Find-PostgresBin {
  $pgCmd = Get-Command 'pg_isready.exe' -ErrorAction SilentlyContinue
  if ($pgCmd) {
    return Split-Path -Parent $pgCmd.Source
  }
  $base = 'C:\Program Files\PostgreSQL'
  if (Test-Path $base) {
    $dirs = Get-ChildItem -Path $base -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending
    foreach ($d in $dirs) {
      $bin = Join-Path $d.FullName 'bin'
      if (Test-Path (Join-Path $bin 'psql.exe')) {
        return $bin
      }
    }
  }
  return $null
}

function Test-RustVersionOk {
  if (-not (Test-CommandExists 'rustc') -or -not (Test-CommandExists 'cargo')) {
    return $false
  }
  $raw = (& rustc --version) -join ''
  if ($raw -match '(\d+)\.(\d+)\.\d+') {
    $major = [int]$Matches[1]
    $minor = [int]$Matches[2]
    return ($major -gt 1) -or ($major -eq 1 -and $minor -ge 85)
  }
  return $false
}

function Test-MsvcBuildTools {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
  if (-not (Test-Path $vswhere)) {
    return $false
  }
  $found = & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  return -not [string]::IsNullOrWhiteSpace(($found -join ''))
}

function Confirm-Action {
  param([string]$Message)
  if ($Yes) { return $true }
  $reply = Read-Host "$Message [y/N]"
  return ($reply -match '^[Yy]$')
}

function New-HexPassword {
  $bytes = New-Object byte[] 24
  $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
  try {
    $rng.GetBytes($bytes)
  } finally {
    $rng.Dispose()
  }
  return ([System.BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
}

function Test-TcpPort {
  param([string]$HostName, [int]$Port)
  $client = New-Object System.Net.Sockets.TcpClient
  try {
    $iar = $client.BeginConnect($HostName, $Port, $null, $null)
    if ($iar.AsyncWaitHandle.WaitOne(1500, $false)) {
      $client.EndConnect($iar)
      return $true
    }
    return $false
  } catch {
    return $false
  } finally {
    $client.Dispose()
  }
}

Write-Host '== Rust-Artex Windows Setup =='

$pgBin = Find-PostgresBin
$missingCore = New-Object System.Collections.Generic.List[string]
if (-not $SkipBuild) {
  if (-not (Test-CommandExists 'git')) { $missingCore.Add('Git.Git') }
  if (-not (Test-RustVersionOk)) { $missingCore.Add('Rustlang.Rustup') }
  if (-not (Test-MsvcBuildTools)) { $missingCore.Add('MSVC-BuildTools') }
}
if (-not $pgBin) { $missingCore.Add('PostgreSQL.PostgreSQL.17') }

$chromeFound = (Test-Path 'C:\Program Files\Google\Chrome\Application\chrome.exe') -or
               (Test-Path 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe') -or
               (Test-CommandExists 'chrome')

Write-Host 'Core status:'
Write-Host ("  - winget:     {0}" -f ($(if (Test-CommandExists 'winget') { 'available' } else { 'MISSING' })))
Write-Host ("  - git:        {0}" -f ($(if (Test-CommandExists 'git') { (& git --version) } else { 'MISSING' })))
Write-Host ("  - rustc:      {0}" -f ($(if (Test-CommandExists 'rustc') { (& rustc --version) } else { 'MISSING' })))
Write-Host ("  - msvc c++:   {0}" -f ($(if (Test-MsvcBuildTools) { 'found' } else { 'MISSING' })))
Write-Host ("  - postgresql: {0}" -f ($(if ($pgBin) { $pgBin } else { 'MISSING' })))
Write-Host 'Optional tools:'
Write-Host ("  - docker:     {0}" -f ($(if (Test-CommandExists 'docker') { (& docker --version) } else { 'not installed' })))
Write-Host ("  - python:     {0}" -f ($(if (Test-CommandExists 'py') { (& py -3 --version 2>$null) } elseif (Test-CommandExists 'python') { (& python --version 2>$null) } else { 'not installed' })))
Write-Host ("  - node/npm:   {0}" -f ($(if (Test-CommandExists 'node') { (& node --version) } else { 'not installed' })))
Write-Host ("  - browser:    {0}" -f ($(if ($chromeFound) { 'found (Chrome/Edge)' } else { 'not installed' })))
Write-Host ("  - playwright: {0}" -f ($(if (Test-CommandExists 'playwright-cli') { 'found' } else { 'not installed' })))
Write-Host ("  - LLM keys:   ANTHROPIC_API_KEY={0} OPENAI_API_KEY={1}" -f `
  ($(if ([string]::IsNullOrWhiteSpace($env:ANTHROPIC_API_KEY)) { 'unset' } else { 'set' })), `
  ($(if ([string]::IsNullOrWhiteSpace($env:OPENAI_API_KEY)) { 'unset' } else { 'set' })))

if ($CheckOnly) {
  if ($missingCore.Count -gt 0) {
    Write-Host ("Missing core items: {0}" -f ($missingCore -join ', '))
    Write-Host 'Run: .\scripts\setup-windows.ps1 -AutoInstall'
    exit 1
  }
  Write-Host 'All core tools present.'
  exit 0
}

if ($missingCore.Count -gt 0) {
  if (-not $AutoInstall) {
    Write-Host ("Missing core items: {0}" -f ($missingCore -join ', '))
    Write-Host 'Re-run with -AutoInstall to install winget packages.'
    exit 1
  }
  if (-not (Test-CommandExists 'winget')) {
    throw 'winget is required for -AutoInstall on Windows. Install App Installer from Microsoft Store or install dependencies manually (docs/setup/windows.md).'
  }
  if (-not (Confirm-Action ("Install missing packages ({0}) via winget?" -f ($missingCore -join ', ')))) {
    exit 1
  }
  if ($missingCore.Contains('Git.Git')) {
    winget install --id Git.Git --exact --accept-package-agreements --accept-source-agreements
  }
  if ($missingCore.Contains('Rustlang.Rustup')) {
    winget install --id Rustlang.Rustup --exact --accept-package-agreements --accept-source-agreements
    Refresh-ProcessPath
    if (Test-CommandExists 'rustup') {
      rustup default stable
    }
  }
  if ($missingCore.Contains('MSVC-BuildTools')) {
    Write-Warning 'MSVC C++ Build Tools is missing. Install via:'
    Write-Host '  winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"'
    Write-Host 'Then open a new PowerShell window and re-run .\scripts\setup-windows.ps1.'
    exit 1
  }
  if ($missingCore.Contains('PostgreSQL.PostgreSQL.17')) {
    winget install --id PostgreSQL.PostgreSQL.17 --exact --accept-package-agreements --accept-source-agreements
  }
  Refresh-ProcessPath
  $pgBin = Find-PostgresBin
}

if ($pgBin -and ($env:PATH -notlike "*$pgBin*")) {
  $env:PATH = "$pgBin;$env:PATH"
}

$pgServices = Get-Service -Name 'postgresql*' -ErrorAction SilentlyContinue
if ($pgServices) {
  foreach ($svc in $pgServices) {
    if ($svc.Status -ne 'Running') {
      Write-Host "Starting Windows service '$($svc.Name)'..."
      try {
        Start-Service -Name $svc.Name
      } catch {
        Write-Warning "Could not start '$($svc.Name)' (try running PowerShell as Administrator): $($_.Exception.Message)"
      }
    }
  }
}

if (-not (Test-TcpPort -HostName '127.0.0.1' -Port $PgPort)) {
  throw "PostgreSQL is not accepting TCP connections on 127.0.0.1:$PgPort. Start the postgresql* service (as Administrator if needed) or pass -PgPort."
}

if (-not (Test-Path 'config.json')) {
  $dbPass = New-HexPassword
  $sql = @"
DO `$`$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '$PgUser') THEN
    CREATE ROLE $PgUser WITH LOGIN PASSWORD '$dbPass';
  ELSE
    ALTER ROLE $PgUser WITH LOGIN PASSWORD '$dbPass';
  END IF;
END
`$`$;
SELECT 'CREATE DATABASE $PgDb OWNER $PgUser'
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = '$PgDb')\gexec
"@
  $psqlExe = if ($pgBin) { Join-Path $pgBin 'psql.exe' } else { 'psql.exe' }
  if (-not [string]::IsNullOrWhiteSpace($env:PGPASSWORD) -and (Test-Path $psqlExe)) {
    Write-Host "Creating PostgreSQL role '$PgUser' and database '$PgDb'..."
    $sql | & $psqlExe -U postgres -h 127.0.0.1 -p $PgPort -v ON_ERROR_STOP=1 | Out-Null
  } else {
    Write-Warning "PGPASSWORD is not set; skipping automatic role/DB creation so script never blocks on a prompt."
    Write-Host "Run these two commands once (replacing <PG_SUPER_PASS> / your postgres password):"
    Write-Host "  & '$psqlExe' -U postgres -h 127.0.0.1 -p $PgPort -c `"CREATE ROLE $PgUser WITH LOGIN PASSWORD '<password-from-config.json>';`""
    Write-Host "  & '$psqlExe' -U postgres -h 127.0.0.1 -p $PgPort -c `"CREATE DATABASE $PgDb OWNER $PgUser;`""
  }

  $configObj = @{
    database = @{
      host = '127.0.0.1'
      port = $PgPort
      user = $PgUser
      password = $dbPass
      dbname = $PgDb
      sslmode = 'disable'
    }
  }
  $json = $configObj | ConvertTo-Json -Depth 4
  $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
  [System.IO.File]::WriteAllText((Join-Path $RepoRoot 'config.json'), $json, $utf8NoBom)
  icacls 'config.json' /inheritance:r /grant:r "${env:USERNAME}:(R,W)" | Out-Null
  Write-Host 'Wrote config.json with user-restricted ACL (password not logged; gitignored).'
} else {
  Write-Host 'Keeping existing config.json.'
}

if ($WithSkillsDeps) {
  if (-not (Test-CommandExists 'npm.cmd')) {
    throw '-WithSkillsDeps requires Node.js and npm on PATH.'
  }
  Write-Host 'Installing api-recon runtime dependencies (npm ci)...'
  Push-Location 'skills\api-recon\scripts'
  try {
    & npm.cmd ci
  } finally {
    Pop-Location
  }
}

if ($WithPlaywright) {
  if (-not (Test-CommandExists 'npm.cmd')) {
    throw '-WithPlaywright requires Node.js and npm on PATH.'
  }
  Write-Host 'Installing @playwright/cli globally...'
  & npm.cmd install -g '@playwright/cli@latest'
}

$binPath = '.\artex-rs.exe'
if (-not $SkipBuild) {
  Write-Host 'Building artex-rs.exe (release, --locked)...'
  & cargo build --release --locked -p artex-bin
  $binPath = '.\target\release\artex-rs.exe'
} elseif (-not (Test-Path $binPath) -and (Test-Path '.\target\release\artex-rs.exe')) {
  $binPath = '.\target\release\artex-rs.exe'
}

if (Test-Path $binPath) {
  Write-Host 'Verifying binary...'
  & $binPath --print-version
  & $binPath --check-deps
  Write-Host ''
  if (Test-Path 'web-dist\index.html') {
    Write-Host 'WebUI bundle: ready (.\web-dist)'
  } else {
    Write-Host 'note: .\web-dist not found; server will start in API mode unless ARTEX_WEB_DIST_DIR is set.'
  }
  Write-Host ''
  Write-Host '1. Start server:'
  Write-Host "     $binPath --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788"
  Write-Host '2. Open WebUI in your browser (do NOT use 0.0.0.0:8787):'
  Write-Host '     http://127.0.0.1:8787'
} else {
  throw "Binary not found at $binPath."
}
