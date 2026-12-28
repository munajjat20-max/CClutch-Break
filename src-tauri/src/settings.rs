use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub local_api_url: String,
    pub local_default_model: String,
    pub agy_binary: String,
    pub claude_binary: String,
    pub last_project_dir: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            local_api_url: "http://127.0.0.1:1234".into(),
            local_default_model: "local-model".into(),
            agy_binary: "agy".into(),
            claude_binary: "claude".into(),
            last_project_dir: String::new(),
        }
    }
}

pub fn settings_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("settings.json")
}

pub fn load_settings(app_data_dir: &Path) -> AppSettings {
    let path = settings_path(app_data_dir);
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(app_data_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    let path = settings_path(app_data_dir);
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}
