---
name: scopesentry-subdomain-recon
description: Configure and run authorized subdomain discovery, takeover detection, and monitoring using ScopeSentry plugins (bbot, Findomain, subdomain, subfinder, ksubdomain, SubdomainTakeover, subdomain-monitor).
---

# ScopeSentry Subdomain Recon & Monitoring

Use for **authorized** subdomain enumeration, brute-force verification, dangling-DNS takeover checks, and continuous monitoring via ScopeSentry MCP or local CLI equivalents.

## Scope & Safety Boundaries

- Enumerate only authorized root domains explicitly listed in task scope.
- Do not attempt DNS zone modifications or claim third-party dangling services (report takeover candidates as verified evidence only).
- Start with passive discovery (`subfinder`, `Findomain`) before active brute-force (`ksubdomain`) or heavy orchestration (`bbot`).

## ScopeSentry Plugins & Exact Parameters

| Plugin | Kind | Module | Version | Default Parameter | Key Options (`info.json`) |
| --- | --- | --- | --- | --- | --- |
| `subfinder` | stub | `SubdomainScan` | `v1.0` | `-t 10 -timeout 20 -max-time 10` | `-t` threads, `-timeout` per-source timeout, `-max-time` max wait |
| `Findomain` | custom | `SubdomainScan` | `1.0` | `-et 20` | `-et` max runtime in minutes |
| `bbot` | custom | `SubdomainScan` | `v1.0` | `-et 120` | `-et` max runtime in minutes (default 120) |
| `subdomain` | custom | `SubdomainScan` | `V1.0` | _(none)_ | no parameter list declared |
| `ksubdomain` | stub | `SubdomainScan` | `v1.0` | `-subfile {dict.subdomain.default} -et 30` | `-subfile` wordlist dict, `-et` max runtime (min) |
| `SubdomainTakeover` | stub | `SubdomainSecurity` | `v1.0` | _(none)_ | dangling CNAME/takeover check (no parameters) |
| `子域名监控` (`subdomain-monitor.zip`) | custom | _(server)_ | `v1.0` | _(none)_ | `type: server` scheduled subdomain monitor |

## Recommended Workflow

1. Confirm plugins are installed on the active ScopeSentry node (`mcp__scopesentry__list_plugins`).
2. Run passive stage first (`subfinder`, `Findomain`) and deduplicate live subdomains.
3. Add `ksubdomain` / `bbot` only when scope explicitly permits active/extended discovery; bound `-et` to the engagement window.
4. Run `SubdomainTakeover` on resolved CNAME records and manually verify HTTP/DNS signatures before reporting any finding.
