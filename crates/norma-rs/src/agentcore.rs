use crate::llm::{LlmMessage, LlmRequest, Usage};
use crate::noa::{NoaConfig, compress_messages};
use crate::pool::LlmPool;
use crate::tool::{ToolContext, ToolRegistry};
use artex_core::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub model: String,
    pub system_prompt: String,
    pub max_turns: usize,
    pub max_tokens: Option<u32>,
    pub noa: NoaConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentEvent {
    pub turn: usize,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRunResult {
    pub final_text: String,
    pub turns_used: usize,
    pub stop_reason: String,
    pub usage: Usage,
}

pub struct AgentRunner {
    pool: LlmPool,
    tools: ToolRegistry,
}

impl AgentRunner {
    pub fn new(pool: LlmPool, tools: ToolRegistry) -> Self {
        Self { pool, tools }
    }

    pub async fn run(
        &self,
        cfg: &AgentConfig,
        ctx: &ToolContext,
        initial_user_prompt: &str,
        cancel: CancellationToken,
        events: Option<mpsc::Sender<AgentEvent>>,
    ) -> AppResult<AgentRunResult> {
        let mut messages = vec![LlmMessage::user(initial_user_prompt)];
        let mut total_usage = Usage::default();
        let mut final_text = String::new();
        let mut stop_reason = "max_turns".to_string();
        let mut turns = 0usize;

        for turn in 1..=cfg.max_turns.max(1) {
            if cancel.is_cancelled() {
                return Err(AppError::Conflict("agent run cancelled".into()));
            }
            turns = turn;
            messages = compress_messages(messages, &cfg.noa);

            let req = LlmRequest {
                model: cfg.model.clone(),
                system: Some(cfg.system_prompt.clone()),
                messages: messages.clone(),
                tools: self.tools.defs(),
                max_tokens: cfg.max_tokens,
                temperature: None,
            };
            let resp = self.pool.complete_with_failover(&req).await?;
            total_usage.input_tokens += resp.usage.input_tokens;
            total_usage.output_tokens += resp.usage.output_tokens;
            total_usage.cache_read_tokens += resp.usage.cache_read_tokens;

            if !resp.content.is_empty() {
                final_text = resp.content.clone();
                if let Some(ref tx) = events {
                    let _ = tx
                        .send(AgentEvent {
                            turn,
                            kind: "assistant_text".into(),
                            detail: resp.content.clone(),
                        })
                        .await;
                }
            }

            if resp.tool_calls.is_empty() {
                stop_reason = resp.stop_reason;
                break;
            }

            messages.push(LlmMessage::assistant(resp.content, resp.tool_calls.clone()));
            for tc in resp.tool_calls {
                if let Some(ref tx) = events {
                    let _ = tx
                        .send(AgentEvent {
                            turn,
                            kind: "tool_call".into(),
                            detail: format!("{}({})", tc.name, tc.arguments),
                        })
                        .await;
                }
                let result_text = match self.tools.execute(&tc.name, ctx, tc.arguments).await {
                    Ok(out) => out,
                    Err(e) => format!("ERROR: {e}"),
                };
                if let Some(ref tx) = events {
                    let _ = tx
                        .send(AgentEvent {
                            turn,
                            kind: "tool_result".into(),
                            detail: result_text.chars().take(1024).collect(),
                        })
                        .await;
                }
                messages.push(LlmMessage::tool_result(tc.id, result_text));
            }
        }

        Ok(AgentRunResult {
            final_text,
            turns_used: turns,
            stop_reason,
            usage: total_usage,
        })
    }
}
