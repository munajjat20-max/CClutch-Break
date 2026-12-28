use crate::mcp_client::McpSession;
use futures_util::StreamExt;
use std::collections::{BTreeMap, HashMap};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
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
    Step {
        run_id: String,
        label: String,
        detail: String,
        state: String,
    },
    Done {
        run_id: String,
        duration_sec: f64,
        in_tok: i64,
        out_tok: i64,
        think_tok: i64,
        cache_tok: i64,
        tok_per_sec: f64,
        conversation_id: String,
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
    pub cache_tok: i64,
    pub conversation_id: String,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeminiModelInfo {
    pub id: String,
    pub display_name: String,
    pub tier: String, // "free", "paid", or "legacy"
    pub input_token_limit: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HardwareStats {
    pub gpu_name: String,
    pub vram_used_mb: i64,
    pub vram_total_mb: i64,
    pub gpu_util_pct: i64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
}


pub fn validate_binary_path(label: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 260 {
        return Err(format!("{label} is empty or too long."));
    }
    let forbidden = ['&', '|', '<', '>', '^', '%', ';', '"', '\'', '`', '$', '(', ')', '!', '\r', '\n', '\0'];
    if trimmed.chars().any(|c| forbidden.contains(&c)) {
        return Err(format!("{label} contains disallowed shell characters."));
    }
    Ok(trimmed.to_string())
}

pub fn validate_model_slug(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("default".into());
    }
    if trimmed.len() > 128
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
    {
        return Err(format!("Invalid model slug '{trimmed}'."));
    }
    Ok(trimmed.to_string())
}

pub fn validate_effort(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    match trimmed {
        "" | "auto" => Ok("auto".into()),
        "low" | "medium" | "high" | "xhigh" | "max" => Ok(trimmed.to_string()),
        _ => Err(format!("Invalid effort level '{trimmed}'.")),
    }
}

pub fn validate_agy_mode(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    match trimmed {
        "" | "default" => Ok("default".into()),
        "auto" | "accept-edits" | "plan" | "bypass" => Ok(trimmed.to_string()),
        _ => Err(format!("Invalid Antigravity mode '{trimmed}'.")),
    }
}

pub fn validate_local_api_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '@' | '&' | '|' | '<' | '>' | '^' | '%' | '"' | '\'' | '`' | ';')
        })
    {
        return Err("Local API URL is invalid.".into());
    }
    let has_host_boundary = |prefix: &str| -> bool {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            rest.is_empty() || rest.starts_with(':') || rest.starts_with('/')
        } else {
            false
        }
    };
    let allowed = has_host_boundary("http://127.0.0.1")
        || has_host_boundary("http://localhost")
        || has_host_boundary("http://[::1]")
        || trimmed.starts_with("https://");
    if !allowed {
        return Err("Local API URL must use http://127.0.0.1, http://localhost, http://[::1], or https://.".into());
    }
    Ok(trimmed.to_string())
}

/// Rejects arguments containing Windows `cmd.exe` metacharacters before using a `cmd /C` shim fallback.
pub fn validate_args_for_cmd_shim(label: &str, args: &[String]) -> Result<(), String> {
    let forbidden = ['&', '|', '<', '>', '^', '%', '!', '\r', '\n', '\0'];
    for arg in args {
        if arg.chars().any(|c| forbidden.contains(&c)) {
            return Err(format!(
                "{label} contains characters that are unsafe for Windows cmd.exe shim execution."
            ));
        }
    }
    Ok(())
}

pub fn make_command(program: &str, args: &[String], cwd: &Path, use_cmd_shim: bool) -> Command {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = if use_cmd_shim {
            let mut sh = Command::new("cmd");
            sh.arg("/C").arg(program).args(args);
            sh
        } else {
            let mut direct = Command::new(program);
            direct.args(args);
            direct
        };
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let _ = use_cmd_shim;
        let mut c = Command::new(program);
        c.args(args);
        c
    };

    cmd.current_dir(cwd)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    cmd
}

/// Spawns a CLI binary directly first; on Windows falls back to `cmd /C` for `.cmd`/`.bat` shims.
pub fn spawn_cli(program: &str, args: &[String], cwd: &Path) -> Result<Child, String> {
    match make_command(program, args, cwd, false).spawn() {
        Ok(child) => Ok(child),
        Err(first_err) => {
            #[cfg(windows)]
            {
                validate_args_for_cmd_shim(program, args)?;
                make_command(program, args, cwd, true)
                    .spawn()
                    .map_err(|e| format!("Failed to spawn '{program}': {first_err} (cmd fallback: {e})"))
            }
            #[cfg(not(windows))]
            {
                Err(format!("Failed to spawn '{program}': {first_err}"))
            }
        }
    }
}

pub fn spawn_cli_with_env(
    program: &str,
    args: &[String],
    cwd: &Path,
    extra_env: &HashMap<String, String>,
) -> Result<Child, String> {
    let attempt = |use_shim: bool| {
        let mut cmd = make_command(program, args, cwd, use_shim);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.spawn()
    };
    match attempt(false) {
        Ok(child) => Ok(child),
        Err(first_err) => {
            #[cfg(windows)]
            {
                validate_args_for_cmd_shim(program, args)?;
                attempt(true).map_err(|e| {
                    format!("Failed to spawn '{program}': {first_err} (cmd fallback: {e})")
                })
            }
            #[cfg(not(windows))]
            {
                Err(format!("Failed to spawn '{program}': {first_err}"))
            }
        }
    }
}

pub async fn run_cli_capture(program: &str, args: &[String], cwd: &Path) -> Result<String, String> {
    let mut child = spawn_cli(program, args, cwd)?;
    drop(child.stdin.take());
    let output = child.wait_with_output().await.map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = if !stderr.trim().is_empty() { stderr } else { stdout };
        return Err(format!("{program} exited with {}: {}", output.status, msg.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn read_usage(u: &Value, in_tok: &mut i64, out_tok: &mut i64, think_tok: &mut i64, cache_tok: &mut i64) {
    if let Some(v) = u.get("input_tokens").and_then(|v| v.as_i64()) {
        *in_tok = v;
    }
    if let Some(v) = u.get("output_tokens").and_then(|v| v.as_i64()) {
        *out_tok = v;
    }
    if let Some(v) = u.get("thinking_tokens").and_then(|v| v.as_i64()) {
        *think_tok = v;
    }
    if let Some(v) = u
        .get("cache_read_tokens")
        .or_else(|| u.get("cache_read_input_tokens"))
        .and_then(|v| v.as_i64())
    {
        *cache_tok = v;
    }
}

fn parse_agy_event(
    app: &AppHandle,
    run_id: &str,
    json: &Value,
    streamed_any: &mut bool,
    in_tok: &mut i64,
    out_tok: &mut i64,
    think_tok: &mut i64,
    cache_tok: &mut i64,
    conversation_id: &mut String,
) -> Option<String> {
    let event = json.get("event").and_then(|v| v.as_str()).unwrap_or("");
    match event {
        "init" => {
            if let Some(cid) = json
                .get("init")
                .and_then(|i| i.get("conversation_id"))
                .and_then(|v| v.as_str())
            {
                *conversation_id = cid.to_string();
            }
            let _ = app.emit(
                "run-event",
                RunEvent::Step {
                    run_id: run_id.into(),
                    label: "init".into(),
                    detail: "Session started".into(),
                    state: "DONE".into(),
                },
            );
        }
        "step_update" => {
            if let Some(su) = json.get("step_update") {
                if let Some(delta) = su.get("text_delta").and_then(|v| v.as_str()) {
                    if !delta.is_empty() {
                        *streamed_any = true;
                        let _ = app.emit(
                            "run-event",
                            RunEvent::Chunk {
                                run_id: run_id.into(),
                                text: delta.to_string(),
                            },
                        );
                    }
                } else {
                    let step_type = su.get("step_type").and_then(|v| v.as_str()).unwrap_or("step");
                    let state = su.get("state").and_then(|v| v.as_str()).unwrap_or("ACTIVE");
                    let detail = su
                        .get("tool_name")
                        .or_else(|| su.get("title"))
                        .or_else(|| su.get("summary"))
                        .or_else(|| su.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if step_type != "user_input" {
                        let _ = app.emit(
                            "run-event",
                            RunEvent::Step {
                                run_id: run_id.into(),
                                label: step_type.to_string(),
                                detail,
                                state: state.to_string(),
                            },
                        );
                    }
                }
            }
        }
        "result" => {
            if let Some(res) = json.get("result") {
                if let Some(cid) = res.get("conversation_id").and_then(|v| v.as_str()) {
                    *conversation_id = cid.to_string();
                }
                if let Some(u) = res.get("usage") {
                    read_usage(u, in_tok, out_tok, think_tok, cache_tok);
                }
                if !*streamed_any {
                    if let Some(resp) = res.get("response").and_then(|v| v.as_str()) {
                        if !resp.is_empty() {
                            *streamed_any = true;
                            let _ = app.emit(
                                "run-event",
                                RunEvent::Chunk {
                                    run_id: run_id.into(),
                                    text: resp.to_string(),
                                },
                            );
                        }
                    }
                }
                if let Some(err) = res.get("error").and_then(|v| v.as_str()) {
                    if !err.trim().is_empty() {
                        return Some(err.to_string());
                    }
                }
            }
        }
        _ => {
            if let Some(u) = json.get("usage") {
                read_usage(u, in_tok, out_tok, think_tok, cache_tok);
            }
        }
    }
    None
}

fn parse_claude_event(
    app: &AppHandle,
    run_id: &str,
    json: &Value,
    streamed_any: &mut bool,
    in_tok: &mut i64,
    out_tok: &mut i64,
    think_tok: &mut i64,
    cache_tok: &mut i64,
    conversation_id: &mut String,
) {
    let ev_type = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(sid) = json.get("session_id").and_then(|v| v.as_str()) {
        *conversation_id = sid.to_string();
    }

    match ev_type {
        "stream_event" => {
            if let Some(inner) = json.get("event") {
                parse_claude_event(
                    app,
                    run_id,
                    inner,
                    streamed_any,
                    in_tok,
                    out_tok,
                    think_tok,
                    cache_tok,
                    conversation_id,
                );
            }
        }
        "content_block_delta" => {
            if let Some(text) = json
                .get("delta")
                .and_then(|d| d.get("text"))
                .and_then(|v| v.as_str())
            {
                if !text.is_empty() {
                    *streamed_any = true;
                    let _ = app.emit(
                        "run-event",
                        RunEvent::Chunk {
                            run_id: run_id.into(),
                            text: text.to_string(),
                        },
                    );
                }
            }
        }
        "assistant" => {
            if let Some(arr) = json
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                for item in arr {
                    let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if itype == "tool_use" {
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                        let _ = app.emit(
                            "run-event",
                            RunEvent::Step {
                                run_id: run_id.into(),
                                label: "tool".into(),
                                detail: name.to_string(),
                                state: "ACTIVE".into(),
                            },
                        );
                    } else if itype == "text" && !*streamed_any {
                        if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                            if !text.is_empty() {
                                *streamed_any = true;
                                let _ = app.emit(
                                    "run-event",
                                    RunEvent::Chunk {
                                        run_id: run_id.into(),
                                        text: text.to_string(),
                                    },
                                );
                            }
                        }
                    }
                }
            }
            if let Some(u) = json.get("message").and_then(|m| m.get("usage")) {
                read_usage(u, in_tok, out_tok, think_tok, cache_tok);
            }
        }
        "result" => {
            if let Some(u) = json.get("usage") {
                read_usage(u, in_tok, out_tok, think_tok, cache_tok);
            }
            if !*streamed_any {
                if let Some(res) = json.get("result").and_then(|v| v.as_str()) {
                    if !res.is_empty() {
                        *streamed_any = true;
                        let _ = app.emit(
                            "run-event",
                            RunEvent::Chunk {
                                run_id: run_id.into(),
                                text: res.to_string(),
                            },
                        );
                    }
                }
            }
        }
        _ => {
            if let Some(u) = json.get("usage") {
                read_usage(u, in_tok, out_tok, think_tok, cache_tok);
            }
        }
    }
}

pub async fn run_cli_stream(
    app: &AppHandle,
    run_id: &str,
    backend: &str,
    binary: &str,
    model: &str,
    effort: &str,
    agy_mode: &str,
    claude_mcp_config: Option<&Path>,
    extra_env: &HashMap<String, String>,
    prompt: &str,
    cwd: &Path,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let binary = validate_binary_path("CLI binary", binary)?;
    let model = validate_model_slug(model)?;
    let effort = validate_effort(effort)?;
    let agy_mode = validate_agy_mode(agy_mode)?;
    let start = Instant::now();
    let mut args: Vec<String> = match backend {
        "claude" => vec![
            "-p".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--include-partial-messages".into(),
        ],
        "agy" => vec![
            "--input-format".into(),
            "stream-json".into(),
            "--output-format".into(),
            "stream-json".into(),
        ],
        _ => return Err(format!("Unsupported CLI backend: {backend}")),
    };

    if !model.trim().is_empty() && model.trim() != "default" {
        args.push("--model".into());
        args.push(model.trim().to_string());
    }
    if backend == "agy" {
        if !effort.trim().is_empty() && effort.trim() != "auto" {
            args.push("--effort".into());
            args.push(effort.trim().to_string());
        }
        match agy_mode.as_str() {
            "auto" | "accept-edits" | "plan" => {
                args.push(format!("--mode={agy_mode}"));
            }
            "bypass" => {
                args.push("--dangerously-skip-permissions".into());
            }
            _ => {}
        }
    }
    if backend == "claude" {
        if let Some(mcp_path) = claude_mcp_config {
            args.push("--mcp-config".into());
            args.push(mcp_path.to_string_lossy().to_string());
        }
    }

    let mut child = spawn_cli_with_env(&binary, &args, cwd, extra_env)?;

    if let Some(mut stdin) = child.stdin.take() {
        let payload = if backend == "agy" {
            let line = serde_json::json!({
                "event": "user",
                "message": { "content": prompt }
            });
            format!("{line}\n")
        } else {
            prompt.to_string()
        };
        let _ = stdin.write_all(payload.as_bytes()).await;
        let _ = stdin.flush().await;
        drop(stdin);
    }

    let stdout = child.stdout.take().ok_or("Missing child stdout")?;
    let stderr = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(se) = stderr {
            let mut r = BufReader::new(se).lines();
            while let Ok(Some(line)) = r.next_line().await {
                if buf.len() < 4000 {
                    buf.push_str(&line);
                    buf.push('\n');
                }
            }
        }
        buf
    });

    let mut lines = BufReader::new(stdout).lines();
    let (mut in_tok, mut out_tok, mut think_tok, mut cache_tok) = (0i64, 0i64, 0i64, 0i64);
    let mut conversation_id = String::new();
    let mut streamed_any = false;
    let mut stream_err: Option<String> = None;

    loop {
        tokio::select! {
            _ = &mut cancel_rx => {
                let _ = child.kill().await;
                let _ = stderr_task.await;
                return Ok(RunMetrics {
                    duration_sec: start.elapsed().as_secs_f64(),
                    in_tok,
                    out_tok,
                    think_tok,
                    cache_tok,
                    conversation_id,
                    cancelled: true,
                });
            }
            line_res = lines.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
                        if let Ok(json) = serde_json::from_str::<Value>(&line) {
                            if backend == "agy" {
                                if let Some(err) = parse_agy_event(
                                    app,
                                    run_id,
                                    &json,
                                    &mut streamed_any,
                                    &mut in_tok,
                                    &mut out_tok,
                                    &mut think_tok,
                                    &mut cache_tok,
                                    &mut conversation_id,
                                ) {
                                    stream_err = Some(err);
                                }
                            } else {
                                parse_claude_event(
                                    app,
                                    run_id,
                                    &json,
                                    &mut streamed_any,
                                    &mut in_tok,
                                    &mut out_tok,
                                    &mut think_tok,
                                    &mut cache_tok,
                                    &mut conversation_id,
                                );
                            }
                        } else if !line.trim().is_empty() {
                            streamed_any = true;
                            let _ = app.emit(
                                "run-event",
                                RunEvent::Chunk {
                                    run_id: run_id.into(),
                                    text: format!("{line}\n"),
                                },
                            );
                        }
                    }
                    Ok(None) => break,
                    Err(e) => return Err(format!("Stream read error: {e}")),
                }
            }
        }
    }

    let status = child.wait().await.map_err(|e| e.to_string())?;
    let stderr_text = stderr_task.await.unwrap_or_default();
    let duration_sec = start.elapsed().as_secs_f64();

    if let Some(err) = stream_err {
        return Err(err);
    }
    if !status.success() {
        let extra = stderr_text.trim();
        if extra.is_empty() {
            return Err(format!("{backend} exited with status {status}"));
        }
        return Err(format!("{backend} exited with {status}: {extra}"));
    }

    Ok(RunMetrics {
        duration_sec,
        in_tok,
        out_tok,
        think_tok,
        cache_tok,
        conversation_id,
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
    mut mcp_session: Option<McpSession>,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let start = Instant::now();
    let safe_base = validate_local_api_url(base_url)?;
    let safe_model = validate_model_slug(model)?;
    let url = format!("{safe_base}/v1/chat/completions");
    let client = reqwest::Client::new();

    let mut messages: Vec<Value> = vec![
        serde_json::json!({ "role": "system", "content": system_prompt }),
        serde_json::json!({ "role": "user", "content": prompt }),
    ];

    let openai_tools = mcp_session
        .as_ref()
        .map(|s| s.openai_tools())
        .unwrap_or_default();

    let (mut total_in, mut total_out) = (0i64, 0i64);
    let max_turns = 8usize;

    for _turn in 0..max_turns {
        let mut payload = serde_json::json!({
            "model": safe_model,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": messages,
        });
        if !openai_tools.is_empty() {
            payload["tools"] = Value::Array(openai_tools.clone());
        }

        let resp = client
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Local server unreachable at {url}: {e}"))?;

        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            if let Some(s) = mcp_session.take() {
                s.close_all().await;
            }
            return Err(format!("Local server error: {body}"));
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let mut turn_text = String::new();
        let mut pending_calls: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
        let (mut turn_in, mut turn_out) = (0i64, 0i64);

        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    if let Some(s) = mcp_session.take() {
                        s.close_all().await;
                    }
                    return Ok(RunMetrics {
                        duration_sec: start.elapsed().as_secs_f64(),
                        in_tok: total_in + turn_in,
                        out_tok: total_out + turn_out,
                        think_tok: 0,
                        cache_tok: 0,
                        conversation_id: String::new(),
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
                                if let Some(data) = line.strip_prefix("data:") {
                                    let data = data.trim();
                                    if data == "[DONE]" {
                                        break;
                                    }
                                    if let Ok(json) = serde_json::from_str::<Value>(data) {
                                        let delta = &json["choices"][0]["delta"];
                                        if let Some(text) = delta["content"].as_str() {
                                            if !text.is_empty() {
                                                turn_text.push_str(text);
                                                let _ = app.emit("run-event", RunEvent::Chunk {
                                                    run_id: run_id.into(),
                                                    text: text.to_string(),
                                                });
                                            }
                                        }
                                        if let Some(tcs) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                                            for tc in tcs {
                                                let idx = tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                                                let entry = pending_calls.entry(idx).or_insert_with(|| {
                                                    (format!("call_{idx}"), String::new(), String::new())
                                                });
                                                if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                                                    if !id.is_empty() {
                                                        entry.0 = id.to_string();
                                                    }
                                                }
                                                if let Some(fn_obj) = tc.get("function") {
                                                    if let Some(name) = fn_obj.get("name").and_then(|v| v.as_str()) {
                                                        entry.1.push_str(name);
                                                    }
                                                    if let Some(args) = fn_obj.get("arguments").and_then(|v| v.as_str()) {
                                                        entry.2.push_str(args);
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(u) = json.get("usage") {
                                            if let Some(p) = u.get("prompt_tokens").and_then(|v| v.as_i64()) {
                                                turn_in = p;
                                            }
                                            if let Some(c) = u.get("completion_tokens").and_then(|v| v.as_i64()) {
                                                turn_out = c;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Some(Err(e)) => {
                            if let Some(s) = mcp_session.take() {
                                s.close_all().await;
                            }
                            return Err(format!("SSE error: {e}"));
                        }
                        None => break,
                    }
                }
            }
        }

        total_in += turn_in;
        total_out += turn_out;

        if pending_calls.is_empty() || mcp_session.is_none() {
            break;
        }

        let tool_calls_json: Vec<Value> = pending_calls
            .values()
            .map(|(id, name, args)| {
                serde_json::json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": args }
                })
            })
            .collect();

        messages.push(serde_json::json!({
            "role": "assistant",
            "content": if turn_text.is_empty() { Value::Null } else { Value::String(turn_text) },
            "tool_calls": tool_calls_json
        }));

        if let Some(session) = mcp_session.as_mut() {
            for (call_id, name, raw_args) in pending_calls.values() {
                let _ = app.emit(
                    "run-event",
                    RunEvent::Step {
                        run_id: run_id.into(),
                        label: "mcp".into(),
                        detail: name.clone(),
                        state: "ACTIVE".into(),
                    },
                );
                let parsed_args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| serde_json::json!({}));
                let result_text = session.call_exposed_tool(name, parsed_args).await;
                let _ = app.emit(
                    "run-event",
                    RunEvent::Step {
                        run_id: run_id.into(),
                        label: "mcp".into(),
                        detail: format!("{name} (done)"),
                        state: "DONE".into(),
                    },
                );
                messages.push(serde_json::json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": result_text
                }));
            }
        }
    }

    if let Some(s) = mcp_session.take() {
        s.close_all().await;
    }

    Ok(RunMetrics {
        duration_sec: start.elapsed().as_secs_f64(),
        in_tok: total_in,
        out_tok: total_out,
        think_tok: 0,
        cache_tok: 0,
        conversation_id: String::new(),
        cancelled: false,
    })
}

pub async fn run_gemini_api_stream(
    app: &AppHandle,
    run_id: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    prompt: &str,
    mut mcp_session: Option<McpSession>,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    if api_key.trim().is_empty() {
        if let Some(s) = mcp_session.take() {
            s.close_all().await;
        }
        return Err("Gemini API key is empty. Add your local key under Settings.".into());
    }
    let start = Instant::now();
    let validated = validate_model_slug(model)?;
    if validated.contains('/') {
        if let Some(s) = mcp_session.take() {
            s.close_all().await;
        }
        return Err("Gemini API model slug cannot contain '/'.".into());
    }
    let slug = if validated == "default" {
        "gemini-helium".to_string()
    } else {
        validated
    };
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{slug}:streamGenerateContent?alt=sse"
    );
    let client = reqwest::Client::new();

    let mut contents: Vec<Value> = vec![serde_json::json!({
        "role": "user",
        "parts": [{ "text": prompt }]
    })];

    let func_decls = mcp_session
        .as_ref()
        .map(|s| s.gemini_function_declarations())
        .unwrap_or_default();

    let (mut total_in, mut total_out, mut total_think, mut total_cache) = (0i64, 0i64, 0i64, 0i64);
    let max_turns = 8usize;

    for _turn in 0..max_turns {
        let mut payload = serde_json::json!({ "contents": contents });
        if !system_prompt.trim().is_empty() {
            payload["systemInstruction"] = serde_json::json!({
                "parts": [{ "text": system_prompt }]
            });
        }
        if !func_decls.is_empty() {
            payload["tools"] = serde_json::json!([{
                "functionDeclarations": func_decls
            }]);
        }

        let resp = client
            .post(&url)
            .header("x-goog-api-key", api_key.trim())
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gemini API request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if let Some(s) = mcp_session.take() {
                s.close_all().await;
            }
            return Err(format!("Gemini API HTTP {status}: {body}"));
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let (mut turn_in, mut turn_out, mut turn_think, mut turn_cache) = (0i64, 0i64, 0i64, 0i64);
        let mut model_parts: Vec<Value> = Vec::new();
        let mut function_calls: Vec<(Option<String>, String, Value)> = Vec::new();

        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    if let Some(s) = mcp_session.take() {
                        s.close_all().await;
                    }
                    return Ok(RunMetrics {
                        duration_sec: start.elapsed().as_secs_f64(),
                        in_tok: total_in + turn_in,
                        out_tok: total_out + turn_out,
                        think_tok: total_think + turn_think,
                        cache_tok: total_cache + turn_cache,
                        conversation_id: String::new(),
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
                                if let Some(data) = line.strip_prefix("data:") {
                                    let data = data.trim();
                                    if let Ok(json) = serde_json::from_str::<Value>(data) {
                                        if let Some(parts) = json["candidates"][0]["content"]["parts"].as_array() {
                                            for part in parts {
                                                if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                                                    if !text.is_empty() {
                                                        let _ = app.emit("run-event", RunEvent::Chunk {
                                                            run_id: run_id.into(),
                                                            text: text.to_string(),
                                                        });
                                                        model_parts.push(part.clone());
                                                    }
                                                } else if let Some(fc) = part.get("functionCall") {
                                                    let name = fc.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                    let args = fc.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
                                                    let call_id = fc.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
                                                    if !name.is_empty() {
                                                        // Preserve exact part (including thoughtSignature if present)
                                                        model_parts.push(part.clone());
                                                        function_calls.push((call_id, name, args));
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(u) = json.get("usageMetadata") {
                                            if let Some(v) = u.get("promptTokenCount").and_then(|v| v.as_i64()) {
                                                turn_in = v;
                                            }
                                            if let Some(v) = u.get("candidatesTokenCount").and_then(|v| v.as_i64()) {
                                                turn_out = v;
                                            }
                                            if let Some(v) = u.get("thoughtsTokenCount").and_then(|v| v.as_i64()) {
                                                turn_think = v;
                                            }
                                            if let Some(v) = u.get("cachedContentTokenCount").and_then(|v| v.as_i64()) {
                                                turn_cache = v;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Some(Err(e)) => {
                            if let Some(s) = mcp_session.take() {
                                s.close_all().await;
                            }
                            return Err(format!("Gemini SSE error: {e}"));
                        }
                        None => break,
                    }
                }
            }
        }

        total_in += turn_in;
        total_out += turn_out;
        total_think += turn_think;
        total_cache += turn_cache;

        if function_calls.is_empty() || mcp_session.is_none() {
            break;
        }

        contents.push(serde_json::json!({
            "role": "model",
            "parts": model_parts
        }));

        let mut response_parts: Vec<Value> = Vec::new();
        if let Some(session) = mcp_session.as_mut() {
            for (call_id, name, args) in function_calls {
                let _ = app.emit(
                    "run-event",
                    RunEvent::Step {
                        run_id: run_id.into(),
                        label: "mcp".into(),
                        detail: name.clone(),
                        state: "ACTIVE".into(),
                    },
                );
                let result_text = session.call_exposed_tool(&name, args).await;
                let _ = app.emit(
                    "run-event",
                    RunEvent::Step {
                        run_id: run_id.into(),
                        label: "mcp".into(),
                        detail: format!("{name} (done)"),
                        state: "DONE".into(),
                    },
                );
                let mut fr = serde_json::json!({
                    "name": name,
                    "response": { "result": result_text }
                });
                if let Some(id) = call_id {
                    fr["id"] = Value::String(id);
                }
                response_parts.push(serde_json::json!({ "functionResponse": fr }));
            }
        }

        contents.push(serde_json::json!({
            "role": "user",
            "parts": response_parts
        }));
    }

    if let Some(s) = mcp_session.take() {
        s.close_all().await;
    }

    Ok(RunMetrics {
        duration_sec: start.elapsed().as_secs_f64(),
        in_tok: total_in,
        out_tok: total_out,
        think_tok: total_think,
        cache_tok: total_cache,
        conversation_id: String::new(),
        cancelled: false,
    })
}

pub async fn fetch_agy_quota(agy_binary: &str) -> Result<Value, String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let safe_bin = validate_binary_path("Antigravity binary", agy_binary)?;
    let args = vec!["usage".into(), "--json".into()];
    let stdout = run_cli_capture(&safe_bin, &args, &cwd).await?;
    serde_json::from_str(&stdout).map_err(|e| format!("Invalid JSON from agy usage: {e}"))
}

pub async fn list_agy_models(agy_binary: &str) -> Result<Vec<String>, String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let safe_bin = validate_binary_path("Antigravity binary", agy_binary)?;
    let args = vec!["models".into()];
    let stdout = run_cli_capture(&safe_bin, &args, &cwd).await?;
    let mut slugs: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("MODEL")
            || trimmed.starts_with("---")
            || trimmed.starts_with("Available")
        {
            continue;
        }
        if let Some(first) = trimmed.split_whitespace().next() {
            let clean = first.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.');
            if (clean.contains("gemini") || clean.contains("claude") || clean.contains("gpt") || clean.contains('-'))
                && clean.len() >= 4
                && !slugs.contains(&clean.to_string())
            {
                slugs.push(clean.to_string());
            }
        }
    }
    Ok(slugs)
}

pub async fn list_local_models(base_url: &str) -> Result<Vec<String>, String> {
    let safe_base = validate_local_api_url(base_url)?;
    let url = format!("{safe_base}/v1/models");
    let resp = reqwest::get(&url)
        .await
        .map_err(|e| format!("Local server unreachable at {url}: {e}"))?;
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut models = Vec::new();
    if let Some(arr) = body.get("data").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                models.push(id.to_string());
            }
        }
    }
    Ok(models)
}

fn classify_gemini_api_tier(id: &str) -> &'static str {
    let m = id.to_lowercase();
    if m.starts_with("gemini-2.")
        || m.starts_with("gemini-1.")
        || m.starts_with("gemini-4-argon")
    {
        return "legacy";
    }
    if m.starts_with("gemini-helium")
        || m.starts_with("gemini-4-hydrogen")
        || m.starts_with("gemini-3.8-flash")
        || m.starts_with("gemini-3.6-flash")
        || m.starts_with("gemini-3.5-flash-lite")
        || m.starts_with("gemini-3.1-flash-lite")
        || m.starts_with("gemini-3-flash")
        || m.starts_with("gemma-")
    {
        return "free";
    }
    "paid"
}

fn is_text_chat_gemini_model(id: &str) -> bool {
    let m = id.to_lowercase();
    let excluded = [
        "tts",
        "image",
        "imagen",
        "veo",
        "lyria",
        "live",
        "audio",
        "embed",
        "aqa",
        "robotics",
        "deep-research",
        "computer-use",
        "nano-banana",
        "omni",
    ];
    !excluded.iter().any(|kw| m.contains(kw))
}

pub async fn list_gemini_models(api_key: &str) -> Result<Vec<GeminiModelInfo>, String> {
    if api_key.trim().is_empty() {
        return Err("Add your Gemini API key in Settings first.".into());
    }
    let client = reqwest::Client::new();
    let resp = client
        .get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=100")
        .header("x-goog-api-key", api_key.trim())
        .send()
        .await
        .map_err(|e| format!("Failed to reach Gemini API: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Gemini API HTTP {status}: {body}"));
    }

    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut models = Vec::new();
    if let Some(arr) = body.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            let supports_gen = item
                .get("supportedGenerationMethods")
                .and_then(|v| v.as_array())
                .map(|methods| {
                    methods
                        .iter()
                        .any(|m| m.as_str() == Some("generateContent"))
                })
                .unwrap_or(false);
            if !supports_gen {
                continue;
            }
            let Some(raw_name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let id = raw_name.strip_prefix("models/").unwrap_or(raw_name).to_string();
            if !is_text_chat_gemini_model(&id) {
                continue;
            }
            let display_name = item
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let input_token_limit = item
                .get("inputTokenLimit")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let tier = classify_gemini_api_tier(&id).to_string();
            models.push(GeminiModelInfo {
                id,
                display_name,
                tier,
                input_token_limit,
            });
        }
    }

    // Sort: Free Tier first, then Paid, then Legacy; alphabetical within each group
    models.sort_by(|a, b| {
        let rank = |t: &str| match t {
            "free" => 0,
            "paid" => 1,
            _ => 2,
        };
        rank(&a.tier).cmp(&rank(&b.tier)).then_with(|| a.id.cmp(&b.id))
    });

    Ok(models)
}

pub async fn read_hardware_stats() -> HardwareStats {
    let mut stats = HardwareStats {
        gpu_name: String::new(),
        vram_used_mb: 0,
        vram_total_mb: 0,
        gpu_util_pct: 0,
        ram_used_gb: 0.0,
        ram_total_gb: 0.0,
    };

    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let gpu_args = vec![
        "--query-gpu=name,memory.used,memory.total,utilization.gpu".into(),
        "--format=csv,noheader,nounits".into(),
    ];
    if let Ok(out) = run_cli_capture("nvidia-smi", &gpu_args, &cwd).await {
        if let Some(line) = out.lines().next() {
            let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
            if parts.len() >= 4 {
                stats.gpu_name = parts[0].to_string();
                stats.vram_used_mb = parts[1].parse().unwrap_or(0);
                stats.vram_total_mb = parts[2].parse().unwrap_or(0);
                stats.gpu_util_pct = parts[3].parse().unwrap_or(0);
            }
        }
    }

    #[cfg(windows)]
    {
        let ps_args = vec![
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            "$os = Get-CimInstance Win32_OperatingSystem; Write-Output ($os.TotalVisibleMemorySize.ToString() + ',' + $os.FreePhysicalMemory.ToString())".into(),
        ];
        if let Ok(out) = run_cli_capture("powershell", &ps_args, &cwd).await {
            if let Some(line) = out.lines().find(|l| l.contains(',')) {
                let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                if parts.len() >= 2 {
                    let total_kb: f64 = parts[0].parse().unwrap_or(0.0);
                    let free_kb: f64 = parts[1].parse().unwrap_or(0.0);
                    if total_kb > 0.0 {
                        stats.ram_total_gb = total_kb / 1_048_576.0;
                        stats.ram_used_gb = (total_kb - free_kb) / 1_048_576.0;
                    }
                }
            }
        }
    }

    stats
}
