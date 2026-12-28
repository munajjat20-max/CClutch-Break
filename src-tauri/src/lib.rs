mod db;
mod ecc;
mod mcp_bridge;
mod mcp_client;
mod runners;
mod settings;
mod skills;
mod vault;

use db::{classify_pool, Db, PoolSummary, RunRecord};
use ecc::{EccSkill, EccStatus};
use mcp_bridge::GeneratedBridgeInfo;
use mcp_client::{McpServerConfig, McpSession, McpTestResult};
use runners::{GeminiModelInfo, HardwareStats, RunEvent};
use settings::{AppSettings, McpBridgeConfig};
use skills::Skill;
use vault::VaultEntry;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::oneshot;

struct AppState {
    db: Arc<Db>,
    app_data_dir: PathBuf,
    telemetry_db_path: PathBuf,
    active_runs: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    mcp_stop_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    settings::load_settings(&state.app_data_dir)
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>, new_settings: AppSettings) -> Result<(), String> {
    runners::validate_local_api_url(&new_settings.local_api_url)?;
    runners::validate_binary_path("Antigravity binary", &new_settings.agy_binary)?;
    runners::validate_binary_path("Claude binary", &new_settings.claude_binary)?;
    runners::validate_model_slug(&new_settings.local_default_model)?;
    runners::validate_model_slug(&new_settings.gemini_default_model)?;
    settings::save_settings(&state.app_data_dir, &new_settings)
}

#[tauri::command]
fn list_vault_entries(state: State<'_, AppState>) -> Vec<VaultEntry> {
    vault::load_vault_entries(&state.app_data_dir)
}

#[tauri::command]
fn create_vault_oauth_profile(
    state: State<'_, AppState>,
    id: String,
    label: String,
    url: String,
    notes: String,
) -> Result<VaultEntry, String> {
    vault::create_oauth_profile(&state.app_data_dir, &id, &label, &url, &notes)
}

#[tauri::command]
async fn open_vault_login_window(state: State<'_, AppState>, id: String) -> Result<String, String> {
    vault::open_oauth_login_window(&state.app_data_dir, &id).await
}

#[tauri::command]
async fn save_vault_password_login(
    state: State<'_, AppState>,
    id: String,
    label: String,
    url: String,
    username: String,
    password: String,
) -> Result<VaultEntry, String> {
    vault::save_auth_vault_login(&state.app_data_dir, &id, &label, &url, &username, &password).await
}

#[tauri::command]
async fn delete_vault_entry_cmd(state: State<'_, AppState>, id: String) -> Result<(), String> {
    vault::delete_vault_entry(&state.app_data_dir, &id).await
}

#[tauri::command]
fn list_mcp_servers(state: State<'_, AppState>) -> Vec<McpServerConfig> {
    mcp_client::load_mcp_servers(&state.app_data_dir)
}

#[tauri::command]
fn save_mcp_servers(
    state: State<'_, AppState>,
    servers: Vec<McpServerConfig>,
) -> Result<(), String> {
    mcp_client::save_mcp_servers(&state.app_data_dir, &servers)
}

#[tauri::command]
async fn test_mcp_server_cmd(
    project_dir: String,
    server: McpServerConfig,
) -> McpTestResult {
    let cwd = if project_dir.trim().is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        PathBuf::from(project_dir)
    };
    mcp_client::test_mcp_server(&server, &cwd).await
}

#[tauri::command]
fn get_mcp_config(state: State<'_, AppState>) -> McpBridgeConfig {
    let mut cfg = settings::load_mcp_config(&state.app_data_dir);
    let app_cfg = settings::load_settings(&state.app_data_dir);
    if cfg.allowed_root.is_empty() && !app_cfg.last_project_dir.is_empty() {
        cfg.allowed_root = app_cfg.last_project_dir;
    }
    if cfg.local_api_url.is_empty() {
        cfg.local_api_url = app_cfg.local_api_url;
    }
    if cfg.local_model == "local-model" && !app_cfg.local_default_model.is_empty() {
        cfg.local_model = app_cfg.local_default_model;
    }
    cfg
}

#[tauri::command]
fn save_and_generate_mcp(
    state: State<'_, AppState>,
    config: McpBridgeConfig,
) -> Result<GeneratedBridgeInfo, String> {
    settings::save_mcp_config(&state.app_data_dir, &config)?;
    let app_cfg = settings::load_settings(&state.app_data_dir);
    mcp_bridge::generate_bridge_files(
        &state.app_data_dir,
        &state.telemetry_db_path,
        &app_cfg.agy_binary,
        &config,
    )
}

#[tauri::command]
fn get_mcp_status(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let running = state
        .mcp_stop_tx
        .lock()
        .map_err(|_| "Lock error")?
        .is_some();
    let dir = mcp_bridge::bridge_dir(&state.app_data_dir);
    let generated = dir.join("agent_router.py").exists();
    Ok(serde_json::json!({
        "running": running,
        "generated": generated,
        "dir": dir.to_string_lossy().to_string(),
    }))
}

#[tauri::command]
async fn start_mcp_bridge(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    {
        let guard = state.mcp_stop_tx.lock().map_err(|_| "Lock error")?;
        if guard.is_some() {
            return Err("MCP bridge is already running.".into());
        }
    }

    let cfg = settings::load_mcp_config(&state.app_data_dir);
    let dir = mcp_bridge::bridge_dir(&state.app_data_dir);
    if !dir.join("agent_router.py").exists() {
        return Err("Generate bridge files first before starting.".into());
    }

    let py_bin = runners::validate_binary_path("Python binary", &cfg.python_binary)?;
    let args = vec!["agent_router.py".to_string()];
    let mut child = runners::spawn_cli(&py_bin, &args, &dir)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();

    {
        let mut guard = state.mcp_stop_tx.lock().map_err(|_| "Lock error")?;
        *guard = Some(stop_tx);
    }

    let mcp_stop_ref = Arc::clone(&state.mcp_stop_tx);
    let app_clone = app.clone();

    tokio::spawn(async move {
        let app_out = app_clone.clone();
        let out_task = tokio::spawn(async move {
            if let Some(so) = stdout {
                let mut r = BufReader::new(so).lines();
                while let Ok(Some(line)) = r.next_line().await {
                    let _ = app_out.emit("mcp-log", line);
                }
            }
        });
        let app_err = app_clone.clone();
        let err_task = tokio::spawn(async move {
            if let Some(se) = stderr {
                let mut r = BufReader::new(se).lines();
                while let Ok(Some(line)) = r.next_line().await {
                    let _ = app_err.emit("mcp-log", line);
                }
            }
        });

        tokio::select! {
            _ = &mut stop_rx => {
                let _ = child.kill().await;
                let _ = app_clone.emit("mcp-log", "[CClutch Break] MCP bridge stopped.");
            }
            status = child.wait() => {
                let msg = match status {
                    Ok(s) => format!("[CClutch Break] MCP bridge exited ({s})."),
                    Err(e) => format!("[CClutch Break] MCP bridge error: {e}"),
                };
                let _ = app_clone.emit("mcp-log", msg);
            }
        }

        let _ = out_task.await;
        let _ = err_task.await;

        if let Ok(mut guard) = mcp_stop_ref.lock() {
            *guard = None;
        }
        let _ = app_clone.emit("mcp-stopped", true);
    });

    Ok(())
}

#[tauri::command]
fn stop_mcp_bridge(state: State<'_, AppState>) -> Result<bool, String> {
    let mut guard = state.mcp_stop_tx.lock().map_err(|_| "Lock error")?;
    if let Some(tx) = guard.take() {
        let _ = tx.send(());
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let allowed_origins = [
        "https://gemini.google.com",
        "https://github.com",
        "https://aistudio.google.com",
        "https://claude.ai",
    ];
    let has_forbidden = trimmed.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '"' | '\'' | '`' | ';' | '!' | '(' | ')')
    });
    let is_allowed = allowed_origins.iter().any(|o| {
        if let Some(rest) = trimmed.strip_prefix(o) {
            rest.is_empty()
                || rest.starts_with('/')
                || rest.starts_with('?')
                || rest.starts_with('#')
        } else {
            false
        }
    });
    if has_forbidden || !is_allowed {
        return Err("URL is not on the allowed HTTPS origin list.".into());
    }
    #[cfg(windows)]
    {
        // Invoke Shell URL handler directly without cmd.exe shell parsing
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn open_bridge_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = mcp_bridge::bridge_dir(&state.app_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn list_skills(project_dir: String) -> Vec<Skill> {
    if project_dir.trim().is_empty() {
        return Vec::new();
    }
    skills::load_skills(&PathBuf::from(project_dir))
}

#[tauri::command]
fn create_new_skill(
    project_dir: String,
    name: String,
    description: String,
    body: String,
) -> Result<Skill, String> {
    if project_dir.trim().is_empty() {
        return Err("Select a project folder first.".into());
    }
    skills::create_skill(&PathBuf::from(project_dir), &name, &description, &body)
}

#[tauri::command]
fn get_ecc_status(state: State<'_, AppState>) -> EccStatus {
    ecc::get_ecc_status(&state.app_data_dir)
}

#[tauri::command]
async fn check_ecc_updates(state: State<'_, AppState>) -> Result<EccStatus, String> {
    ecc::check_ecc_updates(&state.app_data_dir).await
}

#[tauri::command]
async fn sync_ecc_repo(state: State<'_, AppState>) -> Result<EccStatus, String> {
    ecc::install_or_update_ecc(&state.app_data_dir).await
}

#[tauri::command]
fn list_ecc_skills(state: State<'_, AppState>, project_dir: String) -> Vec<EccSkill> {
    ecc::list_ecc_skills(&state.app_data_dir, &PathBuf::from(project_dir.trim()))
}

#[tauri::command]
fn install_ecc_skill(
    state: State<'_, AppState>,
    project_dir: String,
    name: String,
    sync_claude: bool,
) -> Result<(), String> {
    ecc::install_ecc_skill_to_project(
        &state.app_data_dir,
        &PathBuf::from(project_dir.trim()),
        &name,
        sync_claude,
    )
}

#[tauri::command]
fn get_usage_summary(state: State<'_, AppState>) -> Result<Vec<PoolSummary>, String> {
    state.db.usage_summary().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_recent_runs(state: State<'_, AppState>, limit: Option<i64>) -> Result<Vec<RunRecord>, String> {
    state
        .db
        .recent_runs(limit.unwrap_or(50))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_run_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.db.clear_runs().map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_agy_quota(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let cfg = settings::load_settings(&state.app_data_dir);
    runners::fetch_agy_quota(&cfg.agy_binary).await
}

#[tauri::command]
async fn fetch_gemini_models(state: State<'_, AppState>) -> Result<Vec<GeminiModelInfo>, String> {
    let cfg = settings::load_settings(&state.app_data_dir);
    runners::list_gemini_models(&cfg.gemini_api_key).await
}

#[tauri::command]
async fn fetch_models(state: State<'_, AppState>, backend: String) -> Result<Vec<String>, String> {
    let cfg = settings::load_settings(&state.app_data_dir);
    match backend.as_str() {
        "agy" => runners::list_agy_models(&cfg.agy_binary).await,
        "local" => runners::list_local_models(&cfg.local_api_url).await,
        _ => Ok(Vec::new()),
    }
}

#[tauri::command]
fn get_hardware_stats() -> Result<HardwareStats, String> {
    let stats = tauri::async_runtime::block_on(runners::read_hardware_stats());
    Ok(stats)
}

#[tauri::command]
async fn build_context_packet(
    project_dir: String,
    active_skills: Vec<String>,
    prompt: String,
) -> Result<String, String> {
    let cwd = if project_dir.trim().is_empty() {
        std::env::current_dir().map_err(|e| e.to_string())?
    } else {
        PathBuf::from(&project_dir)
    };
    let status = runners::run_cli_capture("git", &["status".into(), "--short".into()], &cwd)
        .await
        .unwrap_or_else(|_| "(not a git repo or git unavailable)".into());
    let diff_stat = runners::run_cli_capture("git", &["diff".into(), "--stat".into()], &cwd)
        .await
        .unwrap_or_default();

    let skills_list = skills::load_skills(&cwd);
    let selected: Vec<Skill> = skills_list
        .into_iter()
        .filter(|s| active_skills.contains(&s.name))
        .collect();

    let mut packet = format!(
        "# CClutch Break Context Packet\n\n## Project\n`{}`\n\n## Git Status\n```text\n{}\n```\n\n",
        cwd.to_string_lossy(),
        if status.trim().is_empty() { "Clean working tree" } else { status.trim() }
    );
    if !diff_stat.trim().is_empty() {
        packet.push_str(&format!("## Git Diff Stat\n```text\n{}\n```\n\n", diff_stat.trim()));
    }
    if !selected.is_empty() {
        packet.push_str("## Active Skills\n");
        for s in selected {
            packet.push_str(&format!("- **`/{}`**: {}\n", s.name, s.description));
        }
        packet.push('\n');
    }
    packet.push_str(&format!("## Request\n{}\n", prompt.trim()));
    Ok(packet)
}

#[tauri::command]
fn cancel_run(state: State<'_, AppState>, run_id: String) -> Result<bool, String> {
    let mut map = state.active_runs.lock().map_err(|_| "Lock error")?;
    if let Some(tx) = map.remove(&run_id) {
        let _ = tx.send(());
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
async fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    project_dir: String,
    backend: String,
    model: String,
    effort: String,
    agy_mode: String,
    prompt: String,
    active_skills: Vec<String>,
    active_mcps: Vec<String>,
    active_vault_profile: String,
) -> Result<String, String> {
    let cwd = if project_dir.trim().is_empty() {
        std::env::current_dir().map_err(|e| e.to_string())?
    } else {
        PathBuf::from(&project_dir)
    };

    let cfg = settings::load_settings(&state.app_data_dir);
    let run_id = uuid::Uuid::new_v4().to_string();
    let all_skills = skills::load_skills(&cwd);
    let selected: Vec<Skill> = all_skills
        .into_iter()
        .filter(|s| active_skills.contains(&s.name))
        .collect();

    let vault_env = vault::build_vault_env(&state.app_data_dir, &active_vault_profile)?;
    let vault_hint = if active_mcps.iter().any(|id| id == "agent-browser") || !active_vault_profile.trim().is_empty() {
        vault::build_agent_vault_hint(&state.app_data_dir, &active_vault_profile)
    } else {
        String::new()
    };
    let all_mcps = mcp_client::load_mcp_servers(&state.app_data_dir);
    let selected_mcps: Vec<McpServerConfig> = all_mcps
        .into_iter()
        .filter(|m| active_mcps.contains(&m.id))
        .collect();

    let mut claude_mcp_path: Option<PathBuf> = None;
    if backend == "claude" {
        for s in &selected {
            let _ = skills::sync_skill_to_claude(&cwd, s);
        }
        if !selected_mcps.is_empty() {
            claude_mcp_path = Some(mcp_client::write_claude_mcp_config(
                &state.app_data_dir,
                &selected_mcps,
            )?);
        }
    } else if backend == "agy" && !selected_mcps.is_empty() {
        mcp_client::sync_workspace_agy_mcp(&cwd, &selected_mcps)?;
    }

    let display_model = if model.trim().is_empty() {
        match backend.as_str() {
            "local" => cfg.local_default_model.clone(),
            "gemini-api" => cfg.gemini_default_model.clone(),
            _ => "default".into(),
        }
    } else {
        model.trim().to_string()
    };

    let pool = classify_pool(&backend, &display_model);
    state
        .db
        .insert_run(&run_id, &cwd.to_string_lossy(), &backend, &pool, &display_model, "gui")
        .map_err(|e| e.to_string())?;

    let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
    {
        let mut map = state.active_runs.lock().map_err(|_| "Lock error")?;
        map.insert(run_id.clone(), cancel_tx);
    }

    let db = Arc::clone(&state.db);
    let active_runs = Arc::clone(&state.active_runs);
    let id_clone = run_id.clone();

    tokio::spawn(async move {
        let res = match backend.as_str() {
            "local" => {
                let mut sys = skills::build_local_system_prompt(&selected);
                if !vault_hint.is_empty() { sys.push_str(&vault_hint); }
                let mcp_sess = if selected_mcps.is_empty() {
                    Ok(None)
                } else {
                    let _ = app.emit(
                        "run-event",
                        RunEvent::Step {
                            run_id: id_clone.clone(),
                            label: "mcp".into(),
                            detail: format!("Connecting {} MCP server(s)...", selected_mcps.len()),
                            state: "ACTIVE".into(),
                        },
                    );
                    McpSession::start(&selected_mcps, &cwd, &vault_env).await.map(Some)
                };
                match mcp_sess {
                    Ok(sess) => {
                        runners::run_lm_studio_stream(
                            &app,
                            &id_clone,
                            &cfg.local_api_url,
                            &display_model,
                            &sys,
                            &prompt,
                            sess,
                            cancel_rx,
                        )
                        .await
                    }
                    Err(e) => Err(e),
                }
            }
            "gemini-api" => {
                let mut sys = if selected.is_empty() {
                    String::new()
                } else {
                    skills::build_local_system_prompt(&selected)
                };
                if !vault_hint.is_empty() {
                    sys.push_str(&vault_hint);
                }
                let mcp_sess = if selected_mcps.is_empty() {
                    Ok(None)
                } else {
                    let _ = app.emit(
                        "run-event",
                        RunEvent::Step {
                            run_id: id_clone.clone(),
                            label: "mcp".into(),
                            detail: format!("Connecting {} MCP server(s)...", selected_mcps.len()),
                            state: "ACTIVE".into(),
                        },
                    );
                    McpSession::start(&selected_mcps, &cwd, &vault_env).await.map(Some)
                };
                match mcp_sess {
                    Ok(sess) => {
                        runners::run_gemini_api_stream(
                            &app,
                            &id_clone,
                            &cfg.gemini_api_key,
                            &display_model,
                            &sys,
                            &prompt,
                            sess,
                            cancel_rx,
                        )
                        .await
                    }
                    Err(e) => Err(e),
                }
            }
            _ => {
                let binary = if backend == "claude" {
                    cfg.claude_binary.as_str()
                } else {
                    cfg.agy_binary.as_str()
                };
                let skill_prefix = selected
                    .iter()
                    .map(|s| format!("/{}", s.name))
                    .collect::<Vec<_>>()
                    .join(" ");
                let mut final_prompt = if skill_prefix.is_empty() {
                    prompt
                } else {
                    format!("{skill_prefix}\n{prompt}")
                };
                if !vault_hint.is_empty() {
                    final_prompt.push_str(&vault_hint);
                }
                runners::run_cli_stream(
                    &app,
                    &id_clone,
                    &backend,
                    binary,
                    &display_model,
                    &effort,
                    &agy_mode,
                    claude_mcp_path.as_deref(),
                    &vault_env,
                    &final_prompt,
                    &cwd,
                    cancel_rx,
                )
                .await
            }
        };

        if let Ok(mut map) = active_runs.lock() {
            map.remove(&id_clone);
        }

        match res {
            Ok(m) if m.cancelled => {
                let _ = db.finish_run(
                    &id_clone,
                    "cancelled",
                    m.duration_sec,
                    m.in_tok,
                    m.out_tok,
                    m.think_tok,
                    m.cache_tok,
                    &m.conversation_id,
                );
                let _ = app.emit(
                    "run-event",
                    RunEvent::Cancelled {
                        run_id: id_clone,
                        duration_sec: m.duration_sec,
                    },
                );
            }
            Ok(m) => {
                let tok_per_sec = if m.duration_sec > 0.0 {
                    m.out_tok as f64 / m.duration_sec
                } else {
                    0.0
                };
                let _ = db.finish_run(
                    &id_clone,
                    "done",
                    m.duration_sec,
                    m.in_tok,
                    m.out_tok,
                    m.think_tok,
                    m.cache_tok,
                    &m.conversation_id,
                );
                let _ = app.emit(
                    "run-event",
                    RunEvent::Done {
                        run_id: id_clone,
                        duration_sec: m.duration_sec,
                        in_tok: m.in_tok,
                        out_tok: m.out_tok,
                        think_tok: m.think_tok,
                        cache_tok: m.cache_tok,
                        tok_per_sec,
                        conversation_id: m.conversation_id,
                    },
                );
            }
            Err(msg) => {
                let _ = db.finish_run(&id_clone, "failed", 0.0, 0, 0, 0, 0, "");
                let _ = app.emit(
                    "run-event",
                    RunEvent::Error {
                        run_id: id_clone,
                        message: msg,
                    },
                );
            }
        }
    });

    Ok(run_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db_path = dir.join("telemetry.db");
            let db = Db::init(&db_path)?;
            app.manage(AppState {
                db: Arc::new(db),
                app_data_dir: dir,
                telemetry_db_path: db_path,
                active_runs: Arc::new(Mutex::new(HashMap::new())),
                mcp_stop_tx: Arc::new(Mutex::new(None)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_vault_entries,
            create_vault_oauth_profile,
            open_vault_login_window,
            save_vault_password_login,
            delete_vault_entry_cmd,
            list_mcp_servers,
            save_mcp_servers,
            test_mcp_server_cmd,
            get_mcp_config,
            save_and_generate_mcp,
            get_mcp_status,
            start_mcp_bridge,
            stop_mcp_bridge,
            open_external_url,
            open_bridge_folder,
            list_skills,
            create_new_skill,
            get_ecc_status,
            check_ecc_updates,
            sync_ecc_repo,
            list_ecc_skills,
            install_ecc_skill,
            get_usage_summary,
            get_recent_runs,
            clear_run_history,
            get_agy_quota,
            fetch_models,
            fetch_gemini_models,
            get_hardware_stats,
            build_context_packet,
            start_run,
            cancel_run
        ])
        .run(tauri::generate_context!())
        .expect("error running CClutch Break");
}
