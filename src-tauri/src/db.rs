use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct Db(pub Mutex<Connection>);

#[derive(Debug, Serialize)]
pub struct PoolSummary {
    pub pool: String,
    pub backend: String,
    pub runs_5h: i64,
    pub tokens_5h: i64,
    pub runs_7d: i64,
    pub tokens_7d: i64,
    pub cache_read_7d: i64,
    pub avg_duration_sec: f64,
}

#[derive(Debug, Serialize)]
pub struct RunRecord {
    pub id: String,
    pub project: String,
    pub backend: String,
    pub pool: String,
    pub model: String,
    pub source: String,
    pub started_at: String,
    pub duration_seconds: f64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub thinking_tokens: i64,
    pub cache_read_tokens: i64,
    pub total_tokens: i64,
    pub status: String,
    pub conversation_id: String,
}

pub fn classify_pool(backend: &str, model: &str) -> String {
    let m = model.to_lowercase();
    match backend {
        "agy" => {
            if m.contains("claude") || m.contains("opus") || m.contains("sonnet") || m.contains("gpt") {
                "agy:claude".into()
            } else {
                "agy:gemini".into()
            }
        }
        "claude" => "claude".into(),
        "gemini-api" => "gemini-api".into(),
        "local" => "local".into(),
        other => other.into(),
    }
}

fn ensure_column(conn: &Connection, name: &str, definition: &str) {
    let sql = format!("ALTER TABLE runs ADD COLUMN {name} {definition}");
    let _ = conn.execute(&sql, []);
}

impl Db {
    pub fn init(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA busy_timeout=5000;
             CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY,
                project TEXT NOT NULL,
                backend TEXT NOT NULL,
                pool TEXT NOT NULL DEFAULT 'default',
                model TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'gui',
                started_at TEXT NOT NULL,
                duration_seconds REAL DEFAULT 0,
                input_tokens INTEGER DEFAULT 0,
                output_tokens INTEGER DEFAULT 0,
                thinking_tokens INTEGER DEFAULT 0,
                cache_read_tokens INTEGER DEFAULT 0,
                total_tokens INTEGER DEFAULT 0,
                status TEXT NOT NULL,
                conversation_id TEXT DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_runs_started_at ON runs(started_at DESC);",
        )?;

        ensure_column(&conn, "pool", "TEXT NOT NULL DEFAULT 'default'");
        ensure_column(&conn, "source", "TEXT NOT NULL DEFAULT 'gui'");
        ensure_column(&conn, "cache_read_tokens", "INTEGER DEFAULT 0");
        ensure_column(&conn, "conversation_id", "TEXT DEFAULT ''");

        let _ = conn.execute(
            "UPDATE runs
             SET pool = CASE
                 WHEN backend = 'agy' AND (
                     LOWER(model) LIKE '%claude%'
                     OR LOWER(model) LIKE '%sonnet%'
                     OR LOWER(model) LIKE '%opus%'
                     OR LOWER(model) LIKE '%gpt%'
                 ) THEN 'agy:claude'
                 WHEN backend = 'agy' THEN 'agy:gemini'
                 ELSE backend
             END
             WHERE pool = 'default' OR pool = ''",
            [],
        );

        Ok(Self(Mutex::new(conn)))
    }

    pub fn insert_run(
        &self,
        id: &str,
        project: &str,
        backend: &str,
        pool: &str,
        model: &str,
        source: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        conn.execute(
            "INSERT INTO runs (id, project, backend, pool, model, source, started_at, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'running')",
            params![id, project, backend, pool, model, source, now],
        )?;
        Ok(())
    }

    pub fn finish_run(
        &self,
        id: &str,
        status: &str,
        duration: f64,
        in_tok: i64,
        out_tok: i64,
        think_tok: i64,
        cache_tok: i64,
        conversation_id: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let total = in_tok + out_tok + think_tok;
        conn.execute(
            "UPDATE runs
             SET status=?1, duration_seconds=?2, input_tokens=?3,
                 output_tokens=?4, thinking_tokens=?5, cache_read_tokens=?6,
                 total_tokens=?7, conversation_id=?8
             WHERE id=?9",
            params![status, duration, in_tok, out_tok, think_tok, cache_tok, total, conversation_id, id],
        )?;
        Ok(())
    }

    pub fn usage_summary(&self) -> rusqlite::Result<Vec<PoolSummary>> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT
                pool,
                MAX(backend),
                SUM(CASE WHEN started_at >= datetime('now', '-5 hours') THEN 1 ELSE 0 END),
                COALESCE(SUM(CASE WHEN started_at >= datetime('now', '-5 hours') THEN total_tokens ELSE 0 END), 0),
                SUM(CASE WHEN started_at >= datetime('now', '-7 days') THEN 1 ELSE 0 END),
                COALESCE(SUM(CASE WHEN started_at >= datetime('now', '-7 days') THEN total_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN started_at >= datetime('now', '-7 days') THEN cache_read_tokens ELSE 0 END), 0),
                COALESCE(AVG(CASE WHEN duration_seconds > 0 THEN duration_seconds END), 0.0)
             FROM runs
             GROUP BY pool
             ORDER BY pool ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PoolSummary {
                pool: r.get(0)?,
                backend: r.get(1)?,
                runs_5h: r.get(2)?,
                tokens_5h: r.get(3)?,
                runs_7d: r.get(4)?,
                tokens_7d: r.get(5)?,
                cache_read_7d: r.get(6)?,
                avg_duration_sec: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    pub fn recent_runs(&self, limit: i64) -> rusqlite::Result<Vec<RunRecord>> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT id, project, backend, pool, model, source, started_at, duration_seconds,
                    input_tokens, output_tokens, thinking_tokens, cache_read_tokens,
                    total_tokens, status, COALESCE(conversation_id, '')
             FROM runs
             ORDER BY started_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(RunRecord {
                id: r.get(0)?,
                project: r.get(1)?,
                backend: r.get(2)?,
                pool: r.get(3)?,
                model: r.get(4)?,
                source: r.get(5)?,
                started_at: r.get(6)?,
                duration_seconds: r.get(7)?,
                input_tokens: r.get(8)?,
                output_tokens: r.get(9)?,
                thinking_tokens: r.get(10)?,
                cache_read_tokens: r.get(11)?,
                total_tokens: r.get(12)?,
                status: r.get(13)?,
                conversation_id: r.get(14)?,
            })
        })?;
        rows.collect()
    }

    pub fn clear_runs(&self) -> rusqlite::Result<usize> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        conn.execute("DELETE FROM runs", [])
    }
}
