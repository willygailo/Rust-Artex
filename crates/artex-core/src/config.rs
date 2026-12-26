use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::env;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_user")]
    pub user: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_dbname")]
    pub dbname: String,
    #[serde(default = "default_sslmode")]
    pub sslmode: String,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}
fn default_port() -> u16 {
    5432
}
fn default_user() -> String {
    "artex".to_string()
}
fn default_dbname() -> String {
    "artex".to_string()
}
fn default_sslmode() -> String {
    "disable".to_string()
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            user: default_user(),
            password: String::new(),
            dbname: default_dbname(),
            sslmode: default_sslmode(),
        }
    }
}

impl DatabaseConfig {
    /// Builds a URL-safe PostgreSQL connection URI from structured config fields.
    pub fn build_dsn(&self) -> String {
        let user = urlencoding_component(&self.user);
        let pass = urlencoding_component(&self.password);
        let auth = if self.password.is_empty() {
            user
        } else {
            format!("{user}:{pass}")
        };
        let host = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!(
            "postgres://{auth}@{host}:{}/{}?sslmode={}",
            self.port,
            urlencoding_component(&self.dbname),
            urlencoding_component(&self.sslmode)
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub database: DatabaseConfig,
    #[serde(default)]
    pub pg_dsn: Option<String>,
    #[serde(default)]
    pub base_dir: PathBuf,
    #[serde(default)]
    pub data_dir: PathBuf,
    #[serde(default)]
    pub skill_dir: PathBuf,
    #[serde(default)]
    pub config_path: PathBuf,
    #[serde(default)]
    pub addr: String,
    #[serde(default)]
    pub proxy_addr: String,
    #[serde(default)]
    pub gateway_token: Option<String>,
    #[serde(default)]
    pub llm_provider: Option<String>,
    #[serde(default)]
    pub llm_model: Option<String>,
    #[serde(default)]
    pub llm_base_url: Option<String>,
    #[serde(default)]
    pub llm_proxy: Option<String>,
    #[serde(default)]
    pub anthropic_api_key: Option<String>,
    #[serde(default)]
    pub openai_api_key: Option<String>,
    #[serde(default)]
    pub http_user_agent: Option<String>,
    #[serde(default = "default_tool_memory_mb")]
    pub tool_memory_limit_mb: u64,
    #[serde(default = "default_tool_timeout_s")]
    pub tool_timeout_s: u64,
    #[serde(default = "default_tool_pids_limit")]
    pub tool_pids_limit: u64,
    #[serde(default)]
    pub tool_cgroup_parent: Option<String>,
    #[serde(default)]
    pub shell: Option<String>,
    #[serde(default)]
    pub update_repo: Option<String>,
}

fn default_tool_memory_mb() -> u64 {
    2048
}
fn default_tool_timeout_s() -> u64 {
    120
}
fn default_tool_pids_limit() -> u64 {
    256
}

impl Config {
    pub fn load(
        config_path: Option<&Path>,
        data_dir_override: Option<&Path>,
        addr: String,
        proxy_addr: String,
    ) -> AppResult<Self> {
        let base_dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let resolved_config = config_path
            .map(PathBuf::from)
            .unwrap_or_else(|| base_dir.join("config.json"));

        let mut cfg = if resolved_config.exists() {
            let raw = std::fs::read_to_string(&resolved_config).map_err(|e| {
                AppError::Config(format!(
                    "failed to read config {}: {e}",
                    resolved_config.display()
                ))
            })?;
            serde_json::from_str::<Config>(&raw).map_err(|e| {
                AppError::Config(format!(
                    "invalid JSON in {}: {e}",
                    resolved_config.display()
                ))
            })?
        } else {
            Config::default()
        };

        cfg.base_dir = base_dir.clone();
        cfg.config_path = resolved_config;
        cfg.data_dir = data_dir_override
            .map(PathBuf::from)
            .or_else(|| env::var("ARTEX_DATA_DIR").ok().map(PathBuf::from))
            .unwrap_or_else(|| base_dir.join("data"));
        cfg.skill_dir = env::var("ARTEX_SKILL_DIR")
            .ok()
            .map(PathBuf::from)
            .unwrap_or_else(|| base_dir.join("skills"));
        cfg.addr = addr;
        cfg.proxy_addr = proxy_addr;

        // Environment overrides (matching Go artex precedence)
        if let Ok(dsn) = env::var("ARTEX_PG_DSN")
            && !dsn.trim().is_empty()
        {
            cfg.pg_dsn = Some(dsn);
        }
        if let Ok(tok) = env::var("ARTEX_GATEWAY_TOKEN")
            && !tok.trim().is_empty()
        {
            cfg.gateway_token = Some(tok);
        }
        if let Ok(v) = env::var("ARTEX_LLM_PROVIDER")
            && !v.trim().is_empty()
        {
            cfg.llm_provider = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_LLM_MODEL")
            && !v.trim().is_empty()
        {
            cfg.llm_model = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_LLM_BASE_URL")
            && !v.trim().is_empty()
        {
            cfg.llm_base_url = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_LLM_PROXY")
            && !v.trim().is_empty()
        {
            cfg.llm_proxy = Some(v);
        }
        if let Ok(v) = env::var("ANTHROPIC_API_KEY")
            && !v.trim().is_empty()
        {
            cfg.anthropic_api_key = Some(v);
        }
        if let Ok(v) = env::var("OPENAI_API_KEY")
            && !v.trim().is_empty()
        {
            cfg.openai_api_key = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_HTTP_USER_AGENT") {
            cfg.http_user_agent = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_TOOL_MEMORY_LIMIT_MB")
            && let Ok(n) = v.trim().parse::<u64>()
        {
            cfg.tool_memory_limit_mb = n;
        }
        if let Ok(v) = env::var("ARTEX_TOOL_TIMEOUT_S")
            && let Ok(n) = v.trim().parse::<u64>()
            && n > 0
        {
            cfg.tool_timeout_s = n;
        }
        if let Ok(v) = env::var("ARTEX_TOOL_PIDS_LIMIT")
            && let Ok(n) = v.trim().parse::<u64>()
        {
            cfg.tool_pids_limit = n;
        }
        if let Ok(v) = env::var("ARTEX_TOOL_CGROUP_PARENT")
            && !v.trim().is_empty()
        {
            cfg.tool_cgroup_parent = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_SHELL")
            && !v.trim().is_empty()
        {
            cfg.shell = Some(v);
        }
        if let Ok(v) = env::var("ARTEX_UPDATE_REPO")
            && !v.trim().is_empty()
        {
            cfg.update_repo = Some(v);
        }

        // Guard zero defaults if config.json omitted them
        if cfg.tool_timeout_s == 0 {
            cfg.tool_timeout_s = default_tool_timeout_s();
        }
        if cfg.database.port == 0 {
            cfg.database.port = default_port();
        }
        if cfg.database.host.is_empty() {
            cfg.database.host = default_host();
        }
        if cfg.database.user.is_empty() {
            cfg.database.user = default_user();
        }
        if cfg.database.dbname.is_empty() {
            cfg.database.dbname = default_dbname();
        }
        if cfg.database.sslmode.is_empty() {
            cfg.database.sslmode = default_sslmode();
        }

        Ok(cfg)
    }

    pub fn postgres_dsn(&self) -> String {
        self.pg_dsn
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.database.build_dsn())
    }

    pub fn jwt_key_path(&self) -> PathBuf {
        if let Ok(dir) = env::var("ARTEX_JWT_KEY_DIR")
            && !dir.trim().is_empty()
        {
            return PathBuf::from(dir).join("jwt.key");
        }
        self.data_dir.join("jwt.key")
    }

    pub fn traffic_dir(&self) -> PathBuf {
        self.data_dir.join("traffic")
    }

    pub fn tasks_dir(&self) -> PathBuf {
        self.data_dir.join("tasks")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir.join("sessions")
    }

    pub fn archives_dir(&self) -> PathBuf {
        self.data_dir.join("archives")
    }

    pub fn redacted(&self) -> Self {
        let mut clone = self.clone();
        if !clone.database.password.is_empty() {
            clone.database.password = redact_secret(&clone.database.password);
        }
        clone.pg_dsn = clone.pg_dsn.as_deref().map(redact_dsn);
        clone.gateway_token = clone.gateway_token.as_deref().map(redact_secret);
        clone.anthropic_api_key = clone.anthropic_api_key.as_deref().map(redact_secret);
        clone.openai_api_key = clone.openai_api_key.as_deref().map(redact_secret);
        clone
    }
}

pub fn redact_secret(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    if value.len() <= 6 {
        return "***".to_string();
    }
    format!("{}***{}", &value[..2], &value[value.len() - 2..])
}

pub fn redact_dsn(dsn: &str) -> String {
    match url::Url::parse(dsn) {
        Ok(mut parsed) => {
            if parsed.password().is_some() {
                let _ = parsed.set_password(Some("***"));
            }
            parsed.to_string()
        }
        Err(_) => {
            // Handle libpq key=value format: password=...
            let re = regex::Regex::new(r"(?i)(password\s*=\s*)(\S+)").expect("valid regex");
            re.replace_all(dsn, "${1}***").into_owned()
        }
    }
}

fn urlencoding_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_dsn_escapes_special_chars() {
        let db = DatabaseConfig {
            host: "db.local".into(),
            port: 5433,
            user: "artex".into(),
            password: "p@ss/word:1".into(),
            dbname: "artex_db".into(),
            sslmode: "require".into(),
        };
        assert_eq!(
            db.build_dsn(),
            "postgres://artex:p%40ss%2Fword%3A1@db.local:5433/artex_db?sslmode=require"
        );
    }

    #[test]
    fn redact_dsn_masks_url_and_kv() {
        assert_eq!(
            redact_dsn("postgres://u:secret@localhost:5432/db"),
            "postgres://u:***@localhost:5432/db"
        );
        assert_eq!(
            redact_dsn("host=127.0.0.1 password=topsecret dbname=artex"),
            "host=127.0.0.1 password=*** dbname=artex"
        );
    }

    #[test]
    fn redact_secret_handles_lengths() {
        assert_eq!(redact_secret(""), "");
        assert_eq!(redact_secret("12345"), "***");
        assert_eq!(redact_secret("sk-abcdef1234"), "sk***34");
    }
}
