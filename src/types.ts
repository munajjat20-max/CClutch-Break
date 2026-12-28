export type Backend = "agy" | "claude" | "gemini-api" | "local";
export type Tab = "run" | "telemetry" | "skills" | "mcp" | "vault";

export interface Skill {
  name: string;
  description: string;
  license?: string;
  body: string;
  dir: string;
  synced_to_claude: boolean;
}

export interface EccStatus {
  installed: boolean;
  installed_version: string;
  installed_commit: string;
  latest_version: string;
  latest_commit: string;
  latest_url: string;
  update_available: boolean;
  last_checked_at: string;
  last_updated_at: string;
  repo_dir: string;
  skill_count: number;
}

export interface EccSkill {
  name: string;
  description: string;
  license?: string;
  body: string;
  rel_path: string;
  installed_in_project: boolean;
  synced_to_claude: boolean;
}

export interface PoolSummary {
  pool: string;
  backend: string;
  runs_5h: number;
  tokens_5h: number;
  runs_7d: number;
  tokens_7d: number;
  cache_read_7d: number;
  avg_duration_sec: number;
}

export interface RunRecord {
  id: string;
  project: string;
  backend: string;
  pool: string;
  model: string;
  source: string;
  started_at: string;
  duration_seconds: number;
  input_tokens: number;
  output_tokens: number;
  thinking_tokens: number;
  cache_read_tokens: number;
  total_tokens: number;
  status: string;
  conversation_id: string;
}

export interface AppSettings {
  local_api_url: string;
  local_default_model: string;
  local_max_tokens_warn: number;
  agy_binary: string;
  claude_binary: string;
  gemini_api_key: string;
  gemini_default_model: string;
  last_project_dir: string;
}

export interface McpBridgeConfig {
  allowed_root: string;
  base_url: string;
  github_client_id: string;
  github_client_secret: string;
  allowed_github_users: string;
  port: number;
  agy_fast_model: string;
  agy_deep_model: string;
  local_api_url: string;
  local_model: string;
  local_max_tokens: number;
  python_binary: string;
}

export interface GeneratedBridgeInfo {
  dir: string;
  router_file: string;
  env_file: string;
  requirements_file: string;
  start_script: string;
  callback_url: string;
  mcp_endpoint: string;
}

export interface McpStatus {
  running: boolean;
  generated: boolean;
  dir: string;
}

export interface HardwareStats {
  gpu_name: string;
  vram_used_mb: number;
  vram_total_mb: number;
  gpu_util_pct: number;
  ram_used_gb: number;
  ram_total_gb: number;
}

export interface StepItem {
  label: string;
  detail: string;
  state: string;
  time: string;
}

export type RunEvent =
  | { kind: "chunk"; run_id: string; text: string }
  | { kind: "step"; run_id: string; label: string; detail: string; state: string }
  | {
      kind: "done";
      run_id: string;
      duration_sec: number;
      in_tok: number;
      out_tok: number;
      think_tok: number;
      cache_tok: number;
      tok_per_sec: number;
      conversation_id: string;
    }
  | { kind: "cancelled"; run_id: string; duration_sec: number }
  | { kind: "error"; run_id: string; message: string };

export interface GeminiModelInfo {
  id: string;
  display_name: string;
  tier: "free" | "paid" | "legacy" | string;
  input_token_limit: number;
}

export interface AgyQuotaBucket {
  id: string;
  name: string;
  window: string;
  remaining_fraction: number;
  reset_time?: string;
  description?: string;
}

export interface AgyQuotaGroup {
  name: string;
  description?: string;
  buckets: AgyQuotaBucket[];
}

export interface McpServerConfig {
  id: string;
  name: string;
  description: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  enabled_by_default: boolean;
}

export interface McpTestResult {
  server_id: string;
  ok: boolean;
  tool_count: number;
  tool_names: string[];
  error?: string | null;
}

export interface VaultEntry {
  id: string;
  label: string;
  kind: "oauth_profile" | "auth_vault" | string;
  url: string;
  notes: string;
  created_at: string;
}

