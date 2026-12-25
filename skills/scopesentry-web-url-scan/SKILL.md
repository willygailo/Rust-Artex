---
name: scopesentry-web-url-scan
description: Use ScopeSentry HTTP probing, crawling, historical URL, directory discovery, and secret-leakage plugins (httpx, katana, rad, wayback, go-dork, SentryDir, PageMonitoring, sensitive, trufflehog).
---

# ScopeSentry Web Probing, URL Discovery & Secret Hygiene

Use for **authorized** live HTTP probing, active/historical URL enumeration, directory discovery, change monitoring, and secret-leakage screening via ScopeSentry.

## Scope & Safety Boundaries

- Operate strictly on authorized web hosts/URLs and keep thread/concurrency limits conservative.
- Never print or retain raw discovered credentials, tokens, or API keys in plain text reports — redact secret values and record location + type + verification status only.
- Note that `trufflehog` defaults to `-verify true`; disable live secret verification (`-verify false`) if the engagement forbids external verification callbacks.

## ScopeSentry Plugins & Exact Parameters

| Plugin | Kind | Module | Version | Default Parameter | Key Options (`info.json`) |
| --- | --- | --- | --- | --- | --- |
| `httpx` | stub | `AssetMapping` | `v1.0` | `-cdncheck false -screenshot true -tlsprobe false -st 10 -fr true -bh false -t 30` | `-cdncheck`, `-screenshot` (needs Chromium), `-tlsprobe`, `-st` timeout, `-fr` follow redirects, `-et`, `-bh` bypass headers, `-t` threads |
| `katana` | stub | `URLScan` | `v1.0` | `-t 5 -timeout 5 -depth 5 -et 20 -p 5 -hl false -xhr false -pc false -rs 3` | `-t` concurrency, `-timeout`, `-depth`, `-et` max min, `-p`, `-hl` headless, `-xhr`, `-pc`, `-rs` body size |
| `wayback` | stub | `URLScan` | `v1.0` | _(none)_ | Historical URLs from Wayback Archive, AlienVault, CommonCrawl |
| `go-dork` | custom | `URLScan` | `1.0` | `-s -p 10` | `-p` pages (10 results/page), `-H` custom header, `-s` silent, `-x` proxy URL |
| `rad` | stub | `WebCrawler` | `v1.0` | `-et 20` | `-et` max runtime (min), `-proxy` proxy URL |
| `SentryDir` | stub | `DirScan` | `v1.0` | `-d {dict.dir.default} -t 10` | `-d` directory wordlist dict, `-t` concurrency limit |
| `PageMonitoring` | stub | `URLSecurity` | `v1.0` | _(none)_ | Adds URLs to ScopeSentry scheduled page monitoring |
| `sensitive` | stub | `URLSecurity` | `v1.0` | `-pdf false` | `-pdf` enable PDF sensitive-info scanning |
| `trufflehog` | stub | `URLSecurity` | `v1.0` | `-pdf false -verify true` | `-pdf` scan PDFs, `-exclude` excluded modules, `-verify` live verify toggle |

## Recommended Workflow

1. Run `httpx` (disable `-bh` unless explicitly testing WAF bypass behavior, and disable `-screenshot` if Chromium is not installed on the node).
2. Gather URLs via `wayback` (passive), `katana` (bounded `-depth` and `-et`), and optionally `rad` / `go-dork`.
3. Run `SentryDir` with low `-t` only when directory discovery is authorized.
4. Screen responses/assets with `sensitive` and `trufflehog` (set `-verify false` for zero-callback audits), then redact findings.
