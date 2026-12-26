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
    #[serde(default)]
    pub shell_override: Option<String>,
}

impl Default for ToolGuardConfig {
    fn default() -> Self {
        Self {
            memory_limit_mb: 2048,
            timeout_s: 120,
            pids_limit: 256,
            max_output_bytes: 512 * 1024,
            cgroup_parent: None,
            shell_override: None,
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

/// Reports the active OS resource-enforcement backend for `/api/system/metrics`.
pub fn enforcement_mode() -> &'static str {
    if cfg!(target_os = "linux") {
        "proc_tree_rss_sampling"
    } else if cfg!(target_os = "macos") {
        "ps_tree_rss_sampling"
    } else if cfg!(windows) {
        "windows_job_object_memory_limit"
    } else {
        "timeout_only"
    }
}

/// Resolves the platform shell executable and invocation flags.
/// Precedence: explicit `shell_override` -> `ARTEX_SHELL` env -> OS default
/// (Unix: `bash` -> `sh`; Windows: `pwsh.exe` -> `powershell.exe` -> `%COMSPEC%`/`cmd.exe`).
pub fn detect_shell(shell_override: Option<&str>) -> (String, Vec<String>) {
    let env_override = std::env::var("ARTEX_SHELL").ok();
    let requested = shell_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_override.as_deref().map(str::trim).filter(|s| !s.is_empty()));

    if let Some(bin) = requested {
        return (bin.to_string(), shell_args_for_bin(bin));
    }

    #[cfg(windows)]
    {
        for candidate in ["pwsh.exe", "powershell.exe"] {
            if find_on_path(candidate) {
                return (candidate.to_string(), shell_args_for_bin(candidate));
            }
        }
        let comspec = std::env::var("COMSPEC")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "cmd.exe".to_string());
        let args = shell_args_for_bin(&comspec);
        (comspec, args)
    }

    #[cfg(not(windows))]
    {
        if find_on_path("bash") {
            return ("bash".to_string(), shell_args_for_bin("bash"));
        }
        ("sh".to_string(), shell_args_for_bin("sh"))
    }
}

/// Returns the non-interactive command execution flags matching a shell executable name.
pub fn shell_args_for_bin(bin: &str) -> Vec<String> {
    let name = Path::new(bin)
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| bin.to_ascii_lowercase());
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    match stem {
        "pwsh" | "powershell" => vec![
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
        ],
        "cmd" => vec!["/C".into()],
        "bash" | "zsh" => vec!["-lc".into()],
        _ => vec!["-c".into()],
    }
}

fn find_on_path(bin: &str) -> bool {
    let p = Path::new(bin);
    if p.components().count() > 1 {
        return p.is_file();
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
}

/// Executes a shell command with timeout enforcement, capped output buffers,
/// process-tree termination (Unix `killpg` / Windows Job Objects), and OS-appropriate
/// memory sampling or enforcement.
pub async fn run_guarded_command(
    command: &str,
    cwd: Option<&Path>,
    cfg: &ToolGuardConfig,
) -> std::io::Result<CommandOutput> {
    let start = Instant::now();
    let timeout = Duration::from_secs(cfg.timeout_s.clamp(1, 600));
    let limit_bytes = cfg.memory_limit_mb.saturating_mul(1024 * 1024);

    let (shell_bin, shell_args) = detect_shell(cfg.shell_override.as_deref());
    let mut cmd = Command::new(&shell_bin);
    cmd.args(&shell_args)
        .arg(command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.as_std_mut().process_group(0);
    }

    let mut child = cmd.spawn()?;
    let pid = child.id();

    #[cfg(windows)]
    let job = child
        .raw_handle()
        .and_then(|h| WindowsJobObject::create_and_assign(h as isize, limit_bytes));

    let mut stdout_handle = child.stdout.take();
    let mut stderr_handle = child.stderr.take();
    let cap = cfg.max_output_bytes.max(4096);

    let read_out = tokio::spawn(async move { read_capped(&mut stdout_handle, cap).await });
    let read_err = tokio::spawn(async move { read_capped(&mut stderr_handle, cap).await });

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
            #[cfg(unix)]
            if let Some(root_pid) = pid {
                terminate_unix_process_group(root_pid);
            }
            #[cfg(windows)]
            if let Some(ref j) = job {
                j.terminate();
            }
            let _ = child.kill().await;
            status = child.wait().await.ok();
            break;
        }
        #[cfg(windows)]
        let rss = job.as_ref().map_or(0, WindowsJobObject::peak_memory_bytes);
        #[cfg(not(windows))]
        let rss = pid.map_or(0, sample_tree_rss_bytes);
        if rss > peak_rss {
            peak_rss = rss;
        }
        if limit_bytes > 0 && rss > limit_bytes {
            memory_killed = true;
            #[cfg(unix)]
            if let Some(root_pid) = pid {
                terminate_unix_process_group(root_pid);
            }
            #[cfg(windows)]
            if let Some(ref j) = job {
                j.terminate();
            }
            let _ = child.kill().await;
            status = child.wait().await.ok();
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    #[cfg(windows)]
    if let Some(ref j) = job {
        let final_peak = j.peak_memory_bytes();
        if final_peak > peak_rss {
            peak_rss = final_peak;
        }
        if !memory_killed && limit_bytes > 0 && peak_rss > limit_bytes {
            memory_killed = true;
        }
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
            format!(
                "command killed: timed out after {}s\n{stderr}",
                timeout.as_secs()
            )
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

#[cfg(unix)]
#[allow(unsafe_code)]
fn terminate_unix_process_group(pgid: u32) {
    // Safety: signals the dedicated process group created via `process_group(0)`.
    unsafe {
        let _ = libc::killpg(pgid as libc::pid_t, libc::SIGKILL);
    }
}

#[cfg(windows)]
#[derive(Debug)]
struct WindowsJobObject(isize);

#[cfg(windows)]
impl WindowsJobObject {
    #[allow(unsafe_code)]
    fn create_and_assign(proc_handle: isize, memory_limit_bytes: u64) -> Option<Self> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if memory_limit_bytes > 0 {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
                info.JobMemoryLimit = usize::try_from(memory_limit_bytes).unwrap_or(usize::MAX);
            }
            let ok_set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            let ok_assign = if ok_set != 0 {
                AssignProcessToJobObject(job, proc_handle as _)
            } else {
                0
            };
            if ok_set == 0 || ok_assign == 0 {
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self(job as isize))
        }
    }

    #[allow(unsafe_code)]
    fn peak_memory_bytes(&self) -> u64 {
        use windows_sys::Win32::System::JobObjects::{
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            QueryInformationJobObject,
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut ret_len = 0u32;
        let ok = unsafe {
            QueryInformationJobObject(
                self.0 as _,
                JobObjectExtendedLimitInformation,
                (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                &mut ret_len,
            )
        };
        if ok != 0 {
            info.PeakJobMemoryUsed as u64
        } else {
            0
        }
    }

    #[allow(unsafe_code)]
    fn terminate(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        unsafe {
            let _ = TerminateJobObject(self.0 as _, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsJobObject {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(self.0 as _);
        }
    }
}

/// Samples resident memory (+ swap on Linux) across a PID and all descendant processes.
#[cfg(target_os = "linux")]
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

#[cfg(target_os = "macos")]
pub fn sample_tree_rss_bytes(root_pid: u32) -> u64 {
    let Ok(output) = std::process::Command::new("ps")
        .args(["-eo", "pid=,ppid=,rss="])
        .output()
    else {
        return 0;
    };
    if !output.status.success() {
        return 0;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_ps_tree_rss_bytes(root_pid, &text)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn sample_tree_rss_bytes(_root_pid: u32) -> u64 {
    0
}

/// Parses `ps -eo pid=,ppid=,rss=` output (RSS in KiB) and sums `root_pid` + descendants.
pub fn parse_ps_tree_rss_bytes(root_pid: u32, ps_output: &str) -> u64 {
    let mut rss_kb: std::collections::HashMap<u32, u64> = std::collections::HashMap::new();
    let mut children_map: std::collections::HashMap<u32, Vec<u32>> =
        std::collections::HashMap::new();

    for line in ps_output.lines() {
        let mut cols = line.split_whitespace();
        let (Some(pid_s), Some(ppid_s), Some(rss_s)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        let (Ok(pid), Ok(ppid), Ok(kb)) = (
            pid_s.parse::<u32>(),
            ppid_s.parse::<u32>(),
            rss_s.parse::<u64>(),
        ) else {
            continue;
        };
        rss_kb.insert(pid, kb);
        children_map.entry(ppid).or_default().push(pid);
    }

    let mut total_kb = 0u64;
    let mut stack = vec![root_pid];
    while let Some(cur) = stack.pop() {
        if let Some(&kb) = rss_kb.get(&cur) {
            total_kb = total_kb.saturating_add(kb);
        }
        if let Some(kids) = children_map.get(&cur) {
            stack.extend_from_slice(kids);
        }
    }
    total_kb.saturating_mul(1024)
}

#[cfg(target_os = "linux")]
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
            && let Some(num) = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok())
        {
            kb = kb.saturating_add(num);
        }
    }
    kb.saturating_mul(1024)
}

#[cfg(target_os = "linux")]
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

    #[test]
    fn parses_ps_tree_rss() {
        let sample = "100 1 512\n101 100 256\n102 101 128\n200 1 999\n";
        assert_eq!(parse_ps_tree_rss_bytes(100, sample), (512 + 256 + 128) * 1024);
    }

    #[test]
    fn selects_shell_args_for_known_shells() {
        assert_eq!(shell_args_for_bin("bash"), vec!["-lc"]);
        assert_eq!(shell_args_for_bin("/bin/sh"), vec!["-c"]);
        assert_eq!(shell_args_for_bin("zsh"), vec!["-lc"]);
        assert_eq!(
            shell_args_for_bin("pwsh.exe"),
            vec!["-NoProfile", "-NonInteractive", "-Command"]
        );
        assert_eq!(
            shell_args_for_bin("powershell.exe"),
            vec!["-NoProfile", "-NonInteractive", "-Command"]
        );
        assert_eq!(shell_args_for_bin("cmd.exe"), vec!["/C"]);
    }

    #[tokio::test]
    async fn executes_simple_command_and_enforces_timeout() {
        let ok_cfg = ToolGuardConfig {
            timeout_s: 10,
            ..Default::default()
        };
        let ok = run_guarded_command("echo hello-rust", None, &ok_cfg)
            .await
            .expect("run");
        assert!(
            !ok.timed_out && !ok.memory_killed,
            "simple command unexpectedly killed (timed_out={}, memory_killed={}, stderr={})",
            ok.timed_out,
            ok.memory_killed,
            ok.stderr
        );
        assert_eq!(ok.exit_code, Some(0), "stderr={}", ok.stderr);
        assert!(ok.stdout.contains("hello-rust"), "stdout={}", ok.stdout);

        let timeout_cfg = ToolGuardConfig {
            timeout_s: 2,
            ..Default::default()
        };
        let sleep_cmd = {
            let (bin, _) = detect_shell(timeout_cfg.shell_override.as_deref());
            let low = bin.to_ascii_lowercase();
            if low.contains("cmd") {
                "ping -n 11 127.0.0.1 >nul"
            } else if low.contains("pwsh") || low.contains("powershell") {
                "Start-Sleep -Seconds 10"
            } else {
                "sleep 10"
            }
        };
        let to = run_guarded_command(sleep_cmd, None, &timeout_cfg)
            .await
            .expect("timeout");
        assert!(to.timed_out, "expected timeout, stderr={}", to.stderr);
    }
}
