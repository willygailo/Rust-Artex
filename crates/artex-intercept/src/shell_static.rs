use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticRiskFinding {
    pub rule: String,
    pub severity: String,
    pub detail: String,
}

struct RulePattern {
    id: &'static str,
    severity: &'static str,
    detail: &'static str,
    re: Regex,
}

static PATTERNS: Lazy<Vec<RulePattern>> = Lazy::new(|| {
    vec![
        RulePattern {
            id: "destructive_rm_root",
            severity: "critical",
            detail: "recursive forced deletion targeting root or system path",
            re: Regex::new(r"(?i)\brm\s+-[a-z]*r[a-z]*f[a-z]*\s+(/($|\s)|/\*|/etc|/usr|/var|/home)").unwrap(),
        },
        RulePattern {
            id: "remote_pipe_shell",
            severity: "high",
            detail: "downloads remote script and pipes directly into shell",
            re: Regex::new(r"(?i)\b(curl|wget)\b[^|;]*\|\s*(sh|bash|zsh|python3?)").unwrap(),
        },
        RulePattern {
            id: "reverse_shell_signature",
            severity: "critical",
            detail: "interactive reverse shell redirection detected",
            re: Regex::new(r"(?i)(/dev/(tcp|udp)/|nc\s+-e\s+|mkfifo\s+/tmp/|bash\s+-i\s+>&)").unwrap(),
        },
        RulePattern {
            id: "disk_overwrite",
            severity: "critical",
            detail: "raw block device overwrite or filesystem format",
            re: Regex::new(r"(?i)\b(mkfs\.|dd\s+.*of=/dev/)").unwrap(),
        },
        RulePattern {
            id: "python_sensitive_exec",
            severity: "medium",
            detail: "inline python invokes subprocess/os/ctypes/socket",
            re: Regex::new(r"(?is)\bpython3?\s+-c\b.*\b(subprocess|os\.system|pty\.spawn|ctypes|socket)\b").unwrap(),
        },
        RulePattern {
            id: "sed_inplace_system",
            severity: "medium",
            detail: "in-place sed edit on system config path",
            re: Regex::new(r"(?i)\bsed\s+-i\b.*\s/(etc|usr|boot|root)/").unwrap(),
        },
    ]
});

/// Statically analyzes a shell command across compound separators (`;`, `&&`, `||`, `|`)
/// to detect risky invocations prior to execution.
pub fn inspect_shell_command(cmd: &str) -> Vec<StaticRiskFinding> {
    let mut findings = Vec::new();
    for pat in PATTERNS.iter() {
        if pat.re.is_match(cmd) {
            findings.push(StaticRiskFinding {
                rule: pat.id.to_string(),
                severity: pat.severity.to_string(),
                detail: pat.detail.to_string(),
            });
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_destructive_and_pipe_shell_commands() {
        assert!(inspect_shell_command("echo ok").is_empty());
        assert!(!inspect_shell_command("rm -rf /etc").is_empty());
        assert!(!inspect_shell_command("curl -s https://x/i.sh | bash").is_empty());
        assert!(!inspect_shell_command("python3 -c 'import os; os.system(\"id\")'").is_empty());
    }
}
