---
name: scopesentry-asset-intel
description: Use ScopeSentry asset-mapping and target-intelligence plugins (ENScan, ICPAPPMP, fofa, hunter, quake, APKHandler) for authorized attack-surface attribution and mobile APK asset analysis.
---

# ScopeSentry Asset Intelligence & Attribution

Use for **authorized** organizational asset discovery, internet search-engine enrichment (`fofa`, `hunter`, `quake`), ICP/mini-program mapping (`ENScan`, `ICPAPPMP`), and authorized APK artifact handling (`APKHandler`).

## Scope & Safety Boundaries

- Query only assets belonging to the explicitly authorized organization/scope.
- Store third-party search-engine API keys (`fofa`, `hunter`, `quake`) strictly in ScopeSentry's server configuration — never print or hardcode credentials in prompts or reports.
- Do not redistribute extracted APK binaries or sensitive embedded secrets; redact tokens/keys in evidence.

## ScopeSentry Plugins & Exact Parameters

| Plugin | Kind | Module | Type | Version | Configurable Fields (`info.json`) |
| --- | --- | --- | --- | --- | --- |
| `ENScan` | custom | `AssetMapping` | scan | `v1.0` | `type`, `field`, `delay`, `invest`, `et` (`-et` default 10m; see ENScan_GO docs) |
| `ICPAPPMP` | custom | `AssetMapping` | scan | `v1.0` | no parameter list declared (root domain ↔ ICP ↔ app/mini-program mapping) |
| `fofa` | custom | `TargetHandler` | `scan` | _(unset)_ | no parameter list declared (requires FOFA config on scan node) |
| `hunter` | custom | `TargetHandler` | scan | _(unset)_ | no parameter list declared (requires Hunter config on scan node) |
| `quake` | custom | `TargetHandler` | scan | `v1.2` | no parameter list declared (requires Quake config on scan node) |
| `APKHandler` | custom | `AssetHandle` | scan | `v1.0` | no parameter list declared (BundleID lookup → `apktool` / `dex-tools` decompile) |

## Recommended Workflow

1. Verify which plugins are uploaded and configured with API keys in ScopeSentry (`list_plugins`).
2. Run `TargetHandler` plugins (`fofa` / `hunter` / `quake`) to expand verified IP/domain seed inventory before port/web scanning.
3. Use `ENScan` / `ICPAPPMP` only when corporate/ICP scope attribution is authorized.
4. For authorized mobile apps, treat `APKHandler` decompilation output as untrusted input; extract endpoints/configs and redact secrets before recording facts.
