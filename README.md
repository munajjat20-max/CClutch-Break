# CClutch Break `v0.5.0`

**Code Clutch Break** — A lightweight, local-first Rust (Tauri v2) desktop cockpit for shifting between **Antigravity CLI (`agy`)**, **Claude Code (`claude`)**, **Gemini API**, and **local OpenAI-compatible LLMs** (LM Studio, Ollama, `llama-server`), with unified `SKILL.md` management, split quota-pool telemetry, and a private in-app **FastMCP 4 Bridge Wizard**.

## What's New in v0.5.0

- **Zero-Knowledge Secret Vault (`Secret Vault` tab + `vault.rs`):** Lets AI agents use your authenticated web accounts (like **Google**, **ElevenLabs**, GitHub, or custom portals) without ever seeing your passwords, emails, or 2FA codes:
  - **OAuth / Google SSO Profiles (`--profile`):** Creates isolated persistent browser profiles inside local OS app data (with one-click presets for **Google + ElevenLabs**, **Google Account**, and **GitHub Web**). Click **Open Browser to Sign In** once manually with 2FA/passkeys, then select that profile in the sidebar.
  - **Encrypted Password Logins (`agent-browser auth save --password-stdin`):** Pipes passwords directly over `stdin` into `agent-browser`'s encrypted auth vault using a local 256-bit `AGENT_BROWSER_ENCRYPTION_KEY`. CClutch Break never saves plaintext passwords to disk.
  - **Process-Only Secret Injection:** `AGENT_BROWSER_PROFILE` and `AGENT_BROWSER_ENCRYPTION_KEY` are injected exclusively into child process memory at runtime—never written to `<project>/.agents/mcp_config.json` or any Git-tracked file.

## What's New in v0.4.0

- **Unified MCP Attachments Across All 4 Engines:** Configure local stdio MCP servers once inside CClutch Break (saved privately in local app data) and toggle them per run with `@server` pills in the sidebar:
  - **Antigravity (`agy`):** Auto-syncs active servers into `<project>/.agents/mcp_config.json` and adds an execution mode selector (`default`, `--mode=auto`, `--mode=accept-edits`, `--mode=plan`, or `--dangerously-skip-permissions` for headless MCP calls).
  - **Claude CLI (`claude`):** Passes active servers via `--mcp-config`.
  - **Gemini API & Local LLM (LM Studio):** Built-in Rust JSON-RPC 2.0 stdio MCP client automatically discovers `tools/list`, sanitizes schemas for Gemini `v1beta`, executes multi-turn tool calls, and streams each MCP tool step live in the Run panel.
- **One-Click MCP Presets & Live Tool Tester:** Built-in presets for **Vercel Agent Browser** (`agent-browser mcp`), **Blender MCP** (`uvx mcp-for-blender`), and **Chrome DevTools MCP** (`npx -y chrome-devtools-mcp@latest`), plus a **Test Tools** button that verifies connection and lists available tools before running a prompt.

## What's New in v0.3.0

- **Gemini API Auto-Discovery & Clean Model Picker:** Automatically fetches available text/chat models from `generativelanguage.googleapis.com/v1beta/models` (0 tokens used), classifies active **$0 Free Tier** models (`gemini-helium`, `gemini-4-hydrogen`, `gemini-3.8-flash`, `gemini-3.6-flash`, `gemini-3.5-flash-lite`, `gemma-4`) separately from paid/legacy models, and includes a **Show Free Tier ($0) only** toggle plus a direct link to AI Studio's rate-limit console.
- **Visual Manual Quota Bars (0 Tokens, No Auto-Polling):** Replaced the raw `agy usage --json` text dump with clean 5-hour and weekly progress bars + reset countdowns triggered only when you click **Check Quota**.
- **Cleaner, Numbered Sidebar Layout:** Reorganized into **1. Engine / Gear** (with subscription/tier labels), **2. Model** (clean dropdown picker + Custom toggle), **3. Live Quota (Manual)**, and **4. Skills**, moving full telemetry breakdowns to the **Telemetry** tab.
- **Auto-Migration:** Automatically upgrades saved `gemini-2.5-flash` defaults to `gemini-helium` and syncs Settings changes straight into the active sidebar model selector.

## Security Hardening in v0.2.1

- **MCP OAuth User Allowlist:** Generated FastMCP 4 bridges now fail closed unless `ALLOWED_GITHUB_USERS` is configured and verified against the authenticated GitHub token's `login` claim.
- **Read-Only MCP `run_command`:** Restricted to read-only inspection commands (`git status/diff/log/show/branch/rev-parse`, `rg`, `ls`, `dir`) with dangerous flags (`git -c`, `rg --pre`) blocked.
- **Skill Path Traversal Protection:** Replaced unmaintained `serde_yaml` (`unsafe-libyaml`) with a safe frontmatter parser enforcing strict skill slug validation and canonical path containment on `.claude/skills/` sync.
- **Windows Command & URL Hardening:** Replaced `cmd /C start` with `rundll32.exe url.dll,FileProtocolHandler` plus an HTTPS origin allowlist, and added strict validation for model slugs, effort flags, binary paths, local API URLs, and `.env`/`.bat` generation.
- **Strict Tauri v2 CSP:** Replaced `"csp": null` with explicit production and development Content Security Policies.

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
