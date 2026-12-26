use crate::shell_static::inspect_shell_command;
use artex_core::types::InterceptDecision;
use dashmap::DashMap;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterceptRule {
    pub id: i64,
    pub name: String,
    pub tool_pattern: String,
    pub arg_pattern: String,
    pub action: InterceptDecision,
    pub enabled: bool,
    pub priority: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub task_id: Option<i64>,
    pub tool_name: String,
    pub args: Value,
    pub reason: String,
    pub status: ApprovalStatus,
    pub created_at: String,
}

#[derive(Clone, Default)]
pub struct InterceptGuard {
    pending: Arc<DashMap<String, ApprovalRequest>>,
    waiters: Arc<DashMap<String, oneshot::Sender<bool>>>,
}

impl InterceptGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate_rules(rules: &[InterceptRule], tool_name: &str, args: &Value) -> (InterceptDecision, String) {
        let mut active: Vec<&InterceptRule> = rules.iter().filter(|r| r.enabled).collect();
        active.sort_by(|a, b| b.priority.cmp(&a.priority));
        let args_str = serde_json::to_string(args).unwrap_or_default();

        for rule in active {
            let tool_ok = Regex::new(&rule.tool_pattern)
                .map(|re| re.is_match(tool_name))
                .unwrap_or_else(|_| rule.tool_pattern == "*" || rule.tool_pattern == tool_name);
            if !tool_ok {
                continue;
            }
            let arg_ok = rule.arg_pattern.is_empty()
                || Regex::new(&rule.arg_pattern)
                    .map(|re| re.is_match(&args_str))
                    .unwrap_or(false);
            if arg_ok {
                return (rule.action, format!("matched rule '{}'", rule.name));
            }
        }

        // Static shell fallback check
        if matches!(tool_name, "bash" | "shell" | "run_command")
            && let Some(cmd) = args.get("command").and_then(|v| v.as_str())
        {
            let findings = inspect_shell_command(cmd);
            if let Some(f) = findings.first() {
                return (InterceptDecision::Ask, format!("static check [{}]: {}", f.rule, f.detail));
            }
        }

        (InterceptDecision::Allow, "no intercept rule matched".into())
    }

    pub fn enqueue_approval(
        &self,
        task_id: Option<i64>,
        tool_name: &str,
        args: Value,
        reason: String,
    ) -> (ApprovalRequest, oneshot::Receiver<bool>) {
        let id = uuid::Uuid::new_v4().to_string();
        let req = ApprovalRequest {
            id: id.clone(),
            task_id,
            tool_name: tool_name.to_string(),
            args,
            reason,
            status: ApprovalStatus::Pending,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let (tx, rx) = oneshot::channel();
        self.pending.insert(id.clone(), req.clone());
        self.waiters.insert(id, tx);
        (req, rx)
    }

    pub fn decide(&self, id: &str, approve: bool) -> bool {
        if let Some(mut entry) = self.pending.get_mut(id) {
            entry.status = if approve {
                ApprovalStatus::Approved
            } else {
                ApprovalStatus::Denied
            };
        }
        if let Some((_, tx)) = self.waiters.remove(id) {
            let _ = tx.send(approve);
            return true;
        }
        false
    }

    pub fn list_pending(&self) -> Vec<ApprovalRequest> {
        self.pending
            .iter()
            .filter(|e| e.status == ApprovalStatus::Pending)
            .map(|e| e.value().clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rule_evaluation_and_approval_broker() {
        let rules = vec![InterceptRule {
            id: 1,
            name: "block rm".into(),
            tool_pattern: "bash".into(),
            arg_pattern: "rm -rf".into(),
            action: InterceptDecision::Deny,
            enabled: true,
            priority: 100,
        }];
        let (d, _) = InterceptGuard::evaluate_rules(&rules, "bash", &json!({"command": "rm -rf /tmp/x"}));
        assert_eq!(d, InterceptDecision::Deny);

        let guard = InterceptGuard::new();
        let (req, mut rx) = guard.enqueue_approval(Some(1), "bash", json!({}), "risky".into());
        assert_eq!(guard.list_pending().len(), 1);
        assert!(guard.decide(&req.id, true));
        assert_eq!(rx.try_recv().ok(), Some(true));
        assert!(guard.list_pending().is_empty());
    }
}
