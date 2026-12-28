use crate::runners::{make_command, validate_args_for_cmd_shim, validate_binary_path};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::time::timeout;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub description: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub enabled_by_default: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            command: String::new(),
            args: Vec::new(),
            env: HashMap::new(),
            enabled_by_default: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolSpec {
    pub server_id: String,
    pub exposed_name: String,
    pub original_name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpTestResult {
    pub server_id: String,
    pub ok: bool,
    pub tool_count: usize,
    pub tool_names: Vec<String>,
    pub error: Option<String>,
}

pub fn servers_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("mcp_servers.json")
}

pub fn is_valid_server_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 48 {
        return false;
    }
    if id.starts_with('-') || id.ends_with('-') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn validate_server_config(cfg: &McpServerConfig) -> Result<(), String> {
    if !is_valid_server_id(&cfg.id) {
        return Err(
            "Server ID must be 1–48 lowercase letters, numbers, hyphens, or underscores.".into(),
        );
    }
    validate_binary_path("MCP server command", &cfg.command)?;
    for arg in &cfg.args {
        if arg.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
            return Err("MCP server args cannot contain newline or null characters.".into());
        }
    }
    for (k, v) in &cfg.env {
        if k.trim().is_empty()
            || k.chars().any(|c| c == '=' || c == '\r' || c == '\n' || c == '\0')
            || v.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
        {
            return Err(format!("Invalid environment variable entry '{k}'."));
        }
    }
    Ok(())
}

pub fn load_mcp_servers(app_data_dir: &Path) -> Vec<McpServerConfig> {
    fs::read_to_string(servers_path(app_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<McpServerConfig>>(&s).ok())
        .unwrap_or_default()
}

pub fn save_mcp_servers(app_data_dir: &Path, servers: &[McpServerConfig]) -> Result<(), String> {
    for s in servers {
        validate_server_config(s)?;
    }
    let json = serde_json::to_string_pretty(servers).map_err(|e| e.to_string())?;
    fs::write(servers_path(app_data_dir), json).map_err(|e| e.to_string())
}

fn build_mcp_servers_map(servers: &[McpServerConfig]) -> Value {
    let mut map = Map::new();
    for s in servers {
        let mut entry = Map::new();
        entry.insert("command".into(), json!(s.command));
        entry.insert("args".into(), json!(s.args));
        if !s.env.is_empty() {
            entry.insert("env".into(), json!(s.env));
        }
        map.insert(s.id.clone(), Value::Object(entry));
    }
    json!({ "mcpServers": Value::Object(map) })
}

/// Syncs active MCP servers into `<project>/.agents/mcp_config.json` for Antigravity CLI (`agy`).
/// Merges cleanly with any existing user-defined entries not managed by CClutch Break.
pub fn sync_workspace_agy_mcp(project_dir: &Path, active: &[McpServerConfig]) -> Result<(), String> {
    let agents_dir = project_dir.join(".agents");
    fs::create_dir_all(&agents_dir).map_err(|e| e.to_string())?;
    let cfg_path = agents_dir.join("mcp_config.json");

    let mut root: Value = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "mcpServers": {} }));

    if !root.get("mcpServers").map(|v| v.is_object()).unwrap_or(false) {
        root["mcpServers"] = json!({});
    }

    if let Some(map) = root["mcpServers"].as_object_mut() {
        for s in active {
            let mut entry = Map::new();
            entry.insert("command".into(), json!(s.command));
            entry.insert("args".into(), json!(s.args));
            if !s.env.is_empty() {
                entry.insert("env".into(), json!(s.env));
            }
            map.insert(s.id.clone(), Value::Object(entry));
        }
    }

    let formatted = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    fs::write(&cfg_path, formatted).map_err(|e| e.to_string())
}

/// Writes an isolated JSON config inside app_data_dir for `claude --mcp-config <path>`.
pub fn write_claude_mcp_config(
    app_data_dir: &Path,
    active: &[McpServerConfig],
) -> Result<PathBuf, String> {
    let path = app_data_dir.join("active_claude_mcp.json");
    let content = serde_json::to_string_pretty(&build_mcp_servers_map(active))
        .map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path)
}

fn sanitize_tool_ident(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

/// Recursively strips JSON Schema fields rejected by Gemini `v1beta` `functionDeclarations.parameters`.
pub fn sanitize_schema_for_gemini(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                match k.as_str() {
                    "$schema"
                    | "$id"
                    | "$defs"
                    | "definitions"
                    | "additionalProperties"
                    | "default"
                    | "title"
                    | "examples"
                    | "exclusiveMinimum"
                    | "exclusiveMaximum"
                    | "const" => continue,
                    "type" => {
                        if let Some(arr) = v.as_array() {
                            let first_non_null = arr
                                .iter()
                                .filter_map(|x| x.as_str())
                                .find(|t| *t != "null")
                                .unwrap_or("string");
                            out.insert("type".into(), json!(first_non_null));
                        } else {
                            out.insert("type".into(), v.clone());
                        }
                    }
                    "properties" => {
                        if let Some(props) = v.as_object() {
                            let mut clean_props = Map::new();
                            for (pk, pv) in props {
                                clean_props.insert(pk.clone(), sanitize_schema_for_gemini(pv));
                            }
                            out.insert("properties".into(), Value::Object(clean_props));
                        }
                    }
                    "items" => {
                        out.insert("items".into(), sanitize_schema_for_gemini(v));
                    }
                    "anyOf" | "oneOf" => {
                        if let Some(arr) = v.as_array() {
                            if let Some(first) = arr.iter().find(|x| {
                                x.get("type").and_then(|t| t.as_str()) != Some("null")
                            }) {
                                if let Value::Object(inner) = sanitize_schema_for_gemini(first) {
                                    for (ik, iv) in inner {
                                        out.entry(ik).or_insert(iv);
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        out.insert(k.clone(), sanitize_schema_for_gemini(v));
                    }
                }
            }
            if !out.contains_key("type") && out.contains_key("properties") {
                out.insert("type".into(), json!("object"));
            }
            if out.is_empty() {
                return json!({ "type": "object" });
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_schema_for_gemini).collect()),
        other => other.clone(),
    }
}

/// Active stdio JSON-RPC 2.0 connection to a single local MCP server process.
pub struct StdioMcpConnection {
    pub server_id: String,
    child: Child,
    stdin: ChildStdin,
    stdout_lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl StdioMcpConnection {
    pub async fn connect(cfg: &McpServerConfig, cwd: &Path, extra_env: &HashMap<String, String>) -> Result<Self, String> {
        validate_server_config(cfg)?;

        let spawn_attempt = |use_shim: bool| {
            let mut cmd = make_command(&cfg.command, &cfg.args, cwd, use_shim);
            for (k, v) in extra_env {
                cmd.env(k, v);
            }
            for (k, v) in &cfg.env {
                cmd.env(k, v);
            }
            cmd.spawn()
        };

        let mut child = match spawn_attempt(false) {
            Ok(c) => c,
            Err(first_err) => {
                #[cfg(windows)]
                {
                    validate_args_for_cmd_shim(&cfg.id, &cfg.args)?;
                    spawn_attempt(true).map_err(|e| {
                        format!(
                            "Failed to start MCP server '{}' ({}): {} (cmd fallback: {})",
                            cfg.id, cfg.command, first_err, e
                        )
                    })?
                }
                #[cfg(not(windows))]
                {
                    return Err(format!(
                        "Failed to start MCP server '{}' ({}): {}",
                        cfg.id, cfg.command, first_err
                    ));
                }
            }
        };

        let stdin = child.stdin.take().ok_or("MCP server stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("MCP server stdout unavailable")?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut r = BufReader::new(stderr).lines();
                while let Ok(Some(_)) = r.next_line().await {}
            });
        }

        let mut conn = Self {
            server_id: cfg.id.clone(),
            child,
            stdin,
            stdout_lines: BufReader::new(stdout).lines(),
            next_id: 1,
        };

        // MCP JSON-RPC 2.0 initialize handshake
        let _init_resp = conn
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {
                        "name": "cclutch-break",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
                Duration::from_secs(20),
            )
            .await?;

        conn.notify("notifications/initialized", json!({})).await?;
        Ok(conn)
    }

    async fn send_line(&mut self, msg: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("MCP '{}' write error: {e}", self.server_id))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("MCP '{}' flush error: {e}", self.server_id))
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send_line(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        }))
        .await
    }

    async fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
        let req_id = self.next_id;
        self.next_id += 1;

        self.send_line(&json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params
        }))
        .await?;

        let read_fut = async {
            while let Some(line) = self
                .stdout_lines
                .next_line()
                .await
                .map_err(|e| format!("MCP '{}' read error: {e}", self.server_id))?
            {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                    // Ignore stray non-JSON stdout banners
                    continue;
                };
                if val.get("id").and_then(|v| v.as_u64()) == Some(req_id) {
                    if let Some(err) = val.get("error") {
                        return Err(format!("MCP '{}' error: {}", self.server_id, err));
                    }
                    return Ok(val.get("result").cloned().unwrap_or(Value::Null));
                }
            }
            Err(format!(
                "MCP server '{}' closed stdout before responding to '{method}'.",
                self.server_id
            ))
        };

        timeout(wait, read_fut)
            .await
            .map_err(|_| format!("MCP server '{}' timed out on '{method}'.", self.server_id))?
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpToolSpec>, String> {
        let res = self
            .request("tools/list", json!({}), Duration::from_secs(15))
            .await?;
        let mut tools = Vec::new();
        if let Some(arr) = res.get("tools").and_then(|v| v.as_array()) {
            for t in arr {
                let Some(orig_name) = t.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let description = t
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let input_schema = t
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                let exposed_name = format!(
                    "{}__{}",
                    sanitize_tool_ident(&self.server_id),
                    sanitize_tool_ident(orig_name)
                );
                tools.push(McpToolSpec {
                    server_id: self.server_id.clone(),
                    exposed_name,
                    original_name: orig_name.to_string(),
                    description,
                    input_schema,
                });
            }
        }
        Ok(tools)
    }

    pub async fn call_tool(&mut self, tool_name: &str, arguments: Value) -> Result<String, String> {
        let res = self
            .request(
                "tools/call",
                json!({
                    "name": tool_name,
                    "arguments": if arguments.is_object() { arguments } else { json!({}) }
                }),
                Duration::from_secs(90),
            )
            .await?;

        let mut parts = Vec::new();
        if let Some(arr) = res.get("content").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                    parts.push(text.to_string());
                } else {
                    parts.push(item.to_string());
                }
            }
        }
        let combined = if parts.is_empty() {
            res.to_string()
        } else {
            parts.join("\n")
        };
        let is_err = res.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
        let capped: String = combined.chars().take(12_000).collect();
        if is_err {
            Ok(format!("[MCP Tool Error] {capped}"))
        } else {
            Ok(capped)
        }
    }

    pub async fn close(mut self) {
        let _ = self.child.kill().await;
    }
}

/// Manages a pool of active MCP stdio connections for a single Gemini API / Local LLM run.
pub struct McpSession {
    conns: HashMap<String, StdioMcpConnection>,
    pub tools: Vec<McpToolSpec>,
}

impl McpSession {
    pub async fn start(servers: &[McpServerConfig], cwd: &Path, extra_env: &HashMap<String, String>) -> Result<Self, String> {
        let mut conns = HashMap::new();
        let mut tools = Vec::new();
        for s in servers {
            let mut conn = StdioMcpConnection::connect(s, cwd, extra_env).await?;
            let server_tools = conn.list_tools().await?;
            tools.extend(server_tools);
            conns.insert(s.id.clone(), conn);
        }
        Ok(Self { conns, tools })
    }

    pub fn gemini_function_declarations(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.exposed_name,
                    "description": format!("[{}] {}", t.server_id, t.description),
                    "parameters": sanitize_schema_for_gemini(&t.input_schema),
                })
            })
            .collect()
    }

    pub fn openai_tools(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.exposed_name,
                        "description": format!("[{}] {}", t.server_id, t.description),
                        "parameters": t.input_schema,
                    }
                })
            })
            .collect()
    }

    pub async fn call_exposed_tool(&mut self, exposed_name: &str, args: Value) -> String {
        let Some(spec) = self.tools.iter().find(|t| t.exposed_name == exposed_name).cloned() else {
            return format!("[MCP Error] Unknown tool '{exposed_name}'");
        };
        let Some(conn) = self.conns.get_mut(&spec.server_id) else {
            return format!("[MCP Error] Server '{}' is not connected.", spec.server_id);
        };
        match conn.call_tool(&spec.original_name, args).await {
            Ok(out) => out,
            Err(e) => format!("[MCP Error] {e}"),
        }
    }

    pub async fn close_all(self) {
        for (_, conn) in self.conns {
            conn.close().await;
        }
    }
}

pub async fn test_mcp_server(cfg: &McpServerConfig, cwd: &Path) -> McpTestResult {
    let empty_env = HashMap::new();
    match StdioMcpConnection::connect(cfg, cwd, &empty_env).await {
        Ok(mut conn) => {
            let res = match conn.list_tools().await {
                Ok(tools) => McpTestResult {
                    server_id: cfg.id.clone(),
                    ok: true,
                    tool_count: tools.len(),
                    tool_names: tools.into_iter().map(|t| t.original_name).collect(),
                    error: None,
                },
                Err(e) => McpTestResult {
                    server_id: cfg.id.clone(),
                    ok: false,
                    tool_count: 0,
                    tool_names: Vec::new(),
                    error: Some(e),
                },
            };
            conn.close().await;
            res
        }
        Err(e) => McpTestResult {
            server_id: cfg.id.clone(),
            ok: false,
            tool_count: 0,
            tool_names: Vec::new(),
            error: Some(e),
        },
    }
}
