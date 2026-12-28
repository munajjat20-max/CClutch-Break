mod db;
mod runners;
mod settings;
mod skills;

use db::{BackendSummary, Db, RunRecord};
use runners::RunEvent;
use settings::AppSettings;
use skills::Skill;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;

struct AppState {
    db: Arc<Db>,
    app_data_dir: PathBuf,
    active_runs: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    settings::load_settings(&state.app_data_dir)
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>, new_settings: AppSettings) -> Result<(), String> {
    settings::save_settings(&state.app_data_dir, &new_settings)
}

#[tauri::command]
fn list_skills(project_dir: String) -> Vec<Skill> {
    if project_dir.trim().is_empty() {
        return Vec::new();
    }
    skills::load_skills(&PathBuf::from(project_dir))
}

#[tauri::command]
fn get_usage_summary(state: State<'_, AppState>) -> Result<Vec<BackendSummary>, String> {
    state.db.usage_summary().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_recent_runs(state: State<'_, AppState>, limit: Option<i64>) -> Result<Vec<RunRecord>, String> {
    state
        .db
        .recent_runs(limit.unwrap_or(20))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_agy_quota(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let cfg = settings::load_settings(&state.app_data_dir);
    runners::fetch_agy_quota(&cfg.agy_binary).await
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
    prompt: String,
    active_skills: Vec<String>,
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

    if backend == "claude" {
        for s in &selected {
            let _ = skills::sync_skill_to_claude(&cwd, s);
        }
    }

    let display_model = if model.trim().is_empty() {
        if backend == "local" {
            cfg.local_default_model.clone()
        } else {
            "default".into()
        }
    } else {
        model.trim().to_string()
    };

    state
        .db
        .insert_run(&run_id, &cwd.to_string_lossy(), &backend, &display_model)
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
        let res = if backend == "local" {
            let sys = skills::build_local_system_prompt(&selected);
            runners::run_lm_studio_stream(
                &app,
                &id_clone,
                &cfg.local_api_url,
                &display_model,
                &sys,
                &prompt,
                cancel_rx,
            )
            .await
        } else {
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
            let final_prompt = if skill_prefix.is_empty() {
                prompt
            } else {
                format!("{skill_prefix}\n{prompt}")
            };
            runners::run_cli_stream(
                &app,
                &id_clone,
                &backend,
                binary,
                &display_model,
                &final_prompt,
                &cwd,
                cancel_rx,
            )
            .await
        };

        if let Ok(mut map) = active_runs.lock() {
            map.remove(&id_clone);
        }

        match res {
            Ok(m) if m.cancelled => {
                let _ = db.finish_run(&id_clone, "cancelled", m.duration_sec, m.in_tok, m.out_tok, m.think_tok);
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
                let _ = db.finish_run(&id_clone, "done", m.duration_sec, m.in_tok, m.out_tok, m.think_tok);
                let _ = app.emit(
                    "run-event",
                    RunEvent::Done {
                        run_id: id_clone,
                        duration_sec: m.duration_sec,
                        in_tok: m.in_tok,
                        out_tok: m.out_tok,
                        think_tok: m.think_tok,
                        tok_per_sec,
                    },
                );
            }
            Err(msg) => {
                let _ = db.finish_run(&id_clone, "failed", 0.0, 0, 0, 0);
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
            let db = Db::init(&dir.join("telemetry.db"))?;
            app.manage(AppState {
                db: Arc::new(db),
                app_data_dir: dir,
                active_runs: Arc::new(Mutex::new(HashMap::new())),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_skills,
            get_usage_summary,
            get_recent_runs,
            get_agy_quota,
            start_run,
            cancel_run
        ])
        .run(tauri::generate_context!())
        .expect("error running CClutch Break");
}
