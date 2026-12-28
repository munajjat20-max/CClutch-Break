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
  Network,
  Play,
  Plus,
  RefreshCw,
  Settings,
  Sparkles,
  Square,
  Trash2,
  Zap,
} from "lucide-react";
import type {
  AppSettings,
  Backend,
  GeneratedBridgeInfo,
  HardwareStats,
  McpBridgeConfig,
  McpStatus,
  PoolSummary,
  RunEvent,
  RunRecord,
  Skill,
  StepItem,
  Tab,
} from "./types";

const APP_VERSION = "0.2.1";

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
  "gemini-api": ["gemini-2.5-flash", "gemini-2.5-pro"],
  local: ["local-model"],
};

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

export default function App() {
  const [tab, setTab] = useState<Tab>("run");
  const [projectDir, setProjectDir] = useState("");
  const [backend, setBackend] = useState<Backend>("agy");
  const [model, setModel] = useState("default");
  const [effort, setEffort] = useState("auto");
  const [modelChoices, setModelChoices] = useState<string[]>(DEFAULT_MODELS.agy);
  const [prompt, setPrompt] = useState("");
  const [skills, setSkills] = useState<Skill[]>([]);
  const [activeSkills, setActiveSkills] = useState<string[]>([]);
  const [selectedSkill, setSelectedSkill] = useState<Skill | null>(null);
  const [newSkillName, setNewSkillName] = useState("");
  const [newSkillDesc, setNewSkillDesc] = useState("");
  const [newSkillBody, setNewSkillBody] = useState(
    "# Guidelines\n\n- Keep changes minimal and verify builds."
  );

  const [usage, setUsage] = useState<PoolSummary[]>([]);
  const [history, setHistory] = useState<RunRecord[]>([]);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [output, setOutput] = useState(
    "Ready. Pick a project folder, shift gears, and run a prompt."
  );
  const [steps, setSteps] = useState<StepItem[]>([]);
  const [showSteps, setShowSteps] = useState(true);
  const [lastStats, setLastStats] = useState("");
  const [elapsedSec, setElapsedSec] = useState(0);
  const [agyQuota, setAgyQuota] = useState<string | null>(null);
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
    gemini_default_model: "gemini-2.5-flash",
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

  useEffect(() => {
    invoke<AppSettings>("get_settings").then((cfg) => {
      setSettings(cfg);
      if (cfg.last_project_dir) {
        setProjectDir(cfg.last_project_dir);
        refreshSkills(cfg.last_project_dir);
      }
    });
    invoke<McpBridgeConfig>("get_mcp_config").then((m) => setMcpCfg(m));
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
    const list = DEFAULT_MODELS[next];
    setModelChoices(list);
    if (next === "local") {
      setModel(settings.local_default_model || "local-model");
    } else if (next === "gemini-api") {
      setModel(settings.gemini_default_model || "gemini-2.5-flash");
    } else {
      setModel("default");
    }
  };

  const handleFetchModels = async () => {
    try {
      const found = await invoke<string[]>("fetch_models", { backend });
      if (found.length === 0) {
        notify("No dynamic models returned.");
        return;
      }
      setModelChoices(backend === "agy" ? ["default", ...found] : found);
      notify(`Loaded ${found.length} models for ${backend}.`);
    } catch (e) {
      notify(`Model fetch failed: ${String(e)}`);
    }
  };

  const pickFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      setProjectDir(selected);
      refreshSkills(selected);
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
        prompt,
        activeSkills,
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
    setAgyQuota("Checking agy usage --json...");
    try {
      const data = await invoke<Record<string, unknown>>("get_agy_quota");
      setAgyQuota(JSON.stringify(data, null, 2));
    } catch (e) {
      setAgyQuota(String(e));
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

  const handleSaveSettings = async () => {
    await invoke("save_settings", { newSettings: settings });
    setShowSettings(false);
    notify("Settings saved locally.");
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
          <button className="btn" onClick={refreshTelemetry} title="Refresh telemetry & hardware">
            <RefreshCw size={13} />
          </button>
          <button className="btn" onClick={() => setShowSettings(true)} title="Settings">
            <Settings size={13} />
          </button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <div>
            <div className="section-title">Gear / Backend</div>
            <div className="gear-grid">
              <button
                className={`gear-btn ${backend === "agy" ? "active" : ""}`}
                onClick={() => switchBackend("agy")}
              >
                Antigravity
              </button>
              <button
                className={`gear-btn ${backend === "claude" ? "active-claude" : ""}`}
                onClick={() => switchBackend("claude")}
              >
                Claude CLI
              </button>
              <button
                className={`gear-btn ${backend === "gemini-api" ? "active-gemini-api" : ""}`}
                onClick={() => switchBackend("gemini-api")}
              >
                Gemini API
              </button>
              <button
                className={`gear-btn ${backend === "local" ? "active-local" : ""}`}
                onClick={() => switchBackend("local")}
              >
                Local LLM
              </button>
            </div>

            <div style={{ display: "flex", gap: 6, marginTop: 8 }}>
              <input
                className="input"
                list="model-suggestions"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="Model slug"
              />
              <datalist id="model-suggestions">
                {modelChoices.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
              {(backend === "agy" || backend === "local") && (
                <button
                  className="btn"
                  onClick={handleFetchModels}
                  title="Fetch available models"
                >
                  <RefreshCw size={12} />
                </button>
              )}
            </div>

            {backend === "agy" && (
              <div style={{ marginTop: 6 }}>
                <select
                  className="select"
                  value={effort}
                  onChange={(e) => setEffort(e.target.value)}
                >
                  <option value="auto">Effort: auto (use slug default)</option>
                  <option value="low">Effort: low</option>
                  <option value="medium">Effort: medium</option>
                  <option value="high">Effort: high</option>
                  <option value="xhigh">Effort: xhigh</option>
                  <option value="max">Effort: max</option>
                </select>
              </div>
            )}
          </div>

          <div>
            <div className="section-title">
              <span>Skills ({skills.length})</span>
              <span className="tabular">{activeSkills.length} active</span>
            </div>
            {skills.length === 0 ? (
              <div style={{ fontSize: 11.5, color: "var(--muted)" }}>
                No skills found in <code>.agents/skills/</code>. Add one in the{" "}
                <strong>Skills</strong> tab or copy from <code>skills.example/</code>.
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

          <div>
            <div className="section-title">
              <span>Pools (5h / 7d)</span>
              <button
                className="btn"
                style={{ padding: "2px 6px", fontSize: 10.5 }}
                onClick={checkAgyQuota}
              >
                agy quota
              </button>
            </div>
            {usage.length === 0 ? (
              <div style={{ fontSize: 11.5, color: "var(--muted)" }}>No runs logged yet.</div>
            ) : (
              usage.map((u) => (
                <div key={u.pool} className="usage-card tabular">
                  <div className="usage-card-head">
                    <span className={poolClass(u.pool)}>{poolLabel(u.pool)}</span>
                    <span style={{ color: "var(--muted)" }}>
                      {u.avg_duration_sec.toFixed(1)}s avg
                    </span>
                  </div>
                  <div className="usage-row">
                    <span>5h</span>
                    <span>
                      {u.runs_5h} runs • {u.tokens_5h.toLocaleString()} tok
                    </span>
                  </div>
                  <div className="usage-row">
                    <span>7d</span>
                    <span>
                      {u.runs_7d} runs • {u.tokens_7d.toLocaleString()} tok
                    </span>
                  </div>
                </div>
              ))
            )}
            {agyQuota && (
              <pre className="log-box" style={{ maxHeight: 140, marginTop: 6 }}>
                {agyQuota}
              </pre>
            )}
          </div>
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
              <Network size={13} /> MCP Bridge
              {mcpStatus.running && (
                <span className="status-pill status-done" style={{ marginLeft: 2 }}>
                  LIVE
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
                        className="btn"
                        style={{ padding: "2px 7px", fontSize: 11 }}
                        onClick={() => setShowSteps((p) => !p)}
                      >
                        {showSteps ? "Hide steps" : `Steps (${steps.length})`}
                      </button>
                    )}
                    <button
                      className="btn"
                      style={{ padding: "2px 7px", fontSize: 11 }}
                      onClick={async () => {
                        await navigator.clipboard.writeText(output);
                        notify("Output copied.");
                      }}
                    >
                      <Copy size={11} /> Copy
                    </button>
                    <button
                      className="btn"
                      style={{ padding: "2px 7px", fontSize: 11 }}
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
                  placeholder="Write your prompt... (Ctrl+Enter to run on selected gear)"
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
                  <button className="btn" onClick={refreshTelemetry}>
                    <RefreshCw size={13} /> Refresh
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
                  <div className="section-title">Workspace Skills (.agents/skills/)</div>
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
                  <div className="section-title">Create New Skill</div>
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
                  <div className="section-title">
                    <span>Preview: /{selectedSkill.name}</span>
                    <span style={{ fontSize: 11 }}>{selectedSkill.dir}</span>
                  </div>
                  <pre className="log-box" style={{ maxHeight: 280 }}>
                    {selectedSkill.body}
                  </pre>
                </div>
              )}
            </div>
          )}

          {tab === "mcp" && (
            <div className="panel-scroll">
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
                <div className="section-title">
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
                    <label>Local LLM Model & Max Tokens</label>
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
                    Save & Generate Local Bridge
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
                <div className="section-title">
                  <span>Bridge Process Logs</span>
                  <button
                    className="btn"
                    style={{ padding: "2px 6px", fontSize: 10.5 }}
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
              <label>Default Gemini API Model</label>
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
