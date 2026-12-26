#!/usr/bin/env bash
set -euo pipefail

# Rust-Artex dedicated Linux setup script (idempotent, secret-safe).
# Usage: ./scripts/setup-linux.sh [--check-only] [--auto-install] [--yes] [--skip-build]
#                                 [--with-skills-deps] [--with-playwright]
#                                 [--pg-port 5432] [--pg-db artex] [--pg-user artex]

CHECK_ONLY=0
AUTO_INSTALL=0
ASSUME_YES=0
SKIP_BUILD=0
WITH_SKILLS_DEPS=0
WITH_PLAYWRIGHT=0
PG_PORT=5432
PG_DB="artex"
PG_USER="artex"

usage() {
  cat <<'EOF'
Usage: ./scripts/setup-linux.sh [OPTIONS]

Options:
  --check-only        Audit dependencies only; make no changes
  --auto-install      Install missing build tools and PostgreSQL via native package manager
  -y, --yes           Skip confirmation prompts
  --skip-build        Skip cargo build (use prebuilt ./artex-rs from release archive)
  --with-skills-deps  Run `npm ci` in skills/api-recon/scripts and check Chromium/Chrome
  --with-playwright   Install global @playwright/cli via npm (requires Node.js/npm)
  --pg-port <PORT>    PostgreSQL port (default: 5432)
  --pg-db <NAME>      PostgreSQL database name (default: artex)
  --pg-user <NAME>    PostgreSQL role name (default: artex)
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --check-only) CHECK_ONLY=1; shift ;;
    --auto-install) AUTO_INSTALL=1; shift ;;
    -y|--yes) ASSUME_YES=1; shift ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --with-skills-deps) WITH_SKILLS_DEPS=1; shift ;;
    --with-playwright) WITH_PLAYWRIGHT=1; shift ;;
    --pg-port)
      [[ $# -ge 2 ]] || { echo "error: --pg-port requires a value" >&2; exit 2; }
      PG_PORT="$2"; shift 2 ;;
    --pg-db)
      [[ $# -ge 2 ]] || { echo "error: --pg-db requires a value" >&2; exit 2; }
      PG_DB="$2"; shift 2 ;;
    --pg-user)
      [[ $# -ge 2 ]] || { echo "error: --pg-user requires a value" >&2; exit 2; }
      PG_USER="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "error: scripts/setup-linux.sh is for Linux only (detected: $(uname -s))." >&2
  exit 1
fi

if ! [[ "$PG_PORT" =~ ^[0-9]+$ ]] || (( PG_PORT < 1 || PG_PORT > 65535 )); then
  echo "error: --pg-port must be between 1 and 65535 (got: $PG_PORT)" >&2
  exit 2
fi
if ! [[ "$PG_DB" =~ ^[a-zA-Z_][a-zA-Z0-9_]*$ ]]; then
  echo "error: invalid --pg-db identifier: $PG_DB" >&2
  exit 2
fi
if ! [[ "$PG_USER" =~ ^[a-zA-Z_][a-zA-Z0-9_]*$ ]]; then
  echo "error: invalid --pg-user identifier: $PG_USER" >&2
  exit 2
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "$REPO_ROOT"

if [[ ! -f "Cargo.toml" && -x "./artex-rs" ]]; then
  SKIP_BUILD=1
fi

PKG_MGR="unknown"
DISTRO="Linux"
if [[ -f /etc/os-release ]]; then
  # shellcheck disable=SC1091
  source /etc/os-release
  DISTRO="${PRETTY_NAME:-${ID:-Linux}}"
fi
if command -v apt-get >/dev/null 2>&1; then
  PKG_MGR="apt"
elif command -v dnf >/dev/null 2>&1; then
  PKG_MGR="dnf"
elif command -v pacman >/dev/null 2>&1; then
  PKG_MGR="pacman"
fi

SUDO=""
if [[ "$(id -u)" -ne 0 ]]; then
  if command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
  fi
fi

confirm() {
  local prompt="$1"
  if [[ "$ASSUME_YES" -eq 1 ]]; then
    return 0
  fi
  if [[ ! -t 0 ]]; then
    echo "error: confirmation required for '$prompt' (pass --yes for non-interactive mode)." >&2
    return 1
  fi
  read -r -p "$prompt [y/N] " reply
  [[ "$reply" =~ ^[Yy]$ ]]
}

rust_version_ok() {
  command -v rustc >/dev/null 2>&1 && command -v cargo >/dev/null 2>&1 || return 1
  local ver major minor
  ver="$(rustc --version | awk '{print $2}')"
  major="${ver%%.*}"
  minor="${ver#*.}"; minor="${minor%%.*}"
  (( major > 1 || (major == 1 && minor >= 85) ))
}

gen_password() {
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex 24
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c 'import secrets; print(secrets.token_hex(24))'
  else
    od -An -tx1 -N24 /dev/urandom | tr -d ' \n'
  fi
}

echo "== Rust-Artex Linux Setup ($DISTRO | pkg: $PKG_MGR) =="

MISSING_CORE=()
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  command -v git >/dev/null 2>&1 || MISSING_CORE+=("git")
  command -v curl >/dev/null 2>&1 || MISSING_CORE+=("curl")
  command -v cc >/dev/null 2>&1 || MISSING_CORE+=("c-compiler")
  rust_version_ok || MISSING_CORE+=("rust>=1.85")
fi
command -v pg_isready >/dev/null 2>&1 || MISSING_CORE+=("postgresql-client")
command -v psql >/dev/null 2>&1 || MISSING_CORE+=("postgresql-server")

echo "Core status:"
printf '  - git:        %s\n' "$(command -v git >/dev/null 2>&1 && git --version || echo 'MISSING')"
printf '  - cc:         %s\n' "$(command -v cc >/dev/null 2>&1 && cc --version 2>/dev/null | sed -n '1p' || echo 'MISSING')"
printf '  - rustc:      %s\n' "$(command -v rustc >/dev/null 2>&1 && rustc --version || echo 'MISSING')"
printf '  - pg_isready: %s\n' "$(command -v pg_isready >/dev/null 2>&1 && command -v pg_isready || echo 'MISSING')"
printf '  - psql:       %s\n' "$(command -v psql >/dev/null 2>&1 && command -v psql || echo 'MISSING')"
echo "Optional tools:"
printf '  - docker:     %s\n' "$(command -v docker >/dev/null 2>&1 && docker --version || echo 'not installed')"
printf '  - python3:    %s\n' "$(command -v python3 >/dev/null 2>&1 && python3 --version || echo 'not installed')"
printf '  - node/npm:   %s\n' "$(command -v node >/dev/null 2>&1 && echo "$(node --version) / npm $(npm --version 2>/dev/null || echo missing)" || echo 'not installed')"
printf '  - chromium:   %s\n' "$( (command -v chromium >/dev/null 2>&1 || command -v chromium-browser >/dev/null 2>&1 || command -v google-chrome >/dev/null 2>&1) && echo 'found' || echo 'not installed')"
printf '  - playwright: %s\n' "$(command -v playwright-cli >/dev/null 2>&1 && command -v playwright-cli || echo 'not installed')"
printf '  - LLM keys:   ANTHROPIC_API_KEY=%s OPENAI_API_KEY=%s\n' \
  "$([[ -n "${ANTHROPIC_API_KEY:-}" ]] && echo set || echo unset)" \
  "$([[ -n "${OPENAI_API_KEY:-}" ]] && echo set || echo unset)"

if [[ -d /etc/postgresql ]]; then
  echo "Detected Debian/Ubuntu PostgreSQL clusters:"
  grep -rn "^port" /etc/postgresql/*/*/postgresql.conf 2>/dev/null | sed 's/^/  /' || true
fi

if [[ "$CHECK_ONLY" -eq 1 ]]; then
  if [[ "${#MISSING_CORE[@]}" -gt 0 ]]; then
    echo "Missing core items: ${MISSING_CORE[*]}"
    echo "Run: ./scripts/setup-linux.sh --auto-install"
    exit 1
  fi
  echo "All core tools present."
  exit 0
fi

if [[ "${#MISSING_CORE[@]}" -gt 0 ]]; then
  if [[ "$AUTO_INSTALL" -eq 0 ]]; then
    echo "Missing core items: ${MISSING_CORE[*]}"
    echo "Re-run with --auto-install to install them via $PKG_MGR (and rustup if needed)."
    exit 1
  fi
  if [[ "$PKG_MGR" == "unknown" ]]; then
    echo "error: unsupported Linux package manager. Install git, gcc/cc, curl, ca-certificates, Rust >= 1.85, and PostgreSQL manually." >&2
    exit 1
  fi
  if [[ "$(id -u)" -ne 0 && -z "$SUDO" ]]; then
    echo "error: sudo is required to install system packages as a non-root user." >&2
    exit 1
  fi
  confirm "Install missing dependencies (${MISSING_CORE[*]}) using $PKG_MGR?" || exit 1

  case "$PKG_MGR" in
    apt)
      $SUDO apt-get update
      $SUDO apt-get install -y ca-certificates curl git build-essential openssl postgresql postgresql-client
      ;;
    dnf)
      $SUDO dnf install -y ca-certificates curl git gcc gcc-c++ make openssl postgresql-server postgresql
      if [[ ! -f /var/lib/pgsql/data/PG_VERSION ]]; then
        $SUDO postgresql-setup --initdb || true
      fi
      ;;
    pacman)
      $SUDO pacman -Sy --needed --noconfirm ca-certificates curl git base-devel openssl postgresql
      if [[ ! -f /var/lib/postgres/data/PG_VERSION ]]; then
        $SUDO su - postgres -c "initdb -D /var/lib/postgres/data" || true
      fi
      ;;
  esac

  if [[ "$SKIP_BUILD" -eq 0 ]] && ! rust_version_ok; then
    echo "Installing Rust toolchain via official rustup..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
    # shellcheck disable=SC1091
    [[ -f "${HOME}/.cargo/env" ]] && source "${HOME}/.cargo/env"
  fi
fi

# Start PostgreSQL service if available and not yet accepting connections
if ! pg_isready -h 127.0.0.1 -p "$PG_PORT" >/dev/null 2>&1; then
  if command -v systemctl >/dev/null 2>&1; then
    echo "Starting PostgreSQL service..."
    $SUDO systemctl enable --now postgresql >/dev/null 2>&1 || $SUDO systemctl start postgresql >/dev/null 2>&1 || true
  elif command -v service >/dev/null 2>&1; then
    $SUDO service postgresql start >/dev/null 2>&1 || true
  fi
fi

if ! pg_isready -h 127.0.0.1 -p "$PG_PORT" >/dev/null 2>&1; then
  echo "error: PostgreSQL is not accepting connections on 127.0.0.1:${PG_PORT}." >&2
  echo "Check active clusters (Debian/Ubuntu: grep -rn '^port' /etc/postgresql/) or pass --pg-port." >&2
  exit 1
fi

# Create role/database and config.json (only if config.json does not already exist)
run_as_postgres() {
  if [[ -n "$SUDO" ]]; then
    $SUDO -u postgres "$@"
  elif [[ "$(id -u)" -eq 0 ]]; then
    su -s /bin/sh postgres -c "$*"
  else
    "$@"
  fi
}

if [[ ! -f "config.json" ]]; then
  echo "Creating PostgreSQL role '${PG_USER}', database '${PG_DB}', and config.json (0600)..."
  # Detect glibc collation version mismatch (common on Kali Rolling / Arch / Debian Testing)
  COLL_SQL="SELECT datname FROM pg_database WHERE datname IN ('postgres','template1') AND datcollversion IS DISTINCT FROM pg_database_collation_actual_version(oid);"
  if [[ -n "$SUDO" ]]; then
    COLL_MISMATCH="$($SUDO -u postgres psql -d postgres -p "$PG_PORT" -tAc "$COLL_SQL" 2>/dev/null || true)"
  else
    COLL_MISMATCH="$(run_as_postgres "psql -d postgres -p ${PG_PORT} -tAc \"${COLL_SQL}\"" 2>/dev/null || true)"
  fi
  if [[ -n "$COLL_MISMATCH" ]]; then
    echo "warning: PostgreSQL collation version mismatch detected on: $(echo "$COLL_MISMATCH" | tr '\n' ' ')" >&2
    if confirm "Refresh collation version (REINDEX + ALTER DATABASE ... REFRESH COLLATION VERSION) on postgres/template1?"; then
      for sysdb in postgres template1; do
        if echo "$COLL_MISMATCH" | grep -qx "$sysdb"; then
          if [[ -n "$SUDO" ]]; then
            $SUDO -u postgres psql -d "$sysdb" -p "$PG_PORT" -v ON_ERROR_STOP=1 \
              -c "REINDEX DATABASE ${sysdb};" \
              -c "ALTER DATABASE ${sysdb} REFRESH COLLATION VERSION;" >/dev/null
          else
            run_as_postgres "psql -d ${sysdb} -p ${PG_PORT} -v ON_ERROR_STOP=1 -c \"REINDEX DATABASE ${sysdb};\" -c \"ALTER DATABASE ${sysdb} REFRESH COLLATION VERSION;\"" >/dev/null
          fi
        fi
      done
    else
      echo "Fix manually before re-running setup-linux.sh (see docs/setup/linux.md)." >&2
      exit 1
    fi
  fi

  DB_PASS="$(gen_password)"
  SQL_PAYLOAD="$(cat <<SQL
DO \$\$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '${PG_USER}') THEN
    CREATE ROLE ${PG_USER} WITH LOGIN PASSWORD '${DB_PASS}';
  ELSE
    ALTER ROLE ${PG_USER} WITH LOGIN PASSWORD '${DB_PASS}';
  END IF;
END
\$\$;
SELECT 'CREATE DATABASE ${PG_DB} OWNER ${PG_USER}'
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = '${PG_DB}')\gexec
SQL
)"
  if [[ -n "$SUDO" ]]; then
    printf '%s\n' "$SQL_PAYLOAD" | $SUDO -u postgres psql -v ON_ERROR_STOP=1 -p "$PG_PORT" >/dev/null
  else
    printf '%s\n' "$SQL_PAYLOAD" | run_as_postgres "psql -v ON_ERROR_STOP=1 -p ${PG_PORT}" >/dev/null
  fi

  umask 077
  cat > config.json <<EOF
{
  "database": {
    "host": "127.0.0.1",
    "port": ${PG_PORT},
    "user": "${PG_USER}",
    "password": "${DB_PASS}",
    "dbname": "${PG_DB}",
    "sslmode": "disable"
  }
}
EOF
  chmod 600 config.json
  echo "Wrote config.json with mode 0600 (password not logged; gitignored)."
else
  echo "Keeping existing config.json (delete it first if you want a fresh one generated)."
fi

# Optional skill runtime dependencies
if [[ "$WITH_SKILLS_DEPS" -eq 1 ]]; then
  if ! command -v npm >/dev/null 2>&1; then
    echo "error: --with-skills-deps requires Node.js and npm on PATH." >&2
    exit 1
  fi
  echo "Installing api-recon runtime dependencies (npm ci)..."
  (cd skills/api-recon/scripts && npm ci)
  if ! command -v chromium >/dev/null 2>&1 && ! command -v chromium-browser >/dev/null 2>&1 && ! command -v google-chrome >/dev/null 2>&1; then
    echo "note: Chromium/Chrome not found; install chromium for runtime_harvest.js."
  fi
fi

if [[ "$WITH_PLAYWRIGHT" -eq 1 ]]; then
  if ! command -v npm >/dev/null 2>&1; then
    echo "error: --with-playwright requires Node.js and npm on PATH." >&2
    exit 1
  fi
  echo "Installing @playwright/cli globally..."
  npm install -g @playwright/cli@latest
fi

# Build (unless skipped / prebuilt release archive)
BIN_PATH="./artex-rs"
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "Building artex-rs (release, --locked)..."
  cargo build --release --locked -p artex-bin
  BIN_PATH="./target/release/artex-rs"
elif [[ ! -x "$BIN_PATH" && -x "./target/release/artex-rs" ]]; then
  BIN_PATH="./target/release/artex-rs"
fi

if [[ -x "$BIN_PATH" ]]; then
  echo "Verifying binary..."
  "$BIN_PATH" --print-version
  "$BIN_PATH" --check-deps
  echo ""
  if [[ -f "web-dist/index.html" ]]; then
    echo "WebUI bundle: ready (./web-dist)"
  else
    echo "note: ./web-dist not found; server will start in API mode unless ARTEX_WEB_DIST_DIR is set."
  fi
  echo ""
  echo "1. Start server:"
  echo "     ${BIN_PATH} --allow-db --addr 0.0.0.0:8787 --proxy 127.0.0.1:8788"
  echo "2. Open WebUI in your browser (do NOT use 0.0.0.0:8787):"
  echo "     http://127.0.0.1:8787"
else
  echo "warning: binary not found at ${BIN_PATH}; skip-build was set without a local artex-rs binary." >&2
  exit 1
fi
