// SPDX-License-Identifier: AGPL-3.0-or-later

//! Agent Memory Persistence (REQ-005.11)
//!
//! SQLite-backed persistent memory store for agent facts, episodic memories,
//! and procedural knowledge. Each agent is identified by its Ed25519
//! fingerprint and maintains an independent namespace within the shared
//! `~/.hence/memory.db` database.
//!
//! Memory entries are typed (`fact`, `episodic`, `procedural`), keyed uniquely
//! per agent, and scored by confidence. The store supports bounded eviction so
//! that low-value memories are automatically pruned when the per-agent cap
//! (default 10 000) is reached.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::error::CliError;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Default upper bound on memory entries per agent.
const DEFAULT_MAX_ENTRIES: usize = 10_000;

/// Schema migration applied on every open.
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS memory (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  agent_fingerprint TEXT NOT NULL,
  type TEXT NOT NULL CHECK(type IN ('fact', 'episodic', 'procedural')),
  key TEXT NOT NULL,
  content TEXT NOT NULL,
  source_task TEXT,
  source_plan TEXT,
  confidence REAL NOT NULL DEFAULT 0.5 CHECK(confidence >= 0.0 AND confidence <= 1.0),
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  last_accessed TEXT NOT NULL DEFAULT (datetime('now')),
  access_count INTEGER NOT NULL DEFAULT 0,
  UNIQUE(agent_fingerprint, type, key)
);

CREATE INDEX IF NOT EXISTS idx_memory_agent ON memory(agent_fingerprint);
CREATE INDEX IF NOT EXISTS idx_memory_type ON memory(agent_fingerprint, type);
CREATE INDEX IF NOT EXISTS idx_memory_confidence ON memory(agent_fingerprint, confidence DESC);
CREATE INDEX IF NOT EXISTS idx_memory_recency ON memory(last_accessed DESC);
"#;

// ---------------------------------------------------------------------------
// MemoryType
// ---------------------------------------------------------------------------

/// The category of an agent memory entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum MemoryType {
    /// A declarative fact the agent has learned.
    Fact,
    /// An episodic record of something the agent experienced.
    Episodic,
    /// A procedural memory describing *how* to do something.
    Procedural,
}

impl MemoryType {
    /// Return the SQLite CHECK-compatible string representation.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fact => "fact",
            Self::Episodic => "episodic",
            Self::Procedural => "procedural",
        }
    }

    /// Parse from the stored string representation.
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "fact" => Some(Self::Fact),
            "episodic" => Some(Self::Episodic),
            "procedural" => Some(Self::Procedural),
            _ => None,
        }
    }
}

impl std::fmt::Display for MemoryType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// MemoryEntry
// ---------------------------------------------------------------------------

/// A single memory row as stored in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: Option<i64>,
    pub agent_fingerprint: String,
    pub memory_type: MemoryType,
    pub key: String,
    pub content: String,
    pub source_task: Option<String>,
    pub source_plan: Option<String>,
    pub source_repo: Option<String>,
    pub confidence: f64,
    pub created_at: String,
    pub last_accessed: String,
    pub access_count: i64,
}

// ---------------------------------------------------------------------------
// MemoryFilter / MemoryOrder
// ---------------------------------------------------------------------------

/// Ordering strategy when querying memories.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum MemoryOrder {
    /// Most recently accessed first.
    Recency,
    /// Highest confidence first.
    Confidence,
    /// Most frequently accessed first.
    Frequency,
}

/// Filter parameters for [`MemoryStore::query`].
#[derive(Debug, Clone)]
pub struct MemoryFilter {
    pub agent_fingerprint: String,
    pub memory_type: Option<MemoryType>,
    pub min_confidence: Option<f64>,
    pub source_repo: Option<String>,
    pub source_plan: Option<String>,
    pub limit: Option<usize>,
    pub order_by: MemoryOrder,
}

// ---------------------------------------------------------------------------
// MemoryStore
// ---------------------------------------------------------------------------

/// SQLite-backed persistent agent memory.
pub struct MemoryStore {
    conn: Connection,
}

impl MemoryStore {
    // -- constructors -------------------------------------------------------

    /// Open (or create) the default memory database at `~/.hence/memory.db`.
    ///
    /// Creates the `~/.hence/` directory if it does not already exist.
    pub fn open() -> Result<Self, CliError> {
        let home =
            dirs::home_dir().ok_or_else(|| CliError::new("could not determine home directory"))?;
        let hence_dir = home.join(".hence");
        std::fs::create_dir_all(&hence_dir)?;
        let db_path = hence_dir.join("memory.db");
        Self::open_at(&db_path)
    }

    /// Open (or create) a memory database at the given `path`.
    ///
    /// Primarily intended for testing, but usable any time an alternative
    /// storage location is desired.
    pub fn open_at(path: &Path) -> Result<Self, CliError> {
        let conn = Connection::open(path)?;

        // Enable WAL mode for concurrent readers.
        conn.pragma_update(None, "journal_mode", "WAL")?;

        // Apply schema migration (idempotent).
        conn.execute_batch(SCHEMA)?;

        // Migration: add source_repo column (idempotent — ignore error if it exists).
        let _ = conn.execute_batch(
            "ALTER TABLE memory ADD COLUMN source_repo TEXT;
             CREATE INDEX IF NOT EXISTS idx_memory_repo ON memory(source_repo);",
        );

        Ok(Self { conn })
    }

    // -- mutations -----------------------------------------------------------

    /// Insert a new memory entry, or replace an existing one that has the same
    /// `(agent_fingerprint, type, key)` triple.
    ///
    /// On conflict the `content`, `confidence`, `source_task`, `source_plan`,
    /// and `last_accessed` columns are updated; `access_count` is
    /// incremented.
    pub fn upsert(&self, entry: &MemoryEntry) -> Result<(), CliError> {
        self.conn.execute(
            "INSERT INTO memory (agent_fingerprint, type, key, content, source_task, source_plan, source_repo, confidence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(agent_fingerprint, type, key) DO UPDATE SET
               content       = excluded.content,
               confidence    = excluded.confidence,
               source_task   = excluded.source_task,
               source_plan   = excluded.source_plan,
               source_repo   = excluded.source_repo,
               last_accessed = datetime('now'),
               access_count  = access_count + 1",
            params![
                entry.agent_fingerprint,
                entry.memory_type.as_str(),
                entry.key,
                entry.content,
                entry.source_task,
                entry.source_plan,
                entry.source_repo,
                entry.confidence,
            ],
        )?;

        // Ensure the agent stays within its memory budget.
        self.ensure_bounded(&entry.agent_fingerprint, DEFAULT_MAX_ENTRIES)?;

        Ok(())
    }

    /// Evict the `count` lowest-value entries for the given agent.
    ///
    /// "Lowest value" is defined as lowest confidence first, then oldest
    /// `last_accessed`.  Returns the number of rows actually removed.
    pub fn evict(&self, agent_fingerprint: &str, count: usize) -> Result<usize, CliError> {
        let removed = self.conn.execute(
            "DELETE FROM memory WHERE id IN (
               SELECT id FROM memory
               WHERE agent_fingerprint = ?1
               ORDER BY confidence ASC, last_accessed ASC
               LIMIT ?2
             )",
            params![agent_fingerprint, count as i64],
        )?;
        Ok(removed)
    }

    // -- queries -------------------------------------------------------------

    /// Query memory entries matching the given `filter`.
    ///
    /// Returned entries have their `last_accessed` timestamp bumped to the
    /// current time and `access_count` incremented (i.e. reading memories
    /// counts as an access).
    pub fn query(&self, filter: &MemoryFilter) -> Result<Vec<MemoryEntry>, CliError> {
        // Build dynamic SQL.
        let mut sql = String::from(
            "SELECT id, agent_fingerprint, type, key, content, source_task,
                    source_plan, source_repo, confidence, created_at,
                    last_accessed, access_count
             FROM memory
             WHERE agent_fingerprint = ?1",
        );
        let mut param_idx: usize = 2;

        if filter.memory_type.is_some() {
            sql.push_str(&format!(" AND type = ?{param_idx}"));
            param_idx += 1;
        }

        if filter.min_confidence.is_some() {
            sql.push_str(&format!(" AND confidence >= ?{param_idx}"));
            param_idx += 1;
        }

        if filter.source_repo.is_some() {
            sql.push_str(&format!(" AND source_repo = ?{param_idx}"));
            param_idx += 1;
        }

        if filter.source_plan.is_some() {
            sql.push_str(&format!(" AND source_plan = ?{param_idx}"));
            param_idx += 1;
        }
        let _ = param_idx; // suppress unused warning

        sql.push_str(match filter.order_by {
            MemoryOrder::Recency => " ORDER BY last_accessed DESC",
            MemoryOrder::Confidence => " ORDER BY confidence DESC",
            MemoryOrder::Frequency => " ORDER BY access_count DESC",
        });

        if let Some(limit) = filter.limit {
            sql.push_str(&format!(" LIMIT {limit}"));
        }

        // Collect dynamic parameter values.
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        param_values.push(Box::new(filter.agent_fingerprint.clone()));
        if let Some(ref mt) = filter.memory_type {
            param_values.push(Box::new(mt.as_str().to_owned()));
        }
        if let Some(mc) = filter.min_confidence {
            param_values.push(Box::new(mc));
        }
        if let Some(ref sr) = filter.source_repo {
            param_values.push(Box::new(sr.clone()));
        }
        if let Some(ref sp) = filter.source_plan {
            param_values.push(Box::new(sp.clone()));
        }

        let params_ref: Vec<&dyn rusqlite::types::ToSql> = param_values
            .iter()
            .map(|b| b.as_ref() as &dyn rusqlite::types::ToSql)
            .collect();

        let mut stmt = self.conn.prepare(&sql)?;
        let entries: Vec<MemoryEntry> = stmt
            .query_map(params_ref.as_slice(), |row| {
                Ok(MemoryEntry {
                    id: row.get(0)?,
                    agent_fingerprint: row.get(1)?,
                    memory_type: MemoryType::from_str(&row.get::<_, String>(2)?)
                        .unwrap_or(MemoryType::Fact),
                    key: row.get(3)?,
                    content: row.get(4)?,
                    source_task: row.get(5)?,
                    source_plan: row.get(6)?,
                    source_repo: row.get(7)?,
                    confidence: row.get(8)?,
                    created_at: row.get(9)?,
                    last_accessed: row.get(10)?,
                    access_count: row.get(11)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // Touch returned entries — bump last_accessed and access_count.
        if !entries.is_empty() {
            let ids: Vec<String> = entries
                .iter()
                .filter_map(|e| e.id.map(|id| id.to_string()))
                .collect();
            if !ids.is_empty() {
                let placeholders = ids.join(",");
                self.conn.execute_batch(&format!(
                    "UPDATE memory SET last_accessed = datetime('now'), access_count = access_count + 1 WHERE id IN ({placeholders})"
                ))?;
            }
        }

        Ok(entries)
    }

    /// Count the number of memory entries for a given agent.
    pub fn count(&self, agent_fingerprint: &str) -> Result<usize, CliError> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM memory WHERE agent_fingerprint = ?1",
            params![agent_fingerprint],
            |row| row.get(0),
        )?;
        Ok(n as usize)
    }

    // -- internal ------------------------------------------------------------

    /// Ensure the agent stays within `max_entries`.  If the current count
    /// exceeds the limit the lowest-value entries are evicted.
    fn ensure_bounded(&self, agent_fingerprint: &str, max_entries: usize) -> Result<(), CliError> {
        let current = self.count(agent_fingerprint)?;
        if current > max_entries {
            self.evict(agent_fingerprint, current - max_entries)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: open an in-memory store backed by a temp file.
    fn tmp_store() -> MemoryStore {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test_memory.db");
        let store = MemoryStore::open_at(&db).unwrap();
        // Keep the tempdir alive by leaking it (test only).
        std::mem::forget(dir);
        store
    }

    fn sample_entry(fp: &str, mt: MemoryType, key: &str) -> MemoryEntry {
        MemoryEntry {
            id: None,
            agent_fingerprint: fp.to_string(),
            memory_type: mt,
            key: key.to_string(),
            content: format!("content for {key}"),
            source_task: None,
            source_plan: None,
            source_repo: None,
            confidence: 0.8,
            created_at: String::new(),
            last_accessed: String::new(),
            access_count: 0,
        }
    }

    #[test]
    fn upsert_and_count() {
        let store = tmp_store();
        let fp = "agent-1";

        store
            .upsert(&sample_entry(fp, MemoryType::Fact, "color"))
            .unwrap();
        store
            .upsert(&sample_entry(fp, MemoryType::Fact, "size"))
            .unwrap();
        assert_eq!(store.count(fp).unwrap(), 2);

        // Upsert same key should not increase count.
        store
            .upsert(&sample_entry(fp, MemoryType::Fact, "color"))
            .unwrap();
        assert_eq!(store.count(fp).unwrap(), 2);
    }

    #[test]
    fn upsert_updates_content_on_conflict() {
        let store = tmp_store();
        let fp = "agent-1";

        let mut entry = sample_entry(fp, MemoryType::Fact, "color");
        entry.content = "blue".to_string();
        store.upsert(&entry).unwrap();

        entry.content = "red".to_string();
        store.upsert(&entry).unwrap();

        let results = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: Some(MemoryType::Fact),
                min_confidence: None,
                source_repo: None,
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Recency,
            })
            .unwrap();

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].content, "red");
    }

    #[test]
    fn query_with_type_filter() {
        let store = tmp_store();
        let fp = "agent-2";

        store
            .upsert(&sample_entry(fp, MemoryType::Fact, "f1"))
            .unwrap();
        store
            .upsert(&sample_entry(fp, MemoryType::Episodic, "e1"))
            .unwrap();
        store
            .upsert(&sample_entry(fp, MemoryType::Procedural, "p1"))
            .unwrap();

        let facts = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: Some(MemoryType::Fact),
                min_confidence: None,
                source_repo: None,
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Recency,
            })
            .unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].key, "f1");
    }

    #[test]
    fn query_with_confidence_filter() {
        let store = tmp_store();
        let fp = "agent-3";

        let mut high = sample_entry(fp, MemoryType::Fact, "high");
        high.confidence = 0.9;
        let mut low = sample_entry(fp, MemoryType::Fact, "low");
        low.confidence = 0.2;

        store.upsert(&high).unwrap();
        store.upsert(&low).unwrap();

        let results = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: None,
                min_confidence: Some(0.5),
                source_repo: None,
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Confidence,
            })
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].key, "high");
    }

    #[test]
    fn evict_removes_lowest_value() {
        let store = tmp_store();
        let fp = "agent-4";

        let mut low = sample_entry(fp, MemoryType::Fact, "low");
        low.confidence = 0.1;
        let mut mid = sample_entry(fp, MemoryType::Fact, "mid");
        mid.confidence = 0.5;
        let mut high = sample_entry(fp, MemoryType::Fact, "high");
        high.confidence = 0.9;

        store.upsert(&low).unwrap();
        store.upsert(&mid).unwrap();
        store.upsert(&high).unwrap();

        let removed = store.evict(fp, 1).unwrap();
        assert_eq!(removed, 1);
        assert_eq!(store.count(fp).unwrap(), 2);

        // The lowest-confidence entry should be gone.
        let all = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: None,
                min_confidence: None,
                source_repo: None,
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Confidence,
            })
            .unwrap();
        assert!(all.iter().all(|e| e.key != "low"));
    }

    #[test]
    fn query_limit() {
        let store = tmp_store();
        let fp = "agent-5";

        for i in 0..5 {
            store
                .upsert(&sample_entry(fp, MemoryType::Episodic, &format!("e{i}")))
                .unwrap();
        }

        let results = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: None,
                min_confidence: None,
                source_repo: None,
                source_plan: None,
                limit: Some(2),
                order_by: MemoryOrder::Recency,
            })
            .unwrap();
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn agents_are_isolated() {
        let store = tmp_store();

        store
            .upsert(&sample_entry("a", MemoryType::Fact, "k"))
            .unwrap();
        store
            .upsert(&sample_entry("b", MemoryType::Fact, "k"))
            .unwrap();

        assert_eq!(store.count("a").unwrap(), 1);
        assert_eq!(store.count("b").unwrap(), 1);
    }

    #[test]
    fn memory_type_round_trip() {
        for mt in &[
            MemoryType::Fact,
            MemoryType::Episodic,
            MemoryType::Procedural,
        ] {
            let s = mt.as_str();
            let parsed = MemoryType::from_str(s).unwrap();
            assert_eq!(&parsed, mt);
        }
    }

    #[test]
    fn query_with_source_repo_filter() {
        let store = tmp_store();
        let fp = "agent-repo";

        // Insert entries for two different repos.
        let mut entry_a = sample_entry(fp, MemoryType::Fact, "fact-a");
        entry_a.source_repo = Some("repo-alpha".to_string());
        store.upsert(&entry_a).unwrap();

        let mut entry_b = sample_entry(fp, MemoryType::Fact, "fact-b");
        entry_b.source_repo = Some("repo-beta".to_string());
        store.upsert(&entry_b).unwrap();

        let mut entry_none = sample_entry(fp, MemoryType::Fact, "fact-none");
        entry_none.source_repo = None;
        store.upsert(&entry_none).unwrap();

        // Query for repo-alpha only.
        let results = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: None,
                min_confidence: None,
                source_repo: Some("repo-alpha".to_string()),
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Confidence,
            })
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].key, "fact-a");
        assert_eq!(results[0].source_repo, Some("repo-alpha".to_string()));

        // Query without repo filter returns all three.
        let all = store
            .query(&MemoryFilter {
                agent_fingerprint: fp.to_string(),
                memory_type: None,
                min_confidence: None,
                source_repo: None,
                source_plan: None,
                limit: None,
                order_by: MemoryOrder::Confidence,
            })
            .unwrap();
        assert_eq!(all.len(), 3);
    }
}
