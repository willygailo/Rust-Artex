use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyPoolEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub healthy: bool,
    pub latency_ms: Option<u64>,
    pub exit_ip: Option<String>,
}

#[derive(Clone, Default)]
pub struct ProxyRouter {
    routes: Arc<DashMap<String, String>>, // "scope:owner_id" -> proxy URL
    global_proxy: Arc<tokio::sync::RwLock<Option<String>>>,
}

impl ProxyRouter {
    pub fn set_route(&self, scope: &str, owner_id: &str, proxy_url: String) {
        self.routes.insert(format!("{scope}:{owner_id}"), proxy_url);
    }

    pub fn remove_route(&self, scope: &str, owner_id: &str) {
        self.routes.remove(&format!("{scope}:{owner_id}"));
    }

    pub async fn set_global(&self, proxy_url: Option<String>) {
        *self.global_proxy.write().await = proxy_url;
    }

    pub async fn resolve(&self, scope: Option<&str>, owner_id: Option<&str>) -> Option<String> {
        if let (Some(s), Some(o)) = (scope, owner_id)
            && let Some(val) = self.routes.get(&format!("{s}:{o}"))
        {
            return Some(val.clone());
        }
        self.global_proxy.read().await.clone()
    }

    pub fn list_routes(&self) -> Vec<(String, String)> {
        self.routes
            .iter()
            .map(|e| (e.key().clone(), e.value().clone()))
            .collect()
    }
}
