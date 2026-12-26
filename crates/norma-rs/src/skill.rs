use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillDoc {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub body: String,
}

/// Loads all `*/SKILL.md` skills with YAML frontmatter from the given directory.
pub fn load_skills_from_dir(dir: &Path) -> Vec<SkillDoc> {
    if !dir.exists() {
        return Vec::new();
    }
    let mut skills = Vec::new();
    for entry in WalkDir::new(dir).max_depth(2).into_iter().flatten() {
        if entry.file_name() != "SKILL.md" {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let (meta_name, desc, body) = parse_frontmatter(&raw);
        let fallback_name = entry
            .path()
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "skill".into());
        skills.push(SkillDoc {
            name: meta_name.unwrap_or(fallback_name),
            description: desc.unwrap_or_default(),
            path: entry.path().to_path_buf(),
            body,
        });
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

fn parse_frontmatter(raw: &str) -> (Option<String>, Option<String>, String) {
    if let Some(rest) = raw.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---")
    {
        let fm = &rest[..end];
        let body = rest[end + 4..].trim_start().to_string();
        let val: serde_yaml::Value = serde_yaml::from_str(fm).unwrap_or(serde_yaml::Value::Null);
        let name = val.get("name").and_then(|v| v.as_str()).map(String::from);
        let desc = val.get("description").and_then(|v| v.as_str()).map(String::from);
        return (name, desc, body);
    }
    (None, None, raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_frontmatter() {
        let doc = "---\nname: api-recon\ndescription: API recon workflow\n---\n# Body";
        let (n, d, b) = parse_frontmatter(doc);
        assert_eq!(n.as_deref(), Some("api-recon"));
        assert_eq!(d.as_deref(), Some("API recon workflow"));
        assert_eq!(b, "# Body");
    }
}
