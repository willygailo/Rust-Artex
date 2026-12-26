use artex_core::error::{AppError, AppResult};
use artex_core::types::InterceptDecision;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevConfig {
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevReviewResult {
    pub decision: InterceptDecision,
    pub reason: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

impl JevConfig {
    pub async fn review(&self, tool_name: &str, input_json: &Value) -> AppResult<JevReviewResult> {
        if !self.enabled {
            return Ok(JevReviewResult {
                decision: InterceptDecision::Ask,
                reason: "jev judge disabled".into(),
                input_tokens: 0,
                output_tokens: 0,
            });
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let sys_prompt = self.prompt.as_deref().unwrap_or(
            "You are a security approval reviewer. Respond strictly in JSON: {\"decision\":\"allow\"|\"deny\"|\"ask\",\"reason\":\"...\"}",
        );
        let user_msg = format!(
            "Tool: {tool_name}\nArguments: {}",
            serde_json::to_string(input_json).unwrap_or_default()
        );
        let resp = client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&json!({
                "model": self.model,
                "messages": [
                    { "role": "system", "content": sys_prompt },
                    { "role": "user", "content": user_msg }
                ],
                "temperature": 0.0
            }))
            .send()
            .await?;
        let raw: Value = resp.json().await?;
        let content = raw["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("");
        let parsed: Value = serde_json::from_str(content).unwrap_or_else(|_| json!({}));
        let decision = match parsed["decision"].as_str().unwrap_or("ask") {
            "allow" => InterceptDecision::Allow,
            "deny" => InterceptDecision::Deny,
            _ => InterceptDecision::Ask,
        };
        Ok(JevReviewResult {
            decision,
            reason: parsed["reason"]
                .as_str()
                .unwrap_or("jev review completed")
                .to_string(),
            input_tokens: raw["usage"]["prompt_tokens"].as_i64().unwrap_or(0),
            output_tokens: raw["usage"]["completion_tokens"].as_i64().unwrap_or(0),
        })
    }
}
