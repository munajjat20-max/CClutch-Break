use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub local_api_url: String,
    pub local_default_model: String,
    pub local_max_tokens_warn: i64,
    pub agy_binary: String,
    pub claude_binary: String,
    pub gemini_api_key: String,
    pub gemini_default_model: String,
    pub last_project_dir: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            local_api_url: "http://127.0.0.1:1234".into(),
            local_default_model: "local-model".into(),
            local_max_tokens_warn: 24_000,
            agy_binary: "agy".into(),
            claude_binary: "claude".into(),
            gemini_api_key: String::new(),
            gemini_default_model: "gemini-2.5-flash".into(),
            last_project_dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpBridgeConfig {
    pub allowed_root: String,
    pub base_url: String,
    pub github_client_id: String,
    pub github_client_secret: String,
    pub allowed_github_users: String,
    pub port: u16,
    pub agy_fast_model: String,
    pub agy_deep_model: String,
    pub local_api_url: String,
    pub local_model: String,
    pub local_max_tokens: i64,
    pub python_binary: String,
}

impl Default for McpBridgeConfig {
    fn default() -> Self {
        Self {
            allowed_root: String::new(),
            base_url: String::new(),
            github_client_id: String::new(),
            github_client_secret: String::new(),
            allowed_github_users: String::new(),
            port: 8787,
            agy_fast_model: "gemini-4-hydrogen-medium".into(),
            agy_deep_model: "gemini-4-neon-high".into(),
            local_api_url: "http://127.0.0.1:1234".into(),
            local_model: "local-model".into(),
            local_max_tokens: 24_000,
            python_binary: "python".into(),
        }
    }
}

pub fn settings_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("settings.json")
}

pub fn mcp_config_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("mcp_config.json")
}

pub fn load_settings(app_data_dir: &Path) -> AppSettings {
    fs::read_to_string(settings_path(app_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(app_data_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(settings_path(app_data_dir), json).map_err(|e| e.to_string())
}

pub fn load_mcp_config(app_data_dir: &Path) -> McpBridgeConfig {
    fs::read_to_string(mcp_config_path(app_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_mcp_config(app_data_dir: &Path, cfg: &McpBridgeConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(mcp_config_path(app_data_dir), json).map_err(|e| e.to_string())
}
