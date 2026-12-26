use crate::llm::{LlmMessage, Role};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct NoaConfig {
    pub max_context_tokens: usize,
    pub keep_recent_messages: usize,
    pub max_tool_output_chars: usize,
}

impl Default for NoaConfig {
    fn default() -> Self {
        Self {
            max_context_tokens: 100_000,
            keep_recent_messages: 16,
            max_tool_output_chars: 12_000,
        }
    }
}

/// Fast conservative token estimator (~3.6 chars/token + tool call overhead).
pub fn estimate_tokens(messages: &[LlmMessage]) -> usize {
    let mut chars = 0usize;
    for m in messages {
        chars += m.content.len() + 16;
        for tc in &m.tool_calls {
            chars += tc.name.len() + tc.arguments.to_string().len() + 12;
        }
    }
    chars.div_ceil(4)
}

/// Compresses conversation history under the `noa` context budget while preserving
/// the initial task message, recent turns, and tool_use / tool_result pair integrity.
pub fn compress_messages(mut messages: Vec<LlmMessage>, cfg: &NoaConfig) -> Vec<LlmMessage> {
    if estimate_tokens(&messages) <= cfg.max_context_tokens {
        return ensure_tool_pair_integrity(messages);
    }

    // Tier 1: truncate oversized older tool outputs
    let cutoff = messages.len().saturating_sub(cfg.keep_recent_messages);
    for (idx, msg) in messages.iter_mut().enumerate() {
        if idx < cutoff && msg.role == Role::Tool && msg.content.len() > cfg.max_tool_output_chars {
            let cut = msg
                .content
                .char_indices()
                .nth(cfg.max_tool_output_chars / 2)
                .map(|(i, _)| i)
                .unwrap_or(msg.content.len());
            msg.content = format!(
                "{}\n...[noa compressed {} bytes]...",
                &msg.content[..cut],
                msg.content.len() - cut
            );
        }
    }

    // Tier 2: drop middle non-system turns if still over budget
    if estimate_tokens(&messages) > cfg.max_context_tokens && messages.len() > cfg.keep_recent_messages + 2 {
        let head = messages[..1].to_vec();
        let tail_start = messages.len().saturating_sub(cfg.keep_recent_messages);
        let dropped = tail_start.saturating_sub(1);
        let mut next = head;
        next.push(LlmMessage::user(format!(
            "[noa context summary: {dropped} earlier messages pruned to stay within token budget]"
        )));
        next.extend_from_slice(&messages[tail_start..]);
        messages = next;
    }

    ensure_tool_pair_integrity(messages)
}

/// Removes orphaned `Role::Tool` messages whose corresponding assistant `tool_call.id`
/// was pruned, preventing API 400 validation errors across Anthropic/OpenAI.
pub fn ensure_tool_pair_integrity(messages: Vec<LlmMessage>) -> Vec<LlmMessage> {
    let mut valid_call_ids: HashSet<String> = HashSet::new();
    for m in &messages {
        if m.role == Role::Assistant {
            for tc in &m.tool_calls {
                valid_call_ids.insert(tc.id.clone());
            }
        }
    }
    messages
        .into_iter()
        .filter(|m| {
            if m.role == Role::Tool {
                m.tool_call_id
                    .as_deref()
                    .is_some_and(|id| valid_call_ids.contains(id))
            } else {
                true
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ToolCall;
    use serde_json::json;

    #[test]
    fn noa_preserves_tool_pair_integrity_after_pruning() {
        let mut msgs = vec![LlmMessage::user("start task")];
        for i in 0..20 {
            msgs.push(LlmMessage::assistant(
                "running",
                vec![ToolCall { id: format!("call-{i}"), name: "bash".into(), arguments: json!({"command":"ls"}) }],
            ));
            msgs.push(LlmMessage::tool_result(format!("call-{i}"), "x".repeat(4000)));
        }
        let cfg = NoaConfig {
            max_context_tokens: 5000,
            keep_recent_messages: 6,
            max_tool_output_chars: 200,
        };
        let out = compress_messages(msgs, &cfg);
        // Every remaining tool result must match an assistant tool_call still present
        let calls: HashSet<_> = out.iter().flat_map(|m| m.tool_calls.iter().map(|c| c.id.clone())).collect();
        for m in &out {
            if m.role == Role::Tool {
                assert!(calls.contains(m.tool_call_id.as_deref().unwrap()));
            }
        }
    }
}
