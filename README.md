# CClutch Break

**Code Clutch Break** — A lightweight, local-first Rust (Tauri v2) desktop cockpit for shifting between **Antigravity CLI (`agy`)**, **Claude Code (`claude`)**, and **local OpenAI-compatible LLMs** (LM Studio, Ollama, `llama-server`) with unified `SKILL.md` management and live SQLite usage & runtime telemetry.

## Features

- **Multi-Backend Gear Shifting:** Switch between `agy`, `claude`, and local OpenAI-compatible servers per prompt inside the same project workspace.
- **Unified Skills (`SKILL.md`):** Reads canonical skills from `<project>/.agents/skills/<name>/SKILL.md`, automatically mirrors enabled skills into `.claude/skills/` when routing to Claude Code, and injects compact skill bodies into the system prompt for local models.
- **Live Streaming & Clean Cancellation:** Streams NDJSON events from `agy` / `claude` and Server-Sent Events (SSE) from LM Studio, with a working **Stop** button that terminates active runs cleanly.
- **5-Hour & 7-Day Usage Telemetry:** Logs every run (duration, input/output/thinking tokens, tok/s, status) in a local SQLite database so you can track subscription burn rates alongside `agy usage --json`.
- **Zero Cloud Telemetry:** All run history and settings stay on your machine.

## Prerequisites

- [Rust](https://rustup.rs/) (1.92+ recommended)
- [Node.js](https://nodejs.org/) (LTS 20+)
- At least one backend installed:
  - Antigravity CLI (`agy`)
  - Claude Code CLI (`claude`)
  - Any OpenAI-compatible local server (e.g., LM Studio on `http://127.0.0.1:1234`)

## Quick Start

```bash
npm install
npm run tauri dev
```

To build a release installer (`.msi` / `.exe` on Windows):

```bash
npm run tauri build
```

## Using Skills

Copy the templates in `skills.example/` into your target project's `.agents/skills/` folder:

```text
<your-project>/
└── .agents/
    └── skills/
        ├── minimal-diff/
        │   └── SKILL.md
        └── strict-rust-review/
            └── SKILL.md
```

Select your project folder in **CClutch Break** and toggle skills on/off per run.

## License

MIT — see [LICENSE](./LICENSE).
