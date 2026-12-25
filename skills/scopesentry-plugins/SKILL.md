---
name: scopesentry-plugins
description: Reference index of all 32 staged ScopeSentry plugins (17 custom Go plugins and 15 built-in wrappers) with exact modules, versions, hashes, default parameters, and upload/MCP usage.
---

# ScopeSentry Staged Plugins Index

Use this skill when selecting, referencing, or troubleshooting ScopeSentry scan plugins staged in `scopesentry-plugins/` (indexed in `scopesentry-plugins/manifest.json`) for **authorized** assessments via ScopeSentry MCP (`list_plugins` / `create_scan_template`).

## Boundary & Safety

- Operate strictly on authorized, in-scope targets.
- Do not enable unreviewed third-party plugins on production scan nodes without inspecting `plugin.go`.
- Upload `.zip` files as-is via **ScopeSentry Web UI → Plugins → Upload/Import** (never extract raw `info.json`/`plugin.go` into ARTEX `skills/`).
- Do not assume a plugin is active until confirmed via `mcp__scopesentry__list_plugins`.

## Custom Go Plugins (`scopesentry-plugins/custom/`, 17 total)

| Plugin Name | Zip File | Module | Type | Version | Hash | Default Parameters |
| --- | --- | --- | --- | --- | --- | --- |
| `AI-Infra-Guard` | `custom/ai-infra-guard.zip` | `VulnerabilityScan` | scan | `v2.6` | `201d2c4695321a9ebb162f64c2ed4a63` | _(none)_ |
| `APKHandler` | `custom/apk-handler.zip` | `AssetHandle` | scan | `v1.0` | `b8ad5a0e7853e170df88582f9df28fea` | _(none)_ |
| `ENScan` | `custom/enscan.zip` | `AssetMapping` | scan | `v1.0` | `5b81880908610070f812ae76678503a2` | _(configurable: `type`, `field`, `delay`, `invest`, `et`)_ |
| `ICPAPPMP` | `custom/icpappmp.zip` | `AssetMapping` | scan | `v1.0` | `963e45e762009d56799758f26ed9143e` | _(none)_ |
| `xray` | `custom/xray.zip` | `PassiveScan` | scan | `v1.2` | `b72185a49d8a88d30ce5bea84a0c0941` | `-port 7777` |
| `masscan` | `custom/masscan.zip` | `PortScan` | scan | `v1.0` | `0bd3596af2b745e4d93d5e59be0016e1` | `-p {port.All Ports} -rate 3500` |
| `SkipSameIP` | `custom/skip-same-ip.zip` | `PortScanPreparation` | scan | `v1.0` | `a8678a14930c3c6f80a3e6de9401be26` | _(none)_ |
| `WafIpCheck` | `custom/waf-ip-check.zip` | `PortScanPreparation` | scan | _(unset)_ | `187ff0e01025bf23f47a8bdcc078cc9a` | _(none)_ |
| `bbot` | `custom/bbot.zip` | `SubdomainScan` | scan | `v1.0` | `087ca325706d73318dcb42ee0254d285` | `-et 120` |
| `Findomain` | `custom/findomain.zip` | `SubdomainScan` | scan | `1.0` | `9cef0742c1e8c81459a015d4fb4168ad` | `-et 20` |
| `subdomain` | `custom/subdomain.zip` | `SubdomainScan` | scan | `V1.0` | `f989a561b889323169c4b3328c732331` | _(none)_ |
| `fofa` | `custom/fofa.zip` | `TargetHandler` | `scan` | _(unset)_ | `96235676cc89ad6cde19de8d31c31739` | _(none)_ |
| `hunter` | `custom/hunter.zip` | `TargetHandler` | scan | _(unset)_ | `1f91ed85b7283ab1cdc0d3631dbeaf53` | _(none)_ |
| `quake` | `custom/quake.zip` | `TargetHandler` | scan | `v1.2` | `57c7b639a7839e5795b73eb1e8b4493d` | _(none)_ |
| `go-dork` | `custom/go-dork.zip` | `URLScan` | scan | `1.0` | `605c05da976420acf3a2a089d4b58911` | `-s -p 10` |
| `Nuclei Monitor` | `custom/nuclei-monitor.zip` | _(server)_ | `server` | `v1.0` | `68350212327baa95a3d0385c108c92a7` | _(none)_ |
| `子域名监控` (Subdomain Monitor) | `custom/subdomain-monitor.zip` | _(server)_ | `server` | `v1.0` | `ee08412f8f7cdfc84465a9ee4e7942f9` | _(none)_ |

## Built-in Wrapper Stubs (`scopesentry-plugins/builtin-wrappers/`, 15 total)

| Plugin Name | Zip File | Module | Version | Hash | Default Parameters |
| --- | --- | --- | --- | --- | --- |
| `httpx` | `builtin-wrappers/httpx.zip` | `AssetMapping` | `v1.0` | `3a0d994a12305cb15a5cb7104d819623` | `-cdncheck false -screenshot true -tlsprobe false -st 10 -fr true -bh false -t 30` |
| `SentryDir` | `builtin-wrappers/sentry-dir.zip` | `DirScan` | `v1.0` | `920546788addc6d29ea63e4a314a1b85` | `-d {dict.dir.default} -t 10` |
| `fingerprintx` | `builtin-wrappers/fingerprintx.zip` | `PortFingerprint` | `v1.0` | `648a6f49eed57b1737ac702e02985b00` | _(none)_ |
| `RustScan` | `builtin-wrappers/rustscan.zip` | `PortScan` | `v1.0` | `66b4ddeb983387df2b7ee7726653874d` | `-port {port.top1000} -b 600 -t 3000` |
| `SkipCdn` | `builtin-wrappers/skip-cdn.zip` | `PortScanPreparation` | `v1.0` | `9b91e0f18ac9043ec9fe250a39b4a2d9` | _(none)_ |
| `ksubdomain` | `builtin-wrappers/ksubdomain.zip` | `SubdomainScan` | `v1.0` | `e8f55f5e0e9f4af1ca40eb19048b8c82` | `-subfile {dict.subdomain.default} -et 30` |
| `subfinder` | `builtin-wrappers/subfinder.zip` | `SubdomainScan` | `v1.0` | `d60ba73c70aac430a0a54e796e7e19b8` | `-t 10 -timeout 20 -max-time 10` |
| `SubdomainTakeover` | `builtin-wrappers/subdomain-takeover.zip` | `SubdomainSecurity` | `v1.0` | `c0c71c101271f38b8be1767f3626d291` | _(none)_ |
| `katana` | `builtin-wrappers/katana.zip` | `URLScan` | `v1.0` | `9669d0dcc52a5ca6dbbe580ffc99c364` | `-t 5 -timeout 5 -depth 5 -et 20 -p 5 -hl false -xhr false -pc false -rs 3` |
| `wayback` | `builtin-wrappers/wayback.zip` | `URLScan` | `v1.0` | `ef244b3462744dad3040f9dcf3194eb1` | _(none)_ |
| `PageMonitoring` | `builtin-wrappers/page-monitoring.zip` | `URLSecurity` | `v1.0` | `e52b8b16d49912ca564c22319c495403` | _(none)_ |
| `sensitive` | `builtin-wrappers/sensitive.zip` | `URLSecurity` | `v1.0` | `2949994c04a4e124b9c98383489510f0` | `-pdf false` |
| `trufflehog` | `builtin-wrappers/trufflehog.zip` | `URLSecurity` | `v1.0` | `1aa212b9578dc3fb1409ee8de8ed005e` | `-pdf false -verify true` |
| `nuclei` | `builtin-wrappers/nuclei.zip` | `VulnerabilityScan` | `v1.0` | `ed93b8af6b72fe54a60efdb932cf6fbc` | `-s high,critical` |
| `rad` | `builtin-wrappers/rad.zip` | `WebCrawler` | `v1.0` | `4b292861d3228af0e4da8e7ef979497c` | `-et 20` |

## Grouped Companion Skills

- `scopesentry-subdomain-recon` — `bbot`, `Findomain`, `subdomain`, `subfinder`, `ksubdomain`, `SubdomainTakeover`, `subdomain-monitor`
- `scopesentry-asset-intel` — `ENScan`, `ICPAPPMP`, `fofa`, `hunter`, `quake`, `APKHandler`
- `scopesentry-port-edge` — `masscan`, `RustScan`, `fingerprintx`, `SkipCdn`, `SkipSameIP`, `WafIpCheck`
- `scopesentry-web-url-scan` — `httpx`, `katana`, `rad`, `wayback`, `go-dork`, `SentryDir`, `PageMonitoring`, `sensitive`, `trufflehog`
- `scopesentry-vuln-passive` — `nuclei`, `Nuclei Monitor`, `xray`, `AI-Infra-Guard`
