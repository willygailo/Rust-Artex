---
name: scopesentry-port-edge
description: Use ScopeSentry port-preparation, port-scanning, and service-fingerprinting plugins (SkipCdn, SkipSameIP, WafIpCheck, masscan, RustScan, fingerprintx) for authorized network discovery.
---

# ScopeSentry Port Scanning & Edge Filtering

Use for **authorized** CDN/WAF pre-filtering, port survival discovery, and service protocol fingerprinting via ScopeSentry scan templates.

## Scope & Safety Boundaries

- Scan only explicitly authorized IPs/CIDRs.
- Always run CDN/WAF/duplicate-IP preparation (`SkipCdn`, `SkipSameIP`, `WafIpCheck`) before high-rate port scans so CDN/edge infrastructure is not hammered.
- Tune `masscan` `-rate` and `RustScan` `-b` conservatively to avoid disrupting target availability.

## ScopeSentry Plugins & Exact Parameters

| Plugin | Kind | Module | Version | Default Parameter | Key Options (`info.json`) |
| --- | --- | --- | --- | --- | --- |
| `SkipCdn` | stub | `PortScanPreparation` | `v1.0` | _(none)_ | Detect CDN IPs and skip CDN port scanning |
| `SkipSameIP` | custom | `PortScanPreparation` | `v1.0` | _(none)_ | Deduplicate identical IPs before port scanning |
| `WafIpCheck` | custom | `PortScanPreparation` | _(unset)_ | _(none)_ | WAF IP check prior to port scanning |
| `RustScan` | stub | `PortScan` | `v1.0` | `-port {port.top1000} -b 600 -t 3000` | `-port` port range, `-b` concurrency, `-t` timeout (ms) |
| `masscan` | custom | `PortScan` | `v1.0` | `-p {port.All Ports} -rate 3500` | `-p` port range, `-rate` packet rate |
| `fingerprintx` | stub | `PortFingerprint` | `v1.0` | _(none)_ | Service/protocol fingerprinting on open ports |

## Recommended Workflow

1. Enable `SkipCdn`, `SkipSameIP`, and optionally `WafIpCheck` in `PortScanPreparation`.
2. Prefer `RustScan` with `{port.top1000}` for initial low-impact discovery; use `masscan` with a lower `-rate` only when full-range scanning is authorized.
3. Follow immediately with `fingerprintx` to identify concrete services before web/vulnerability stages.
