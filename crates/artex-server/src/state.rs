use artex_core::Config;
use artex_db::{PgStore, SqliteTrafficStore};
use artex_engine::EngineManager;
use artex_evidence::EvidenceStore;
use artex_traffic::CaAuthority;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BasicAuthRuntime {
    pub enabled: bool,
    pub username: String,
    pub password_hash: String,
    pub cookie_epoch: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct McpServerRuntime {
    pub enabled: bool,
    pub allowlist_cidrs: Vec<String>,
    pub trusted_proxies: Vec<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub cfg: Config,
    pub engine: EngineManager,
    pub ca: Option<CaAuthority>,
    pub jwt_secret: Arc<Vec<u8>>,
    pub basic_auth: Arc<RwLock<BasicAuthRuntime>>,
    pub mcp_cfg: Arc<RwLock<McpServerRuntime>>,
    pub memory_settings: Arc<DashMap<String, String>>,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub llm_recorder: Arc<norma_rs::InMemoryLlmRecorder>,
    pub metrics: Arc<crate::metrics::MetricsRegistry>,
    pub rate_limiter: Arc<crate::rate_limit::RateLimiter>,
    pub plugins_dir: std::path::PathBuf,
    pub allow_private_targets: bool,
}

impl AppState {
    pub fn new(
        cfg: Config,
        pg: Option<PgStore>,
        traffic: SqliteTrafficStore,
        evidence: EvidenceStore,
        ca: Option<CaAuthority>,
    ) -> Self {
        let jwt_secret = Arc::new(load_or_create_jwt_key(&cfg));
        let engine = EngineManager::new(cfg.clone(), pg, traffic, evidence);
        let plugins_dir = std::env::var("ARTEX_PLUGINS_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("scopesentry-plugins"));
        let allow_private_targets = matches!(
            std::env::var("ARTEX_ALLOW_PRIVATE_TARGETS")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "1" | "true" | "yes"
        );
        Self {
            cfg,
            engine,
            ca,
            jwt_secret,
            basic_auth: Arc::new(RwLock::new(BasicAuthRuntime::default())),
            mcp_cfg: Arc::new(RwLock::new(McpServerRuntime::default())),
            memory_settings: Arc::new(DashMap::new()),
            started_at: chrono::Utc::now(),
            llm_recorder: Arc::new(norma_rs::InMemoryLlmRecorder::default()),
            metrics: Arc::new(crate::metrics::MetricsRegistry::new()),
            rate_limiter: Arc::new(crate::rate_limit::RateLimiter::default()),
            plugins_dir,
            allow_private_targets,
        }
    }
}

fn load_or_create_jwt_key(cfg: &Config) -> Vec<u8> {
    let key_path = cfg.jwt_key_path();
    if let Ok(bytes) = std::fs::read(&key_path)
        && bytes.len() >= 16
    {
        return bytes;
    }
    if let Some(parent) = key_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let generated = artex_core::password::random_token_hex(32).into_bytes();
    if std::fs::write(&key_path, &generated).is_ok() {
        set_owner_only_perms(&key_path);
    }
    generated
}

#[cfg(unix)]
fn set_owner_only_perms(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_owner_only_perms(_path: &std::path::Path) {}
