use crate::runners::run_cli_capture;
use crate::skills::{is_valid_skill_name, parse_frontmatter};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

pub const ECC_REPO_URL: &str = "https://github.com/affaan-m/ECC.git";
const ECC_LATEST_RELEASE_API: &str = "https://api.github.com/repos/affaan-m/ECC/releases/latest";
const ECC_LATEST_COMMIT_API: &str = "https://api.github.com/repos/affaan-m/ECC/commits/main";
const ECC_USER_AGENT: &str = concat!("CClutch-Break/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct EccState {
    installed_version: String,
    installed_commit: String,
    latest_version: String,
    latest_commit: String,
    latest_url: String,
    last_checked_at: String,
    last_updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EccStatus {
    pub installed: bool,
    pub installed_version: String,
    pub installed_commit: String,
    pub latest_version: String,
    pub latest_commit: String,
    pub latest_url: String,
    pub update_available: bool,
    pub last_checked_at: String,
    pub last_updated_at: String,
    pub repo_dir: String,
    pub skill_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EccSkill {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    pub body: String,
    pub rel_path: String,
    pub installed_in_project: bool,
    pub synced_to_claude: bool,
}

fn ecc_root_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("ecc")
}

pub fn ecc_repo_dir(app_data_dir: &Path) -> PathBuf {
    ecc_root_dir(app_data_dir).join("repo")
}

fn ecc_state_path(app_data_dir: &Path) -> PathBuf {
    ecc_root_dir(app_data_dir).join("state.json")
}

fn load_state(app_data_dir: &Path) -> EccState {
    fs::read_to_string(ecc_state_path(app_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<EccState>(&s).ok())
        .unwrap_or_default()
}

fn save_state(app_data_dir: &Path, state: &EccState) -> Result<(), String> {
    fs::create_dir_all(ecc_root_dir(app_data_dir)).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(ecc_state_path(app_data_dir), json).map_err(|e| e.to_string())
}

fn is_installed(app_data_dir: &Path) -> bool {
    ecc_repo_dir(app_data_dir).join(".git").exists()
}

fn collect_ecc_skill_files(skills_root: &Path, current: &Path, out: &mut Vec<PathBuf>) {
    let Ok(canonical_root) = fs::canonicalize(skills_root) else {
        return;
    };
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with('.') {
                    continue;
                }
            }
            let skill_md = path.join("SKILL.md");
            if skill_md.is_file() {
                if let Ok(canon) = fs::canonicalize(&skill_md) {
                    if canon.starts_with(&canonical_root) {
                        out.push(canon);
                    }
                }
            } else if path == skills_root || path.parent() == Some(skills_root) {
                // Support one extra nesting level inside skills/ if ECC groups by category
                collect_ecc_skill_files(skills_root, &path, out);
            }
        }
    }
}

pub fn list_ecc_skills(app_data_dir: &Path, project_dir: &Path) -> Vec<EccSkill> {
    let repo = ecc_repo_dir(app_data_dir);
    let skills_root = repo.join("skills");
    if !skills_root.is_dir() {
        return Vec::new();
    }

    let mut files = Vec::new();
    collect_ecc_skill_files(&skills_root, &skills_root, &mut files);

    let has_project = !project_dir.as_os_str().is_empty();
    let mut skills = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for file in files {
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let normalized = raw.replace("\r\n", "\n");
        let Some(rest) = normalized.strip_prefix("---\n") else {
            continue;
        };
        let Some((yaml, body)) = rest.split_once("\n---\n") else {
            continue;
        };
        let Some((name, description, license)) = parse_frontmatter(yaml) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        let rel_path = file
            .strip_prefix(&repo)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| format!("skills/{name}/SKILL.md"));

        let installed_in_project = has_project
            && project_dir
                .join(".agents")
                .join("skills")
                .join(&name)
                .join("SKILL.md")
                .exists();
        let synced_to_claude = has_project
            && project_dir
                .join(".claude")
                .join("skills")
                .join(&name)
                .join("SKILL.md")
                .exists();

        skills.push(EccSkill {
            name,
            description,
            license,
            body: body.trim().to_string(),
            rel_path,
            installed_in_project,
            synced_to_claude,
        });
    }

    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

fn build_status(app_data_dir: &Path, state: &EccState) -> EccStatus {
    let installed = is_installed(app_data_dir);
    let skill_count = if installed {
        list_ecc_skills(app_data_dir, Path::new("")).len()
    } else {
        0
    };
    let update_available = installed
        && ((!state.latest_version.is_empty()
            && !state.installed_version.is_empty()
            && state.latest_version != state.installed_version)
            || (!state.latest_commit.is_empty()
                && !state.installed_commit.is_empty()
                && state.latest_commit != state.installed_commit));

    EccStatus {
        installed,
        installed_version: state.installed_version.clone(),
        installed_commit: state.installed_commit.clone(),
        latest_version: state.latest_version.clone(),
        latest_commit: state.latest_commit.clone(),
        latest_url: state.latest_url.clone(),
        update_available,
        last_checked_at: state.last_checked_at.clone(),
        last_updated_at: state.last_updated_at.clone(),
        repo_dir: ecc_repo_dir(app_data_dir).to_string_lossy().to_string(),
        skill_count,
    }
}

pub fn get_ecc_status(app_data_dir: &Path) -> EccStatus {
    let state = load_state(app_data_dir);
    build_status(app_data_dir, &state)
}

async fn fetch_latest_upstream() -> Result<(String, String, String), String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut latest_version = String::new();
    let mut latest_commit = String::new();
    let mut latest_url = "https://github.com/affaan-m/ECC/releases".to_string();

    if let Ok(resp) = client
        .get(ECC_LATEST_RELEASE_API)
        .header("User-Agent", ECC_USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(tag) = val.get("tag_name").and_then(|v| v.as_str()) {
                    latest_version = tag.trim().to_string();
                }
                if let Some(html) = val.get("html_url").and_then(|v| v.as_str()) {
                    if html.starts_with("https://github.com/") {
                        latest_url = html.to_string();
                    }
                }
            }
        }
    }

    if let Ok(resp) = client
        .get(ECC_LATEST_COMMIT_API)
        .header("User-Agent", ECC_USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(sha) = val.get("sha").and_then(|v| v.as_str()) {
                    latest_commit = sha.chars().take(7).collect();
                }
            }
        }
    }

    if latest_version.is_empty() && latest_commit.is_empty() {
        return Err("Could not reach GitHub API to check ECC releases. Check your internet connection.".into());
    }

    Ok((latest_version, latest_commit, latest_url))
}

pub async fn check_ecc_updates(app_data_dir: &Path) -> Result<EccStatus, String> {
    let (latest_version, latest_commit, latest_url) = fetch_latest_upstream().await?;
    let mut state = load_state(app_data_dir);
    state.latest_version = latest_version;
    state.latest_commit = latest_commit;
    state.latest_url = latest_url;
    state.last_checked_at = chrono::Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
    save_state(app_data_dir, &state)?;
    Ok(build_status(app_data_dir, &state))
}

/// Clones or updates `affaan-m/ECC` strictly inside `<app_data_dir>/ecc/repo` using `git` directly.
pub async fn install_or_update_ecc(app_data_dir: &Path) -> Result<EccStatus, String> {
    let root = ecc_root_dir(app_data_dir);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let repo = ecc_repo_dir(app_data_dir);

    if repo.join(".git").exists() {
        let fetch_args = vec![
            "-C".to_string(),
            repo.to_string_lossy().to_string(),
            "fetch".to_string(),
            "--depth".to_string(),
            "1".to_string(),
            "origin".to_string(),
        ];
        run_cli_capture("git", &fetch_args, &root).await?;

        let reset_args = vec![
            "-C".to_string(),
            repo.to_string_lossy().to_string(),
            "reset".to_string(),
            "--hard".to_string(),
            "FETCH_HEAD".to_string(),
        ];
        run_cli_capture("git", &reset_args, &root).await?;
    } else {
        if repo.exists() {
            fs::remove_dir_all(&repo).map_err(|e| e.to_string())?;
        }
        let clone_args = vec![
            "clone".to_string(),
            "--depth".to_string(),
            "1".to_string(),
            ECC_REPO_URL.to_string(),
            repo.to_string_lossy().to_string(),
        ];
        run_cli_capture("git", &clone_args, &root).await?;
    }

    let rev_args = vec![
        "-C".to_string(),
        repo.to_string_lossy().to_string(),
        "rev-parse".to_string(),
        "--short".to_string(),
        "HEAD".to_string(),
    ];
    let commit = run_cli_capture("git", &rev_args, &root)
        .await
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut state = load_state(app_data_dir);
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
    if let Ok((ver, latest_sha, url)) = fetch_latest_upstream().await {
        if !ver.is_empty() {
            state.installed_version = ver.clone();
            state.latest_version = ver;
        }
        if !latest_sha.is_empty() {
            state.latest_commit = latest_sha;
        }
        state.latest_url = url;
        state.last_checked_at = now.clone();
    }
    state.installed_commit = commit;
    state.last_updated_at = now;
    save_state(app_data_dir, &state)?;

    Ok(build_status(app_data_dir, &state))
}

/// Safely copies a single validated ECC skill into `<project>/.agents/skills/<name>/SKILL.md`
/// (and optionally `<project>/.claude/skills/<name>/SKILL.md`).
pub fn install_ecc_skill_to_project(
    app_data_dir: &Path,
    project_dir: &Path,
    skill_name: &str,
    sync_claude: bool,
) -> Result<(), String> {
    if project_dir.as_os_str().is_empty() {
        return Err("Select a project folder first.".into());
    }
    if !is_valid_skill_name(skill_name) {
        return Err("Invalid ECC skill name.".into());
    }

    let skills_root = ecc_repo_dir(app_data_dir).join("skills");
    let canonical_ecc_root = fs::canonicalize(&skills_root)
        .map_err(|_| "ECC is not downloaded yet. Click 'Install / Update ECC' first.")?;

    let mut files = Vec::new();
    collect_ecc_skill_files(&skills_root, &skills_root, &mut files);
    let mut matched_src: Option<PathBuf> = None;

    for file in files {
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let normalized = raw.replace("\r\n", "\n");
        let Some(rest) = normalized.strip_prefix("---\n") else {
            continue;
        };
        let Some((yaml, _)) = rest.split_once("\n---\n") else {
            continue;
        };
        if let Some((name, _, _)) = parse_frontmatter(yaml) {
            if name == skill_name {
                matched_src = Some(file);
                break;
            }
        }
    }

    let src = matched_src.ok_or_else(|| format!("ECC skill '{skill_name}' not found."))?;
    let canonical_src = fs::canonicalize(&src).map_err(|e| e.to_string())?;
    if !canonical_src.starts_with(&canonical_ecc_root) {
        return Err("ECC skill source escaped repository directory.".into());
    }

    let agents_root = project_dir.join(".agents").join("skills");
    fs::create_dir_all(&agents_root).map_err(|e| e.to_string())?;
    let dest_dir = agents_root.join(skill_name);
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let canonical_agents_root = fs::canonicalize(&agents_root).map_err(|e| e.to_string())?;
    let canonical_dest_dir = fs::canonicalize(&dest_dir).map_err(|e| e.to_string())?;
    if !canonical_dest_dir.starts_with(&canonical_agents_root) {
        return Err("Target skill directory escaped .agents/skills.".into());
    }
    fs::copy(&canonical_src, canonical_dest_dir.join("SKILL.md")).map_err(|e| e.to_string())?;

    if sync_claude {
        let claude_root = project_dir.join(".claude").join("skills");
        fs::create_dir_all(&claude_root).map_err(|e| e.to_string())?;
        let claude_dest = claude_root.join(skill_name);
        fs::create_dir_all(&claude_dest).map_err(|e| e.to_string())?;
        let canonical_claude_root = fs::canonicalize(&claude_root).map_err(|e| e.to_string())?;
        let canonical_claude_dest = fs::canonicalize(&claude_dest).map_err(|e| e.to_string())?;
        if !canonical_claude_dest.starts_with(&canonical_claude_root) {
            return Err("Target skill directory escaped .claude/skills.".into());
        }
        fs::copy(&canonical_src, canonical_claude_dest.join("SKILL.md"))
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}
