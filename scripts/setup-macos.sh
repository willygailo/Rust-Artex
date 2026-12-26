#!/usr/bin/env bash
set -euo pipefail

# Rust-Artex dedicated macOS setup script (idempotent, secret-safe).
# Usage: ./scripts/setup-macos.sh [--check-only] [--auto-install] [--yes] [--skip-build]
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
Usage: ./scripts/setup-macos.sh [OPTIONS]

Options:
  --check-only        Audit dependencies only; make no changes
  --auto-install      Install PostgreSQL@17 (Homebrew) and Rust (rustup) if missing
  -y, --yes           Skip confirmation prompts
  --skip-build        Skip cargo build (use prebuilt ./artex-rs from release archive)
  --with-skills-deps  Run `npm ci` in skills/api-recon/scripts and check Chrome/Chromium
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

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: scripts/setup-macos.sh is for macOS only (detected: $(uname -s))." >&2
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

ARCH="$(uname -m)"
if [[ "$ARCH" == "arm64" ]]; then
  BREW_PREFIX="/opt/homebrew"
else
  BREW_PREFIX="/usr/local"
fi
[[ -x "${BREW_PREFIX}/bin/brew" ]] && export PATH="${BREW_PREFIX}/bin:${PATH}"

for pg_formula in postgresql@17 postgresql@18 postgresql@16; do
  if [[ -d "${BREW_PREFIX}/opt/${pg_formula}/bin" ]]; then
    export PATH="${BREW_PREFIX}/opt/${pg_formula}/bin:${PATH}"
    ACTIVE_PG_FORMULA="$pg_formula"
    break
  fi
done
ACTIVE_PG_FORMULA="${ACTIVE_PG_FORMULA:-postgresql@17}"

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

echo "== Rust-Artex macOS Setup (${ARCH} | Homebrew prefix: ${BREW_PREFIX}) =="

MISSING_CORE=()
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  xcode-select -p >/dev/null 2>&1 || MISSING_CORE+=("xcode-clt")
  command -v git >/dev/null 2>&1 || MISSING_CORE+=("git")
  rust_version_ok || MISSING_CORE+=("rust>=1.85")
fi
command -v brew >/dev/null 2>&1 || MISSING_CORE+=("homebrew")
command -v pg_isready >/dev/null 2>&1 || MISSING_CORE+=("${ACTIVE_PG_FORMULA}")
command -v psql >/dev/null 2>&1 || MISSING_CORE+=("psql")

echo "Core status:"
printf '  - xcode-clt:  %s\n' "$(xcode-select -p 2>/dev/null || echo 'MISSING')"
printf '  - homebrew:   %s\n' "$(command -v brew >/dev/null 2>&1 && brew --version 2>/dev/null | sed -n '1p' || echo 'MISSING')"
printf '  - git:        %s\n' "$(command -v git >/dev/null 2>&1 && git --version || echo 'MISSING')"
printf '  - rustc:      %s\n' "$(command -v rustc >/dev/null 2>&1 && rustc --version || echo 'MISSING')"
printf '  - pg_isready: %s\n' "$(command -v pg_isready >/dev/null 2>&1 && command -v pg_isready || echo 'MISSING')"
printf '  - psql:       %s\n' "$(command -v psql >/dev/null 2>&1 && command -v psql || echo 'MISSING')"
echo "Optional tools:"
printf '  - docker:     %s\n' "$(command -v docker >/dev/null 2>&1 && docker --version || echo 'not installed')"
printf '  - python3:    %s\n' "$(command -v python3 >/dev/null 2>&1 && python3 --version || echo 'not installed')"
printf '  - node/npm:   %s\n' "$(command -v node >/dev/null 2>&1 && echo "$(node --version) / npm $(npm --version 2>/dev/null || echo missing)" || echo 'not installed')"
printf '  - chrome:     %s\n' "$([[ -x '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' ]] || command -v chromium >/dev/null 2>&1 && echo 'found' || echo 'not installed')"
printf '  - playwright: %s\n' "$(command -v playwright-cli >/dev/null 2>&1 && command -v playwright-cli || echo 'not installed')"
printf '  - LLM keys:   ANTHROPIC_API_KEY=%s OPENAI_API_KEY=%s\n' \
  "$([[ -n "${ANTHROPIC_API_KEY:-}" ]] && echo set || echo unset)" \
  "$([[ -n "${OPENAI_API_KEY:-}" ]] && echo set || echo unset)"

if [[ "$CHECK_ONLY" -eq 1 ]]; then
  if [[ "${#MISSING_CORE[@]}" -gt 0 ]]; then
    echo "Missing core items: ${MISSING_CORE[*]}"
    echo "Run: ./scripts/setup-macos.sh --auto-install"
    exit 1
  fi
  echo "All core tools present."
  exit 0
fi

if [[ "${#MISSING_CORE[@]}" -gt 0 ]]; then
  if [[ "$AUTO_INSTALL" -eq 0 ]]; then
    echo "Missing core items: ${MISSING_CORE[*]}"
    echo "Re-run with --auto-install to install missing dependencies."
    exit 1
  fi
  if ! command -v brew >/dev/null 2>&1; then
    echo "error: Homebrew is required for --auto-install on macOS." >&2
    echo "Install Homebrew from https://brew.sh and re-run this script." >&2
    exit 1
  fi
  if [[ "$SKIP_BUILD" -eq 0 ]] && ! xcode-select -p >/dev/null 2>&1; then
    echo "Requesting Xcode Command Line Tools installation..."
    xcode-select --install || true
    echo "Complete the Xcode CLT installer, then re-run ./scripts/setup-macos.sh --auto-install."
    exit 1
  fi
  confirm "Install missing dependencies (${MISSING_CORE[*]}) via Homebrew/rustup?" || exit 1

  if [[ "$SKIP_BUILD" -eq 0 ]] && ! command -v git >/dev/null 2>&1; then
    brew install git
  fi
  if ! command -v pg_isready >/dev/null 2>&1 || ! command -v psql >/dev/null 2>&1; then
    brew install "${ACTIVE_PG_FORMULA}"
    export PATH="${BREW_PREFIX}/opt/${ACTIVE_PG_FORMULA}/bin:${PATH}"
    echo "Tip: add PostgreSQL to your shell profile:"
    echo "  echo 'export PATH=\"${BREW_PREFIX}/opt/${ACTIVE_PG_FORMULA}/bin:\$PATH\"' >> ~/.zshrc"
  fi
  if [[ "$SKIP_BUILD" -eq 0 ]] && ! rust_version_ok; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
    # shellcheck disable=SC1091
    [[ -f "${HOME}/.cargo/env" ]] && source "${HOME}/.cargo/env"
  fi
fi

if ! pg_isready -h 127.0.0.1 -p "$PG_PORT" >/dev/null 2>&1; then
  echo "Starting ${ACTIVE_PG_FORMULA} via brew services..."
  brew services start "${ACTIVE_PG_FORMULA}" || true
  sleep 2
fi

if ! pg_isready -h 127.0.0.1 -p "$PG_PORT" >/dev/null 2>&1; then
  echo "error: PostgreSQL is not accepting connections on 127.0.0.1:${PG_PORT}." >&2
  echo "Check \`brew services list\` or pass --pg-port." >&2
  exit 1
fi

if [[ ! -f "config.json" ]]; then
  echo "Creating PostgreSQL role '${PG_USER}', database '${PG_DB}', and config.json (0600)..."
  DB_PASS="$(gen_password)"
  psql -d postgres -p "$PG_PORT" -v ON_ERROR_STOP=1 >/dev/null <<SQL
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

if [[ "$WITH_SKILLS_DEPS" -eq 1 ]]; then
  if ! command -v npm >/dev/null 2>&1; then
    echo "error: --with-skills-deps requires Node.js and npm on PATH." >&2
    exit 1
  fi
  echo "Installing api-recon runtime dependencies (npm ci)..."
  (cd skills/api-recon/scripts && npm ci)
fi

if [[ "$WITH_PLAYWRIGHT" -eq 1 ]]; then
  if ! command -v npm >/dev/null 2>&1; then
    echo "error: --with-playwright requires Node.js and npm on PATH." >&2
    exit 1
  fi
  echo "Installing @playwright/cli globally..."
  npm install -g @playwright/cli@latest
fi

BIN_PATH="./artex-rs"
if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "Building artex-rs (release, --locked)..."
  cargo build --release --locked -p artex-bin
  BIN_PATH="./target/release/artex-rs"
elif [[ ! -x "$BIN_PATH" && -x "./target/release/artex-rs" ]]; then
  BIN_PATH="./target/release/artex-rs"
elif [[ -f "./artex-rs" ]] && xattr -p com.apple.quarantine "./artex-rs" >/dev/null 2>&1; then
  if confirm "Clear macOS Gatekeeper quarantine attribute on ./artex-rs?"; then
    xattr -d com.apple.quarantine "./artex-rs"
  fi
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
  echo "warning: binary not found at ${BIN_PATH}." >&2
  exit 1
fi
