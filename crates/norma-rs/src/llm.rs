use artex_core::error::{AppError, AppResult};
use artex_core::llm_http::{HttpClientOptions, build_client};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: Role,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl LlmMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self { role: Role::System, content: content.into(), tool_calls: vec![], tool_call_id: None }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: Role::User, content: content.into(), tool_calls: vec![], tool_call_id: None }
    }
    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self { role: Role::Assistant, content: content.into(), tool_calls, tool_call_id: None }
    }
    pub fn tool_result(call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self { role: Role::Tool, content: content.into(), tool_calls: vec![], tool_call_id: Some(call_id.into()) }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<LlmMessage>,
    pub tools: Vec<ToolDef>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop_reason: String,
    pub usage: Usage,
    pub raw_json: Option<Value>,
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn id(&self) -> &str;
    fn provider_kind(&self) -> &str;
    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse>;
}

// ---- Anthropic Messages API ----

#[derive(Clone)]
pub struct AnthropicProvider {
    pub profile_id: String,
    pub base_url: String,
    pub api_key: String,
    pub client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(id: String, base_url: String, api_key: String, proxy: Option<String>) -> AppResult<Self> {
        let client = build_client(&HttpClientOptions {
            proxy_url: proxy,
            timeout: Duration::from_secs(180),
            ..Default::default()
        })?;
        Ok(Self {
            profile_id: id,
            base_url: if base_url.trim().is_empty() {
                "https://api.anthropic.com".into()
            } else {
                base_url.trim_end_matches('/').to_string()
            },
            api_key,
            client,
        })
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &str {
        &self.profile_id
    }
    fn provider_kind(&self) -> &str {
        "anthropic"
    }
    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let url = format!("{}/v1/messages", self.base_url);
        let mut msgs = Vec::new();
        for m in &req.messages {
            match m.role {
                Role::System => {}
                Role::User => msgs.push(json!({ "role": "user", "content": m.content })),
                Role::Assistant => {
                    let mut blocks = Vec::new();
                    if !m.content.is_empty() {
                        blocks.push(json!({ "type": "text", "text": m.content }));
                    }
                    for tc in &m.tool_calls {
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": tc.id,
                            "name": tc.name,
                            "input": tc.arguments
                        }));
                    }
                    msgs.push(json!({ "role": "assistant", "content": blocks }));
                }
                Role::Tool => {
                    msgs.push(json!({
                        "role": "user",
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                            "content": m.content
                        }]
                    }));
                }
            }
        }
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.parameters
            }))
            .collect();

        let mut body = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "messages": msgs
        });
        if let Some(ref sys) = req.system {
            body["system"] = json!(sys);
        }
        if !tools.is_empty() {
            body["tools"] = json!(tools);
        }
        if let Some(temp) = req.temperature {
            body["temperature"] = json!(temp);
        }

        let resp = self
            .client
            .post(&url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let raw: Value = resp.json().await?;
        if !status.is_success() {
            return Err(AppError::Internal(format!("anthropic HTTP {status}: {raw}")));
        }

        let mut text = String::new();
        let mut tool_calls = Vec::new();
        if let Some(arr) = raw["content"].as_array() {
            for b in arr {
                match b["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = b["text"].as_str() {
                            text.push_str(t);
                        }
                    }
                    Some("tool_use") => {
                        tool_calls.push(ToolCall {
                            id: b["id"].as_str().unwrap_or("").to_string(),
                            name: b["name"].as_str().unwrap_or("").to_string(),
                            arguments: b["input"].clone(),
                        });
                    }
                    _ => {}
                }
            }
        }
        Ok(LlmResponse {
            content: text,
            tool_calls,
            stop_reason: raw["stop_reason"].as_str().unwrap_or("end_turn").to_string(),
            usage: Usage {
                input_tokens: raw["usage"]["input_tokens"].as_i64().unwrap_or(0),
                output_tokens: raw["usage"]["output_tokens"].as_i64().unwrap_or(0),
                cache_read_tokens: raw["usage"]["cache_read_input_tokens"].as_i64().unwrap_or(0),
            },
            raw_json: Some(raw),
        })
    }
}

// ---- OpenAI Chat Completions Compatible ----

#[derive(Clone)]
pub struct OpenAiChatProvider {
    pub profile_id: String,
    pub base_url: String,
    pub api_key: String,
    pub client: reqwest::Client,
}

impl OpenAiChatProvider {
    pub fn new(id: String, base_url: String, api_key: String, proxy: Option<String>) -> AppResult<Self> {
        let client = build_client(&HttpClientOptions {
            proxy_url: proxy,
            timeout: Duration::from_secs(180),
            ..Default::default()
        })?;
        Ok(Self {
            profile_id: id,
            base_url: if base_url.trim().is_empty() {
                "https://api.openai.com/v1".into()
            } else {
                base_url.trim_end_matches('/').to_string()
            },
            api_key,
            client,
        })
    }
}

#[async_trait]
impl LlmProvider for OpenAiChatProvider {
    fn id(&self) -> &str {
        &self.profile_id
    }
    fn provider_kind(&self) -> &str {
        "openai"
    }
    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let url = format!("{}/chat/completions", self.base_url);
        let mut msgs = Vec::new();
        if let Some(ref sys) = req.system {
            msgs.push(json!({ "role": "system", "content": sys }));
        }
        for m in &req.messages {
            match m.role {
                Role::System => msgs.push(json!({ "role": "system", "content": m.content })),
                Role::User => msgs.push(json!({ "role": "user", "content": m.content })),
                Role::Assistant => {
                    let mut obj = json!({ "role": "assistant", "content": m.content });
                    if !m.tool_calls.is_empty() {
                        let tcs: Vec<Value> = m
                            .tool_calls
                            .iter()
                            .map(|tc| json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": serde_json::to_string(&tc.arguments).unwrap_or_else(|_| "{}".into())
                                }
                            }))
                            .collect();
                        obj["tool_calls"] = json!(tcs);
                    }
                    msgs.push(obj);
                }
                Role::Tool => msgs.push(json!({
                    "role": "tool",
                    "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.content
                })),
            }
        }
        let mut body = json!({ "model": req.model, "messages": msgs });
        if let Some(mt) = req.max_tokens {
            body["max_tokens"] = json!(mt);
        }
        if let Some(temp) = req.temperature {
            body["temperature"] = json!(temp);
        }
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    }
                }))
                .collect();
            body["tools"] = json!(tools);
        }
        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let raw: Value = resp.json().await?;
        if !status.is_success() {
            return Err(AppError::Internal(format!("openai HTTP {status}: {raw}")));
        }
        let msg = &raw["choices"][0]["message"];
        let content = msg["content"].as_str().unwrap_or("").to_string();
        let mut tool_calls = Vec::new();
        if let Some(arr) = msg["tool_calls"].as_array() {
            for tc in arr {
                let args_str = tc["function"]["arguments"].as_str().unwrap_or("{}");
                let args = serde_json::from_str(args_str).unwrap_or_else(|_| json!({}));
                tool_calls.push(ToolCall {
                    id: tc["id"].as_str().unwrap_or("").to_string(),
                    name: tc["function"]["name"].as_str().unwrap_or("").to_string(),
                    arguments: args,
                });
            }
        }
        Ok(LlmResponse {
            content,
            tool_calls,
            stop_reason: raw["choices"][0]["finish_reason"]
                .as_str()
                .unwrap_or("stop")
                .to_string(),
            usage: Usage {
                input_tokens: raw["usage"]["prompt_tokens"].as_i64().unwrap_or(0),
                output_tokens: raw["usage"]["completion_tokens"].as_i64().unwrap_or(0),
                cache_read_tokens: 0,
            },
            raw_json: Some(raw),
        })
    }
}

// ---- Google Gemini generateContent ----

#[derive(Clone)]
pub struct GeminiProvider {
    pub profile_id: String,
    pub base_url: String,
    pub api_key: String,
    pub client: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(id: String, base_url: String, api_key: String, proxy: Option<String>) -> AppResult<Self> {
        let client = build_client(&HttpClientOptions {
            proxy_url: proxy,
            timeout: Duration::from_secs(180),
            ..Default::default()
        })?;
        Ok(Self {
            profile_id: id,
            base_url: if base_url.trim().is_empty() {
                "https://generativelanguage.googleapis.com/v1beta".into()
            } else {
                base_url.trim_end_matches('/').to_string()
            },
            api_key,
            client,
        })
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn id(&self) -> &str {
        &self.profile_id
    }
    fn provider_kind(&self) -> &str {
        "gemini"
    }
    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let url = format!("{}/models/{}:generateContent", self.base_url, req.model);
        let contents: Vec<Value> = req
            .messages
            .iter()
            .filter(|m| m.role != Role::System)
            .map(|m| {
                let role = if m.role == Role::Assistant { "model" } else { "user" };
                json!({ "role": role, "parts": [{ "text": m.content }] })
            })
            .collect();
        let mut body = json!({ "contents": contents });
        if let Some(ref sys) = req.system {
            body["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
        }
        let resp = self
            .client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let raw: Value = resp.json().await?;
        if !status.is_success() {
            return Err(AppError::Internal(format!("gemini HTTP {status}: {raw}")));
        }
        let text = raw["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        Ok(LlmResponse {
            content: text,
            tool_calls: Vec::new(),
            stop_reason: raw["candidates"][0]["finishReason"]
                .as_str()
                .unwrap_or("STOP")
                .to_string(),
            usage: Usage {
                input_tokens: raw["usageMetadata"]["promptTokenCount"].as_i64().unwrap_or(0),
                output_tokens: raw["usageMetadata"]["candidatesTokenCount"].as_i64().unwrap_or(0),
                cache_read_tokens: 0,
            },
            raw_json: Some(raw),
        })
    }
}
