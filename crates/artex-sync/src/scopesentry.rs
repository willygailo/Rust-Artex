use artex_core::error::{AppError, AppResult};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone)]
pub struct ScopeSentryClient {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl ScopeSentryClient {
    pub fn new(base_url: &str, api_key: &str) -> AppResult<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            client,
        })
    }

    pub async fn list_projects(&self) -> AppResult<Value> {
        self.get_json("/api/project/list").await
    }

    pub async fn list_tasks(&self) -> AppResult<Value> {
        self.get_json("/api/task/list").await
    }

    pub async fn fetch_assets(&self, project_or_task: &str, asset_type: &str) -> AppResult<Value> {
        let url = format!("{}/api/assets/{asset_type}", self.base_url);
        let resp = self
            .client
            .post(&url)
            .header("X-API-Key", &self.api_key)
            .json(&json!({ "target": project_or_task }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Internal(format!("ScopeSentry HTTP {}", resp.status())));
        }
        Ok(resp.json().await?)
    }

    async fn get_json(&self, path: &str) -> AppResult<Value> {
        let url = format!("{}{path}", self.base_url);
        let resp = self
            .client
            .get(&url)
            .header("X-API-Key", &self.api_key)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Internal(format!("ScopeSentry HTTP {}", resp.status())));
        }
        Ok(resp.json().await?)
    }
}
