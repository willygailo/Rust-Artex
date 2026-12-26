use artex_core::error::{AppError, AppResult};
use artex_core::password::sha256_hex;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
}

pub fn expected_asset_name(version: &str) -> String {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("artex-rs-{version}-{os}-{arch}.zip")
}

pub async fn check_github_release(repo: &str, proxy: Option<&str>) -> AppResult<UpdateCheckResult> {
    let current = artex_core::APP_VERSION.to_string();
    let client = artex_core::llm_http::build_client(&artex_core::llm_http::HttpClientOptions {
        proxy_url: proxy.map(String::from),
        timeout: Duration::from_secs(20),
        user_agent: Some(artex_core::http_identity::resolve_user_agent(None)),
        ..Default::default()
    })?;
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!("GitHub release check HTTP {}", resp.status())));
    }
    let body: Value = resp.json().await?;
    let tag = body["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let cur_v = Version::parse(&current).ok();
    let lat_v = Version::parse(&tag).ok();
    let update_available = match (cur_v, lat_v) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    };
    let want = expected_asset_name(&tag);
    let download_url = body["assets"].as_array().and_then(|arr| {
        arr.iter()
            .find(|a| a["name"].as_str() == Some(want.as_str()))
            .and_then(|a| a["browser_download_url"].as_str().map(String::from))
    });
    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: if tag.is_empty() { None } else { Some(tag) },
        update_available,
        download_url,
        asset_name: Some(want),
    })
}

pub fn verify_sha256_file(file_path: &Path, expected_hex: &str) -> AppResult<bool> {
    let bytes = std::fs::read(file_path)?;
    let actual = sha256_hex(&bytes);
    Ok(actual.eq_ignore_ascii_case(expected_hex.trim()))
}

/// Computes the backup binary path beside `exe_path`, preserving `.exe` on Windows
/// (where a running executable must be renamed rather than overwritten in place).
pub fn backup_path(exe_path: &Path) -> PathBuf {
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("artex-rs");
    match exe_path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => exe_path.with_file_name(format!("{stem}.old.{ext}")),
        _ => exe_path.with_file_name(format!("{stem}.old")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_path_preserves_extension() {
        assert_eq!(
            backup_path(Path::new("/opt/artex/artex-rs")),
            PathBuf::from("/opt/artex/artex-rs.old")
        );
        assert_eq!(
            backup_path(Path::new("/opt/artex/artex-rs.exe")),
            PathBuf::from("/opt/artex/artex-rs.old.exe")
        );
    }

    #[test]
    fn asset_name_matches_release_convention() {
        let name = expected_asset_name(artex_core::APP_VERSION);
        assert!(name.starts_with(&format!("artex-rs-{}-", artex_core::APP_VERSION)));
        assert!(name.ends_with(".zip"));
    }
}
