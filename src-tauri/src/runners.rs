use futures_util::StreamExt;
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

#[derive(Debug, Serialize)]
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

pub fn validate_local_api_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Local API URL is invalid.".into());
    }
    let allowed = trimmed.starts_with("http://127.0.0.1")
        || trimmed.starts_with("http://localhost")
        || trimmed.starts_with("http://[::1]")
        || trimmed.starts_with("https://");
    if !allowed {
        return Err("Local API URL must use http://127.0.0.1, http://localhost, http://[::1], or https://.".into());
    }
    Ok(trimmed.to_string())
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
    prompt: &str,
    cwd: &Path,
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let binary = validate_binary_path("CLI binary", binary)?;
    let model = validate_model_slug(model)?;
    let effort = validate_effort(effort)?;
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
    if backend == "agy" && !effort.trim().is_empty() && effort.trim() != "auto" {
        args.push("--effort".into());
        args.push(effort.trim().to_string());
    }

    let mut child = spawn_cli(&binary, &args, cwd)?;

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
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    let start = Instant::now();
    let safe_base = validate_local_api_url(base_url)?;
    let safe_model = validate_model_slug(model)?;
    let url = format!("{safe_base}/v1/chat/completions");
    let client = reqwest::Client::new();

    let resp = client
        .post(&url)
        .json(&serde_json::json!({
            "model": safe_model,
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
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Local server error: {body}"));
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
                                    if let Some(delta) = json["choices"][0]["delta"]["content"].as_str() {
                                        if !delta.is_empty() {
                                            let _ = app.emit("run-event", RunEvent::Chunk {
                                                run_id: run_id.into(),
                                                text: delta.to_string(),
                                            });
                                        }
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
    mut cancel_rx: oneshot::Receiver<()>,
) -> Result<RunMetrics, String> {
    if api_key.trim().is_empty() {
        return Err("Gemini API key is empty. Add your local key under Settings.".into());
    }
    let start = Instant::now();
    let validated = validate_model_slug(model)?;
    if validated.contains('/') {
        return Err("Gemini API model slug cannot contain '/'.".into());
    }
    let slug = if validated == "default" {
        "gemini-2.5-flash".to_string()
    } else {
        validated
    };
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{slug}:streamGenerateContent?alt=sse"
    );
    let client = reqwest::Client::new();

    let mut payload = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": prompt }]
        }]
    });
    if !system_prompt.trim().is_empty() {
        payload["systemInstruction"] = serde_json::json!({
            "parts": [{ "text": system_prompt }]
        });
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
        return Err(format!("Gemini API HTTP {status}: {body}"));
    }

    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    let (mut in_tok, mut out_tok, mut think_tok, mut cache_tok) = (0i64, 0i64, 0i64, 0i64);

    loop {
        tokio::select! {
            _ = &mut cancel_rx => {
                return Ok(RunMetrics {
                    duration_sec: start.elapsed().as_secs_f64(),
                    in_tok,
                    out_tok,
                    think_tok,
                    cache_tok,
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
                                                }
                                            }
                                        }
                                    }
                                    if let Some(u) = json.get("usageMetadata") {
                                        if let Some(v) = u.get("promptTokenCount").and_then(|v| v.as_i64()) {
                                            in_tok = v;
                                        }
                                        if let Some(v) = u.get("candidatesTokenCount").and_then(|v| v.as_i64()) {
                                            out_tok = v;
                                        }
                                        if let Some(v) = u.get("thoughtsTokenCount").and_then(|v| v.as_i64()) {
                                            think_tok = v;
                                        }
                                        if let Some(v) = u.get("cachedContentTokenCount").and_then(|v| v.as_i64()) {
                                            cache_tok = v;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(Err(e)) => return Err(format!("Gemini SSE error: {e}")),
                    None => break,
                }
            }
        }
    }

    Ok(RunMetrics {
        duration_sec: start.elapsed().as_secs_f64(),
        in_tok,
        out_tok,
        think_tok,
        cache_tok,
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
