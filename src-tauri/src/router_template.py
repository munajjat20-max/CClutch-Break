"""CClutch Break — Private Local FastMCP 4 Router Bridge.

Generated locally inside your app data directory. Never commit this folder or .env to Git.
"""

import json
import os
import shlex
import sqlite3
import subprocess
import threading
import time
import uuid
from datetime import datetime, timezone
from pathlib import Path

import httpx
from dotenv import load_dotenv
from fastmcp import FastMCP
from fastmcp.server.auth.providers.github import GitHubProvider

load_dotenv(Path(__file__).resolve().parent / ".env")

ALLOWED_ROOT = Path(os.environ["ALLOWED_ROOT"]).resolve()
LOCAL_LLM_URL = os.environ.get("LOCAL_LLM_URL", "http://127.0.0.1:1234").rstrip("/")
LOCAL_MODEL = os.environ.get("LOCAL_MODEL", "local-model")
LOCAL_MAX_TOKENS = int(os.environ.get("LOCAL_MAX_TOKENS", "24000"))
BASE_URL = os.environ["BASE_URL"].rstrip("/")
PORT = int(os.environ.get("PORT", "8787"))
TELEMETRY_DB = Path(os.environ["TELEMETRY_DB"])
AGY_BINARY = os.environ.get("AGY_BINARY", "agy")

AGY_MODELS = {
    "fast": os.environ.get("AGY_FAST_MODEL", "gemini-4-hydrogen-medium"),
    "deep": os.environ.get("AGY_DEEP_MODEL", "gemini-4-neon-high"),
}

# Read-only allowlisted executable names (executed with shell=False to block command injection)
ALLOWED_CMDS = {
    "git",
    "dotnet",
    "python",
    "py",
    "pytest",
    "npm",
    "cargo",
    "rg",
    "dir",
    "ls",
    "cat",
    "type",
}

LOCAL_SYSTEM = (
    "You are a fast local coding worker inside CClutch Break. "
    "Complete the requested single-file edit, diff, or log summary. "
    "If the task needs >2 files, deep cross-repo context you do not have, or fails cleanly, "
    "DO NOT GUESS. Reply ONLY with JSON: "
    '{"status":"escalate","reason":"<why>","recommended_next":"deep","partial_findings":"<what you found>"}'
)

auth = GitHubProvider(
    client_id=os.environ["GITHUB_CLIENT_ID"],
    client_secret=os.environ["GITHUB_CLIENT_SECRET"],
    base_url=BASE_URL,
)

mcp = FastMCP("CClutch-Break-Router", auth=auth)
JOBS: dict[str, dict] = {}


def _classify_pool(backend: str, model: str) -> str:
    m = model.lower()
    if backend == "agy":
        if any(k in m for k in ("claude", "sonnet", "opus", "gpt")):
            return "agy:claude"
        return "agy:gemini"
    return backend


def _db_insert(run_id: str, project: str, backend: str, model: str) -> None:
    try:
        conn = sqlite3.connect(TELEMETRY_DB, timeout=5)
        conn.execute("PRAGMA journal_mode=WAL;")
        now = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M:%S")
        conn.execute(
            "INSERT INTO runs (id, project, backend, pool, model, source, started_at, status) "
            "VALUES (?, ?, ?, ?, ?, 'mcp', ?, 'running')",
            (run_id, project, backend, _classify_pool(backend, model), model, now),
        )
        conn.commit()
        conn.close()
    except Exception:
        pass


def _db_finish(
    run_id: str,
    status: str,
    dur: float,
    in_t: int = 0,
    out_t: int = 0,
    think_t: int = 0,
    cache_t: int = 0,
) -> None:
    try:
        conn = sqlite3.connect(TELEMETRY_DB, timeout=5)
        conn.execute("PRAGMA journal_mode=WAL;")
        conn.execute(
            "UPDATE runs SET status=?, duration_seconds=?, input_tokens=?, output_tokens=?, "
            "thinking_tokens=?, cache_read_tokens=?, total_tokens=? WHERE id=?",
            (status, dur, in_t, out_t, think_t, cache_t, in_t + out_t + think_t, run_id),
        )
        conn.commit()
        conn.close()
    except Exception:
        pass


def _safe_dir(project: str) -> Path:
    target = (ALLOWED_ROOT / project).resolve() if project else ALLOWED_ROOT
    if target != ALLOWED_ROOT and not target.is_relative_to(ALLOWED_ROOT):
        raise ValueError("Path outside ALLOWED_ROOT")
    return target


def _estimate_tokens(text: str) -> int:
    try:
        r = httpx.post(f"{LOCAL_LLM_URL}/tokenize", json={"content": text}, timeout=5)
        if r.status_code == 200:
            data = r.json()
            if isinstance(data.get("tokens"), list):
                return len(data["tokens"])
    except Exception:
        pass
    return len(text) // 4


def _run_job(job_id: str, backend: str, model: str, effort: str, instructions: str, cwd: Path) -> None:
    started = time.monotonic()
    try:
        if backend == "local":
            selected_model = LOCAL_MODEL if model in ("", "local-model", "default") else model
            _db_insert(job_id, str(cwd), "local", selected_model)
            toks = _estimate_tokens(instructions)
            if toks > LOCAL_MAX_TOKENS:
                JOBS[job_id] = {
                    "status": "context_exceeded",
                    "prompt_tokens": toks,
                    "suggestion": "Split prompt or escalate to agy.",
                }
                _db_finish(job_id, "failed", time.monotonic() - started, toks, 0, 0, 0)
                return

            payload = {
                "model": selected_model,
                "messages": [
                    {"role": "system", "content": LOCAL_SYSTEM},
                    {"role": "user", "content": f"Working dir: {cwd}\n\n{instructions}"},
                ],
            }
            r = httpx.post(f"{LOCAL_LLM_URL}/v1/chat/completions", json=payload, timeout=180)
            r.raise_for_status()
            data = r.json()
            msg = data["choices"][0]["message"]["content"]
            usage = data.get("usage", {})
            in_t = int(usage.get("prompt_tokens", toks))
            out_t = int(usage.get("completion_tokens", 0))
            dur = time.monotonic() - started
            JOBS[job_id] = {
                "status": "done",
                "duration_sec": round(dur, 2),
                "usage": usage,
                "output": msg[-6000:],
            }
            _db_finish(job_id, "done", dur, in_t, out_t, 0, 0)

        elif backend == "agy":
            slug = AGY_MODELS.get(model, model)
            _db_insert(job_id, str(cwd), "agy", slug)
            cmd = [
                AGY_BINARY,
                "--input-format",
                "stream-json",
                "--output-format",
                "json",
                "--model",
                slug,
            ]
            if effort and effort != "auto":
                cmd.extend(["--effort", effort])
            stdin_line = json.dumps({"event": "user", "message": {"content": instructions}}) + "\n"
            res = subprocess.run(
                cmd,
                input=stdin_line,
                cwd=cwd,
                capture_output=True,
                text=True,
                timeout=600,
            )
            diff = subprocess.run(
                ["git", "diff", "--stat"],
                cwd=cwd,
                capture_output=True,
                text=True,
            )
            dur = time.monotonic() - started
            status = "done" if res.returncode == 0 else "failed"
            in_t = out_t = think_t = cache_t = 0
            try:
                parsed = json.loads(res.stdout)
                u = parsed.get("usage", {})
                in_t = int(u.get("input_tokens", 0))
                out_t = int(u.get("output_tokens", 0))
                think_t = int(u.get("thinking_tokens", 0))
                cache_t = int(u.get("cache_read_tokens", 0))
            except Exception:
                pass
            JOBS[job_id] = {
                "status": status,
                "exit_code": res.returncode,
                "duration_sec": round(dur, 2),
                "diff": diff.stdout[-3000:],
                "stdout": res.stdout[-4000:],
                "stderr": res.stderr[-1500:],
            }
            _db_finish(job_id, status, dur, in_t, out_t, think_t, cache_t)
        else:
            JOBS[job_id] = {"status": "error", "output": f"Unknown backend: {backend}"}
    except Exception as exc:
        dur = time.monotonic() - started
        JOBS[job_id] = {"status": "error", "output": str(exc)}
        _db_finish(job_id, "failed", dur, 0, 0, 0, 0)


@mcp.tool()
def start_task(
    project: str,
    instructions: str,
    backend: str = "local",
    model: str = "local-model",
    effort: str = "auto",
) -> str:
    """Spawn a non-blocking background job on local LLM or Antigravity CLI (agy)."""
    cwd = _safe_dir(project)
    job_id = uuid.uuid4().hex[:10]
    JOBS[job_id] = {"status": "running", "backend": backend, "model": model, "effort": effort}
    threading.Thread(
        target=_run_job,
        args=(job_id, backend, model, effort, instructions, cwd),
        daemon=True,
    ).start()
    return f"Started job {job_id} ({backend}/{model}). Call check_task('{job_id}') for results."


@mcp.tool()
def check_task(job_id: str) -> dict:
    """Poll status, output tail, token usage, and git diff --stat for a dispatched job."""
    return JOBS.get(job_id, {"status": "not_found"})


@mcp.tool()
def run_command(project: str, command: str) -> dict:
    """Run an allowlisted read-only/verification command safely (shell=False)."""
    tokens = shlex.split(command, posix=(os.name != "nt"))
    if not tokens:
        return {"error": "Empty command."}
    exe = Path(tokens[0]).name.lower().removesuffix(".exe")
    if exe not in ALLOWED_CMDS:
        return {"error": f"Blocked executable '{exe}'. Allowed: {sorted(ALLOWED_CMDS)}"}
    cwd = _safe_dir(project)
    res = subprocess.run(tokens, cwd=cwd, shell=False, capture_output=True, text=True, timeout=60)
    return {
        "exit_code": res.returncode,
        "stdout": res.stdout[-4000:],
        "stderr": res.stderr[-2000:],
    }


if __name__ == "__main__":
    mcp.run(transport="http", host="127.0.0.1", port=PORT, path="/mcp")
