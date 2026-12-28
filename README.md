# CClutch Break `v0.2.0`

**Code Clutch Break** — A lightweight, local-first Rust (Tauri v2) desktop cockpit for shifting between **Antigravity CLI (`agy`)**, **Claude Code (`claude`)**, **Gemini API**, and **local OpenAI-compatible LLMs** (LM Studio, Ollama, `llama-server`), with unified `SKILL.md` management, split quota-pool telemetry, and a private in-app **FastMCP 4 Bridge Wizard**.

## What's New in v0.2.0

- **Split Antigravity Quota Pools:** Tracks `agy:gemini` and `agy:claude` separately in SQLite and on your 5-hour / 7-day usage cards, alongside `claude`, `gemini-api`, and `local`.
- **Safe Prompt Piping (`stdin`):** Sends prompts via `agy --input-format stream-json` and `claude -p` stdin instead of shell-interpolated command arguments, eliminating Windows `cmd.exe` escaping and length limits.
- **Live NDJSON Step Parsing:** Properly parses `agy` (`init`, `step_update.text_delta`, `tool`, `result`) and `claude` (`content_block_delta`, `assistant`, `result`) without duplicate final text, with a collapsible step trace.
- **Gemini API Lane (Optional BYO Key):** Streams directly from `generativelanguage.googleapis.com` using your local API key (`x-goog-api-key` header) stored only in local app data.
- **Model Discovery & Effort Control:** Fetch available models straight from `agy models` and LM Studio `/v1/models`, plus optional `--effort` override for Antigravity runs.
- **Private In-App MCP Bridge Wizard:** Generates a hardened **FastMCP 4 + GitHub OAuth + HTTP** router script (`agent_router.py`), `.env`, `requirements.txt`, and `start_bridge.bat` strictly inside your local app data folder—never inside your GitHub repo. Includes Start/Stop controls, live logs, and shared SQLite telemetry (`source='mcp'`).
- **Gemini Web Context Packet:** One-click button to copy a compact Markdown handoff packet (`git status`, `git diff --stat`, active skills, prompt draft) and open `gemini.google.com`.
- **Hardware Pill:** Live GPU VRAM (`nvidia-smi`) and system RAM readout for sizing local models safely.
- **In-App Skill Manager:** Preview full `SKILL.md` files, create new skills from a starter template, and mirror active skills to `.claude/skills/` when routing to Claude Code.
- **Published GitHub Releases:** Release workflow publishes directly (`releaseDraft: false`) so installers appear immediately under **Releases**.

## Prerequisites

- Download the prebuilt Windows installer directly from **GitHub Releases** (compiled via GitHub Actions), or install [Rust](https://rustup.rs/) + [Node.js](https://nodejs.org/) (LTS 20+) to build locally.
- Any combination of:
  - Antigravity CLI (`agy`)
  - Claude Code CLI (`claude`)
  - LM Studio / Ollama / `llama-server`
  - Optional: Google AI Studio `GEMINI_API_KEY`
  - Optional: Python 3.11+ + Tailscale Funnel + GitHub OAuth App (only if enabling the private MCP Bridge)

## Local Development

```bash
npm install
npm run tauri dev
```

## Privacy & Security

- Zero secrets, tunnel URLs, or personal workspace paths are stored in this repository.
- API keys, OAuth secrets, settings, generated MCP bridge scripts, and `telemetry.db` stay strictly inside your OS app data directory.
- The generated MCP bridge avoids `shell=True` and executes only allowlisted read-only command binaries via argument arrays (`shlex.split`).

## License

MIT — see [LICENSE](./LICENSE).
