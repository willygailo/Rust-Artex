use crate::llm::ToolDef;
use artex_core::error::{AppError, AppResult};
use artex_core::webfetch::WebFetcher;
use artex_sandbox::{ToolGuardConfig, run_guarded_command};
use async_trait::async_trait;
use dashmap::DashMap;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct ToolContext {
    pub workspace_dir: PathBuf,
    pub task_id: Option<i64>,
    pub proxy_url: Option<String>,
    pub tool_guard: ToolGuardConfig,
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn def(&self) -> ToolDef;
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String>;
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: Arc<DashMap<String, Arc<dyn Tool>>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.def().name, tool);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).map(|e| e.value().clone())
    }

    pub fn defs(&self) -> Vec<ToolDef> {
        let mut out: Vec<ToolDef> = self.tools.iter().map(|e| e.value().def()).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub async fn execute(&self, name: &str, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let tool = self
            .get(name)
            .ok_or_else(|| AppError::NotFound(format!("unknown tool '{name}'")))?;
        tool.execute(ctx, args).await
    }
}

pub fn register_default_tools(reg: &ToolRegistry) {
    reg.register(Arc::new(BashTool));
    reg.register(Arc::new(ReadFileTool));
    reg.register(Arc::new(WriteFileTool));
    reg.register(Arc::new(ListDirTool));
    reg.register(Arc::new(WebFetchTool));
    reg.register(Arc::new(SleepTool));
}

struct BashTool;
#[async_trait]
impl Tool for BashTool {
    fn def(&self) -> ToolDef {
        let (shell_bin, _) = artex_sandbox::detect_shell(None);
        ToolDef {
            name: "bash".into(),
            description: format!(
                "Execute a shell command inside the workspace with memory/timeout guards (detected shell: {shell_bin}; override with ARTEX_SHELL)."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" },
                    "timeout_ms": { "type": "integer" }
                },
                "required": ["command"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let cmd = args["command"]
            .as_str()
            .ok_or_else(|| AppError::BadRequest("missing command".into()))?;
        let mut cfg = ctx.tool_guard.clone();
        if let Some(ms) = args["timeout_ms"].as_u64() {
            cfg.timeout_s = (ms / 1000).clamp(1, 600);
        }
        let out = run_guarded_command(cmd, Some(&ctx.workspace_dir), &cfg).await?;
        Ok(serde_json::to_string_pretty(&out)?)
    }
}

struct ReadFileTool;
#[async_trait]
impl Tool for ReadFileTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "read_file".into(),
            description: "Read a UTF-8 file relative to the workspace.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let rel = args["path"]
            .as_str()
            .ok_or_else(|| AppError::BadRequest("missing path".into()))?;
        let p = artex_sandbox::path::safe_join(&ctx.workspace_dir, rel)?;
        Ok(std::fs::read_to_string(p)?)
    }
}

struct WriteFileTool;
#[async_trait]
impl Tool for WriteFileTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "write_file".into(),
            description: "Write UTF-8 text to a file relative to the workspace.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let rel = args["path"]
            .as_str()
            .ok_or_else(|| AppError::BadRequest("missing path".into()))?;
        let content = args["content"]
            .as_str()
            .ok_or_else(|| AppError::BadRequest("missing content".into()))?;
        let p = artex_sandbox::path::safe_join(&ctx.workspace_dir, rel)?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, content)?;
        Ok(format!("wrote {} bytes to {}", content.len(), rel))
    }
}

struct ListDirTool;
#[async_trait]
impl Tool for ListDirTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "ls".into(),
            description: "List files in a directory inside the workspace.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } }
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let rel = args["path"].as_str().unwrap_or(".");
        let p = artex_sandbox::path::safe_join(&ctx.workspace_dir, rel)?;
        let mut names = Vec::new();
        for ent in std::fs::read_dir(p)? {
            let ent = ent?;
            names.push(ent.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names.join("\n"))
    }
}

struct WebFetchTool;
#[async_trait]
impl Tool for WebFetchTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "webfetch".into(),
            description: "Fetch a URL and extract markdown text, forms, links, and scripts.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }),
        }
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> AppResult<String> {
        let url = args["url"]
            .as_str()
            .ok_or_else(|| AppError::BadRequest("missing url".into()))?;
        let fetcher = WebFetcher::new(ctx.proxy_url.clone(), Duration::from_secs(20), 40_000, true, None);
        let res = fetcher.fetch(url).await?;
        Ok(serde_json::to_string_pretty(&res)?)
    }
}

struct SleepTool;
#[async_trait]
impl Tool for SleepTool {
    fn def(&self) -> ToolDef {
        ToolDef {
            name: "sleep".into(),
            description: "Pause briefly (up to 60 seconds).".into(),
            parameters: json!({
                "type": "object",
                "properties": { "seconds": { "type": "integer" } },
                "required": ["seconds"]
            }),
        }
    }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> AppResult<String> {
        let secs = args["seconds"].as_u64().unwrap_or(1).clamp(1, 60);
        tokio::time::sleep(Duration::from_secs(secs)).await;
        Ok(format!("slept {secs}s"))
    }
}
