use crate::llm::{GeminiProvider, LlmMessage, LlmProvider, LlmRequest, LlmResponse, Role, ToolCall, Usage};
use artex_core::error::{AppError, AppResult};
use async_trait::async_trait;
use serde_json::{Value, json};

/// Gemini `generateContent` provider wrapper with full function-calling support
/// (`functionDeclarations`, `functionCall`, and `functionResponse`).
///
/// Wraps [`GeminiProvider`] without altering its original implementation or signature.
#[derive(Clone)]
pub struct GeminiToolProvider {
    inner: GeminiProvider,
}

impl GeminiToolProvider {
    pub fn new(inner: GeminiProvider) -> Self {
        Self { inner }
    }

    pub fn from_config(
        id: String,
        base_url: String,
        api_key: String,
        proxy: Option<String>,
    ) -> AppResult<Self> {
        Ok(Self {
            inner: GeminiProvider::new(id, base_url, api_key, proxy)?,
        })
    }

    pub fn inner(&self) -> &GeminiProvider {
        &self.inner
    }

    /// Maps a normalized [`LlmRequest`] into Gemini's `generateContent` JSON body,
    /// including `functionDeclarations`, `functionCall`, `functionResponse`, and generation config.
    pub fn build_payload(req: &LlmRequest) -> Value {
        let mut contents = Vec::new();
        // Track tool_call_id -> function name so tool results carry the required function name.
        let mut call_names = std::collections::HashMap::<String, String>::new();
        for m in &req.messages {
            for tc in &m.tool_calls {
                if !tc.id.is_empty() && !tc.name.is_empty() {
                    call_names.insert(tc.id.clone(), tc.name.clone());
                }
            }
        }

        for m in &req.messages {
            match m.role {
                Role::System => {}
                Role::User => {
                    contents.push(json!({
                        "role": "user",
                        "parts": [{ "text": m.content }]
                    }));
                }
                Role::Assistant => {
                    let mut parts = Vec::new();
                    if !m.content.is_empty() {
                        parts.push(json!({ "text": m.content }));
                    }
                    for tc in &m.tool_calls {
                        parts.push(json!({
                            "functionCall": {
                                "name": tc.name,
                                "args": tc.arguments
                            }
                        }));
                    }
                    if parts.is_empty() {
                        parts.push(json!({ "text": "" }));
                    }
                    contents.push(json!({ "role": "model", "parts": parts }));
                }
                Role::Tool => {
                    let name = m
                        .tool_call_id
                        .as_deref()
                        .and_then(|id| call_names.get(id))
                        .map(String::as_str)
                        .unwrap_or("tool");
                    let parsed_resp = serde_json::from_str::<Value>(&m.content)
                        .unwrap_or_else(|_| json!({ "output": m.content }));
                    let response_obj = if parsed_resp.is_object() {
                        parsed_resp
                    } else {
                        json!({ "result": parsed_resp })
                    };
                    contents.push(json!({
                        "role": "user",
                        "parts": [{
                            "functionResponse": {
                                "name": name,
                                "response": response_obj
                            }
                        }]
                    }));
                }
            }
        }

        let mut body = json!({ "contents": contents });
        if let Some(ref sys) = req.system
            && !sys.trim().is_empty()
        {
            body["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
        }

        if !req.tools.is_empty() {
            let decls: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    })
                })
                .collect();
            body["tools"] = json!([{ "functionDeclarations": decls }]);
        }

        let mut gen_cfg = serde_json::Map::new();
        if let Some(mt) = req.max_tokens
            && mt > 0
        {
            gen_cfg.insert("maxOutputTokens".into(), json!(mt));
        }
        if let Some(temp) = req.temperature {
            gen_cfg.insert("temperature".into(), json!(temp));
        }
        if !gen_cfg.is_empty() {
            body["generationConfig"] = Value::Object(gen_cfg);
        }

        body
    }

    /// Parses a Gemini `generateContent` JSON response into [`LlmResponse`], extracting
    /// both text parts and `functionCall` invocations.
    pub fn parse_response(raw: &Value) -> LlmResponse {
        let mut content = String::new();
        let mut tool_calls = Vec::new();
        if let Some(parts) = raw["candidates"][0]["content"]["parts"].as_array() {
            for (idx, part) in parts.iter().enumerate() {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    content.push_str(text);
                }
                if let Some(fc) = part.get("functionCall") {
                    let name = fc["name"].as_str().unwrap_or("").to_string();
                    let arguments = fc
                        .get("args")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let id = fc
                        .get("id")
                        .and_then(Value::as_str)
                        .map(String::from)
                        .unwrap_or_else(|| format!("gemini-call-{idx}-{name}"));
                    tool_calls.push(ToolCall {
                        id,
                        name,
                        arguments,
                    });
                }
            }
        }
        let stop_reason = if !tool_calls.is_empty() {
            "tool_use".to_string()
        } else {
            raw["candidates"][0]["finishReason"]
                .as_str()
                .unwrap_or("STOP")
                .to_string()
        };
        LlmResponse {
            content,
            tool_calls,
            stop_reason,
            usage: Usage {
                input_tokens: raw["usageMetadata"]["promptTokenCount"]
                    .as_i64()
                    .unwrap_or(0),
                output_tokens: raw["usageMetadata"]["candidatesTokenCount"]
                    .as_i64()
                    .unwrap_or(0),
                cache_read_tokens: raw["usageMetadata"]["cachedContentTokenCount"]
                    .as_i64()
                    .unwrap_or(0),
            },
            raw_json: Some(raw.clone()),
        }
    }

    pub fn messages_include_tools(messages: &[LlmMessage]) -> bool {
        messages
            .iter()
            .any(|m| m.role == Role::Tool || !m.tool_calls.is_empty())
    }
}

#[async_trait]
impl LlmProvider for GeminiToolProvider {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn provider_kind(&self) -> &str {
        "gemini"
    }

    async fn complete(&self, req: &LlmRequest) -> AppResult<LlmResponse> {
        let url = format!("{}/models/{}:generateContent", self.inner.base_url, req.model);
        let body = Self::build_payload(req);
        let resp = self
            .inner
            .client
            .post(&url)
            .header("x-goog-api-key", &self.inner.api_key)
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let raw: Value = resp.json().await?;
        if !status.is_success() {
            return Err(AppError::Internal(format!("gemini HTTP {status}: {raw}")));
        }
        Ok(Self::parse_response(&raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ToolDef;

    #[test]
    fn builds_and_parses_gemini_function_calls() {
        let req = LlmRequest {
            model: "gemini-2.5-pro".into(),
            system: Some("Be precise".into()),
            messages: vec![
                LlmMessage::user("List graph"),
                LlmMessage::assistant(
                    "",
                    vec![ToolCall {
                        id: "c1".into(),
                        name: "graph_overview".into(),
                        arguments: json!({}),
                    }],
                ),
                LlmMessage::tool_result("c1", r#"{"nodes":[]}"#),
            ],
            tools: vec![ToolDef {
                name: "graph_overview".into(),
                description: "Overview".into(),
                parameters: json!({ "type": "object", "properties": {} }),
            }],
            max_tokens: Some(1024),
            temperature: Some(0.2),
        };
        let payload = GeminiToolProvider::build_payload(&req);
        assert_eq!(
            payload["tools"][0]["functionDeclarations"][0]["name"],
            "graph_overview"
        );
        assert_eq!(
            payload["contents"][2]["parts"][0]["functionResponse"]["name"],
            "graph_overview"
        );
        assert_eq!(payload["generationConfig"]["maxOutputTokens"], 1024);

        let raw = json!({
            "candidates": [{
                "finishReason": "STOP",
                "content": {
                    "parts": [
                        { "text": "Checking now." },
                        { "functionCall": { "name": "add_intent", "args": { "title": "probe" } } }
                    ]
                }
            }],
            "usageMetadata": {
                "promptTokenCount": 42,
                "candidatesTokenCount": 13,
                "cachedContentTokenCount": 10
            }
        });
        let resp = GeminiToolProvider::parse_response(&raw);
        assert_eq!(resp.content, "Checking now.");
        assert_eq!(resp.stop_reason, "tool_use");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].name, "add_intent");
        assert_eq!(resp.tool_calls[0].arguments["title"], "probe");
        assert_eq!(resp.usage.input_tokens, 42);
        assert_eq!(resp.usage.cache_read_tokens, 10);
    }
}
