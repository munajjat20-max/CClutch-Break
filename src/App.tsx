import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Play, RefreshCw, Settings, Square, Zap } from "lucide-react";

type Backend = "agy" | "claude" | "local";

interface Skill {
  name: string;
  description: string;
}

interface BackendSummary {
  backend: string;
  runs_5h: number;
  tokens_5h: number;
  runs_7d: number;
  tokens_7d: number;
  avg_duration_sec: number;
}

interface RunRecord {
  id: string;
  project: string;
  backend: string;
  model: string;
  started_at: string;
  duration_seconds: number;
  total_tokens: number;
  status: string;
}

interface AppSettings {
  local_api_url: string;
  local_default_model: string;
  agy_binary: string;
  claude_binary: string;
  last_project_dir: string;
}

type RunEvent =
  | { kind: "chunk"; run_id: string; text: string }
  | { kind: "meta"; run_id: string; raw: Record<string, unknown> }
  | {
      kind: "done";
      run_id: string;
      duration_sec: number;
      in_tok: number;
      out_tok: number;
      think_tok: number;
      tok_per_sec: number;
    }
  | { kind: "cancelled"; run_id: string; duration_sec: number }
  | { kind: "error"; run_id: string; message: string };

export default function App() {
  const [projectDir, setProjectDir] = useState("");
  const [backend, setBackend] = useState<Backend>("agy");
  const [model, setModel] = useState("default");
  const [prompt, setPrompt] = useState("");
  const [skills, setSkills] = useState<Skill[]>([]);
  const [activeSkills, setActiveSkills] = useState<string[]>([]);
  const [usage, setUsage] = useState<BackendSummary[]>([]);
  const [history, setHistory] = useState<RunRecord[]>([]);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [output, setOutput] = useState("Ready. Pick a project folder, shift gears, and run a prompt.");
  const [lastStats, setLastStats] = useState("");
  const [agyQuota, setAgyQuota] = useState<string | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [settings, setSettings] = useState<AppSettings>({
    local_api_url: "http://127.0.0.1:1234",
    local_default_model: "local-model",
    agy_binary: "agy",
    claude_binary: "claude",
    last_project_dir: "",
  });

  const refreshTelemetry = async () => {
    try {
      const [u, h] = await Promise.all([
        invoke<BackendSummary[]>("get_usage_summary"),
        invoke<RunRecord[]>("get_recent_runs", { limit: 12 }),
      ]);
      setUsage(u);
      setHistory(h);
    } catch (e) {
      console.error(e);
    }
  };

  const refreshSkills = async (dir: string) => {
    if (!dir) {
      setSkills([]);
      return;
    }
    const found = await invoke<Skill[]>("list_skills", { projectDir: dir });
    setSkills(found);
  };

  useEffect(() => {
    invoke<AppSettings>("get_settings").then((cfg) => {
      setSettings(cfg);
      if (cfg.last_project_dir) {
        setProjectDir(cfg.last_project_dir);
        refreshSkills(cfg.last_project_dir);
      }
    });
    refreshTelemetry();

    const unlistenPromise = listen<RunEvent>("run-event", (event) => {
      const ev = event.payload;
      if (ev.kind === "chunk") {
        setOutput((prev) => prev + ev.text);
      } else if (ev.kind === "done") {
        setActiveRunId(null);
        setLastStats(
          `Done in ${ev.duration_sec.toFixed(1)}s • ${ev.in_tok} in / ${ev.out_tok} out` +
            (ev.tok_per_sec > 0 ? ` (${ev.tok_per_sec.toFixed(1)} tok/s)` : "")
        );
        refreshTelemetry();
      } else if (ev.kind === "cancelled") {
        setActiveRunId(null);
        setLastStats(`Cancelled after ${ev.duration_sec.toFixed(1)}s`);
        refreshTelemetry();
      } else if (ev.kind === "error") {
        setActiveRunId(null);
        setOutput((prev) => `${prev}\n\n[ERROR] ${ev.message}`);
        refreshTelemetry();
      }
    });

    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, []);

  const pickFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      setProjectDir(selected);
      refreshSkills(selected);
      const updated = { ...settings, last_project_dir: selected };
      setSettings(updated);
      await invoke("save_settings", { newSettings: updated });
    }
  };

  const toggleSkill = (name: string) => {
    setActiveSkills((prev) =>
      prev.includes(name) ? prev.filter((s) => s !== name) : [...prev, name]
    );
  };

  const handleRun = async () => {
    if (!prompt.trim() || activeRunId) return;
    setOutput("");
    setLastStats(`Running on ${backend}...`);
    try {
      const runId = await invoke<string>("start_run", {
        projectDir,
        backend,
        model,
        prompt,
        activeSkills,
      });
      setActiveRunId(runId);
    } catch (e) {
      setOutput(`[ERROR] ${String(e)}`);
      setLastStats("");
    }
  };

  const handleCancel = async () => {
    if (!activeRunId) return;
    await invoke("cancel_run", { runId: activeRunId });
  };

  const checkAgyQuota = async () => {
    setAgyQuota("Checking agy usage...");
    try {
      const data = await invoke<Record<string, unknown>>("get_agy_quota");
      setAgyQuota(JSON.stringify(data, null, 2));
    } catch (e) {
      setAgyQuota(String(e));
    }
  };

  const handleSaveSettings = async () => {
    await invoke("save_settings", { newSettings: settings });
    setShowSettings(false);
  };

  return (
    <div className="layout">
      <header className="topbar">
        <div className="brand">
          <Zap size={18} color="#38bdf8" />
          <span>CClutch Break</span>
          <span className="brand-badge">v0.1</span>
        </div>

        <div className="project-bar">
          <input
            className="input"
            value={projectDir}
            onChange={(e) => {
              setProjectDir(e.target.value);
              refreshSkills(e.target.value);
            }}
            placeholder="Project folder path (scans .agents/skills/)"
          />
          <button className="btn" onClick={pickFolder}>
            <FolderOpen size={14} /> Browse
          </button>
        </div>

        <div style={{ display: "flex", gap: 8 }}>
          <button className="btn" onClick={refreshTelemetry}>
            <RefreshCw size={14} /> Refresh
          </button>
          <button className="btn" onClick={() => setShowSettings(true)}>
            <Settings size={14} /> Settings
          </button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <div>
            <div className="section-title">Gear / Backend</div>
            <div className="gear-grid">
              {(["agy", "claude", "local"] as Backend[]).map((b) => (
                <button
                  key={b}
                  className={`gear-btn ${backend === b ? "active" : ""}`}
                  onClick={() => {
                    setBackend(b);
                    setModel(b === "local" ? settings.local_default_model : "default");
                  }}
                >
                  {b === "agy" ? "Antigravity" : b === "claude" ? "Claude" : "Local"}
                </button>
              ))}
            </div>
            <div style={{ marginTop: 8 }}>
              <input
                className="input"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="Model slug (or 'default')"
              />
            </div>
          </div>

          <div>
            <div className="section-title">
              <span>Skills (.agents/skills)</span>
              <span>{activeSkills.length} on</span>
            </div>
            {skills.length === 0 ? (
              <div style={{ fontSize: 12, color: "var(--muted)" }}>
                No skills found in <code>.agents/skills/</code>. Copy from{" "}
                <code>skills.example/</code> to test.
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
              <span>Usage (5h / 7d)</span>
              <button className="btn" style={{ padding: "2px 6px", fontSize: 11 }} onClick={checkAgyQuota}>
                agy quota
              </button>
            </div>
            {usage.length === 0 ? (
              <div style={{ fontSize: 12, color: "var(--muted)" }}>No runs logged yet.</div>
            ) : (
              usage.map((u) => (
                <div key={u.backend} className="usage-card">
                  <strong style={{ textTransform: "uppercase" }}>{u.backend}</strong>
                  <div className="usage-row">
                    <span>5h window</span>
                    <span>
                      {u.runs_5h} runs • {u.tokens_5h.toLocaleString()} tok
                    </span>
                  </div>
                  <div className="usage-row">
                    <span>7d window</span>
                    <span>
                      {u.runs_7d} runs • {u.tokens_7d.toLocaleString()} tok
                    </span>
                  </div>
                  <div className="usage-row">
                    <span>Avg runtime</span>
                    <span>{u.avg_duration_sec.toFixed(1)}s</span>
                  </div>
                </div>
              ))
            )}
            {agyQuota && (
              <pre
                style={{
                  fontSize: 11,
                  background: "var(--bg)",
                  padding: 8,
                  borderRadius: 8,
                  border: "1px solid var(--border)",
                  overflowX: "auto",
                  maxHeight: 140,
                }}
              >
                {agyQuota}
              </pre>
            )}
          </div>
        </aside>

        <main className="main">
          <div className="feed">
            <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12, color: "var(--muted)" }}>
              <span>Live Stream ({backend} / {model})</span>
              <span>{lastStats}</span>
            </div>
            <div className="output-box">{output || "Waiting for stream..."}</div>

            <div className="section-title" style={{ marginTop: 6 }}>Recent Runs</div>
            <table className="history-table">
              <thead>
                <tr>
                  <th>Time (UTC)</th>
                  <th>Backend</th>
                  <th>Model</th>
                  <th>Duration</th>
                  <th>Tokens</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {history.map((r) => (
                  <tr key={r.id}>
                    <td>{r.started_at}</td>
                    <td>{r.backend}</td>
                    <td>{r.model}</td>
                    <td>{r.duration_seconds.toFixed(1)}s</td>
                    <td>{r.total_tokens.toLocaleString()}</td>
                    <td>
                      <span className={`status-pill status-${r.status}`}>{r.status}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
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
              placeholder="Write your prompt... (Ctrl+Enter to run)"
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
        </main>
      </div>

      {showSettings && (
        <div className="modal-backdrop" onClick={() => setShowSettings(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3 style={{ margin: 0 }}>Settings</h3>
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
                onChange={(e) => setSettings({ ...settings, local_default_model: e.target.value })}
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
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button className="btn" onClick={() => setShowSettings(false)}>Cancel</button>
              <button className="btn btn-primary" onClick={handleSaveSettings}>Save</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
