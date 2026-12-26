use artex_core::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ARCHIVE_FORMAT_V4: u32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskArchiveManifest {
    pub format_version: u32,
    pub task_id: i64,
    pub task_name: String,
    pub exported_at: String,
    #[serde(default)]
    pub intelligence: Vec<Value>,
    #[serde(default)]
    pub findings: Vec<Value>,
    #[serde(default)]
    pub assets: Vec<Value>,
    #[serde(default)]
    pub exploration: Value,
}

impl TaskArchiveManifest {
    /// Parses v1, v2, v3, or v4 task archive manifests cleanly (defaulting new v4 fields).
    pub fn from_json_compat(bytes: &[u8]) -> AppResult<Self> {
        let m: Self = serde_json::from_slice(bytes)?;
        if !(1..=ARCHIVE_FORMAT_V4).contains(&m.format_version) {
            return Err(AppError::BadRequest(format!(
                "unsupported archive format_version {}",
                m.format_version
            )));
        }
        Ok(m)
    }
}
