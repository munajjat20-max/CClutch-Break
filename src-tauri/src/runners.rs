use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::oneshot;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunEvent {
    Chunk {
        run_id: String,
        text: String,
    },
    Meta {
        run_id: String,
        raw: Value,
    },
    Done {
        run_id: String,
        duration_sec: f64,
        in_tok: i64,
        out_tok: i64,
        think_tok: i64,
        tok_per_sec: f64,
    },
    Cancelled {
        run_id: String,
        duration_sec: f64,
    },
    Error {
        run_id: String,
        message: String,
    },
}

pub struct RunMetrics {
    pub duration_sec: f64,
    pub in_tok: i64,
    pub out_tok: i64,
    pub think_tok: i64,
    pub cancelled: bool,
}

fn build_cli_command(program: &str, args: &[&str], cwd: &Path) -> Command {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(program).args(args);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(program);
        c.args(args);
        c
    };
    cmd.current_dir(cwd)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    cmd
}

fn extract_stream_text(json: &Value) -> Option<String> {
    // Handle common NDJSON fields from Claude Code and Antigravity CLI
    if let Some(s) = json.get("delta").and_then(|d| d.get("text")).and_then(|v| v.as_str()) {
        return Some(s.to_string());
    }
    if let Some(s) = json.get("result").and_then(|v| v.as_str()) {
        return Some(s.to_string());
    }
    if let Some(arr) = json
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_array())
    {
        let joined: String = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("");
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

pub async fn run_cli_stream(
    app: &AppHandle,
    run_id: &str,
    backend: &str,
    binary: &str,
    model: &str,
    prompt: &str,
    cwd: &Path,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let start = Instant::now();
    let mut args: Vec<&str> = match backend {
        "claude" => vec!["-p", prompt, "--output-format", "stream-json", "--verbose"],
        "agy" => vec!["-p", prompt, "--output-format", "stream-json"],
        _ => return Err(format!("Unsupported CLI backend: {backend}")),
    };
    if !model.trim().is_empty() && model.trim() != "default" {
        args.push("--model");
        args.push(model.trim());
    }

    let mut child = build_cli_command(binary, &args, cwd)
        .spawn()
        .map_err(|e| format!("Failed to spawn '{binary}': {e}"))?;

    let stdout = child.stdout.take().ok_or("Missing child stdout")?;
    let mut lines = BufReader::new(stdout).lines();

    let (mut in_tok, mut out_tok, mut think_tok) = (0i64, 0i64, 0i64);

    loop {
        tokio::select! {
            _ = &mut cancel_rx => {
                let _ = child.kill().await;
                return Ok(RunMetrics {
                    duration_sec: start.elapsed().as_secs_f64(),
                    in_tok,
                    out_tok,
                    think_tok,
                    cancelled: true,
                });
            }
            line_res = lines.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
                        if let Ok(json) = serde_json::from_str::<Value>(&line) {
                            if let Some(u) = json.get("usage") {
                                in_tok = u.get("input_tokens").and_then(|v| v.as_i64()).unwrap_or(in_tok);
                                out_tok = u.get("output_tokens").and_then(|v| v.as_i64()).unwrap_or(out_tok);
                                think_tok = u.get("thinking_tokens").and_then(|v| v.as_i64()).unwrap_or(think_tok);
                            }
                            if let Some(text) = extract_stream_text(&json) {
                                let _ = app.emit("run-event", RunEvent::Chunk {
                                    run_id: run_id.into(),
                                    text,
                                });
                            } else {
                                let _ = app.emit("run-event", RunEvent::Meta {
                                    run_id: run_id.into(),
                                    raw: json,
                                });
                            }
                        } else if !line.trim().is_empty() {
                            let _ = app.emit("run-event", RunEvent::Chunk {
                                run_id: run_id.into(),
                                text: format!("{line}\n"),
                            });
                        }
                    }
                    Ok(None) => break,
                    Err(e) => return Err(format!("Stream read error: {e}")),
                }
            }
        }
    }

    let status = child.wait().await.map_err(|e| e.to_string())?;
    let duration_sec = start.elapsed().as_secs_f64();
    if !status.success() {
        return Err(format!("{backend} exited with status {status}"));
    }

    Ok(RunMetrics {
        duration_sec,
        in_tok,
        out_tok,
        think_tok,
        cancelled: false,
    })
}

pub async fn run_lm_studio_stream(
    app: &AppHandle,
    run_id: &str,
    base_url: &str,
    model: &str,
    system_prompt: &str,
    prompt: &str,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let start = Instant::now();
    let url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));
    let client = reqwest::Client::new();

    let resp = client
        .post(&url)
        .json(&serde_json::json!({
            "model": model,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": prompt }
            ]
        }))
        .send()
        .await
        .map_err(|e| format!("Local server unreachable at {url}: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Local server returned HTTP {}", resp.status()));
    }

    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    let (mut in_tok, mut out_tok) = (0i64, 0i64);

    loop {
        tokio::select! {
            _ = &mut cancel_rx => {
                return Ok(RunMetrics {
                    duration_sec: start.elapsed().as_secs_f64(),
                    in_tok,
                    out_tok,
                    think_tok: 0,
                    cancelled: true,
                });
            }
            item = stream.next() => {
                match item {
                    Some(Ok(bytes)) => {
                        buffer.push_str(&String::from_utf8_lossy(&bytes));
                        while let Some(pos) = buffer.find('\n') {
                            let line = buffer[..pos].trim().to_string();
                            buffer = buffer[pos + 1..].to_string();
                            if let Some(data) = line.strip_prefix("data: ") {
                                if data == "[DONE]" {
                                    break;
                                }
                                if let Ok(json) = serde_json::from_str::<Value>(data) {
                                    if let Some(delta) = json["choices"][0]["delta"]["content"].as_str() {
                                        let _ = app.emit("run-event", RunEvent::Chunk {
                                            run_id: run_id.into(),
                                            text: delta.to_string(),
                                        });
                                    }
                                    if let Some(u) = json.get("usage") {
                                        if let Some(p) = u.get("prompt_tokens").and_then(|v| v.as_i64()) {
                                            in_tok = p;
                                        }
                                        if let Some(c) = u.get("completion_tokens").and_then(|v| v.as_i64()) {
                                            out_tok = c;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(Err(e)) => return Err(format!("SSE error: {e}")),
                    None => break,
                }
            }
        }
    }

    Ok(RunMetrics {
        duration_sec: start.elapsed().as_secs_f64(),
        in_tok,
        out_tok,
        think_tok: 0,
        cancelled: false,
    })
}

pub async fn fetch_agy_quota(agy_binary: &str) -> Result<Value, String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let output = build_cli_command(agy_binary, &["usage", "--json"], &cwd)
        .output()
        .await
        .map_err(|e| format!("Failed to run '{agy_binary} usage --json': {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("agy usage failed: {stderr}"));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).map_err(|e| format!("Invalid JSON from agy usage: {e}"))
}
