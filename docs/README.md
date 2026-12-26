# Rust-Artex Documentation

Start here for copy-paste setup, upgrades, uninstallation, and technical reference.

## Setup Guides (Step 1 → End)

| Platform | Step-by-Step Guide | Setup Script |
| :--- | :--- | :--- |
| **Linux** (`amd64`, `arm64`) | [setup/linux.md](setup/linux.md) | [`scripts/setup-linux.sh`](../scripts/setup-linux.sh) |
| **macOS** (`arm64`, `amd64`) | [setup/macos.md](setup/macos.md) | [`scripts/setup-macos.sh`](../scripts/setup-macos.sh) |
| **Windows** (`amd64`) | [setup/windows.md](setup/windows.md) | [`scripts/setup-windows.ps1`](../scripts/setup-windows.ps1) |
| **Docker (GHCR)** | [setup/linux.md#alternative-a-docker-ghcr](setup/linux.md#alternative-a-docker-ghcr) | `ghcr.io/willygailo/rust-artex:latest` |

## Maintenance & Operations

- **[Upgrade Guide](UPGRADE_GUIDE.md)** — How to update `artex-rs` safely (source build, Docker, release zip), plus `/api/v2/*` endpoints and added modules.
- **[Uninstall & Wipe Guide](../DELETED-ARTEX.md)** — Reset data only, quick wipe (keep repo), or full wipe across Linux, macOS, and Windows.
- **[Main Project README](../README.md)** — Architecture, CLI flags, environment variables, HTTP routes, MCP server, skills, and plugins.

## Parity & Reverse-Engineering Specs (`reverse-spec/`)

- [`reverse-spec/exact_http_routes.txt`](reverse-spec/exact_http_routes.txt) — Catalog of 348 HTTP routes
- [`reverse-spec/artex_go_files.txt`](reverse-spec/artex_go_files.txt) — Original Go file inventory
- [`reverse-spec/artex_symbols.txt`](reverse-spec/artex_symbols.txt) — Symbol parity reference
- [`reverse-spec/webui_manifest.json`](reverse-spec/webui_manifest.json) — Static WebUI manifest reference
