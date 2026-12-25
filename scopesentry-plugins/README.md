# ScopeSentry Staged Plugins

Deduplicated ScopeSentry Go scan plugins extracted from `W-skills/` (32 unique payloads: **17 custom Go plugins** + **15 built-in wrapper stubs**; 7 duplicate downloads skipped; `ScopeSentry-Scan-main.zip` excluded).

## Layout

- `custom/` — 17 full ScopeSentry Go plugins (`plugin.go` > 1 KB). Upload `.zip` files directly in **ScopeSentry Web UI → Plugins → Upload/Import** (do not unzip before uploading).
- `builtin-wrappers/` — 15 metadata-only stubs (`plugin.go` = 1–2 B) corresponding to ScopeSentry built-in scanner modules.
- `manifest.json` — full metadata index (`name`, `file`, `kind`, `module`, `type`, `version`, `plugin_hash`, `parameter`, `parameterList`, `content_sha256`, `zip_sha256`, and `skipped_duplicates`).

## Notes

- Upload only the plugins needed for your authorized scan node.
- Server-type plugins (`custom/nuclei-monitor.zip`, `custom/subdomain-monitor.zip`) run on the ScopeSentry server side rather than inside a standard scan module.
- All plugin names, hashes, and default parameters are documented for ARTEX agents under `skills/scopesentry-*/SKILL.md`.
- Always verify plugin source code (`plugin.go`) before enabling third-party plugins on production scan nodes.
