use crate::runners::{validate_binary_path, validate_local_api_url, validate_model_slug};
use crate::settings::McpBridgeConfig;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct GeneratedBridgeInfo {
    pub dir: String,
    pub router_file: String,
    pub env_file: String,
    pub requirements_file: String,
    pub start_script: String,
    pub callback_url: String,
    pub mcp_endpoint: String,
}

const ROUTER_TEMPLATE: &str = include_str!("router_template.py");

pub fn bridge_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("mcp-bridge")
}

fn ensure_single_line(field: &str, value: &str) -> Result<String, String> {
    if value.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err(format!("{field} cannot contain newline or null characters."));
    }
    Ok(value.trim().to_string())
}

fn validate_github_users(raw: &str) -> Result<String, String> {
    let cleaned = ensure_single_line("Allowed GitHub usernames", raw)?;
    let mut users = Vec::new();
    for part in cleaned.split(',') {
        let u = part.trim();
        if u.is_empty() {
            continue;
        }
        if u.len() > 39
            || u.starts_with('-')
            || u.ends_with('-')
            || !u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(format!("Invalid GitHub username '{u}'."));
        }
        users.push(u.to_lowercase());
    }
    if users.is_empty() {
        return Err("At least one Allowed GitHub username is required so strangers cannot access your bridge.".into());
    }
    Ok(users.join(","))
}

pub fn generate_bridge_files(
    app_data_dir: &Path,
    telemetry_db_path: &Path,
    agy_binary: &str,
    cfg: &McpBridgeConfig,
) -> Result<GeneratedBridgeInfo, String> {
    let allowed_root = ensure_single_line("Allowed workspace root", &cfg.allowed_root)?;
    if allowed_root.is_empty() {
        return Err("Allowed workspace root folder is required.".into());
    }

    let base = ensure_single_line("HTTPS Base URL", &cfg.base_url)?
        .trim_end_matches('/')
        .to_string();
    if !base.starts_with("https://") || base.chars().any(|c| c.is_whitespace()) {
        return Err("Base URL must be a valid HTTPS URL without spaces (e.g. your Tailscale Funnel address).".into());
    }

    let client_id = ensure_single_line("GitHub Client ID", &cfg.github_client_id)?;
    let client_secret = ensure_single_line("GitHub Client Secret", &cfg.github_client_secret)?;
    if client_id.is_empty() || client_secret.is_empty() {
        return Err("Both GitHub OAuth Client ID and Client Secret are required.".into());
    }

    let allowed_users = validate_github_users(&cfg.allowed_github_users)?;
    if cfg.port < 1024 {
        return Err("Port must be between 1024 and 65535.".into());
    }

    let local_url = validate_local_api_url(&cfg.local_api_url)?;
    let local_model = validate_model_slug(&cfg.local_model)?;
    let agy_fast = validate_model_slug(&cfg.agy_fast_model)?;
    let agy_deep = validate_model_slug(&cfg.agy_deep_model)?;
    let py_bin = validate_binary_path("Python binary", &cfg.python_binary)?;
    let agy_bin = validate_binary_path("Antigravity binary", agy_binary)?;

    let dir = bridge_dir(app_data_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let router_path = dir.join("agent_router.py");
    let env_path = dir.join(".env");
    let req_path = dir.join("requirements.txt");
    let bat_path = dir.join("start_bridge.bat");

    let env_content = format!(
        "ALLOWED_ROOT={allowed_root}\n\
         BASE_URL={base}\n\
         PORT={}\n\
         GITHUB_CLIENT_ID={client_id}\n\
         GITHUB_CLIENT_SECRET={client_secret}\n\
         ALLOWED_GITHUB_USERS={allowed_users}\n\
         LOCAL_LLM_URL={local_url}\n\
         LOCAL_MODEL={local_model}\n\
         LOCAL_MAX_TOKENS={}\n\
         AGY_BINARY={agy_bin}\n\
         AGY_FAST_MODEL={agy_fast}\n\
         AGY_DEEP_MODEL={agy_deep}\n\
         TELEMETRY_DB={}\n",
        cfg.port,
        cfg.local_max_tokens,
        telemetry_db_path.to_string_lossy()
    );

    let req_content = "fastmcp>=4.0.0\nhttpx>=0.28.0\npython-dotenv>=1.0.0\n";
    let bat_content = format!(
        "@echo off\r\ncd /d \"%~dp0\"\r\n\"{py_bin}\" agent_router.py\r\npause\r\n"
    );

    fs::write(&router_path, ROUTER_TEMPLATE).map_err(|e| e.to_string())?;
    fs::write(&env_path, env_content).map_err(|e| e.to_string())?;
    fs::write(&req_path, req_content).map_err(|e| e.to_string())?;
    fs::write(&bat_path, bat_content).map_err(|e| e.to_string())?;

    Ok(GeneratedBridgeInfo {
        dir: dir.to_string_lossy().to_string(),
        router_file: router_path.to_string_lossy().to_string(),
        env_file: env_path.to_string_lossy().to_string(),
        requirements_file: req_path.to_string_lossy().to_string(),
        start_script: bat_path.to_string_lossy().to_string(),
        callback_url: format!("{base}/auth/callback"),
        mcp_endpoint: format!("{base}/mcp"),
    })
}
