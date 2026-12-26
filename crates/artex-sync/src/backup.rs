use artex_core::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub app_version: String,
    pub created_at: String,
    pub table_count: usize,
    pub includes_data_dir: bool,
    pub includes_skills_dir: bool,
}

/// Archives `data_dir` and `skills_dir` into a single `.tar.zst`, explicitly excluding `jwt.key`
/// and transient logs (matching ARTEX backup contract).
pub fn create_dir_tar_zst(
    out_path: &Path,
    data_dir: Option<&Path>,
    skills_dir: Option<&Path>,
    manifest: &BackupManifest,
) -> AppResult<u64> {
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let file = File::create(out_path)?;
    let encoder = zstd::stream::Encoder::new(file, 3)?;
    let mut builder = tar::Builder::new(encoder);

    let manifest_json = serde_json::to_vec_pretty(manifest)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest_json.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, "manifest.json", manifest_json.as_slice())?;

    for (prefix, maybe_dir) in [("data", data_dir), ("skills", skills_dir)] {
        let Some(dir) = maybe_dir else { continue };
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let rel = path.strip_prefix(dir).unwrap_or(path);
            let rel_str = rel.to_string_lossy();
            if rel_str == "jwt.key" || rel_str.ends_with(".tmp") {
                continue;
            }
            let arc_path = format!("{prefix}/{rel_str}");
            let mut f = File::open(path)?;
            builder.append_file(arc_path, &mut f)?;
        }
    }

    let encoder = builder.into_inner()?;
    encoder.finish()?;
    Ok(std::fs::metadata(out_path)?.len())
}

/// Safely extracts a `.tar.zst` backup into `dest_dir`, rejecting path traversal / symlinks.
pub fn extract_tar_zst_safe(archive_path: &Path, dest_dir: &Path) -> AppResult<Vec<PathBuf>> {
    std::fs::create_dir_all(dest_dir)?;
    let file = File::open(archive_path)?;
    let decoder = zstd::stream::Decoder::new(file)?;
    let mut archive = tar::Archive::new(decoder);
    let mut extracted = Vec::new();

    for entry in archive.entries()? {
        let mut entry = entry?;
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            return Err(AppError::Forbidden("backup contains forbidden link entry".into()));
        }
        let rel = entry.path()?.into_owned();
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            return Err(AppError::Forbidden("backup contains path traversal entry".into()));
        }
        let target = dest_dir.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if etype.is_file() {
            entry.unpack(&target)?;
            extracted.push(target);
        }
    }
    Ok(extracted)
}
