import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  Copy,
  Cpu,
  ExternalLink,
  FolderOpen,
  Gauge,
  Network,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Settings,
  Shield,
  Sparkles,
  Square,
  Trash2,
  Zap,
} from "lucide-react";
import type {
  AgyQuotaGroup,
  AppSettings,
  Backend,
  EccSkill,
  EccStatus,
  GeminiModelInfo,
  GeneratedBridgeInfo,
  HardwareStats,
  McpBridgeConfig,
  McpServerConfig,
  McpTestResult,
  McpStatus,
  PoolSummary,
  RunEvent,
  RunRecord,
  Skill,
  StepItem,
  Tab,
  VaultEntry,
} from "./types";

const APP_VERSION = "0.5.3";

const DEFAULT_MODELS: Record<Backend, string[]> = {
  agy: [
    "default",
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-high",
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-carbon-high",
    "gemini-pro-orchestrator",
    "claude-sonnet-5-5-medium",
    "claude-opus-5-5-high",
  ],
  claude: ["default", "sonnet", "opus", "haiku"],
  "gemini-api": [
    "gemini-helium",
    "gemini-4-hydrogen",
    "gemini-3.8-flash",
    "gemini-3.6-flash",
    "gemini-3.5-flash-lite",
    "gemma-4",
  ],
  local: ["local-model"],
};

const DEFAULT_GEMINI_MODELS: GeminiModelInfo[] = [
  { id: "gemini-helium", display_name: "Gemini Helium", tier: "free", input_token_limit: 1048576 },
  { id: "gemini-4-hydrogen", display_name: "Gemini 4 Hydrogen", tier: "free", input_token_limit: 1048576 },
  { id: "gemini-3.8-flash", display_name: "Gemini 3.8 Flash", tier: "free", input_token_limit: 1048576 },
  { id: "gemini-3.6-flash", display_name: "Gemini 3.6 Flash", tier: "free", input_token_limit: 1048576 },
  { id: "gemini-3.5-flash-lite", display_name: "Gemini 3.5 Flash-Lite", tier: "free", input_token_limit: 1048576 },
  { id: "gemma-4", display_name: "Gemma 4", tier: "free", input_token_limit: 131072 },
];

const MCP_PRESETS: Array<McpServerConfig & { install_hint: string }> = [
  {
    id: "agent-browser",
    name: "Vercel Agent Browser (Recommended Default)",
    description: "Best overall + required for Secret Vault (Google/ElevenLabs/2FA logins & compact @eN snapshots).",
    command: "agent-browser",
    args: ["mcp"],
    env: {},
    enabled_by_default: false,
    install_hint: "npm install -g agent-browser && agent-browser install",
  },
  {
    id: "obscura",
    name: "Obscura Browser (Fast / Public Pages)",
    description: "Lightweight headless Rust browser (~30 MB RAM, no Chromium). Best for public pages & research without logins.",
    command: "obscura",
    args: ["mcp"],
    env: {},
    enabled_by_default: false,
    install_hint: "Install obscura binary on PATH (or use command 'docker' with args: run --rm -i h4ckf0r0day/obscura mcp)",
  },
  {
    id: "blender",
    name: "Blender MCP",
    description: "Control Blender scenes, meshes, materials & scripts (ahujasid/mcp-for-blender).",
    command: "uvx",
    args: ["mcp-for-blender"],
    env: {},
    enabled_by_default: false,
    install_hint: "uvx mcp-for-blender install-addon (then enable add-on in Blender)",
  },
  {
    id: "chrome-devtools",
    name: "Chrome DevTools MCP",
    description: "Inspect live Chrome console, network, DOM & perf traces (ChromeDevTools/chrome-devtools-mcp).",
    command: "npx",
    args: ["-y", "chrome-devtools-mcp@latest"],
    env: { CHROME_DEVTOOLS_MCP_NO_USAGE_STATISTICS: "1" },
    enabled_by_default: false,
    install_hint: "Requires Node.js + Chrome (auto-downloads via npx)",
  },
];

const VAULT_OAUTH_PRESETS = [
  {
    id: "google-elevenlabs",
    label: "Google + ElevenLabs",
    url: "https://elevenlabs.io/app/sign-in",
    notes: "Sign in with Google once — keeps Google SSO + ElevenLabs authenticated.",
  },
  {
    id: "google-main",
    label: "Google Account",
    url: "https://accounts.google.com",
    notes: "Shared Google login session for Google-connected web apps.",
  },
  {
    id: "github-web",
    label: "GitHub Web",
    url: "https://github.com/login",
    notes: "Persistent GitHub web session (works with 2FA / passkeys).",
  },
];

function poolClass(pool: string): string {
  return `pool-tag pool-${pool.replace(/[^a-z0-9-]/gi, "-")}`;
}

function poolLabel(pool: string): string {
  switch (pool) {
    case "agy:gemini":
      return "AGY · GEMINI";
    case "agy:claude":
      return "AGY · CLAUDE/3P";
    case "claude":
      return "CLAUDE CLI";
    case "gemini-api":
      return "GEMINI API";
    case "local":
      return "LOCAL LLM";
    default:
      return pool.toUpperCase();
  }
}

function formatResetCountdown(iso?: string): string {
  if (!iso) return "";
  const ms = Date.parse(iso) - Date.now();
  if (Number.isNaN(ms) || ms <= 0) return "resetting soon";
  const mins = Math.floor(ms / 60000);
  const days = Math.floor(mins / 1440);
  const hours = Math.floor((mins % 1440) / 60);
  const remMins = mins % 60;
  if (days > 0) return `resets in ${days}d ${hours}h`;
  if (hours > 0) return `resets in ${hours}h ${remMins}m`;
  return `resets in ${remMins}m`;
}

function fillClass(pct: number): string {
  if (pct >= 50) return "progress-fill fill-high";
  if (pct >= 20) return "progress-fill fill-mid";
  return "progress-fill fill-low";
}

function parseAgyQuotaGroups(raw: Record<string, unknown>): AgyQuotaGroup[] {
  try {
    const cmd = raw.command as Record<string, unknown> | undefined;
    const data = cmd?.data as Record<string, unknown> | undefined;
    const groups = data?.groups as AgyQuotaGroup[] | undefined;
    if (Array.isArray(groups)) {
      return groups;
    }
  } catch {
    // ignore
  }
  return [];
}

export default function App() {
  const [tab, setTab] = useState<Tab>("run");
  const [projectDir, setProjectDir] = useState("");
  const [backend, setBackend] = useState<Backend>("agy");
  const [model, setModel] = useState("default");
  const [effort, setEffort] = useState("auto");
  const [agyMode, setAgyMode] = useState("default");
  const [mcpServers, setMcpServers] = useState<McpServerConfig[]>([]);
  const [activeMcps, setActiveMcps] = useState<string[]>([]);
  const [mcpTestResults, setMcpTestResults] = useState<Record<string, McpTestResult>>({});
  const [testingMcpId, setTestingMcpId] = useState<string | null>(null);
  const [newMcpId, setNewMcpId] = useState("");
  const [newMcpName, setNewMcpName] = useState("");
  const [newMcpCmd, setNewMcpCmd] = useState("");
  const [newMcpArgs, setNewMcpArgs] = useState("");
  const [newMcpDesc, setNewMcpDesc] = useState("");
  const [vaultEntries, setVaultEntries] = useState<VaultEntry[]>([]);
  const [activeVaultProfile, setActiveVaultProfile] = useState("");
  const [openingVaultId, setOpeningVaultId] = useState<string | null>(null);
  const [oauthId, setOauthId] = useState("");
  const [oauthLabel, setOauthLabel] = useState("");
  const [oauthUrl, setOauthUrl] = useState("https://");
  const [oauthNotes, setOauthNotes] = useState("");
  const [pwId, setPwId] = useState("");
  const [pwLabel, setPwLabel] = useState("");
  const [pwUrl, setPwUrl] = useState("https://");
  const [pwUser, setPwUser] = useState("");
  const [pwSecret, setPwSecret] = useState("");
  const [savingPw, setSavingPw] = useState(false);
  const [modelChoices, setModelChoices] = useState<string[]>(DEFAULT_MODELS.agy);
  const [geminiModels, setGeminiModels] = useState<GeminiModelInfo[]>(DEFAULT_GEMINI_MODELS);
  const [geminiFreeOnly, setGeminiFreeOnly] = useState(true);
  const [customModelMode, setCustomModelMode] = useState(false);
  const [loadingModels, setLoadingModels] = useState(false);

  const [prompt, setPrompt] = useState("");
  const [skills, setSkills] = useState<Skill[]>([]);
  const [activeSkills, setActiveSkills] = useState<string[]>([]);
  const [selectedSkill, setSelectedSkill] = useState<Skill | null>(null);
  const [eccStatus, setEccStatus] = useState<EccStatus | null>(null);
  const [eccSkills, setEccSkills] = useState<EccSkill[]>([]);
  const [eccSearch, setEccSearch] = useState("");
  const [eccChecking, setEccChecking] = useState(false);
  const [eccSyncing, setEccSyncing] = useState(false);
  const [eccSyncClaude, setEccSyncClaude] = useState(true);
  const [selectedEccSkill, setSelectedEccSkill] = useState<EccSkill | null>(null);
  const [newSkillName, setNewSkillName] = useState("");
  const [newSkillDesc, setNewSkillDesc] = useState("");
  const [newSkillBody, setNewSkillBody] = useState(
    "# Guidelines\n\n- Keep changes minimal and verify builds."
  );

  const [usage, setUsage] = useState<PoolSummary[]>([]);
  const [history, setHistory] = useState<RunRecord[]>([]);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [output, setOutput] = useState(
    "Welcome to CClutch Break v0.3.0.\n\n1. Pick a project folder above.\n2. Choose an engine on the left (Antigravity, Claude CLI, Gemini API, or Local LLM).\n3. Click 'Check Quota' anytime for a 0-token manual quota refresh.\n4. Write a prompt below and press Ctrl+Enter."
  );
  const [steps, setSteps] = useState<StepItem[]>([]);
  const [showSteps, setShowSteps] = useState(true);
  const [lastStats, setLastStats] = useState("");
  const [elapsedSec, setElapsedSec] = useState(0);

  const [agyQuotaGroups, setAgyQuotaGroups] = useState<AgyQuotaGroup[]>([]);
  const [agyQuotaRaw, setAgyQuotaRaw] = useState<string | null>(null);
  const [agyQuotaError, setAgyQuotaError] = useState<string | null>(null);
  const [agyQuotaCheckedAt, setAgyQuotaCheckedAt] = useState<string | null>(null);
  const [checkingQuota, setCheckingQuota] = useState(false);
  const [showRawQuota, setShowRawQuota] = useState(false);

  const [hw, setHw] = useState<HardwareStats | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const [showSettings, setShowSettings] = useState(false);
  const [settings, setSettings] = useState<AppSettings>({
    local_api_url: "http://127.0.0.1:1234",
    local_default_model: "local-model",
    local_max_tokens_warn: 24000,
    agy_binary: "agy",
    claude_binary: "claude",
    gemini_api_key: "",
    gemini_default_model: "gemini-helium",
    last_project_dir: "",
  });

  const [mcpCfg, setMcpCfg] = useState<McpBridgeConfig>({
    allowed_root: "",
    base_url: "",
    github_client_id: "",
    github_client_secret: "",
    allowed_github_users: "",
    port: 8787,
    agy_fast_model: "gemini-4-hydrogen-medium",
    agy_deep_model: "gemini-4-neon-high",
    local_api_url: "http://127.0.0.1:1234",
    local_model: "local-model",
    local_max_tokens: 24000,
    python_binary: "python",
  });
  const [mcpStatus, setMcpStatus] = useState<McpStatus>({
    running: false,
    generated: false,
    dir: "",
  });
  const [bridgeInfo, setBridgeInfo] = useState<GeneratedBridgeInfo | null>(null);
  const [mcpLogs, setMcpLogs] = useState<string[]>([]);

  const outputRef = useRef<HTMLDivElement | null>(null);
  const projectDirRef = useRef("");
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    projectDirRef.current = projectDir;
  }, [projectDir]);

  const notify = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast(null), 2800);
  };

  const refreshTelemetry = async () => {
    try {
      const [u, h, hwStats] = await Promise.all([
        invoke<PoolSummary[]>("get_usage_summary"),
        invoke<RunRecord[]>("get_recent_runs", { limit: 50 }),
        invoke<HardwareStats>("get_hardware_stats"),
      ]);
      setUsage(u);
      setHistory(h);
      setHw(hwStats);
    } catch (e) {
      console.error(e);
    }
  };

  const refreshMcpStatus = async () => {
    try {
      const st = await invoke<McpStatus>("get_mcp_status");
      setMcpStatus(st);
    } catch (e) {
      console.error(e);
    }
  };

  const refreshSkills = async (dir: string) => {
    if (!dir) {
      setSkills([]);
      return;
    }
    try {
      const found = await invoke<Skill[]>("list_skills", { projectDir: dir });
      setSkills(found);
      setSelectedSkill((prev) =>
        prev ? found.find((s) => s.name === prev.name) || null : null
      );
    } catch (e) {
      console.error(e);
    }
  };

  const refreshEcc = async (dir: string) => {
    try {
      const [status, list] = await Promise.all([
        invoke<EccStatus>("get_ecc_status"),
        invoke<EccSkill[]>("list_ecc_skills", { projectDir: dir }),
      ]);
      setEccStatus(status);
      setEccSkills(list);
      setSelectedEccSkill((prev) =>
        prev ? list.find((s) => s.name === prev.name) || null : null
      );
    } catch (e) {
      console.error(e);
    }
  };

  const loadGeminiModels = async (silent = false) => {
    setLoadingModels(true);
    try {
      const found = await invoke<GeminiModelInfo[]>("fetch_gemini_models");
      if (found.length > 0) {
        setGeminiModels(found);
        const freeList = found.filter((m) => m.tier === "free");
        if (!silent) {
          notify(`Loaded ${found.length} Gemini models (${freeList.length} Free Tier, 0 tokens used).`);
        }
      } else if (!silent) {
        notify("No Gemini models returned.");
      }
    } catch (e) {
      if (!silent) {
        notify(`Gemini model fetch failed: ${String(e)}`);
      }
    } finally {
      setLoadingModels(false);
    }
  };

  useEffect(() => {
    invoke<AppSettings>("get_settings").then((cfg) => {
      // Auto-migrate dead gemini-2.5-flash saved in v0.2.x settings
      const safeCfg =
        cfg.gemini_default_model === "gemini-2.5-flash"
          ? { ...cfg, gemini_default_model: "gemini-helium" }
          : cfg;
      setSettings(safeCfg);
      if (safeCfg.last_project_dir) {
        setProjectDir(safeCfg.last_project_dir);
        refreshSkills(safeCfg.last_project_dir);
        refreshEcc(safeCfg.last_project_dir);
      } else {
        refreshEcc("");
      }
      // If user already has a Gemini API key saved, fetch available models once (0 tokens)
      if (safeCfg.gemini_api_key.trim().length > 0) {
        loadGeminiModels(true);
      }
    });
    invoke<McpBridgeConfig>("get_mcp_config").then((m) => setMcpCfg(m));
    invoke<VaultEntry[]>("list_vault_entries").then((entries) => {
      setVaultEntries(entries);
    });
    invoke<McpServerConfig[]>("list_mcp_servers").then((list) => {
      setMcpServers(list);
      setActiveMcps(list.filter((s) => s.enabled_by_default).map((s) => s.id));
    });
    refreshTelemetry();
    refreshMcpStatus();

    const unlistenRun = listen<RunEvent>("run-event", (event) => {
      const ev = event.payload;
      if (ev.kind === "chunk") {
        setOutput((prev) => prev + ev.text);
      } else if (ev.kind === "step") {
        const ts = new Date().toLocaleTimeString([], { hour12: false });
        setSteps((prev) => [
          ...prev.slice(-49),
          { label: ev.label, detail: ev.detail, state: ev.state, time: ts },
        ]);
      } else if (ev.kind === "done") {
        setActiveRunId(null);
        const cachePart = ev.cache_tok > 0 ? ` • ${ev.cache_tok} cached` : "";
        const speedPart = ev.tok_per_sec > 0 ? ` (${ev.tok_per_sec.toFixed(1)} tok/s)` : "";
        setLastStats(
          `Done in ${ev.duration_sec.toFixed(1)}s • ${ev.in_tok} in / ${ev.out_tok} out${cachePart}${speedPart}`
        );
        refreshTelemetry();
        if (projectDirRef.current) refreshSkills(projectDirRef.current);
      } else if (ev.kind === "cancelled") {
        setActiveRunId(null);
        setLastStats(`Cancelled after ${ev.duration_sec.toFixed(1)}s`);
        refreshTelemetry();
      } else if (ev.kind === "error") {
        setActiveRunId(null);
        setOutput((prev) => `${prev}\n\n[ERROR] ${ev.message}`);
        setLastStats("Run failed");
        refreshTelemetry();
      }
    });

    const unlistenMcpLog = listen<string>("mcp-log", (e) => {
      setMcpLogs((prev) => [...prev.slice(-199), e.payload]);
    });
    const unlistenMcpStop = listen<boolean>("mcp-stopped", () => {
      refreshMcpStatus();
    });

    return () => {
      unlistenRun.then((fn) => fn());
      unlistenMcpLog.then((fn) => fn());
      unlistenMcpStop.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (outputRef.current) {
      outputRef.current.scrollTop = outputRef.current.scrollHeight;
    }
  }, [output]);

  useEffect(() => {
    if (activeRunId) {
      setElapsedSec(0);
      timerRef.current = window.setInterval(() => {
        setElapsedSec((prev) => prev + 0.1);
      }, 100);
    } else if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    return () => {
      if (timerRef.current !== null) {
        window.clearInterval(timerRef.current);
      }
    };
  }, [activeRunId]);

  const switchBackend = (next: Backend) => {
    setBackend(next);
    setCustomModelMode(false);
    const list = DEFAULT_MODELS[next];
    setModelChoices(list);
    if (next === "local") {
      setModel(settings.local_default_model || "local-model");
    } else if (next === "gemini-api") {
      const def =
        settings.gemini_default_model && settings.gemini_default_model !== "gemini-2.5-flash"
          ? settings.gemini_default_model
          : "gemini-helium";
      setModel(def);
    } else {
      setModel("default");
    }
  };

  const handleFetchModels = async () => {
    if (backend === "gemini-api") {
      await loadGeminiModels(false);
      return;
    }
    setLoadingModels(true);
    try {
      const found = await invoke<string[]>("fetch_models", { backend });
      if (found.length === 0) {
        notify("No dynamic models returned.");
        return;
      }
      const nextList = backend === "agy" ? ["default", ...found] : found;
      setModelChoices(nextList);
      if (backend === "local" && found.length > 0) {
        setModel(found[0]);
      }
      notify(`Loaded ${found.length} models for ${backend}.`);
    } catch (e) {
      notify(`Model fetch failed: ${String(e)}`);
    } finally {
      setLoadingModels(false);
    }
  };

  const pickFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      setProjectDir(selected);
      refreshSkills(selected);
      refreshEcc(selected);
      const updated = { ...settings, last_project_dir: selected };
      setSettings(updated);
      await invoke("save_settings", { newSettings: updated });
      if (!mcpCfg.allowed_root) {
        setMcpCfg((prev) => ({ ...prev, allowed_root: selected }));
      }
    }
  };

  const pickMcpRoot = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      setMcpCfg((prev) => ({ ...prev, allowed_root: selected }));
    }
  };

  const toggleSkill = (name: string) => {
    setActiveSkills((prev) =>
      prev.includes(name) ? prev.filter((s) => s !== name) : [...prev, name]
    );
  };

  const toggleMcp = (id: string) => {
    setActiveMcps((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const persistMcpServers = async (next: McpServerConfig[], toastMsg?: string) => {
    try {
      await invoke("save_mcp_servers", { servers: next });
      setMcpServers(next);
      if (toastMsg) notify(toastMsg);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleAddPresetMcp = async (preset: McpServerConfig) => {
    if (mcpServers.some((s) => s.id === preset.id)) {
      notify(`@${preset.id} is already attached.`);
      return;
    }
    const next = [
      ...mcpServers,
      {
        id: preset.id,
        name: preset.name,
        description: preset.description,
        command: preset.command,
        args: preset.args,
        env: preset.env,
        enabled_by_default: true,
      },
    ];
    await persistMcpServers(next, `Attached @${preset.id}.`);
    setActiveMcps((prev) => (prev.includes(preset.id) ? prev : [...prev, preset.id]));
  };

  const handleAddCustomMcp = async () => {
    const id = newMcpId.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "-");
    if (!id || !newMcpCmd.trim()) {
      notify("Server ID and Command are required.");
      return;
    }
    if (mcpServers.some((s) => s.id === id)) {
      notify(`Server '@${id}' already exists.`);
      return;
    }
    const args = newMcpArgs
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    const next: McpServerConfig[] = [
      ...mcpServers,
      {
        id,
        name: newMcpName.trim() || id,
        description: newMcpDesc.trim() || "Custom stdio MCP server",
        command: newMcpCmd.trim(),
        args,
        env: {},
        enabled_by_default: true,
      },
    ];
    await persistMcpServers(next, `Attached @${id}.`);
    setActiveMcps((prev) => [...prev, id]);
    setNewMcpId("");
    setNewMcpName("");
    setNewMcpCmd("");
    setNewMcpArgs("");
    setNewMcpDesc("");
  };

  const handleRemoveMcp = async (id: string) => {
    const next = mcpServers.filter((s) => s.id !== id);
    await persistMcpServers(next, `Removed @${id}.`);
    setActiveMcps((prev) => prev.filter((x) => x !== id));
  };

  const handleTestMcp = async (server: McpServerConfig) => {
    setTestingMcpId(server.id);
    try {
      const res = await invoke<McpTestResult>("test_mcp_server_cmd", {
        projectDir,
        server,
      });
      setMcpTestResults((prev) => ({ ...prev, [server.id]: res }));
      if (res.ok) {
        notify(`@${server.id} connected (${res.tool_count} tools).`);
      } else {
        notify(`@${server.id} failed: ${res.error || "Unknown error"}`);
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setTestingMcpId(null);
    }
  };

  const refreshVault = async () => {
    try {
      const entries = await invoke<VaultEntry[]>("list_vault_entries");
      setVaultEntries(entries);
    } catch (e) {
      console.error(e);
    }
  };

  const handleCreateOauthPreset = async (p: {
    id: string;
    label: string;
    url: string;
    notes: string;
  }) => {
    try {
      await invoke<VaultEntry>("create_vault_oauth_profile", {
        id: p.id,
        label: p.label,
        url: p.url,
        notes: p.notes,
      });
      await refreshVault();
      setActiveVaultProfile(p.id);
      notify(`Created profile '${p.label}'. Click 'Open Browser to Sign In' to log in once.`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleCreateCustomOauth = async () => {
    try {
      const created = await invoke<VaultEntry>("create_vault_oauth_profile", {
        id: oauthId,
        label: oauthLabel,
        url: oauthUrl,
        notes: oauthNotes,
      });
      setOauthId("");
      setOauthLabel("");
      setOauthUrl("https://");
      setOauthNotes("");
      await refreshVault();
      setActiveVaultProfile(created.id);
      notify(`Created profile '${created.label}'.`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleOpenVaultLogin = async (id: string) => {
    setOpeningVaultId(id);
    try {
      const msg = await invoke<string>("open_vault_login_window", { id });
      notify(msg);
    } catch (e) {
      notify(String(e));
    } finally {
      setOpeningVaultId(null);
    }
  };

  const handleSaveVaultPassword = async () => {
    setSavingPw(true);
    try {
      const created = await invoke<VaultEntry>("save_vault_password_login", {
        id: pwId,
        label: pwLabel,
        url: pwUrl,
        username: pwUser,
        password: pwSecret,
      });
      setPwId("");
      setPwLabel("");
      setPwUrl("https://");
      setPwUser("");
      setPwSecret("");
      await refreshVault();
      notify(`Encrypted '${created.id}' in agent-browser auth vault.`);
    } catch (e) {
      notify(String(e));
    } finally {
      setSavingPw(false);
    }
  };

  const handleDeleteVaultEntry = async (id: string) => {
    try {
      await invoke("delete_vault_entry_cmd", { id });
      if (activeVaultProfile === id) setActiveVaultProfile("");
      await refreshVault();
      notify(`Deleted vault entry '${id}'.`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleRun = async () => {
    if (!prompt.trim() || activeRunId) return;
    setTab("run");
    setOutput("");
    setSteps([]);
    setLastStats(`Running on ${backend}...`);
    try {
      const runId = await invoke<string>("start_run", {
        projectDir,
        backend,
        model,
        effort,
        agyMode,
        prompt,
        activeSkills,
        activeMcps,
        activeVaultProfile,
      });
      setActiveRunId(runId);
    } catch (e) {
      setOutput(`[ERROR] ${String(e)}`);
      setLastStats("Failed to start");
    }
  };

  const handleCancel = async () => {
    if (!activeRunId) return;
    await invoke("cancel_run", { runId: activeRunId });
  };

  const handleCopyPacket = async () => {
    try {
      const packet = await invoke<string>("build_context_packet", {
        projectDir,
        activeSkills,
        prompt,
      });
      await navigator.clipboard.writeText(packet);
      notify("Context packet copied for Gemini Web.");
    } catch (e) {
      notify(`Failed to build packet: ${String(e)}`);
    }
  };

  const checkAgyQuota = async () => {
    setCheckingQuota(true);
    setAgyQuotaError(null);
    try {
      const data = await invoke<Record<string, unknown>>("get_agy_quota");
      const groups = parseAgyQuotaGroups(data);
      setAgyQuotaGroups(groups);
      setAgyQuotaRaw(JSON.stringify(data, null, 2));
      setAgyQuotaCheckedAt(new Date().toLocaleTimeString([], { hour12: false }));
      notify("Antigravity quota updated (0 tokens used).");
    } catch (e) {
      setAgyQuotaError(String(e));
    } finally {
      setCheckingQuota(false);
    }
  };

  const handleCreateSkill = async () => {
    try {
      const created = await invoke<Skill>("create_new_skill", {
        projectDir,
        name: newSkillName,
        description: newSkillDesc,
        body: newSkillBody,
      });
      setNewSkillName("");
      setNewSkillDesc("");
      await refreshSkills(projectDir);
      setSelectedSkill(created);
      notify(`Created /${created.name} in .agents/skills/`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleCheckEccUpdates = async () => {
    setEccChecking(true);
    try {
      const st = await invoke<EccStatus>("check_ecc_updates");
      setEccStatus(st);
      if (st.update_available) {
        notify(`ECC update available: ${st.latest_version || st.latest_commit}`);
      } else if (st.installed) {
        notify(`ECC is up to date (${st.installed_version || st.installed_commit}).`);
      } else {
        notify(`Latest ECC release: ${st.latest_version || st.latest_commit}`);
      }
    } catch (e) {
      notify(`ECC check failed: ${String(e)}`);
    } finally {
      setEccChecking(false);
    }
  };

  const handleSyncEcc = async () => {
    setEccSyncing(true);
    try {
      const st = await invoke<EccStatus>("sync_ecc_repo");
      setEccStatus(st);
      await refreshEcc(projectDir);
      notify(
        `ECC synced (${st.installed_version || st.installed_commit || "latest"} · ${st.skill_count} skills).`
      );
    } catch (e) {
      notify(`ECC sync failed: ${String(e)}`);
    } finally {
      setEccSyncing(false);
    }
  };

  const handleInstallEccSkill = async (skillName: string) => {
    try {
      await invoke("install_ecc_skill", {
        projectDir,
        name: skillName,
        syncClaude: eccSyncClaude,
      });
      await Promise.all([refreshSkills(projectDir), refreshEcc(projectDir)]);
      notify(`Installed ECC skill /${skillName} into project.`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleSaveSettings = async () => {
    try {
      await invoke("save_settings", { newSettings: settings });
      setShowSettings(false);
      if (backend === "gemini-api" && settings.gemini_default_model) {
        setModel(settings.gemini_default_model);
      } else if (backend === "local" && settings.local_default_model) {
        setModel(settings.local_default_model);
      }
      notify("Settings saved locally.");
      if (settings.gemini_api_key.trim().length > 0) {
        loadGeminiModels(true);
      }
    } catch (e) {
      notify(`Save failed: ${String(e)}`);
    }
  };

  const handleGenerateMcp = async () => {
    try {
      const info = await invoke<GeneratedBridgeInfo>("save_and_generate_mcp", {
        config: mcpCfg,
      });
      setBridgeInfo(info);
      refreshMcpStatus();
      notify("Private MCP bridge files generated in app data.");
    } catch (e) {
      notify(String(e));
    }
  };

  const handleStartMcp = async () => {
    try {
      setMcpLogs(["[CClutch Break] Starting private FastMCP 4 bridge..."]);
      await invoke("start_mcp_bridge");
      refreshMcpStatus();
    } catch (e) {
      setMcpLogs((prev) => [...prev, `[ERROR] ${String(e)}`]);
      notify(String(e));
    }
  };

  const handleStopMcp = async () => {
    await invoke("stop_mcp_bridge");
    refreshMcpStatus();
  };

  const handleClearHistory = async () => {
    await invoke("clear_run_history");
    refreshTelemetry();
    notify("Telemetry history cleared.");
  };

  const vramGbUsed = hw && hw.vram_total_mb > 0 ? (hw.vram_used_mb / 1024).toFixed(1) : null;
  const vramGbTotal = hw && hw.vram_total_mb > 0 ? (hw.vram_total_mb / 1024).toFixed(1) : null;

  const freeGeminiModels = geminiModels.filter((m) => m.tier === "free");
  const paidGeminiModels = geminiModels.filter((m) => m.tier === "paid");
  const legacyGeminiModels = geminiModels.filter((m) => m.tier === "legacy");
  const visibleGeminiModels = geminiFreeOnly ? freeGeminiModels : geminiModels;

  return (
    <div className="layout">
      <header className="topbar">
        <div className="brand">
          <Zap size={18} color="#38bdf8" />
          <span>CClutch Break</span>
          <span className="brand-badge">v{APP_VERSION}</span>
        </div>

        <div className="project-bar">
          <input
            className="input"
            value={projectDir}
            onChange={(e) => {
              setProjectDir(e.target.value);
              refreshSkills(e.target.value);
              refreshEcc(e.target.value);
            }}
            placeholder="Project folder (scans .agents/skills/)"
          />
          <button className="btn" onClick={pickFolder}>
            <FolderOpen size={13} /> Browse
          </button>
        </div>

        {hw && (vramGbTotal || hw.ram_total_gb > 0) && (
          <div className="hw-pill tabular" title={hw.gpu_name || "System resources"}>
            <Cpu size={13} color="#38bdf8" />
            {vramGbTotal && (
              <span>
                VRAM {vramGbUsed}/{vramGbTotal}G
              </span>
            )}
            {hw.ram_total_gb > 0 && (
              <span>
                RAM {hw.ram_used_gb.toFixed(1)}/{hw.ram_total_gb.toFixed(0)}G
              </span>
            )}
          </div>
        )}

        <div style={{ display: "flex", gap: 6 }}>
          <button className="btn" onClick={handleCopyPacket} title="Copy Markdown handoff for Gemini Web">
            <Copy size={13} /> Packet
          </button>
          <button
            className="btn"
            onClick={() => invoke("open_external_url", { url: "https://gemini.google.com" })}
            title="Open Gemini Web"
          >
            <ExternalLink size={13} /> Gemini
          </button>
          <button className="btn" onClick={refreshTelemetry} title="Refresh local telemetry & hardware">
            <RefreshCw size={13} />
          </button>
          <button className="btn" onClick={() => setShowSettings(true)} title="Settings">
            <Settings size={13} />
          </button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <div className="sidebar-section">
            <div className="section-title">1. Engine / Gear</div>
            <div className="gear-grid">
              <button
                className={`gear-btn ${backend === "agy" ? "active" : ""}`}
                onClick={() => switchBackend("agy")}
              >
                <span>Antigravity</span>
                <span className="gear-sub">Google AI Pro</span>
              </button>
              <button
                className={`gear-btn ${backend === "claude" ? "active-claude" : ""}`}
                onClick={() => switchBackend("claude")}
              >
                <span>Claude CLI</span>
                <span className="gear-sub">Claude Pro</span>
              </button>
              <button
                className={`gear-btn ${backend === "gemini-api" ? "active-gemini-api" : ""}`}
                onClick={() => switchBackend("gemini-api")}
              >
                <span>Gemini API</span>
                <span className="gear-sub">Free Tier ($0)</span>
              </button>
              <button
                className={`gear-btn ${backend === "local" ? "active-local" : ""}`}
                onClick={() => switchBackend("local")}
              >
                <span>Local LLM</span>
                <span className="gear-sub">LM Studio</span>
              </button>
            </div>
          </div>

          <div className="sidebar-section">
            <div className="section-title">
              <span>2. Model</span>
              <div style={{ display: "flex", gap: 4 }}>
                <button
                  className="btn btn-sm"
                  onClick={() => setCustomModelMode((p) => !p)}
                  title="Toggle dropdown vs custom slug"
                >
                  {customModelMode ? "Picker" : "Custom"}
                </button>
                {(backend === "agy" || backend === "local" || backend === "gemini-api") && (
                  <button
                    className="btn btn-sm"
                    disabled={loadingModels}
                    onClick={handleFetchModels}
                    title="Fetch live model list from server (0 tokens)"
                  >
                    <RefreshCw size={11} /> {loadingModels ? "..." : "Fetch"}
                  </button>
                )}
              </div>
            </div>

            {backend === "gemini-api" && !customModelMode ? (
              <>
                <select
                  className="select"
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                >
                  {!visibleGeminiModels.some((m) => m.id === model) && (
                    <option value={model}>{model} (current)</option>
                  )}
                  {freeGeminiModels.length > 0 && (
                    <optgroup label="Free Tier ($0)">
                      {freeGeminiModels.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.display_name} ({m.id})
                        </option>
                      ))}
                    </optgroup>
                  )}
                  {!geminiFreeOnly && paidGeminiModels.length > 0 && (
                    <optgroup label="Paid API Tier">
                      {paidGeminiModels.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.display_name} ({m.id})
                        </option>
                      ))}
                    </optgroup>
                  )}
                  {!geminiFreeOnly && legacyGeminiModels.length > 0 && (
                    <optgroup label="Legacy">
                      {legacyGeminiModels.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.display_name} ({m.id})
                        </option>
                      ))}
                    </optgroup>
                  )}
                </select>
                <div className="toggle-row">
                  <label className="toggle-label">
                    <input
                      type="checkbox"
                      checked={geminiFreeOnly}
                      onChange={(e) => setGeminiFreeOnly(e.target.checked)}
                    />
                    <span>Show Free Tier ($0) only</span>
                  </label>
                  <button
                    className="btn btn-sm"
                    onClick={() =>
                      invoke("open_external_url", {
                        url: "https://aistudio.google.com/rate-limit",
                      })
                    }
                    title="View your live Free Tier limits in AI Studio"
                  >
                    <ExternalLink size={10} /> Limits
                  </button>
                </div>
                {!settings.gemini_api_key.trim() && (
                  <div style={{ fontSize: 11, color: "#fcd34d" }}>
                    No Gemini API key saved yet. Click the gear icon (top right) to paste it.
                  </div>
                )}
              </>
            ) : !customModelMode ? (
              <select
                className="select"
                value={model}
                onChange={(e) => setModel(e.target.value)}
              >
                {!modelChoices.includes(model) && <option value={model}>{model}</option>}
                {modelChoices.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            ) : (
              <input
                className="input"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="Type exact model slug..."
              />
            )}

            {backend === "agy" && (
              <>
                <select
                  className="select"
                  value={effort}
                  onChange={(e) => setEffort(e.target.value)}
                >
                  <option value="auto">Effort: auto (model default)</option>
                  <option value="low">Effort: low</option>
                  <option value="medium">Effort: medium</option>
                  <option value="high">Effort: high</option>
                  <option value="xhigh">Effort: xhigh</option>
                  <option value="max">Effort: max</option>
                </select>
                <select
                  className="select"
                  value={agyMode}
                  onChange={(e) => setAgyMode(e.target.value)}
                  title="Antigravity CLI execution/permission mode"
                >
                  <option value="default">Mode: default (ask rules)</option>
                  <option value="auto">Mode: auto (safe cmds auto)</option>
                  <option value="accept-edits">Mode: accept-edits</option>
                  <option value="plan">Mode: plan (outline first)</option>
                  <option value="bypass">Mode: skip permissions (headless MCP)</option>
                </select>
              </>
            )}
          </div>

          <div className="sidebar-section">
            <div className="section-title">
              <span>3. Live Quota (Manual)</span>
              <button
                className="btn btn-sm btn-primary"
                disabled={checkingQuota}
                onClick={checkAgyQuota}
                title="Manually query agy usage --json (0 tokens consumed, never auto-polls)"
              >
                <Gauge size={11} /> {checkingQuota ? "Checking..." : "Check Quota"}
              </button>
            </div>

            <div className="quota-card tabular">
              {agyQuotaError ? (
                <div style={{ fontSize: 11.5, color: "#fca5a5" }}>{agyQuotaError}</div>
              ) : agyQuotaGroups.length > 0 ? (
                <>
                  {agyQuotaGroups.map((g) => (
                    <div key={g.name}>
                      <div className="quota-group-title">{g.name}</div>
                      {g.buckets.map((b) => {
                        const pct = Math.max(0, Math.min(100, Math.round(b.remaining_fraction * 100)));
                        const label = b.window === "5h" ? "5-Hour" : b.window === "weekly" ? "Weekly" : b.name;
                        const reset = formatResetCountdown(b.reset_time);
                        return (
                          <div key={b.id} className="quota-bar-row">
                            <div className="quota-bar-meta">
                              <span>
                                {label}
                                {reset ? ` · ${reset}` : ""}
                              </span>
                              <strong style={{ color: "var(--text)" }}>{pct}%</strong>
                            </div>
                            <div className="progress-track">
                              <div className={fillClass(pct)} style={{ width: `${pct}%` }} />
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  ))}
                  <div className="toggle-row" style={{ marginTop: 2 }}>
                    <span style={{ fontSize: 10.5 }}>
                      Checked {agyQuotaCheckedAt} · 0 tok
                    </span>
                    <button
                      className="btn btn-sm"
                      onClick={() => setShowRawQuota((p) => !p)}
                    >
                      {showRawQuota ? "Hide JSON" : "Raw JSON"}
                    </button>
                  </div>
                </>
              ) : (
                <div style={{ fontSize: 11.5, color: "var(--muted)", lineHeight: 1.45 }}>
                  Click <strong>Check Quota</strong> to pull your Antigravity 5h &amp; weekly meters.
                  Never auto-refreshes; uses <strong>0 tokens</strong>.
                </div>
              )}

              {showRawQuota && agyQuotaRaw && (
                <pre className="log-box" style={{ maxHeight: 140, margin: 0 }}>
                  {agyQuotaRaw}
                </pre>
              )}
            </div>
          </div>

          <div className="sidebar-section">
            <div className="section-title">
              <span>4. Skills ({skills.length})</span>
              <span className="tabular">{activeSkills.length} active</span>
            </div>
            {skills.length === 0 ? (
              <div style={{ fontSize: 11.5, color: "var(--muted)" }}>
                No skills in <code>.agents/skills/</code> yet. Create one in the{" "}
                <strong>Skills</strong> tab.
              </div>
            ) : (
              <div className="skill-list">
                {skills.map((s) => (
                  <button
                    key={s.name}
                    title={s.description}
                    className={`skill-pill ${activeSkills.includes(s.name) ? "active" : ""}`}
                    onClick={() => toggleSkill(s.name)}
                  >
                    /{s.name}
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="sidebar-section">
            <div className="section-title">
              <span>5. Attached MCPs ({mcpServers.length})</span>
              <button className="btn btn-sm" onClick={() => setTab("mcp")}>
                <Plug size={10} /> Manage
              </button>
            </div>
            {mcpServers.length === 0 ? (
              <div style={{ fontSize: 11.5, color: "var(--muted)" }}>
                No MCPs attached. Add <strong>Agent Browser</strong> or <strong>Blender</strong> in
                the <strong>MCP</strong> tab.
              </div>
            ) : (
              <div className="skill-list">
                {mcpServers.map((m) => (
                  <button
                    key={m.id}
                    title={`${m.name}: ${m.command} ${m.args.join(" ")}`}
                    className={`mcp-pill ${activeMcps.includes(m.id) ? "active" : ""}`}
                    onClick={() => toggleMcp(m.id)}
                  >
                    @{m.id}
                  </button>
                ))}
              </div>
            )}
            {vaultEntries.some((v) => v.kind === "oauth_profile") && (
              <div style={{ marginTop: 4 }}>
                <div style={{ fontSize: 10.5, color: "var(--muted)", marginBottom: 3 }}>
                  Browser Session Profile (Zero-Password)
                </div>
                <select
                  className="select"
                  value={activeVaultProfile}
                  onChange={(e) => setActiveVaultProfile(e.target.value)}
                >
                  <option value="">None (fresh incognito session)</option>
                  {vaultEntries
                    .filter((v) => v.kind === "oauth_profile")
                    .map((v) => (
                      <option key={v.id} value={v.id}>
                        {v.label} ({v.id})
                      </option>
                    ))}
                </select>
              </div>
            )}
          </div>

          {usage.length > 0 && (
            <div className="sidebar-section">
              <div className="section-title">
                <span>Local Run Totals (5h)</span>
                <button className="btn btn-sm" onClick={() => setTab("telemetry")}>
                  Details
                </button>
              </div>
              <div className="usage-card tabular">
                {usage.map((u) => (
                  <div key={u.pool} className="usage-row" style={{ alignItems: "center" }}>
                    <span className={poolClass(u.pool)}>{poolLabel(u.pool)}</span>
                    <span>
                      {u.runs_5h} runs · {u.tokens_5h.toLocaleString()} tok
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </aside>

        <main className="main">
          <div className="tabs">
            <button
              className={`tab-btn ${tab === "run" ? "active" : ""}`}
              onClick={() => setTab("run")}
            >
              <Play size={13} /> Run
            </button>
            <button
              className={`tab-btn ${tab === "telemetry" ? "active" : ""}`}
              onClick={() => setTab("telemetry")}
            >
              <Activity size={13} /> Telemetry
            </button>
            <button
              className={`tab-btn ${tab === "skills" ? "active" : ""}`}
              onClick={() => setTab("skills")}
            >
              <Sparkles size={13} /> Skills
            </button>
            <button
              className={`tab-btn ${tab === "mcp" ? "active" : ""}`}
              onClick={() => setTab("mcp")}
            >
              <Network size={13} /> MCP Tools
              {mcpStatus.running && (
                <span className="status-pill status-done" style={{ marginLeft: 2 }}>
                  LIVE
                </span>
              )}
            </button>
            <button
              className={`tab-btn ${tab === "vault" ? "active" : ""}`}
              onClick={() => setTab("vault")}
            >
              <Shield size={13} /> Secret Vault
              {vaultEntries.length > 0 && (
                <span className="status-pill" style={{ background: "var(--bg)", marginLeft: 2 }}>
                  {vaultEntries.length}
                </span>
              )}
            </button>
          </div>

          {tab === "run" && (
            <div className="run-pane">
              <div className="feed">
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    fontSize: 12,
                    color: "var(--muted)",
                  }}
                >
                  <span>
                    Stream: <strong>{backend}</strong> / <code>{model}</code>
                    {activeRunId && (
                      <span className="tabular"> • {elapsedSec.toFixed(1)}s</span>
                    )}
                  </span>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span className="tabular">{lastStats}</span>
                    {steps.length > 0 && (
                      <button
                        className="btn btn-sm"
                        onClick={() => setShowSteps((p) => !p)}
                      >
                        {showSteps ? "Hide steps" : `Steps (${steps.length})`}
                      </button>
                    )}
                    <button
                      className="btn btn-sm"
                      onClick={async () => {
                        await navigator.clipboard.writeText(output);
                        notify("Output copied.");
                      }}
                    >
                      <Copy size={11} /> Copy
                    </button>
                    <button
                      className="btn btn-sm"
                      onClick={() => {
                        setOutput("");
                        setSteps([]);
                        setLastStats("");
                      }}
                    >
                      Clear
                    </button>
                  </div>
                </div>

                {showSteps && steps.length > 0 && (
                  <div className="step-strip tabular">
                    {steps.map((st, idx) => (
                      <div key={idx} className="step-item">
                        <span style={{ color: "var(--accent)", minWidth: 56 }}>{st.time}</span>
                        <span style={{ fontWeight: 600, color: "var(--text)" }}>
                          [{st.label}]
                        </span>
                        <span>{st.detail || st.state}</span>
                      </div>
                    ))}
                  </div>
                )}

                <div ref={outputRef} className="output-box">
                  {output || "Waiting for stream..."}
                </div>
              </div>

              <div className="composer">
                <textarea
                  value={prompt}
                  onChange={(e) => setPrompt(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                      handleRun();
                    }
                  }}
                  placeholder={`Ask ${backend} (${model})... Press Ctrl+Enter to run`}
                />
                {activeRunId ? (
                  <button className="btn btn-danger" onClick={handleCancel}>
                    <Square size={14} /> Stop
                  </button>
                ) : (
                  <button className="btn btn-primary" onClick={handleRun}>
                    <Play size={14} /> Run
                  </button>
                )}
              </div>
            </div>
          )}

          {tab === "telemetry" && (
            <div className="panel-scroll">
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <h3 style={{ margin: 0 }}>Split Quota Pool Telemetry</h3>
                <div style={{ display: "flex", gap: 8 }}>
                  <button className="btn btn-primary" disabled={checkingQuota} onClick={checkAgyQuota}>
                    <Gauge size={13} /> {checkingQuota ? "Checking..." : "Check Antigravity Quota (0 tok)"}
                  </button>
                  <button className="btn" onClick={refreshTelemetry}>
                    <RefreshCw size={13} /> Refresh Local DB
                  </button>
                  <button className="btn btn-danger" onClick={handleClearHistory}>
                    <Trash2 size={13} /> Clear History
                  </button>
                </div>
              </div>

              <div className="summary-grid">
                {usage.map((u) => (
                  <div key={u.pool} className="card tabular">
                    <div className="usage-card-head">
                      <span className={poolClass(u.pool)}>{poolLabel(u.pool)}</span>
                      <span style={{ fontSize: 11.5, color: "var(--muted)" }}>
                        {u.avg_duration_sec.toFixed(1)}s avg
                      </span>
                    </div>
                    <div className="usage-row">
                      <span>Last 5 hours</span>
                      <strong>
                        {u.runs_5h} runs • {u.tokens_5h.toLocaleString()} tok
                      </strong>
                    </div>
                    <div className="usage-row">
                      <span>Last 7 days</span>
                      <strong>
                        {u.runs_7d} runs • {u.tokens_7d.toLocaleString()} tok
                      </strong>
                    </div>
                    <div className="usage-row">
                      <span>Cache read (7d)</span>
                      <span>{u.cache_read_7d.toLocaleString()} tok</span>
                    </div>
                  </div>
                ))}
              </div>

              <table className="history-table tabular">
                <thead>
                  <tr>
                    <th>Time (UTC)</th>
                    <th>Src</th>
                    <th>Pool</th>
                    <th>Model</th>
                    <th>Duration</th>
                    <th>In / Out / Cache</th>
                    <th>Status</th>
                  </tr>
                </thead>
                <tbody>
                  {history.length === 0 ? (
                    <tr>
                      <td colSpan={7} style={{ color: "var(--muted)", textAlign: "center" }}>
                        No runs recorded yet.
                      </td>
                    </tr>
                  ) : (
                    history.map((r) => (
                      <tr key={r.id}>
                        <td>{r.started_at}</td>
                        <td>
                          <span className="status-pill" style={{ background: "var(--panel-alt)" }}>
                            {r.source.toUpperCase()}
                          </span>
                        </td>
                        <td>
                          <span className={poolClass(r.pool)}>{poolLabel(r.pool)}</span>
                        </td>
                        <td>
                          <code>{r.model}</code>
                        </td>
                        <td>{r.duration_seconds.toFixed(1)}s</td>
                        <td>
                          {r.input_tokens.toLocaleString()} / {r.output_tokens.toLocaleString()} /{" "}
                          {r.cache_read_tokens.toLocaleString()}
                        </td>
                        <td>
                          <span className={`status-pill status-${r.status}`}>{r.status}</span>
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
          )}

          {tab === "skills" && (
            <div className="panel-scroll">
              <div className="skills-grid">
                <div className="card">
                  <div className="section-title" style={{ marginBottom: 8 }}>
                    Workspace Skills (.agents/skills/)
                  </div>
                  {skills.length === 0 ? (
                    <div style={{ fontSize: 12.5, color: "var(--muted)" }}>
                      Select a project folder containing <code>.agents/skills/</code>, or create a
                      skill on the right.
                    </div>
                  ) : (
                    <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                      {skills.map((s) => (
                        <div
                          key={s.name}
                          className="usage-card"
                          style={{
                            cursor: "pointer",
                            borderColor:
                              selectedSkill?.name === s.name
                                ? "var(--accent)"
                                : "var(--border)",
                          }}
                          onClick={() => setSelectedSkill(s)}
                        >
                          <div className="usage-card-head">
                            <strong>/{s.name}</strong>
                            <div style={{ display: "flex", gap: 6 }}>
                              {s.synced_to_claude && (
                                <span className="status-pill status-done">Claude synced</span>
                              )}
                              <button
                                className={`skill-pill ${
                                  activeSkills.includes(s.name) ? "active" : ""
                                }`}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  toggleSkill(s.name);
                                }}
                              >
                                {activeSkills.includes(s.name) ? "Active" : "Enable"}
                              </button>
                            </div>
                          </div>
                          <div style={{ fontSize: 11.5, color: "var(--muted)" }}>
                            {s.description}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                <div className="card">
                  <div className="section-title" style={{ marginBottom: 8 }}>
                    Create New Skill
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Name (slug)</label>
                    <input
                      className="input"
                      value={newSkillName}
                      onChange={(e) => setNewSkillName(e.target.value)}
                      placeholder="e.g. rust-safety-audit"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Description</label>
                    <input
                      className="input"
                      value={newSkillDesc}
                      onChange={(e) => setNewSkillDesc(e.target.value)}
                      placeholder="When should agents apply this skill?"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 10 }}>
                    <label>Instructions (Markdown body)</label>
                    <textarea
                      className="textarea-sm"
                      rows={6}
                      value={newSkillBody}
                      onChange={(e) => setNewSkillBody(e.target.value)}
                    />
                  </div>
                  <button className="btn btn-primary" onClick={handleCreateSkill}>
                    <Plus size={13} /> Save SKILL.md
                  </button>
                </div>
              </div>

              {selectedSkill && (
                <div className="card">
                  <div className="section-title" style={{ marginBottom: 8 }}>
                    <span>Preview: /{selectedSkill.name}</span>
                    <span style={{ fontSize: 11 }}>{selectedSkill.dir}</span>
                  </div>
                  <pre className="log-box" style={{ maxHeight: 280 }}>
                    {selectedSkill.body}
                  </pre>
                </div>
              )}

              <div className="card">
                <div className="section-title" style={{ marginBottom: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span>ECC Library (affaan-m/ECC)</span>
                    {eccStatus?.update_available && (
                      <span className="status-pill status-running">Update available</span>
                    )}
                    {eccStatus?.installed && !eccStatus?.update_available && (
                      <span className="status-pill status-done">Installed</span>
                    )}
                  </div>
                  <div style={{ display: "flex", gap: 6 }}>
                    <button
                      className="btn btn-sm"
                      disabled={eccChecking}
                      onClick={handleCheckEccUpdates}
                    >
                      <RefreshCw size={11} /> {eccChecking ? "Checking..." : "Check Updates"}
                    </button>
                    <button
                      className="btn btn-sm btn-primary"
                      disabled={eccSyncing}
                      onClick={handleSyncEcc}
                    >
                      {eccSyncing
                        ? "Syncing..."
                        : eccStatus?.installed
                        ? "Update ECC"
                        : "Install ECC"}
                    </button>
                    <button
                      className="btn btn-sm"
                      onClick={() =>
                        invoke("open_external_url", {
                          url: "https://github.com/affaan-m/ECC/releases",
                        })
                      }
                      title="View ECC releases on GitHub"
                    >
                      <ExternalLink size={11} /> Releases
                    </button>
                  </div>
                </div>

                <div style={{ fontSize: 11.5, color: "var(--muted)", marginBottom: 10 }}>
                  Stored privately in CClutch Break app data (never committed to your game repos).{" "}
                  {eccStatus?.installed ? (
                    <>
                      Installed:{" "}
                      <code>{eccStatus.installed_version || eccStatus.installed_commit || "local"}</code>{" "}
                      ({eccStatus.skill_count} skills)
                      {eccStatus.latest_version && (
                        <>
                          {" "}
                          · Latest: <code>{eccStatus.latest_version}</code>
                        </>
                      )}
                      {eccStatus.last_checked_at ? ` · Checked ${eccStatus.last_checked_at}` : ""}
                    </>
                  ) : (
                    <>Click <strong>Install ECC</strong> to download skills once (requires Git).</>
                  )}
                </div>

                {eccStatus?.installed && (
                  <>
                    <div
                      style={{
                        display: "flex",
                        gap: 10,
                        alignItems: "center",
                        marginBottom: 10,
                        flexWrap: "wrap",
                      }}
                    >
                      <input
                        className="input"
                        style={{ flex: 1, minWidth: 200 }}
                        value={eccSearch}
                        onChange={(e) => setEccSearch(e.target.value)}
                        placeholder="Filter ECC skills by name or description..."
                      />
                      <label className="toggle-label" style={{ fontSize: 11.5 }}>
                        <input
                          type="checkbox"
                          checked={eccSyncClaude}
                          onChange={(e) => setEccSyncClaude(e.target.checked)}
                        />
                        <span>Also mirror to .claude/skills/</span>
                      </label>
                    </div>

                    {eccSkills.length === 0 ? (
                      <div style={{ fontSize: 12, color: "var(--muted)" }}>
                        No SKILL.md files found under ECC's <code>skills/</code> folder yet.
                      </div>
                    ) : (
                      <div style={{ display: "flex", flexDirection: "column", gap: 8, maxHeight: 340, overflowY: "auto" }}>
                        {eccSkills
                          .filter((s) => {
                            const q = eccSearch.trim().toLowerCase();
                            if (!q) return true;
                            return (
                              s.name.toLowerCase().includes(q) ||
                              s.description.toLowerCase().includes(q)
                            );
                          })
                          .map((s) => (
                            <div
                              key={s.name}
                              className="usage-card"
                              style={{
                                cursor: "pointer",
                                borderColor:
                                  selectedEccSkill?.name === s.name
                                    ? "var(--accent)"
                                    : "var(--border)",
                              }}
                              onClick={() => setSelectedEccSkill(s)}
                            >
                              <div className="usage-card-head">
                                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                                  <strong>/{s.name}</strong>
                                  {s.installed_in_project && (
                                    <span className="status-pill status-done">In project</span>
                                  )}
                                </div>
                                <button
                                  className="btn btn-sm btn-primary"
                                  disabled={!projectDir}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleInstallEccSkill(s.name);
                                  }}
                                  title={
                                    projectDir
                                      ? `Copy /${s.name} into .agents/skills/`
                                      : "Select a project folder first"
                                  }
                                >
                                  {s.installed_in_project ? "Re-sync" : "Install"}
                                </button>
                              </div>
                              <div style={{ fontSize: 11.5, color: "var(--muted)" }}>
                                {s.description}
                              </div>
                            </div>
                          ))}
                      </div>
                    )}
                  </>
                )}

                {selectedEccSkill && (
                  <div style={{ marginTop: 10 }}>
                    <div className="section-title" style={{ marginBottom: 6 }}>
                      <span>ECC Preview: /{selectedEccSkill.name}</span>
                      <span style={{ fontSize: 11 }}>{selectedEccSkill.rel_path}</span>
                    </div>
                    <pre className="log-box" style={{ maxHeight: 220 }}>
                      {selectedEccSkill.body}
                    </pre>
                  </div>
                )}
              </div>
            </div>
          )}

          {tab === "mcp" && (
            <div className="panel-scroll">
              <div className="card">
                <div className="section-title" style={{ marginBottom: 10 }}>
                  <span>Unified MCP Attachments (Shared Across All 4 Gears)</span>
                  <span className="tabular">{activeMcps.length} active</span>
                </div>
                <div style={{ fontSize: 12, color: "var(--muted)", marginBottom: 12, lineHeight: 1.45 }}>
                  Attach local stdio MCP servers once in CClutch Break. Active <code>@server</code>{" "}
                  pills sync into <code>.agents/mcp_config.json</code> for Antigravity, pass via{" "}
                  <code>--mcp-config</code> for Claude CLI, and connect directly over JSON-RPC 2.0
                  stdio for <strong>Gemini API</strong> and <strong>Local LLM</strong>.
                </div>

                <div className="section-title" style={{ marginBottom: 6 }}>
                  One-Click Presets
                </div>
                <div className="preset-grid" style={{ marginBottom: 14 }}>
                  {MCP_PRESETS.map((p) => {
                    const already = mcpServers.some((s) => s.id === p.id);
                    return (
                      <div key={p.id} className="usage-card">
                        <div className="usage-card-head">
                          <strong>{p.name}</strong>
                          <button
                            className="btn btn-sm btn-primary"
                            disabled={already}
                            onClick={() => handleAddPresetMcp(p)}
                          >
                            {already ? "Added" : "+ Attach"}
                          </button>
                        </div>
                        <div style={{ fontSize: 11, color: "var(--muted)", marginBottom: 5 }}>
                          {p.description}
                        </div>
                        <div style={{ fontSize: 10.5, color: "#7dd3fc" }}>
                          <code>{p.install_hint}</code>
                        </div>
                      </div>
                    );
                  })}
                </div>

                <div className="section-title" style={{ marginBottom: 6 }}>
                  Your Attached Servers ({mcpServers.length})
                </div>
                {mcpServers.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--muted)", marginBottom: 12 }}>
                    No servers attached yet. Click a preset above or add a custom stdio server below.
                  </div>
                ) : (
                  <div style={{ display: "flex", flexDirection: "column", gap: 8, marginBottom: 14 }}>
                    {mcpServers.map((s) => {
                      const testRes = mcpTestResults[s.id];
                      const isActive = activeMcps.includes(s.id);
                      return (
                        <div key={s.id} className="usage-card">
                          <div className="usage-card-head">
                            <div>
                              <strong>@{s.id}</strong>{" "}
                              <span style={{ color: "var(--muted)" }}>— {s.name}</span>
                            </div>
                            <div style={{ display: "flex", gap: 6 }}>
                              <button
                                className={`mcp-pill ${isActive ? "active" : ""}`}
                                onClick={() => toggleMcp(s.id)}
                              >
                                {isActive ? "Active" : "Enable"}
                              </button>
                              <button
                                className="btn btn-sm"
                                disabled={testingMcpId === s.id}
                                onClick={() => handleTestMcp(s)}
                              >
                                {testingMcpId === s.id ? "Testing..." : "Test Tools"}
                              </button>
                              <button
                                className="btn btn-sm btn-danger"
                                onClick={() => handleRemoveMcp(s.id)}
                              >
                                <Trash2 size={11} />
                              </button>
                            </div>
                          </div>
                          <div style={{ fontSize: 11, color: "var(--muted)" }}>
                            Command: <code>{s.command} {s.args.join(" ")}</code>
                          </div>
                          {testRes && (
                            <div
                              style={{
                                marginTop: 6,
                                fontSize: 11,
                                color: testRes.ok ? "#86efac" : "#fca5a5",
                              }}
                            >
                              {testRes.ok
                                ? `Connected · ${testRes.tool_count} tools: ${testRes.tool_names.slice(0, 10).join(", ")}${testRes.tool_names.length > 10 ? "..." : ""}`
                                : `Error: ${testRes.error}`}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}

                <div className="section-title" style={{ marginBottom: 6 }}>
                  Add Custom Stdio MCP Server
                </div>
                <div className="form-grid" style={{ marginBottom: 8 }}>
                  <div className="field">
                    <label>Server ID (lowercase slug)</label>
                    <input
                      className="input"
                      value={newMcpId}
                      onChange={(e) => setNewMcpId(e.target.value)}
                      placeholder="e.g. filesystem"
                    />
                  </div>
                  <div className="field">
                    <label>Display Name</label>
                    <input
                      className="input"
                      value={newMcpName}
                      onChange={(e) => setNewMcpName(e.target.value)}
                      placeholder="e.g. Local Filesystem MCP"
                    />
                  </div>
                  <div className="field">
                    <label>Executable Command</label>
                    <input
                      className="input"
                      value={newMcpCmd}
                      onChange={(e) => setNewMcpCmd(e.target.value)}
                      placeholder="e.g. npx or uvx or agent-browser"
                    />
                  </div>
                  <div className="field">
                    <label>Arguments (space-separated)</label>
                    <input
                      className="input"
                      value={newMcpArgs}
                      onChange={(e) => setNewMcpArgs(e.target.value)}
                      placeholder="e.g. mcp or -y @modelcontextprotocol/server-..."
                    />
                  </div>
                </div>
                <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                  <input
                    className="input"
                    value={newMcpDesc}
                    onChange={(e) => setNewMcpDesc(e.target.value)}
                    placeholder="Short description (optional)"
                  />
                  <button className="btn btn-primary" onClick={handleAddCustomMcp}>
                    <Plus size={13} /> Add Server
                  </button>
                </div>
              </div>

              <div className="notice">
                <strong>Private Local Setup (Zero Secrets on GitHub):</strong> CClutch Break
                generates your FastMCP 4 + GitHub OAuth bridge (<code>agent_router.py</code>,{" "}
                <code>.env</code>, <code>requirements.txt</code>, <code>start_bridge.bat</code>)
                strictly inside your local OS app data folder—never inside your repo. Dispatched
                runs log straight into the same SQLite database tagged <code>MCP</code>.
                <br />
                Note: Gemini Web custom Connected Apps generally require a personal Google account,
                English, Keep Activity enabled, and regional rollout availability.
              </div>

              <div className="card">
                <div className="section-title" style={{ marginBottom: 10 }}>
                  <span>MCP Bridge Wizard (FastMCP 4 + Streamable HTTP)</span>
                  <span className={`status-pill ${mcpStatus.running ? "status-done" : "status-cancelled"}`}>
                    {mcpStatus.running ? "Running" : mcpStatus.generated ? "Generated" : "Not set up"}
                  </span>
                </div>

                <div className="form-grid">
                  <div className="field">
                    <label>Allowed Workspace Root Folder</label>
                    <div style={{ display: "flex", gap: 6 }}>
                      <input
                        className="input"
                        value={mcpCfg.allowed_root}
                        onChange={(e) => setMcpCfg({ ...mcpCfg, allowed_root: e.target.value })}
                        placeholder="C:\Projects"
                      />
                      <button className="btn" onClick={pickMcpRoot}>
                        <FolderOpen size={13} />
                      </button>
                    </div>
                  </div>
                  <div className="field">
                    <label>HTTPS Base URL (e.g. Tailscale Funnel)</label>
                    <input
                      className="input"
                      value={mcpCfg.base_url}
                      onChange={(e) => setMcpCfg({ ...mcpCfg, base_url: e.target.value })}
                      placeholder="https://your-device.tailnet.ts.net"
                    />
                  </div>
                  <div className="field">
                    <label>GitHub OAuth App Client ID</label>
                    <input
                      className="input"
                      value={mcpCfg.github_client_id}
                      onChange={(e) =>
                        setMcpCfg({ ...mcpCfg, github_client_id: e.target.value })
                      }
                      placeholder="Iv1.xxxxxxxx"
                    />
                  </div>
                  <div className="field">
                    <label>GitHub OAuth App Client Secret</label>
                    <input
                      className="input"
                      type="password"
                      value={mcpCfg.github_client_secret}
                      onChange={(e) =>
                        setMcpCfg({ ...mcpCfg, github_client_secret: e.target.value })
                      }
                      placeholder="Stored only in local app data .env"
                    />
                  </div>
                  <div className="field">
                    <label>Allowed GitHub Usernames (Required — comma-separated)</label>
                    <input
                      className="input"
                      value={mcpCfg.allowed_github_users}
                      onChange={(e) =>
                        setMcpCfg({ ...mcpCfg, allowed_github_users: e.target.value })
                      }
                      placeholder="your-github-username"
                    />
                  </div>
                  <div className="field">
                    <label>Local Port</label>
                    <input
                      className="input"
                      type="number"
                      value={mcpCfg.port}
                      onChange={(e) =>
                        setMcpCfg({ ...mcpCfg, port: Number(e.target.value) || 8787 })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>Python 3.11+ Binary</label>
                    <input
                      className="input"
                      value={mcpCfg.python_binary}
                      onChange={(e) => setMcpCfg({ ...mcpCfg, python_binary: e.target.value })}
                    />
                  </div>
                  <div className="field">
                    <label>AGY Fast Model Alias</label>
                    <input
                      className="input"
                      value={mcpCfg.agy_fast_model}
                      onChange={(e) => setMcpCfg({ ...mcpCfg, agy_fast_model: e.target.value })}
                    />
                  </div>
                  <div className="field">
                    <label>AGY Deep Model Alias</label>
                    <input
                      className="input"
                      value={mcpCfg.agy_deep_model}
                      onChange={(e) => setMcpCfg({ ...mcpCfg, agy_deep_model: e.target.value })}
                    />
                  </div>
                  <div className="field">
                    <label>Local LLM OpenAI URL</label>
                    <input
                      className="input"
                      value={mcpCfg.local_api_url}
                      onChange={(e) => setMcpCfg({ ...mcpCfg, local_api_url: e.target.value })}
                    />
                  </div>
                  <div className="field">
                    <label>Local LLM Model &amp; Max Tokens</label>
                    <div style={{ display: "flex", gap: 6 }}>
                      <input
                        className="input"
                        value={mcpCfg.local_model}
                        onChange={(e) => setMcpCfg({ ...mcpCfg, local_model: e.target.value })}
                      />
                      <input
                        className="input"
                        type="number"
                        style={{ maxWidth: 110 }}
                        value={mcpCfg.local_max_tokens}
                        onChange={(e) =>
                          setMcpCfg({
                            ...mcpCfg,
                            local_max_tokens: Number(e.target.value) || 24000,
                          })
                        }
                      />
                    </div>
                  </div>
                </div>

                <div style={{ display: "flex", flexWrap: "wrap", gap: 8, marginTop: 12 }}>
                  <button className="btn btn-primary" onClick={handleGenerateMcp}>
                    Save &amp; Generate Local Bridge
                  </button>
                  {mcpStatus.running ? (
                    <button className="btn btn-danger" onClick={handleStopMcp}>
                      <Square size={13} /> Stop Bridge
                    </button>
                  ) : (
                    <button
                      className="btn btn-amber"
                      disabled={!mcpStatus.generated}
                      onClick={handleStartMcp}
                    >
                      <Play size={13} /> Start Bridge
                    </button>
                  )}
                  <button
                    className="btn"
                    onClick={() => invoke("open_bridge_folder")}
                  >
                    <FolderOpen size={13} /> Open Bridge Folder
                  </button>
                </div>

                {bridgeInfo && (
                  <pre className="log-box" style={{ marginTop: 12 }}>
                    {`Generated in: ${bridgeInfo.dir}
GitHub OAuth Callback URL: ${bridgeInfo.callback_url}
MCP Endpoint URL:          ${bridgeInfo.mcp_endpoint}

First-time setup inside that folder:
  pip install -r requirements.txt
  tailscale funnel --bg ${mcpCfg.port}`}
                  </pre>
                )}
              </div>

              <div className="card">
                <div className="section-title" style={{ marginBottom: 8 }}>
                  <span>Bridge Process Logs</span>
                  <button
                    className="btn btn-sm"
                    onClick={() => setMcpLogs([])}
                  >
                    Clear
                  </button>
                </div>
                <pre className="log-box">
                  {mcpLogs.length > 0
                    ? mcpLogs.join("\n")
                    : "No bridge logs yet. Click Generate, install requirements.txt once, then Start Bridge."}
                </pre>
              </div>
            </div>
          )}
          {tab === "vault" && (
            <div className="panel-scroll">
              <div className="notice">
                <strong>Zero-Knowledge Browser Vault (AI Never Sees Your Passwords):</strong>
                <br />• <strong>Google / ElevenLabs / 2FA Accounts (OAuth Profiles):</strong>{" "}
                Creates an isolated local Chrome profile inside your OS app data folder. Click{" "}
                <strong>Open Browser to Sign In</strong> to log in manually once with Google/2FA—the
                AI reuses that authenticated session without ever seeing your email, password, or
                2FA codes.
                <br />• <strong>Username + Password Sites (Encrypted Auth Vault):</strong> Pipes
                your password directly over <code>stdin</code> into{" "}
                <code>agent-browser auth save</code> encrypted with a local 256-bit key. CClutch
                Break never stores your password, and the AI only references the alias (
                <code>auth login &lt;id&gt;</code>).
              </div>

              <div className="card">
                <div className="section-title" style={{ marginBottom: 8 }}>
                  Quick-Add OAuth / Google SSO Profiles
                </div>
                <div className="preset-grid">
                  {VAULT_OAUTH_PRESETS.map((p) => {
                    const exists = vaultEntries.some((v) => v.id === p.id);
                    return (
                      <div key={p.id} className="usage-card">
                        <div className="usage-card-head">
                          <strong>{p.label}</strong>
                          <button
                            className="btn btn-sm btn-primary"
                            disabled={exists}
                            onClick={() => handleCreateOauthPreset(p)}
                          >
                            {exists ? "Added" : "+ Create"}
                          </button>
                        </div>
                        <div style={{ fontSize: 11, color: "var(--muted)" }}>{p.notes}</div>
                      </div>
                    );
                  })}
                </div>
              </div>

              <div className="card">
                <div className="section-title" style={{ marginBottom: 8 }}>
                  Saved Vault Accounts ({vaultEntries.length})
                </div>
                {vaultEntries.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--muted)" }}>
                    No accounts saved yet. Add <strong>Google + ElevenLabs</strong> above or create
                    a custom entry below.
                  </div>
                ) : (
                  <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                    {vaultEntries.map((v) => {
                      const isOauth = v.kind === "oauth_profile";
                      const isSelected = activeVaultProfile === v.id;
                      return (
                        <div key={v.id} className="usage-card">
                          <div className="usage-card-head">
                            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                              <strong>{v.label}</strong>
                              <span
                                className={`status-pill ${
                                  isOauth ? "status-running" : "status-done"
                                }`}
                              >
                                {isOauth ? "OAUTH PROFILE" : "AUTH VAULT"}
                              </span>
                              <code>{v.id}</code>
                            </div>
                            <div style={{ display: "flex", gap: 6 }}>
                              {isOauth && (
                                <>
                                  <button
                                    className={`mcp-pill ${isSelected ? "active" : ""}`}
                                    onClick={() =>
                                      setActiveVaultProfile(isSelected ? "" : v.id)
                                    }
                                  >
                                    {isSelected ? "Active Session" : "Use Session"}
                                  </button>
                                  <button
                                    className="btn btn-sm btn-primary"
                                    disabled={openingVaultId === v.id}
                                    onClick={() => handleOpenVaultLogin(v.id)}
                                  >
                                    <ExternalLink size={11} />{" "}
                                    {openingVaultId === v.id
                                      ? "Opening..."
                                      : "Open Browser to Sign In"}
                                  </button>
                                </>
                              )}
                              <button
                                className="btn btn-sm btn-danger"
                                onClick={() => handleDeleteVaultEntry(v.id)}
                              >
                                <Trash2 size={11} />
                              </button>
                            </div>
                          </div>
                          <div style={{ fontSize: 11, color: "var(--muted)" }}>
                            URL: <code>{v.url}</code>
                            {v.notes ? ` · ${v.notes}` : ""}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              <div className="skills-grid">
                <div className="card">
                  <div className="section-title" style={{ marginBottom: 8 }}>
                    Add Custom OAuth / SSO Browser Profile
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Profile ID (slug)</label>
                    <input
                      className="input"
                      value={oauthId}
                      onChange={(e) => setOauthId(e.target.value)}
                      placeholder="e.g. figma-google"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Display Name</label>
                    <input
                      className="input"
                      value={oauthLabel}
                      onChange={(e) => setOauthLabel(e.target.value)}
                      placeholder="e.g. Figma (Google SSO)"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Sign-In URL (HTTPS)</label>
                    <input
                      className="input"
                      value={oauthUrl}
                      onChange={(e) => setOauthUrl(e.target.value)}
                      placeholder="https://..."
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 10 }}>
                    <label>Notes (optional)</label>
                    <input
                      className="input"
                      value={oauthNotes}
                      onChange={(e) => setOauthNotes(e.target.value)}
                      placeholder="e.g. Uses Google OAuth"
                    />
                  </div>
                  <button className="btn btn-primary" onClick={handleCreateCustomOauth}>
                    <Plus size={13} /> Create OAuth Profile
                  </button>
                </div>

                <div className="card">
                  <div className="section-title" style={{ marginBottom: 8 }}>
                    Add Encrypted Password Login (Non-OAuth Sites)
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Login Alias (slug the AI calls)</label>
                    <input
                      className="input"
                      value={pwId}
                      onChange={(e) => setPwId(e.target.value)}
                      placeholder="e.g. my-portal"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Display Name</label>
                    <input
                      className="input"
                      value={pwLabel}
                      onChange={(e) => setPwLabel(e.target.value)}
                      placeholder="e.g. Staging Dashboard"
                    />
                  </div>
                  <div className="field" style={{ marginBottom: 8 }}>
                    <label>Login Page URL (HTTPS)</label>
                    <input
                      className="input"
                      value={pwUrl}
                      onChange={(e) => setPwUrl(e.target.value)}
                      placeholder="https://app.example.com/login"
                    />
                  </div>
                  <div className="form-grid" style={{ marginBottom: 10 }}>
                    <div className="field">
                      <label>Username / Email</label>
                      <input
                        className="input"
                        value={pwUser}
                        onChange={(e) => setPwUser(e.target.value)}
                        placeholder="user@example.com"
                      />
                    </div>
                    <div className="field">
                      <label>Password (piped via stdin, never stored in app)</label>
                      <input
                        className="input"
                        type="password"
                        value={pwSecret}
                        onChange={(e) => setPwSecret(e.target.value)}
                        placeholder="••••••••"
                      />
                    </div>
                  </div>
                  <button
                    className="btn btn-primary"
                    disabled={savingPw}
                    onClick={handleSaveVaultPassword}
                  >
                    <Shield size={13} /> {savingPw ? "Encrypting..." : "Save to Auth Vault"}
                  </button>
                </div>
              </div>
            </div>
          )}
        </main>
      </div>

      {showSettings && (
        <div className="modal-backdrop" onClick={() => setShowSettings(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3 style={{ margin: 0 }}>Settings (Local App Data Only)</h3>
            <div className="field">
              <label>Local OpenAI-Compatible URL (LM Studio / Ollama)</label>
              <input
                className="input"
                value={settings.local_api_url}
                onChange={(e) => setSettings({ ...settings, local_api_url: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Default Local Model Slug</label>
              <input
                className="input"
                value={settings.local_default_model}
                onChange={(e) =>
                  setSettings({ ...settings, local_default_model: e.target.value })
                }
              />
            </div>
            <div className="field">
              <label>Antigravity CLI Binary</label>
              <input
                className="input"
                value={settings.agy_binary}
                onChange={(e) => setSettings({ ...settings, agy_binary: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Claude Code CLI Binary</label>
              <input
                className="input"
                value={settings.claude_binary}
                onChange={(e) => setSettings({ ...settings, claude_binary: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Gemini API Key (Optional — stored locally, never committed)</label>
              <input
                className="input"
                type="password"
                value={settings.gemini_api_key}
                onChange={(e) => setSettings({ ...settings, gemini_api_key: e.target.value })}
                placeholder="AIza..."
              />
            </div>
            <div className="field">
              <label>Default Gemini API Model (Free Tier recommended: gemini-helium)</label>
              <input
                className="input"
                value={settings.gemini_default_model}
                onChange={(e) =>
                  setSettings({ ...settings, gemini_default_model: e.target.value })
                }
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 4 }}>
              <button className="btn" onClick={() => setShowSettings(false)}>
                Cancel
              </button>
              <button className="btn btn-primary" onClick={handleSaveSettings}>
                Save
              </button>
            </div>
          </div>
        </div>
      )}

      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}
