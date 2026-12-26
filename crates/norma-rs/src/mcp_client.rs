use crate::llm::ToolDef;
use crate::tool::{Tool, ToolContext, ToolRegistry};
use artex_core::error::{AppError, AppResult};
use artex_core::llm_http::{HttpClientOptions, build_client};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalMcpConfig {
    pub server_id: i64,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default = "default_timeout_s")]
    pub timeout_s: u64,
}

fn default_timeout_s() -> u64 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredMcpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Stateless Streamable HTTP JSON-RPC client for external MCP servers.
#[derive(Clone)]
pub struct McpHttpClient {
    cfg: ExternalMcpConfig,
    client: reqwest::Client,
}

impl McpHttpClient {
    pub fn new(cfg: ExternalMcpConfig) -> AppResult<Self> {
        let client = build_client(&HttpClientOptions {
            timeout: Duration::from_secs(cfg.timeout_s.clamp(5, 180)),
            accept_invalid_certs: cfg.insecure,
            ..Default::default()
        })?;
        Ok(Self { cfg, client })
    }

    pub fn config(&self) -> &ExternalMcpConfig {
        &self.cfg
    }

    pub fn build_rpc_request(id: u64, method: &str, params: Value) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        })
    }

    pub async fn initialize(&self) -> AppResult<Value> {
        self.rpc(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "clientInfo": { "name": "artex-rust", "version": artex_core::APP_VERSION },
                "capabilities": {}
            }),
        )
        .await
    }

    pub async fn list_tools(&self) -> AppResult<Vec<DiscoveredMcpTool>> {
        let resp = self.rpc("tools/list", json!({})).await?;
        let mut out = Vec::new();
        if let Some(arr) = resp["tools"].as_array() {
            for t in arr {
                let Some(name) = t["name"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                out.push(DiscoveredMcpTool {
                    name: name.to_string(),
                    description: t["description"].as_str().unwrap_or("").to_string(),
                    input_schema: t
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({ "type": "object" })),
                });
            }
        }
        Ok(out)
    }

    pub async fn call_tool(&self, name: &str, arguments: Value) -> AppResult<Value> {
        self.rpc(
            "tools/call",
            json!({
                "name": name,
                "arguments": arguments
            }),
        )
        .await
    }

    async fn rpc(&self, method: &str, params: Value) -> AppResult<Value> {
        let payload = Self::build_rpc_request(1, method, params);
        let mut req = self.client.post(&self.cfg.url).json(&payload);
        for (k, v) in &self.cfg.headers {
            if !k.trim().is_empty() && !v.is_empty() {
                req = req.header(k.as_str(), v.as_str());
            }
        }
        let resp = req.send().await?;
        let status = resp.status();
        let body: Value = resp.json().await?;
        if !status.is_success() {
            return Err(AppError::Internal(format!(
                "MCP '{}' HTTP {status}: {body}",
                self.cfg.name
            )));
        }
        if let Some(err) = body.get("error") {
            return Err(AppError::Internal(format!(
                "MCP '{}' RPC error: {err}",
                self.cfg.name
            )));
        }
        Ok(body.get("result").cloned().unwrap_or(Value::Null))
    }
}

/// Adapts a remote MCP tool into a native `norma-rs` [`Tool`].
pub struct McpToolAdapter {
    client: McpHttpClient,
    qualified_name: String,
    remote_name: String,
    description: String,
    input_schema: Value,
}

impl McpToolAdapter {
    pub fn new(client: McpHttpClient, tool: DiscoveredMcpTool) -> Self {
        let prefix = sanitize_prefix(&client.config().name);
        let qualified_name = format!("mcp__{prefix}__{}", tool.name);
        Self {
            client,
            qualified_name,
            remote_name: tool.name,
            description: tool.description,
            input_schema: tool.input_schema,
        }
    }
}

#[async_trait]
impl Tool for McpToolAdapter {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: self.qualified_name.clone(),
            description: self.description.clone(),
            parameters: self.input_schema.clone(),
        }
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let res = self.client.call_tool(&self.remote_name, args).await?;
        if let Some(arr) = res.get("content").and_then(Value::as_array) {
            let texts: Vec<&str> = arr
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect();
            if !texts.is_empty() {
                return Ok(texts.join("\n"));
            }
        }
        Ok(serde_json::to_string_pretty(&res)?)
    }
}

pub fn register_mcp_tools(
    reg: &ToolRegistry,
    client: &McpHttpClient,
    tools: Vec<DiscoveredMcpTool>,
) -> usize {
    let count = tools.len();
    for tool in tools {
        reg.register(Arc::new(McpToolAdapter::new(client.clone(), tool)));
    }
    count
}

fn sanitize_prefix(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_rpc_envelope_and_qualified_tool_name() {
        let req = McpHttpClient::build_rpc_request(7, "tools/list", json!({}));
        assert_eq!(req["jsonrpc"], "2.0");
        assert_eq!(req["id"], 7);
        assert_eq!(req["method"], "tools/list");

        let client = McpHttpClient::new(ExternalMcpConfig {
            server_id: 1,
            name: "Scope-Sentry".into(),
            url: "http://127.0.0.1:9999/mcp".into(),
            headers: HashMap::new(),
            insecure: false,
            timeout_s: 10,
        })
        .expect("client");
        let adapter = McpToolAdapter::new(
            client,
            DiscoveredMcpTool {
                name: "list_projects".into(),
                description: "List".into(),
                input_schema: json!({ "type": "object" }),
            },
        );
        assert_eq!(adapter.def().name, "mcp__scope_sentry__list_projects");
    }
}
