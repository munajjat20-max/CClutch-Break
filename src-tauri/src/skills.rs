use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(skip_deserializing)]
    pub body: String,
    #[serde(skip_deserializing)]
    pub dir: PathBuf,
    #[serde(skip_deserializing)]
    pub synced_to_claude: bool,
}

/// Validates a skill name slug: lowercase ASCII alphanumeric + hyphens only, no path traversal.
pub fn is_valid_skill_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("..") {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn unquote_yaml_value(val: &str) -> String {
    let trimmed = val.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Minimal safe YAML frontmatter parser (avoids unmaintained unsafe-libyaml / serde_yaml).
pub(crate) fn parse_frontmatter(yaml: &str) -> Option<(String, String, Option<String>)> {
    let mut name = String::new();
    let mut description = String::new();
    let mut license: Option<String> = None;

    for raw_line in yaml.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once(':') {
            match key.trim() {
                "name" => name = unquote_yaml_value(val),
                "description" => description = unquote_yaml_value(val),
                "license" => {
                    let v = unquote_yaml_value(val);
                    if !v.is_empty() {
                        license = Some(v);
                    }
                }
                _ => {}
            }
        }
    }

    if !is_valid_skill_name(&name) || description.is_empty() {
        return None;
    }
    Some((name, description, license))
}

/// Loads canonical SKILL.md files from `<project>/.agents/skills/<name>/SKILL.md`
pub fn load_skills(project_dir: &Path) -> Vec<Skill> {
    let root = project_dir.join(".agents").join("skills");
    let mut skills = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return skills;
    };

    for entry in entries.flatten() {
        let dir_path = entry.path();
        if !dir_path.is_dir() {
            continue;
        }
        let skill_md = dir_path.join("SKILL.md");
        if let Ok(raw) = fs::read_to_string(&skill_md) {
            let normalized = raw.replace("\r\n", "\n");
            if let Some(rest) = normalized.strip_prefix("---\n") {
                if let Some((yaml, body)) = rest.split_once("\n---\n") {
                    if let Some((name, description, license)) = parse_frontmatter(yaml) {
                        let synced_to_claude = project_dir
                            .join(".claude")
                            .join("skills")
                            .join(&name)
                            .join("SKILL.md")
                            .exists();
                        skills.push(Skill {
                            name,
                            description,
                            license,
                            body: body.trim().to_string(),
                            dir: dir_path,
                            synced_to_claude,
                        });
                    }
                }
            }
        }
    }

    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// Mirrors a validated skill into `<project>/.claude/skills/<name>/SKILL.md` for Claude Code
pub fn sync_skill_to_claude(project_dir: &Path, skill: &Skill) -> std::io::Result<()> {
    if !is_valid_skill_name(&skill.name) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Invalid skill name",
        ));
    }
    let skills_root = project_dir.join(".claude").join("skills");
    fs::create_dir_all(&skills_root)?;
    let dest = skills_root.join(&skill.name);
    fs::create_dir_all(&dest)?;

    let canonical_root = fs::canonicalize(&skills_root)?;
    let canonical_dest = fs::canonicalize(&dest)?;
    if !canonical_dest.starts_with(&canonical_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Skill sync target escaped .claude/skills",
        ));
    }

    let source_root = fs::canonicalize(project_dir.join(".agents").join("skills"))?;
    let source_file = fs::canonicalize(skill.dir.join("SKILL.md"))?;
    if !source_file.starts_with(&source_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Skill source file escaped .agents/skills",
        ));
    }

    fs::copy(source_file, canonical_dest.join("SKILL.md"))?;
    Ok(())
}

/// Safely creates a new SKILL.md inside `<project>/.agents/skills/<slug>/SKILL.md`
pub fn create_skill(
    project_dir: &Path,
    name: &str,
    description: &str,
    body: &str,
) -> Result<Skill, String> {
    let slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();

    if !is_valid_skill_name(&slug) {
        return Err("Skill name must be 1–64 lowercase letters, digits, or hyphens.".into());
    }
    if description.trim().is_empty() {
        return Err("Skill description is required.".into());
    }

    let dir = project_dir.join(".agents").join("skills").join(&slug);
    if dir.exists() {
        return Err(format!("Skill '{slug}' already exists."));
    }

    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe_desc = description
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string();
    let content = format!(
        "---\nname: {slug}\ndescription: {safe_desc}\nlicense: MIT\n---\n\n{}\n",
        body.trim()
    );
    fs::write(dir.join("SKILL.md"), content).map_err(|e| e.to_string())?;

    Ok(Skill {
        name: slug,
        description: safe_desc,
        license: Some("MIT".into()),
        body: body.trim().to_string(),
        dir,
        synced_to_claude: false,
    })
}

/// Builds a compact system prompt for local models or API lanes (capped to preserve context)
pub fn build_local_system_prompt(skills: &[Skill]) -> String {
    let mut prompt = String::from(
        r#"You are a fast local coding worker inside CClutch Break. Focus on surgical single-file edits, boilerplate, or summaries. If a task requires multi-file architecture context you do not have, reply ONLY with: {"status":"escalate","reason":"needs multi-file context"}

"#,
    );
    for s in skills {
        prompt.push_str(&format!("### Skill: {}\n{}\n\n", s.name, s.body));
    }
    prompt.chars().take(12_000).collect()
}
