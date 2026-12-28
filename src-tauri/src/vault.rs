use crate::runners::{make_command, validate_args_for_cmd_shim};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// Non-secret metadata stored locally in `app_data_dir/vault.json`.
/// Passwords are NEVER stored here:
/// - `oauth_profile` entries use isolated persistent Chromium user-data directories (`--profile`).
/// - `auth_vault` entries pipe credentials via stdin straight into `agent-browser auth save`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub label: String,
    pub kind: String, // "oauth_profile" | "auth_vault"
    pub url: String,
    #[serde(default)]
    pub notes: String,
    pub created_at: String,
}

pub fn is_valid_vault_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 48 {
        return false;
    }
    if id.starts_with('-') || id.ends_with('-') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn validate_https_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with("https://")
        || trimmed.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '&' | '|' | '<' | '>' | '^' | '%' | '"' | '\'' | '`' | ';' | '!' | '$' | '(' | ')'
                )
        })
    {
        return Err("URL must be a valid https:// URL without spaces or shell characters.".into());
    }
    Ok(trimmed.to_string())
}

fn vault_meta_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("vault.json")
}

fn vault_key_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("vault.key")
}

pub fn profiles_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("vault-profiles")
}

pub fn profile_dir(app_data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !is_valid_vault_id(id) {
        return Err("Invalid vault profile ID.".into());
    }
    Ok(profiles_root(app_data_dir).join(id))
}

/// Returns or creates a 32-byte (64-hex-char) encryption key stored strictly in app_data_dir.
pub fn get_or_create_encryption_key(app_data_dir: &Path) -> Result<String, String> {
    let path = vault_key_path(app_data_dir);
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(trimmed.to_string());
        }
    }
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    fs::write(&path, &key).map_err(|e| format!("Failed to write vault key: {e}"))?;
    Ok(key)
}

pub fn load_vault_entries(app_data_dir: &Path) -> Vec<VaultEntry> {
    fs::read_to_string(vault_meta_path(app_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<VaultEntry>>(&s).ok())
        .unwrap_or_default()
}

fn save_vault_entries(app_data_dir: &Path, entries: &[VaultEntry]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
    fs::write(vault_meta_path(app_data_dir), json).map_err(|e| e.to_string())
}

pub fn create_oauth_profile(
    app_data_dir: &Path,
    id: &str,
    label: &str,
    url: &str,
    notes: &str,
) -> Result<VaultEntry, String> {
    let clean_id = id.trim().to_lowercase();
    if !is_valid_vault_id(&clean_id) {
        return Err("Profile ID must be 1–48 lowercase letters, numbers, hyphens, or underscores.".into());
    }
    let clean_url = validate_https_url(url)?;
    let clean_label = if label.trim().is_empty() {
        clean_id.clone()
    } else {
        label.trim().to_string()
    };

    let mut entries = load_vault_entries(app_data_dir);
    if entries.iter().any(|e| e.id == clean_id) {
        return Err(format!("Vault entry '{clean_id}' already exists."));
    }

    let dir = profile_dir(app_data_dir, &clean_id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let entry = VaultEntry {
        id: clean_id,
        label: clean_label,
        kind: "oauth_profile".into(),
        url: clean_url,
        notes: notes.trim().to_string(),
        created_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    entries.push(entry.clone());
    save_vault_entries(app_data_dir, &entries)?;
    Ok(entry)
}

fn find_system_chromium_browser() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates = vec![
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local)
                    .join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
            );
        }
        candidates.push(PathBuf::from(
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ));
        candidates.push(PathBuf::from(
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ));
        return candidates.into_iter().find(|p| p.is_file());
    }
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
        ];
        return candidates.into_iter().find(|p| p.is_file());
    }
    #[cfg(target_os = "linux")]
    {
        let candidates = [
            PathBuf::from("/usr/bin/google-chrome"),
            PathBuf::from("/usr/bin/google-chrome-stable"),
            PathBuf::from("/usr/bin/chromium"),
            PathBuf::from("/usr/bin/chromium-browser"),
        ];
        return candidates.into_iter().find(|p| p.is_file());
    }
}

/// Launches real installed Chrome/Edge (without automation flags so Google Sign-In works!)
/// bound to the isolated profile directory. Falls back to `agent-browser --headed` only if
/// no system Chromium browser is installed.
pub async fn open_oauth_login_window(app_data_dir: &Path, id: &str) -> Result<String, String> {
    let entries = load_vault_entries(app_data_dir);
    let entry = entries
        .into_iter()
        .find(|e| e.id == id && e.kind == "oauth_profile")
        .ok_or_else(|| format!("OAuth profile '{id}' not found."))?;

    let dir = profile_dir(app_data_dir, &entry.id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _ = get_or_create_encryption_key(app_data_dir)?;

    if let Some(browser_exe) = find_system_chromium_browser() {
        let mut cmd = std::process::Command::new(&browser_exe);
        cmd.arg(format!("--user-data-dir={}", dir.to_string_lossy()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg(&entry.url);
        cmd.spawn()
            .map_err(|e| format!("Could not launch {}: {e}", browser_exe.to_string_lossy()))?;

        let browser_name = browser_exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("browser");
        return Ok(format!(
            "Opened '{}' in real {} (no automation flags). Sign in with Google/2FA, then close that window so the AI can reuse your saved session.",
            entry.label, browser_name
        ));
    }

    let key = get_or_create_encryption_key(app_data_dir)?;
    let args = vec![
        "--headed".to_string(),
        "--profile".to_string(),
        dir.to_string_lossy().to_string(),
        "open".to_string(),
        entry.url.clone(),
    ];

    let spawn_with = |use_shim: bool| {
        let mut cmd = make_command("agent-browser", &args, &dir, use_shim);
        cmd.env("AGENT_BROWSER_ENCRYPTION_KEY", &key);
        cmd.kill_on_drop(false);
        cmd.spawn()
    };

    let child = match spawn_with(false) {
        Ok(c) => c,
        Err(first_err) => {
            #[cfg(windows)]
            {
                validate_args_for_cmd_shim("agent-browser", &args)?;
                spawn_with(true).map_err(|e| {
                    format!(
                        "Could not launch agent-browser (install with `npm install -g agent-browser && agent-browser install`): {first_err} / {e}"
                    )
                })?
            }
            #[cfg(not(windows))]
            {
                return Err(format!("Could not launch agent-browser: {first_err}"));
            }
        }
    };

    let output = child.wait_with_output().await.map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = if !stderr.trim().is_empty() { stderr } else { stdout };
        return Err(format!("agent-browser error: {}", msg.trim()));
    }

    Ok(format!(
        "Opened '{}' in an isolated browser window. Complete your Google / 2FA login there—cookies stay saved in this profile.",
        entry.label
    ))
}

/// Pipes a username/password directly into `agent-browser auth save --password-stdin`.
/// CClutch Break never saves the password to disk.
pub async fn save_auth_vault_login(
    app_data_dir: &Path,
    id: &str,
    label: &str,
    url: &str,
    username: &str,
    password: &str,
) -> Result<VaultEntry, String> {
    let clean_id = id.trim().to_lowercase();
    if !is_valid_vault_id(&clean_id) {
        return Err("Login ID must be 1–48 lowercase letters, numbers, hyphens, or underscores.".into());
    }
    let clean_url = validate_https_url(url)?;
    let clean_user = username.trim();
    if clean_user.is_empty() || clean_user.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("Username is required and cannot contain newlines.".into());
    }
    if password.is_empty() || password.contains('\0') {
        return Err("Password cannot be empty.".into());
    }

    let key = get_or_create_encryption_key(app_data_dir)?;
    let args = vec![
        "auth".to_string(),
        "save".to_string(),
        clean_id.clone(),
        "--url".to_string(),
        clean_url.clone(),
        "--username".to_string(),
        clean_user.to_string(),
        "--password-stdin".to_string(),
    ];

    let spawn_with = |use_shim: bool| {
        let mut cmd = make_command("agent-browser", &args, app_data_dir, use_shim);
        cmd.env("AGENT_BROWSER_ENCRYPTION_KEY", &key);
        cmd.spawn()
    };

    let mut child = match spawn_with(false) {
        Ok(c) => c,
        Err(first_err) => {
            #[cfg(windows)]
            {
                validate_args_for_cmd_shim("agent-browser", &args)?;
                spawn_with(true).map_err(|e| {
                    format!(
                        "Could not run agent-browser auth save (install agent-browser first): {first_err} / {e}"
                    )
                })?
            }
            #[cfg(not(windows))]
            {
                return Err(format!("Could not run agent-browser auth save: {first_err}"));
            }
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let mut pw_line = password.to_string();
        pw_line.push('\n');
        let _ = stdin.write_all(pw_line.as_bytes()).await;
        let _ = stdin.flush().await;
        drop(stdin);
    }

    let output = child.wait_with_output().await.map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = if !stderr.trim().is_empty() { stderr } else { stdout };
        return Err(format!("agent-browser auth save failed: {}", msg.trim()));
    }

    let clean_label = if label.trim().is_empty() {
        clean_id.clone()
    } else {
        label.trim().to_string()
    };

    let mut entries = load_vault_entries(app_data_dir);
    entries.retain(|e| e.id != clean_id);
    let entry = VaultEntry {
        id: clean_id,
        label: clean_label,
        kind: "auth_vault".into(),
        url: clean_url,
        notes: "Encrypted in agent-browser auth vault (LLM never sees password)".into(),
        created_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    entries.push(entry.clone());
    save_vault_entries(app_data_dir, &entries)?;
    Ok(entry)
}

pub async fn delete_vault_entry(app_data_dir: &Path, id: &str) -> Result<(), String> {
    if !is_valid_vault_id(id) {
        return Err("Invalid vault entry ID.".into());
    }
    let mut entries = load_vault_entries(app_data_dir);
    let existing = entries.iter().find(|e| e.id == id).cloned();
    entries.retain(|e| e.id != id);
    save_vault_entries(app_data_dir, &entries)?;

    if let Some(entry) = existing {
        if entry.kind == "oauth_profile" {
            if let Ok(dir) = profile_dir(app_data_dir, &entry.id) {
                if dir.exists() {
                    let _ = fs::remove_dir_all(&dir);
                }
            }
        } else if entry.kind == "auth_vault" {
            let key = get_or_create_encryption_key(app_data_dir).unwrap_or_default();
            let args = vec!["auth".into(), "delete".into(), entry.id];
            if let Ok(child) = make_command("agent-browser", &args, app_data_dir, false)
                .env("AGENT_BROWSER_ENCRYPTION_KEY", &key)
                .spawn()
            {
                let _ = child.wait_with_output().await;
            }
        }
    }
    Ok(())
}

/// Builds process-only environment variables (`AGENT_BROWSER_ENCRYPTION_KEY` + optional `AGENT_BROWSER_PROFILE`)
/// so secrets never touch `.agents/mcp_config.json` or any workspace file.
pub fn build_vault_env(
    app_data_dir: &Path,
    active_vault_profile: &str,
) -> Result<HashMap<String, String>, String> {
    let mut env = HashMap::new();
    let entries = load_vault_entries(app_data_dir);

    if vault_key_path(app_data_dir).exists() || !entries.is_empty() {
        let key = get_or_create_encryption_key(app_data_dir)?;
        env.insert("AGENT_BROWSER_ENCRYPTION_KEY".into(), key);
    }

    let trimmed = active_vault_profile.trim();
    if !trimmed.is_empty() {
        let found = entries
            .iter()
            .find(|e| e.id == trimmed && e.kind == "oauth_profile")
            .ok_or_else(|| format!("Selected vault profile '{trimmed}' does not exist."))?;
        let dir = profile_dir(app_data_dir, &found.id)?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        env.insert(
            "AGENT_BROWSER_PROFILE".into(),
            dir.to_string_lossy().to_string(),
        );
    }

    Ok(env)
}

/// Generates a secret-free note telling the AI which saved profiles/aliases exist without revealing any credentials.
pub fn build_agent_vault_hint(app_data_dir: &Path, active_vault_profile: &str) -> String {
    let entries = load_vault_entries(app_data_dir);
    let mut lines = Vec::new();

    if !active_vault_profile.trim().is_empty() {
        if let Some(p) = entries
            .iter()
            .find(|e| e.id == active_vault_profile.trim() && e.kind == "oauth_profile")
        {
            lines.push(format!(
                "- Persistent browser session '{}' ({}) is pre-authenticated via AGENT_BROWSER_PROFILE. Navigate directly without asking for passwords.",
                p.label, p.url
            ));
        }
    }

    let vault_logins: Vec<&VaultEntry> = entries
        .iter()
        .filter(|e| e.kind == "auth_vault")
        .collect();
    if !vault_logins.is_empty() {
        let aliases: Vec<String> = vault_logins
            .iter()
            .map(|e| format!("`{}` ({})", e.id, e.url))
            .collect();
        lines.push(format!(
            "- Encrypted auth-vault profiles available (never ask the user for passwords; use `agent-browser auth login <alias>`): {}",
            aliases.join(", ")
        ));
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n### Browser Vault Context (Secret-Free)\n{}\n",
            lines.join("\n")
        )
    }
}
