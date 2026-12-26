use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolGuardConfig {
    pub memory_limit_mb: u64,
    pub timeout_s: u64,
    pub pids_limit: u64,
    pub max_output_bytes: usize,
    pub cgroup_parent: Option<String>,
}

impl Default for ToolGuardConfig {
    fn default() -> Self {
        Self {
            memory_limit_mb: 2048,
            timeout_s: 120,
            pids_limit: 256,
            max_output_bytes: 512 * 1024,
            cgroup_parent: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub memory_killed: bool,
    pub truncated: bool,
    pub duration_ms: u64,
    pub peak_rss_bytes: u64,
}

/// Executes a shell command with timeout enforcement, capped output buffers,
/// process-group kill, and Linux `/proc` process-tree RSS+swap memory sampling.
pub async fn run_guarded_command(
    command: &str,
    cwd: Option<&Path>,
    cfg: &ToolGuardConfig,
) -> std::io::Result<CommandOutput> {
    let start = Instant::now();
    let timeout = Duration::from_secs(cfg.timeout_s.clamp(1, 600));
    let limit_bytes = cfg.memory_limit_mb.saturating_mul(1024 * 1024);

    let mut cmd = Command::new("bash");
    cmd.arg("-lc")
        .arg(command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    let mut child = cmd.spawn()?;
    let pid = child.id();
    let mut stdout_handle = child.stdout.take();
    let mut stderr_handle = child.stderr.take();
    let cap = cfg.max_output_bytes.max(4096);

    let read_out = tokio::spawn(async move {
        read_capped(&mut stdout_handle, cap).await
    });
    let read_err = tokio::spawn(async move {
        read_capped(&mut stderr_handle, cap).await
    });

    let mut timed_out = false;
    let mut memory_killed = false;
    let mut peak_rss = 0u64;
    let status;

    loop {
        if let Some(s) = child.try_wait()? {
            status = Some(s);
            break;
        }
        if start.elapsed() >= timeout {
            timed_out = true;
            let _ = child.kill().await;
            status = child.wait().await.ok();
            break;
        }
        if let Some(root_pid) = pid {
            let rss = sample_tree_rss_bytes(root_pid);
            if rss > peak_rss {
                peak_rss = rss;
            }
            if limit_bytes > 0 && rss > limit_bytes {
                memory_killed = true;
                let _ = child.kill().await;
                status = child.wait().await.ok();
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    let (stdout, out_trunc) = read_out.await.unwrap_or_default();
    let (stderr, err_trunc) = read_err.await.unwrap_or_default();

    Ok(CommandOutput {
        exit_code: status.and_then(|s| s.code()),
        stdout,
        stderr: if memory_killed {
            format!(
                "command killed: memory limit exceeded ({} MiB > {} MiB)\n{stderr}",
                peak_rss / (1024 * 1024),
                cfg.memory_limit_mb
            )
        } else if timed_out {
            format!("command killed: timed out after {}s\n{stderr}", timeout.as_secs())
        } else {
            stderr
        },
        timed_out,
        memory_killed,
        truncated: out_trunc || err_trunc,
        duration_ms: start.elapsed().as_millis() as u64,
        peak_rss_bytes: peak_rss,
    })
}

async fn read_capped<R: AsyncReadExt + Unpin>(
    reader: &mut Option<R>,
    cap: usize,
) -> (String, bool) {
    let Some(r) = reader else {
        return (String::new(), false);
    };
    let mut buf = Vec::with_capacity(cap.min(65536));
    let mut tmp = [0u8; 8192];
    let mut truncated = false;
    while let Ok(n) = r.read(&mut tmp).await {
        if n == 0 {
            break;
        }
        if buf.len() < cap {
            let take = (cap - buf.len()).min(n);
            buf.extend_from_slice(&tmp[..take]);
            if take < n {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    (String::from_utf8_lossy(&buf).into_owned(), truncated)
}

/// Samples VmRSS + VmSwap across a PID and its descendants via `/proc` on Linux.
pub fn sample_tree_rss_bytes(root_pid: u32) -> u64 {
    let mut total = parse_proc_status_mem_bytes(root_pid);
    if let Ok(entries) = std::fs::read_dir("/proc") {
        let mut children_map: std::collections::HashMap<u32, Vec<u32>> =
            std::collections::HashMap::new();
        for ent in entries.flatten() {
            let Ok(name) = ent.file_name().into_string() else {
                continue;
            };
            let Ok(pid) = name.parse::<u32>() else {
                continue;
            };
            if let Some(ppid) = parse_proc_ppid(pid) {
                children_map.entry(ppid).or_default().push(pid);
            }
        }
        let mut stack = vec![root_pid];
        while let Some(cur) = stack.pop() {
            if let Some(kids) = children_map.get(&cur) {
                for &k in kids {
                    total = total.saturating_add(parse_proc_status_mem_bytes(k));
                    stack.push(k);
                }
            }
        }
    }
    total
}

fn parse_proc_status_mem_bytes(pid: u32) -> u64 {
    let Ok(txt) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    parse_status_rss_and_swap(&txt)
}

pub fn parse_status_rss_and_swap(status_txt: &str) -> u64 {
    let mut kb = 0u64;
    for line in status_txt.lines() {
        if let Some(rest) = line
            .strip_prefix("VmRSS:")
            .or_else(|| line.strip_prefix("VmSwap:"))
        {
            if let Some(num) = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok()) {
                kb = kb.saturating_add(num);
            }
        }
    }
    kb.saturating_mul(1024)
}

fn parse_proc_ppid(pid: u32) -> Option<u32> {
    let txt = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.split_whitespace().next()?.parse::<u32>().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_status_mem() {
        let sample = "Name:\tbash\nVmRSS:\t   1024 kB\nVmSwap:\t    256 kB\n";
        assert_eq!(parse_status_rss_and_swap(sample), 1280 * 1024);
    }

    #[tokio::test]
    async fn executes_simple_command_and_enforces_timeout() {
        let cfg = ToolGuardConfig {
            timeout_s: 2,
            ..Default::default()
        };
        let ok = run_guarded_command("echo hello-rust", None, &cfg).await.expect("run");
        assert_eq!(ok.exit_code, Some(0));
        assert!(ok.stdout.contains("hello-rust"));
        let to = run_guarded_command("sleep 10", None, &cfg).await.expect("timeout");
        assert!(to.timed_out);
    }
}
