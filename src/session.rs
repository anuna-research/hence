// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Session management backed by SQLite.
//!
//! Each session tracks a single plan execution. Sessions live at
//! `$XDG_DATA_HOME/hence/sessions.db` (default `~/.local/share/hence/sessions.db`)
//! and are keyed by name. Re-opening a session
//! with the same name resumes the existing row; if the plan file's
//! SHA-256 hash has changed since last open a warning is emitted and
//! the stored hash is updated.

use std::path::PathBuf;

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::error::CliError;

// ── Types ────────────────────────────────────────────────

/// Session status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Active,
    Completed,
}

impl SessionStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
        }
    }

    fn from_str(s: &str) -> Result<Self, CliError> {
        match s {
            "active" => Ok(Self::Active),
            "completed" => Ok(Self::Completed),
            other => Err(CliError::new(format!("unknown session status: {other}"))),
        }
    }
}

/// A single plan-execution session.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: i64,
    pub name: String,
    pub plan_path: String,
    pub plan_hash: String,
    pub created_at: String,
    pub updated_at: String,
    pub status: SessionStatus,
}

// ── Store ────────────────────────────────────────────────

/// SQLite-backed session store at `$XDG_DATA_HOME/hence/sessions.db`.
pub struct SessionStore {
    conn: Connection,
}

impl SessionStore {
    /// Open (or create) the session database.
    pub fn open() -> Result<Self, CliError> {
        let path = db_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                CliError::new(format!("failed to create {}: {e}", parent.display()))
            })?;
        }
        let conn = Connection::open(&path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 name       TEXT    NOT NULL UNIQUE,
                 plan_path  TEXT    NOT NULL,
                 plan_hash  TEXT    NOT NULL,
                 created_at TEXT    NOT NULL,
                 updated_at TEXT    NOT NULL,
                 status     TEXT    NOT NULL DEFAULT 'active'
             );",
        )?;
        Ok(Self { conn })
    }

    /// Get an existing session by name, or create a new one.
    ///
    /// If a session with the given name already exists its row is returned.
    /// When the plan file's SHA-256 hash differs from the stored hash a
    /// warning is printed to stderr and the hash is updated in-place.
    pub fn get_or_create(&self, name: &str, plan_path: &str) -> Result<Session, CliError> {
        let hash = file_sha256(plan_path)?;
        let now = now_iso8601();

        // Try to find existing session.
        let existing: Option<Session> = self
            .conn
            .prepare("SELECT id, name, plan_path, plan_hash, created_at, updated_at, status FROM sessions WHERE name = ?1")?
            .query_row(params![name], |row| {
                Ok(Session {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    plan_path: row.get(2)?,
                    plan_hash: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                    status: SessionStatus::from_str(&row.get::<_, String>(6)?).unwrap_or(SessionStatus::Active),
                })
            })
            .ok();

        if let Some(mut session) = existing {
            // Resuming — check for plan changes.
            if session.plan_hash != hash {
                let warn = crate::color::warn_prefix_lower(crate::color::use_color_stderr());
                eprintln!(
                    "{warn} plan file changed since session was created (hash {:.8}… → {:.8}…); updating stored hash",
                    session.plan_hash, hash,
                );
                self.conn.execute(
                    "UPDATE sessions SET plan_hash = ?1, updated_at = ?2 WHERE id = ?3",
                    params![hash, now, session.id],
                )?;
                session.plan_hash = hash;
                session.updated_at = now;
            }
            return Ok(session);
        }

        // Create new session.
        self.conn.execute(
            "INSERT INTO sessions (name, plan_path, plan_hash, created_at, updated_at, status)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active')",
            params![name, plan_path, hash, &now, &now],
        )?;

        let id = self.conn.last_insert_rowid();
        Ok(Session {
            id,
            name: name.to_string(),
            plan_path: plan_path.to_string(),
            plan_hash: hash,
            created_at: now.clone(),
            updated_at: now,
            status: SessionStatus::Active,
        })
    }

    /// Look up a session by name (returns `None` if not found).
    pub fn get_by_name(&self, name: &str) -> Result<Option<Session>, CliError> {
        let session = self
            .conn
            .prepare("SELECT id, name, plan_path, plan_hash, created_at, updated_at, status FROM sessions WHERE name = ?1")?
            .query_row(params![name], |row| {
                Ok(Session {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    plan_path: row.get(2)?,
                    plan_hash: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                    status: SessionStatus::from_str(&row.get::<_, String>(6)?).unwrap_or(SessionStatus::Active),
                })
            })
            .ok();
        Ok(session)
    }

    /// Persist a status transition (e.g. active → completed).
    pub fn update(&self, session: &Session) -> Result<(), CliError> {
        let now = now_iso8601();
        self.conn.execute(
            "UPDATE sessions SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![session.status.as_str(), now, session.id],
        )?;
        Ok(())
    }

    /// List all sessions, most-recently updated first.
    pub fn list(&self) -> Result<Vec<Session>, CliError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, plan_path, plan_hash, created_at, updated_at, status
             FROM sessions ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Session {
                id: row.get(0)?,
                name: row.get(1)?,
                plan_path: row.get(2)?,
                plan_hash: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                status: SessionStatus::from_str(&row.get::<_, String>(6)?)
                    .unwrap_or(SessionStatus::Active),
            })
        })?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }
        Ok(sessions)
    }
}

// ── Helpers ──────────────────────────────────────────────

/// Resolve `$XDG_DATA_HOME/hence/sessions.db`.
fn db_path() -> Result<PathBuf, CliError> {
    let data_dir = crate::config::global_data_dir()
        .ok_or_else(|| CliError::new("could not determine data directory"))?;
    Ok(data_dir.join("sessions.db"))
}

/// SHA-256 hex digest of a file's contents.
fn file_sha256(path: &str) -> Result<String, CliError> {
    let bytes =
        std::fs::read(path).map_err(|e| CliError::new(format!("failed to read {path}: {e}")))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Current UTC time in ISO 8601.
fn now_iso8601() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

// ── Tests ────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Helper: open an in-memory session store for testing.
    fn test_store() -> SessionStore {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                 id         INTEGER PRIMARY KEY AUTOINCREMENT,
                 name       TEXT    NOT NULL UNIQUE,
                 plan_path  TEXT    NOT NULL,
                 plan_hash  TEXT    NOT NULL,
                 created_at TEXT    NOT NULL,
                 updated_at TEXT    NOT NULL,
                 status     TEXT    NOT NULL DEFAULT 'active'
             );",
        )
        .unwrap();
        SessionStore { conn }
    }

    /// Helper: write content to a temp file and return its path.
    fn tmp_plan(content: &str) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn create_new_session() {
        let store = test_store();
        let plan = tmp_plan("plan-v1");
        let session = store
            .get_or_create("my-session", plan.path().to_str().unwrap())
            .unwrap();
        assert_eq!(session.name, "my-session");
        assert_eq!(session.status, SessionStatus::Active);
        assert!(!session.plan_hash.is_empty());
    }

    #[test]
    fn resume_returns_same_session() {
        let store = test_store();
        let plan = tmp_plan("plan-v1");
        let path = plan.path().to_str().unwrap().to_string();

        let s1 = store.get_or_create("sess", &path).unwrap();
        let s2 = store.get_or_create("sess", &path).unwrap();
        assert_eq!(s1.id, s2.id);
        assert_eq!(s1.plan_hash, s2.plan_hash);
    }

    #[test]
    fn plan_change_updates_hash() {
        let store = test_store();
        let plan = tmp_plan("plan-v1");
        let path = plan.path().to_str().unwrap().to_string();

        let s1 = store.get_or_create("sess", &path).unwrap();

        // Overwrite the plan file.
        std::fs::write(&path, "plan-v2").unwrap();

        let s2 = store.get_or_create("sess", &path).unwrap();
        assert_eq!(s1.id, s2.id);
        assert_ne!(s1.plan_hash, s2.plan_hash);
    }

    #[test]
    fn update_status() {
        let store = test_store();
        let plan = tmp_plan("plan");
        let mut session = store
            .get_or_create("sess", plan.path().to_str().unwrap())
            .unwrap();
        assert_eq!(session.status, SessionStatus::Active);

        session.status = SessionStatus::Completed;
        store.update(&session).unwrap();

        let reloaded = store
            .get_or_create("sess", plan.path().to_str().unwrap())
            .unwrap();
        assert_eq!(reloaded.status, SessionStatus::Completed);
    }

    #[test]
    fn get_by_name_found() {
        let store = test_store();
        let plan = tmp_plan("plan-v1");
        store
            .get_or_create("my-session", plan.path().to_str().unwrap())
            .unwrap();
        let found = store.get_by_name("my-session").unwrap();
        assert!(found.is_some());
        assert_eq!(found.unwrap().name, "my-session");
    }

    #[test]
    fn get_by_name_not_found() {
        let store = test_store();
        let found = store.get_by_name("nonexistent").unwrap();
        assert!(found.is_none());
    }

    #[test]
    fn list_sessions() {
        let store = test_store();
        let p1 = tmp_plan("a");
        let p2 = tmp_plan("b");

        store
            .get_or_create("alpha", p1.path().to_str().unwrap())
            .unwrap();
        store
            .get_or_create("beta", p2.path().to_str().unwrap())
            .unwrap();

        let all = store.list().unwrap();
        assert_eq!(all.len(), 2);
    }
}
