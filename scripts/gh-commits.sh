#!/usr/bin/env bash
set -euo pipefail

# Prints valid full 64-char SHA-256 GitHub commit URLs (avoiding 40-char IDE truncation 404s).
LIMIT="${1:-15}"
REPO_URL="$(git remote get-url origin | sed -E 's#\.git$##; s#^git@github\.com:#https://github.com/#')"
git log -n "$LIMIT" --format="${REPO_URL}/commit/%H  %s"
