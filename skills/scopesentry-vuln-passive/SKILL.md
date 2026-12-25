---
name: scopesentry-vuln-passive
description: Use ScopeSentry vulnerability, AI infrastructure, passive proxy, and template-monitoring plugins (nuclei, Nuclei Monitor, xray, AI-Infra-Guard) for authorized security screening.
---

# ScopeSentry Vulnerability, AI-Infra & Passive Screening

Use for **authorized** template-based vulnerability screening (`nuclei`), AI infrastructure review (`AI-Infra-Guard`), passive proxy scanning (`xray`), and template update monitoring (`Nuclei Monitor`).

## Scope & Safety Boundaries

- Run strictly against explicitly authorized targets and non-destructive severities/tags.
- Exclude intrusive, DoS, fuzzing, or exploit-execution templates (`-etags dos,fuzz,intrusive` where applicable).
- Treat every scanner hit as a **candidate** until independently reproduced with non-destructive evidence — never report unverified template matches as confirmed findings.
- Confirm `xray` passive proxy listener (`-port`) stays bound safely inside an internal/authorized lab network.

## ScopeSentry Plugins & Exact Parameters

| Plugin | Kind | Module | Type | Version | Default Parameter | Key Options (`info.json`) |
| --- | --- | --- | --- | --- | --- | --- |
| `nuclei` | stub | `VulnerabilityScan` | scan | `v1.0` | `-s high,critical` | `s`, `es`, `tags`, `etags`, `rl`, `rld`, `bs`, `c`, `hbs`, `headc`, `jsc`, `pc`, `prc`, `as` |
| `AI-Infra-Guard` | custom | `VulnerabilityScan` | scan | `v2.6` | _(none)_ | Linux v2.6 binary wrapper supporting scan mode only |
| `xray` | custom | `PassiveScan` | scan | `v1.2` | `-port 7777` | `-port` passive proxy listen port (default `7777`) |
| `Nuclei Monitor` | custom | _(server)_ | `server` | `v1.0` | _(none)_ | `type: server` monitor plugin (no scan parameters) |

## Recommended Workflow

1. Confirm target scope and rate limit (`-rl`) before launching `nuclei`.
2. Exclude destructive/noisy tags (`-etags`) and start with safe detection templates.
3. Enable `AI-Infra-Guard` only on authorized AI/LLM/inference hosts discovered in earlier asset mapping.
4. Route crawler/browser traffic through `xray` (`-port 7777`) only inside an authorized isolated lab or approved test window.
5. Independently verify every candidate match before recording a confirmed finding.
