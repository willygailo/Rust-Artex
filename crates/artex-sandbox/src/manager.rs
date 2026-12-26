use artex_core::error::{AppError, AppResult};
use bollard::Docker;
use bollard::container::{Config as ContainerConfig, CreateContainerOptions, ListContainersOptions, RemoveContainerOptions, StartContainerOptions, StopContainerOptions};
use bollard::exec::{CreateExecOptions, StartExecResults};
use bollard::models::HostConfig;
use dashmap::DashMap;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxConfig {
    pub enabled: bool,
    pub image: String,
    pub memory_limit_bytes: i64,
    pub pids_limit: i64,
    pub network_mode: String,
    pub idle_timeout_secs: u64,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            image: "ruoji6/artex-sandbox:latest".into(),
            memory_limit_bytes: 2 * 1024 * 1024 * 1024,
            pids_limit: 256,
            network_mode: "bridge".into(),
            idle_timeout_secs: 900,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxContainerInfo {
    pub scope: String,
    pub owner_id: String,
    pub container_id: String,
    pub name: String,
    pub state: String,
    pub ip_address: String,
}

#[derive(Clone)]
pub struct SandboxManager {
    cfg: Arc<RwLock<SandboxConfig>>,
    docker: Option<Docker>,
    containers: Arc<DashMap<String, SandboxContainerInfo>>,
}

impl SandboxManager {
    pub fn new(cfg: SandboxConfig) -> Self {
        let docker = Docker::connect_with_defaults()
            .or_else(|_| Docker::connect_with_local_defaults())
            .ok();
        Self {
            cfg: Arc::new(RwLock::new(cfg)),
            docker,
            containers: Arc::new(DashMap::new()),
        }
    }

    pub async fn config(&self) -> SandboxConfig {
        self.cfg.read().await.clone()
    }

    pub async fn update_config(&self, cfg: SandboxConfig) {
        *self.cfg.write().await = cfg;
    }

    pub fn docker_available(&self) -> bool {
        self.docker.is_some()
    }

    /// Performs a short-timeout live daemon ping rather than relying on lazy client construction.
    pub async fn is_docker_reachable(&self) -> bool {
        let Some(docker) = self.docker.as_ref() else {
            return false;
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), docker.ping())
            .await
            .is_ok_and(|res| res.is_ok())
    }

    fn key(scope: &str, owner_id: &str) -> String {
        format!("{scope}:{owner_id}")
    }

    fn container_name(scope: &str, owner_id: &str) -> String {
        let safe_scope: String = scope.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let safe_owner: String = owner_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        format!("artex-sbx-{safe_scope}-{safe_owner}")
    }

    pub async fn ensure(&self, scope: &str, owner_id: &str) -> AppResult<SandboxContainerInfo> {
        let cfg = self.cfg.read().await.clone();
        if !cfg.enabled {
            return Err(AppError::Unavailable("sandbox mode is disabled".into()));
        }
        let docker = self
            .docker
            .as_ref()
            .ok_or_else(|| AppError::Unavailable("docker daemon unavailable".into()))?;
        let name = Self::container_name(scope, owner_id);

        let mut filters = HashMap::new();
        filters.insert("name".to_string(), vec![name.clone()]);
        let existing = docker
            .list_containers(Some(ListContainersOptions {
                all: true,
                filters,
                ..Default::default()
            }))
            .await
            .map_err(|e| AppError::Internal(format!("docker list failed: {e}")))?;

        let cid = if let Some(c) = existing.first().and_then(|c| c.id.clone()) {
            c
        } else {
            let host_config = HostConfig {
                memory: Some(cfg.memory_limit_bytes),
                pids_limit: Some(cfg.pids_limit),
                network_mode: Some(cfg.network_mode.clone()),
                ..Default::default()
            };
            let created = docker
                .create_container(
                    Some(CreateContainerOptions {
                        name: name.as_str(),
                        platform: None,
                    }),
                    ContainerConfig {
                        image: Some(cfg.image.as_str()),
                        cmd: Some(vec!["sleep", "infinity"]),
                        user: Some("10001:10001"),
                        host_config: Some(host_config),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|e| AppError::Internal(format!("docker create failed: {e}")))?;
            created.id
        };

        let _ = docker
            .start_container(&cid, None::<StartContainerOptions<String>>)
            .await;

        let inspect = docker
            .inspect_container(&cid, None)
            .await
            .map_err(|e| AppError::Internal(format!("docker inspect failed: {e}")))?;
        let ip = inspect
            .network_settings
            .and_then(|ns| ns.ip_address)
            .unwrap_or_default();
        let state = inspect
            .state
            .and_then(|s| s.status)
            .map(|s| format!("{s:?}").to_lowercase())
            .unwrap_or_else(|| "unknown".into());

        let info = SandboxContainerInfo {
            scope: scope.to_string(),
            owner_id: owner_id.to_string(),
            container_id: cid,
            name,
            state,
            ip_address: ip,
        };
        self.containers.insert(Self::key(scope, owner_id), info.clone());
        Ok(info)
    }

    pub async fn stop(&self, scope: &str, owner_id: &str) -> AppResult<()> {
        let docker = self
            .docker
            .as_ref()
            .ok_or_else(|| AppError::Unavailable("docker daemon unavailable".into()))?;
        let name = Self::container_name(scope, owner_id);
        let _ = docker
            .stop_container(&name, Some(StopContainerOptions { t: 10 }))
            .await;
        if let Some(mut entry) = self.containers.get_mut(&Self::key(scope, owner_id)) {
            entry.state = "exited".into();
        }
        Ok(())
    }

    pub async fn remove(&self, scope: &str, owner_id: &str) -> AppResult<()> {
        let docker = self
            .docker
            .as_ref()
            .ok_or_else(|| AppError::Unavailable("docker daemon unavailable".into()))?;
        let name = Self::container_name(scope, owner_id);
        docker
            .remove_container(
                &name,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|e| AppError::Internal(format!("docker remove failed: {e}")))?;
        self.containers.remove(&Self::key(scope, owner_id));
        Ok(())
    }

    pub async fn exec_capture(&self, scope: &str, owner_id: &str, cmd: Vec<String>) -> AppResult<String> {
        let info = self.ensure(scope, owner_id).await?;
        let docker = self
            .docker
            .as_ref()
            .ok_or_else(|| AppError::Unavailable("docker daemon unavailable".into()))?;
        let exec = docker
            .create_exec(
                &info.container_id,
                CreateExecOptions {
                    attach_stdout: Some(true),
                    attach_stderr: Some(true),
                    cmd: Some(cmd),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| AppError::Internal(format!("docker exec create failed: {e}")))?;
        let mut out = String::new();
        if let StartExecResults::Attached { mut output, .. } = docker
            .start_exec(&exec.id, None)
            .await
            .map_err(|e| AppError::Internal(format!("docker exec start failed: {e}")))?
        {
            while let Some(Ok(chunk)) = output.next().await {
                out.push_str(&chunk.to_string());
                if out.len() > 2 * 1024 * 1024 {
                    out.push_str("\n...[output truncated]");
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn list_cached(&self) -> Vec<SandboxContainerInfo> {
        self.containers.iter().map(|e| e.value().clone()).collect()
    }
}
