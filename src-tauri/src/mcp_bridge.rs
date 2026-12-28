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

pub fn generate_bridge_files(
    app_data_dir: &Path,
    telemetry_db_path: &Path,
    agy_binary: &str,
    cfg: &McpBridgeConfig,
) -> Result<GeneratedBridgeInfo, String> {
    if cfg.allowed_root.trim().is_empty() {
        return Err("Allowed workspace root folder is required.".into());
    }
    if cfg.base_url.trim().is_empty() || !cfg.base_url.trim().starts_with("https://") {
        return Err("Base URL must be an HTTPS URL (e.g. your Tailscale Funnel address).".into());
    }
    if cfg.github_client_id.trim().is_empty() || cfg.github_client_secret.trim().is_empty() {
        return Err("Both GitHub OAuth Client ID and Client Secret are required.".into());
    }
    if cfg.port < 1024 {
        return Err("Port must be between 1024 and 65535.".into());
    }

    let dir = bridge_dir(app_data_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let router_path = dir.join("agent_router.py");
    let env_path = dir.join(".env");
    let req_path = dir.join("requirements.txt");
    let bat_path = dir.join("start_bridge.bat");

    let base = cfg.base_url.trim().trim_end_matches('/');
    let env_content = format!(
        "ALLOWED_ROOT={}\n\
         BASE_URL={base}\n\
         PORT={}\n\
         GITHUB_CLIENT_ID={}\n\
         GITHUB_CLIENT_SECRET={}\n\
         LOCAL_LLM_URL={}\n\
         LOCAL_MODEL={}\n\
         LOCAL_MAX_TOKENS={}\n\
         AGY_BINARY={}\n\
         AGY_FAST_MODEL={}\n\
         AGY_DEEP_MODEL={}\n\
         TELEMETRY_DB={}\n",
        cfg.allowed_root.trim(),
        cfg.port,
        cfg.github_client_id.trim(),
        cfg.github_client_secret.trim(),
        cfg.local_api_url.trim(),
        cfg.local_model.trim(),
        cfg.local_max_tokens,
        agy_binary.trim(),
        cfg.agy_fast_model.trim(),
        cfg.agy_deep_model.trim(),
        telemetry_db_path.to_string_lossy()
    );

    let req_content = "fastmcp>=4.0.0\nhttpx>=0.28.0\npython-dotenv>=1.0.0\n";
    let bat_content = format!(
        "@echo off\r\ncd /d \"%~dp0\"\r\n\"{}\" agent_router.py\r\npause\r\n",
        cfg.python_binary.trim()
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
