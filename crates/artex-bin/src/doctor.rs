use artex_core::config::redact_dsn;
use artex_core::{APP_NAME, APP_VERSION, Config};
use artex_db::PgStore;
use artex_sandbox::{SandboxConfig, SandboxManager, detect_shell, enforcement_mode};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct CheckItem {
    pub name: &'static str,
    pub required: bool,
    pub ok: bool,
    pub detail: String,
}

impl CheckItem {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "required": self.required,
            "ok": self.ok,
            "detail": self.detail,
        })
    }
}

pub fn platform_setup_hint(os: &str) -> &'static str {
    match os {
        "linux" => "./scripts/setup-linux.sh --auto-install",
        "macos" => "./scripts/setup-macos.sh --auto-install",
        "windows" => r".\scripts\setup-windows.ps1 -AutoInstall",
        _ => "See README.md for setup instructions",
    }
}

fn find_exe_on_path(candidates: &[&str]) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    for &name in candidates {
        let p = Path::new(name);
        if p.components().count() > 1 && p.is_file() {
            return Some(name.to_string());
        }
        for dir in std::env::split_paths(&paths) {
            if dir.join(name).is_file() {
                return Some(name.to_string());
            }
            #[cfg(windows)]
            {
                for ext in [".exe", ".cmd", ".bat"] {
                    let full = dir.join(format!("{name}{ext}"));
                    if full.is_file() {
                        return Some(format!("{name}{ext}"));
                    }
                }
            }
        }
    }
    None
}

fn count_skill_files(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().join("SKILL.md").is_file())
        .count()
}

fn env_is_set(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|v| !v.trim().is_empty())
}

fn check_dir_ready(path: &Path) -> (bool, String) {
    if path.exists() {
        if path.is_dir() {
            return (true, format!("{} (exists)", path.display()));
        }
        return (false, format!("{} (exists but is not a directory)", path.display()));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent.is_dir() {
        (true, format!("{} (will be created on start)", path.display()))
    } else {
        (false, format!("{} (parent directory missing: {})", path.display(), parent.display()))
    }
}

pub fn build_report_json(ok: bool, items: &[CheckItem], shell_bin: &str) -> Value {
    json!({
        "app": APP_NAME,
        "version": APP_VERSION,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "enforcement": enforcement_mode(),
        "shell": shell_bin,
        "ok": ok,
        "setup_hint": platform_setup_hint(std::env::consts::OS),
        "checks": items.iter().map(CheckItem::to_json).collect::<Vec<_>>(),
    })
}

pub fn format_report_text(ok: bool, items: &[CheckItem], shell_bin: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{APP_NAME} {APP_VERSION} dependency check ({}/{} | enforcement: {} | shell: {shell_bin})\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        enforcement_mode(),
    ));
    out.push('\n');
    for item in items {
        let tag = if item.ok {
            "OK"
        } else if item.required {
            "FAIL"
        } else {
            "OPTIONAL"
        };
        let kind = if item.required { "required" } else { "optional" };
        out.push_str(&format!("  [{tag:<8}] {:<20} ({kind}) {}\n", item.name, item.detail));
    }
    out.push('\n');
    if ok {
        out.push_str("Result: ready to start.\n");
    } else {
        out.push_str(&format!(
            "Result: missing required runtime dependency. Run `{}` or see docs/setup/{}.md.\n",
            platform_setup_hint(std::env::consts::OS),
            std::env::consts::OS,
        ));
    }
    out
}

/// Runs read-only dependency and environment diagnostics without modifying files or DB schema.
/// Returns `Ok(true)` when all required runtime checks pass, `Ok(false)` otherwise.
pub async fn run_check(cfg: &Config, as_json: bool) -> anyhow::Result<bool> {
    let (shell_bin, _) = detect_shell(cfg.shell.as_deref());
    let mut items = Vec::new();

    // Required: config file note + data directory readiness
    let (data_ok, data_detail) = check_dir_ready(&cfg.data_dir);
    items.push(CheckItem {
        name: "data_dir",
        required: true,
        ok: data_ok,
        detail: data_detail,
    });

    // Required: PostgreSQL connectivity (read-only ping; never creates schema or prints password)
    let raw_dsn = cfg.postgres_dsn();
    let safe_dsn = redact_dsn(&raw_dsn);
    let cfg_note = if cfg.config_path.exists() {
        format!("config: {}", cfg.config_path.display())
    } else {
        "config.json absent; using env/defaults".to_string()
    };
    let (pg_ok, pg_detail) = match PgStore::connect_with_timeout(&raw_dsn, 2, Duration::from_secs(5)).await {
        Ok(store) => match store.ping().await {
            Ok(()) => (true, format!("connected ({safe_dsn}; {cfg_note})")),
            Err(e) => (false, format!("ping failed ({safe_dsn}; {cfg_note}): {e}")),
        },
        Err(e) => (false, format!("unreachable ({safe_dsn}; {cfg_note}): {e}")),
    };
    items.push(CheckItem {
        name: "postgresql",
        required: true,
        ok: pg_ok,
        detail: pg_detail,
    });

    // Optional: LLM API keys (presence only; never output secret values)
    let llm_present = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"]
        .iter()
        .filter(|k| env_is_set(k))
        .copied()
        .collect::<Vec<_>>();
    let llm_provider_set = env_is_set("ARTEX_LLM_PROVIDER");
    let llm_ok = !llm_present.is_empty()
        || cfg.anthropic_api_key.as_deref().is_some_and(|v| !v.trim().is_empty())
        || cfg.openai_api_key.as_deref().is_some_and(|v| !v.trim().is_empty());
    let llm_detail = if llm_ok {
        let mut parts = Vec::new();
        if !llm_present.is_empty() {
            parts.push(format!("env set: {}", llm_present.join(", ")));
        }
        if llm_provider_set {
            parts.push("ARTEX_LLM_PROVIDER set".to_string());
        }
        if parts.is_empty() {
            "configured via config.json (redacted)".to_string()
        } else {
            parts.join("; ")
        }
    } else {
        "not set (set ANTHROPIC_API_KEY or OPENAI_API_KEY for agent execution)".to_string()
    };
    items.push(CheckItem {
        name: "llm_api_key",
        required: false,
        ok: llm_ok,
        detail: llm_detail,
    });

    // Optional: skills, plugins, and static web-dist
    let skill_count = count_skill_files(&cfg.skill_dir);
    items.push(CheckItem {
        name: "skills_dir",
        required: false,
        ok: skill_count > 0,
        detail: format!("{} ({skill_count} SKILL.md entries)", cfg.skill_dir.display()),
    });

    let plugins_dir = std::env::var("ARTEX_PLUGINS_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.base_dir.join("scopesentry-plugins"));
    let manifest_ok = plugins_dir.join("manifest.json").is_file();
    items.push(CheckItem {
        name: "plugins_dir",
        required: false,
        ok: manifest_ok,
        detail: format!(
            "{} (manifest.json: {})",
            plugins_dir.display(),
            if manifest_ok { "present" } else { "missing" }
        ),
    });

    let web_dist_dir = if let Ok(v) = std::env::var("ARTEX_WEB_DIST_DIR")
        && !v.trim().is_empty()
    {
        PathBuf::from(v)
    } else {
        let base_candidate = cfg.base_dir.join("web-dist");
        if base_candidate.join("index.html").is_file() {
            base_candidate
        } else if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
            && exe_dir.join("web-dist").join("index.html").is_file()
        {
            exe_dir.join("web-dist")
        } else {
            base_candidate
        }
    };
    let web_ok = web_dist_dir.join("index.html").is_file();
    items.push(CheckItem {
        name: "web_dist",
        required: false,
        ok: web_ok,
        detail: if web_ok {
            format!("{} (WebUI enabled -> http://127.0.0.1:8787)", web_dist_dir.display())
        } else {
            format!("{} absent (API mode)", web_dist_dir.display())
        },
    });

    // Optional: live Docker daemon ping
    let sandbox = SandboxManager::new(SandboxConfig::default());
    let docker_ok = sandbox.is_docker_reachable().await;
    items.push(CheckItem {
        name: "docker_daemon",
        required: false,
        ok: docker_ok,
        detail: if docker_ok {
            "reachable".to_string()
        } else {
            "unreachable (only needed for container sandbox mode)".to_string()
        },
    });

    // Optional: toolchain & skill helper binaries
    for (name, candidates, note) in [
        ("pg_cli", &["pg_isready", "psql"][..], "PostgreSQL client tools"),
        ("git", &["git"][..], "source cloning & updates"),
        ("rust_cargo", &["cargo"][..], "building from source"),
        ("python3", &["python3", "py", "python"][..], "api-recon Python stdlib scripts"),
        ("node_npm", &["node"][..], "api-recon runtime harvest / playwright-cli"),
        ("playwright_cli", &["playwright-cli"][..], "playwright-cli skill"),
        (
            "chromium",
            &["chromium", "chromium-browser", "google-chrome", "msedge"][..],
            "browser for runtime_harvest.js",
        ),
    ] {
        let found = find_exe_on_path(candidates);
        items.push(CheckItem {
            name,
            required: false,
            ok: found.is_some(),
            detail: match found {
                Some(bin) => format!("found: {bin}"),
                None => format!("not on PATH ({note})"),
            },
        });
    }

    let ok = items.iter().filter(|i| i.required).all(|i| i.ok);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&build_report_json(ok, &items, &shell_bin))?);
    } else {
        print!("{}", format_report_text(ok, &items, &shell_bin));
    }
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_hints_match_expected_scripts() {
        assert!(platform_setup_hint("linux").contains("setup-linux.sh"));
        assert!(platform_setup_hint("macos").contains("setup-macos.sh"));
        assert!(platform_setup_hint("windows").contains("setup-windows.ps1"));
    }

    #[test]
    fn json_and_text_reports_mask_secrets_and_compute_ok() {
        let safe = redact_dsn("postgres://artex:never-leak-me@127.0.0.1:5432/artex");
        let items = vec![
            CheckItem {
                name: "data_dir",
                required: true,
                ok: true,
                detail: "/tmp/data (exists)".into(),
            },
            CheckItem {
                name: "postgresql",
                required: true,
                ok: false,
                detail: format!("unreachable ({safe})"),
            },
            CheckItem {
                name: "docker_daemon",
                required: false,
                ok: false,
                detail: "unreachable".into(),
            },
        ];
        let json_val = build_report_json(false, &items, "bash");
        let serialized = json_val.to_string();
        assert_eq!(json_val["ok"], false);
        assert!(!serialized.contains("never-leak-me"));
        assert!(serialized.contains("postgres://artex:***@127.0.0.1:5432/artex"));

        let text = format_report_text(false, &items, "bash");
        assert!(text.contains("[FAIL"));
        assert!(text.contains("[OPTIONAL"));
        assert!(!text.contains("never-leak-me"));
    }

    #[test]
    fn check_dir_ready_accepts_missing_child_under_existing_parent() {
        let target = std::env::temp_dir().join("artex_doctor_nonexistent_child");
        let (ok, detail) = check_dir_ready(&target);
        assert!(ok, "detail={detail}");
        assert!(detail.contains("will be created"));
    }
}
