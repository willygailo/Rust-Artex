use artex_core::error::{AppError, AppResult};
use artex_core::password::sha256_hex;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default)]
    pub source_dir: String,
    #[serde(default)]
    pub total_plugins: usize,
    #[serde(default)]
    pub custom_plugins: usize,
    #[serde(default)]
    pub builtin_wrappers: usize,
    #[serde(default)]
    pub plugins: Vec<PluginEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginEntry {
    pub name: String,
    pub file: String,
    #[serde(default)]
    pub source_file: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub module: Option<String>,
    #[serde(rename = "type", default)]
    pub plugin_type: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub plugin_hash: Option<String>,
    #[serde(default)]
    pub plugin_go_bytes: Option<u64>,
    #[serde(default)]
    pub parameter: Option<String>,
    #[serde(rename = "parameterList", default)]
    pub parameter_list: Option<serde_json::Value>,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub introduction: Option<String>,
    #[serde(default)]
    pub content_sha256: Option<String>,
    #[serde(default)]
    pub zip_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginVerification {
    pub name: String,
    pub file: String,
    pub exists: bool,
    pub sha256_match: bool,
    pub expected_sha256: String,
    pub actual_sha256: Option<String>,
}

pub fn load_plugin_manifest(plugins_dir: &Path) -> AppResult<PluginManifest> {
    let path = plugins_dir.join("manifest.json");
    let raw = std::fs::read(&path)
        .map_err(|e| AppError::NotFound(format!("plugin manifest unreadable at {}: {e}", path.display())))?;
    let manifest: PluginManifest = serde_json::from_slice(&raw)?;
    Ok(manifest)
}

pub fn search_plugins<'a>(manifest: &'a PluginManifest, q: Option<&str>, kind: Option<&str>) -> Vec<&'a PluginEntry> {
    let needle = q.unwrap_or("").trim().to_ascii_lowercase();
    let kind_filter = kind.unwrap_or("").trim().to_ascii_lowercase();
    manifest
        .plugins
        .iter()
        .filter(|p| {
            kind_filter.is_empty()
                || p.kind
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    == kind_filter
        })
        .filter(|p| {
            needle.is_empty()
                || p.name.to_ascii_lowercase().contains(&needle)
                || p.module
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&needle)
                || p.introduction
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&needle)
        })
        .collect()
}

pub fn verify_plugin_archive(plugins_dir: &Path, entry: &PluginEntry) -> PluginVerification {
    let expected = entry.zip_sha256.clone().unwrap_or_default();
    let rel = Path::new(&entry.file);
    let safe = !rel.is_absolute()
        && !rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)));
    if !safe {
        return PluginVerification {
            name: entry.name.clone(),
            file: entry.file.clone(),
            exists: false,
            sha256_match: false,
            expected_sha256: expected,
            actual_sha256: None,
        };
    }
    let full = plugins_dir.join(rel);
    match std::fs::read(&full) {
        Ok(bytes) => {
            let actual = sha256_hex(&bytes);
            let ok = !expected.is_empty() && actual.eq_ignore_ascii_case(&expected);
            PluginVerification {
                name: entry.name.clone(),
                file: entry.file.clone(),
                exists: true,
                sha256_match: ok,
                expected_sha256: expected,
                actual_sha256: Some(actual),
            }
        }
        Err(_) => PluginVerification {
            name: entry.name.clone(),
            file: entry.file.clone(),
            exists: false,
            sha256_match: false,
            expected_sha256: expected,
            actual_sha256: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn loads_and_verifies_real_scopesentry_manifest() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("scopesentry-plugins");
        if !dir.join("manifest.json").exists() {
            return;
        }
        let manifest = load_plugin_manifest(&dir).expect("manifest");
        assert_eq!(manifest.total_plugins, 32);
        assert_eq!(manifest.custom_plugins, 17);
        assert_eq!(manifest.builtin_wrappers, 15);
        let first = &manifest.plugins[0];
        let v = verify_plugin_archive(&dir, first);
        assert!(v.exists);
        assert!(v.sha256_match);
        assert!(!search_plugins(&manifest, Some("enscan"), Some("custom")).is_empty());
    }
}
