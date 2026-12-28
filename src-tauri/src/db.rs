use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct Db(pub Mutex<Connection>);

#[derive(Debug, Serialize)]
pub struct BackendSummary {
    pub backend: String,
    pub runs_5h: i64,
    pub tokens_5h: i64,
    pub runs_7d: i64,
    pub tokens_7d: i64,
    pub avg_duration_sec: f64,
}

#[derive(Debug, Serialize)]
pub struct RunRecord {
    pub id: String,
    pub project: String,
    pub backend: String,
    pub model: String,
    pub started_at: String,
    pub duration_seconds: f64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub thinking_tokens: i64,
    pub total_tokens: i64,
    pub status: String,
}

impl Db {
    pub fn init(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY,
                project TEXT NOT NULL,
                backend TEXT NOT NULL,
                model TEXT NOT NULL,
                started_at TEXT NOT NULL,
                duration_seconds REAL DEFAULT 0,
                input_tokens INTEGER DEFAULT 0,
                output_tokens INTEGER DEFAULT 0,
                thinking_tokens INTEGER DEFAULT 0,
                total_tokens INTEGER DEFAULT 0,
                status TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_runs_started_at ON runs(started_at DESC);",
        )?;
        Ok(Self(Mutex::new(conn)))
    }

    pub fn insert_run(
        &self,
        id: &str,
        project: &str,
        backend: &str,
        model: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        conn.execute(
            "INSERT INTO runs (id, project, backend, model, started_at, status)
             VALUES (?1, ?2, ?3, ?4, ?5, 'running')",
            params![id, project, backend, model, now],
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
    ) -> rusqlite::Result<()> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let total = in_tok + out_tok + think_tok;
        conn.execute(
            "UPDATE runs
             SET status=?1, duration_seconds=?2, input_tokens=?3,
                 output_tokens=?4, thinking_tokens=?5, total_tokens=?6
             WHERE id=?7",
            params![status, duration, in_tok, out_tok, think_tok, total, id],
        )?;
        Ok(())
    }

    pub fn usage_summary(&self) -> rusqlite::Result<Vec<BackendSummary>> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT
                backend,
                SUM(CASE WHEN started_at >= datetime('now', '-5 hours') THEN 1 ELSE 0 END),
                COALESCE(SUM(CASE WHEN started_at >= datetime('now', '-5 hours') THEN total_tokens ELSE 0 END), 0),
                SUM(CASE WHEN started_at >= datetime('now', '-7 days') THEN 1 ELSE 0 END),
                COALESCE(SUM(CASE WHEN started_at >= datetime('now', '-7 days') THEN total_tokens ELSE 0 END), 0),
                COALESCE(AVG(CASE WHEN duration_seconds > 0 THEN duration_seconds END), 0.0)
             FROM runs
             GROUP BY backend
             ORDER BY backend ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(BackendSummary {
                backend: r.get(0)?,
                runs_5h: r.get(1)?,
                tokens_5h: r.get(2)?,
                runs_7d: r.get(3)?,
                tokens_7d: r.get(4)?,
                avg_duration_sec: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn recent_runs(&self, limit: i64) -> rusqlite::Result<Vec<RunRecord>> {
        let conn = self.0.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT id, project, backend, model, started_at, duration_seconds,
                    input_tokens, output_tokens, thinking_tokens, total_tokens, status
             FROM runs
             ORDER BY started_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(RunRecord {
                id: r.get(0)?,
                project: r.get(1)?,
                backend: r.get(2)?,
                model: r.get(3)?,
                started_at: r.get(4)?,
                duration_seconds: r.get(5)?,
                input_tokens: r.get(6)?,
                output_tokens: r.get(7)?,
                thinking_tokens: r.get(8)?,
                total_tokens: r.get(9)?,
                status: r.get(10)?,
            })
        })?;
        rows.collect()
    }
}
