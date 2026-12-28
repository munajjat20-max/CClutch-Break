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

/// Loads canonical SKILL.md files from `<project>/.agents/skills/<name>/SKILL.md`
pub fn load_skills(project_dir: &Path) -> Vec<Skill> {
    let root = project_dir.join(".agents").join("skills");
    let mut skills = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return skills;
    };

    for entry in entries.flatten() {
        let skill_md = entry.path().join("SKILL.md");
        if let Ok(raw) = fs::read_to_string(&skill_md) {
            let normalized = raw.replace("\r\n", "\n");
            if let Some(rest) = normalized.strip_prefix("---\n") {
                if let Some((yaml, body)) = rest.split_once("\n---\n") {
                    if let Ok(mut meta) = serde_yaml::from_str::<Skill>(yaml) {
                        meta.body = body.trim().to_string();
                        meta.dir = entry.path();
                        meta.synced_to_claude = project_dir
                            .join(".claude")
                            .join("skills")
                            .join(&meta.name)
                            .join("SKILL.md")
                            .exists();
                        skills.push(meta);
                    }
                }
            }
        }
    }

    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// Mirrors a skill into `<project>/.claude/skills/<name>/SKILL.md` for Claude Code
pub fn sync_skill_to_claude(project_dir: &Path, skill: &Skill) -> std::io::Result<()> {
    let dest = project_dir.join(".claude").join("skills").join(&skill.name);
    fs::create_dir_all(&dest)?;
    fs::copy(skill.dir.join("SKILL.md"), dest.join("SKILL.md"))?;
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

    if slug.is_empty() {
        return Err("Skill name must contain letters or numbers.".into());
    }
    if description.trim().is_empty() {
        return Err("Skill description is required.".into());
    }

    let dir = project_dir.join(".agents").join("skills").join(&slug);
    if dir.exists() {
        return Err(format!("Skill '{slug}' already exists."));
    }

    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe_desc = description.replace('\n', " ").trim().to_string();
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
