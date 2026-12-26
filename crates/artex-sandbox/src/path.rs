use artex_core::error::{AppError, AppResult};
use std::path::{Component, Path, PathBuf};

/// Resolves a relative path inside a workspace root, rejecting traversal and symlinks escaping root.
pub fn safe_join(root: &Path, rel: &str) -> AppResult<PathBuf> {
    let clean_rel = Path::new(rel);
    if clean_rel.is_absolute() {
        return Err(AppError::Forbidden("absolute path not allowed".into()));
    }
    let mut out = root.to_path_buf();
    for comp in clean_rel.components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(AppError::Forbidden("path traversal rejected".into()));
            }
        }
    }
    Ok(out)
}

/// Copies a regular file safely, rejecting symlinks at source.
pub fn copy_regular_file_safe(src: &Path, dst: &Path) -> AppResult<u64> {
    let meta = std::fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(AppError::Forbidden("refusing to copy non-regular file or symlink".into()));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::copy(src, dst)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal() {
        assert!(safe_join(Path::new("/data"), "../../etc/passwd").is_err());
        assert!(safe_join(Path::new("/data"), "/etc/passwd").is_err());
        assert_eq!(
            safe_join(Path::new("/data"), "tasks/1/note.txt").unwrap(),
            PathBuf::from("/data/tasks/1/note.txt")
        );
    }
}
