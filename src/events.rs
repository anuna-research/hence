// SPDX-License-Identifier: AGPL-3.0-or-later

//! NDJSON event streaming (REQ-009).
//!
//! Provides [`EventSink`] for writing structured events to a file, stdout, or
//! nowhere (noop). Each event is serialized as a single JSON line and flushed
//! immediately, matching the CON-009.1 schema.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Stdout, Write};

use chrono::Utc;
use serde::Serialize;
use serde_json::Value;

use crate::error::CliError;

// ── Event struct (CON-009.1) ────────────────────────────────

/// A single NDJSON event matching the CON-009.1 schema.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    /// ISO 8601 UTC timestamp with millisecond precision.
    pub ts: String,
    /// Event type identifier from the CON-009.2 catalogue.
    pub event: String,
    /// Session identifier, when `--session` is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Task identifier, when the event is task-scoped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Plan file path as provided to the command.
    pub plan: String,
    /// Agent name, when an agent is involved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Event-specific payload (may be empty `{}`).
    pub data: Value,
}

impl Event {
    /// Create a new event with the current UTC timestamp.
    ///
    /// The `session` field is left as `None` here; [`EventSink::emit`] injects
    /// the session name when one is configured.
    fn new(
        event: impl Into<String>,
        plan: impl Into<String>,
        task: Option<String>,
        agent: Option<String>,
        data: Value,
    ) -> Self {
        Self {
            ts: Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
            event: event.into(),
            session: None,
            plan: plan.into(),
            task,
            agent,
            data,
        }
    }
}

// ── EventSink ───────────────────────────────────────────────

/// Internal writer target.
enum SinkWriter {
    /// Write to a file in append mode via a buffered writer.
    File(BufWriter<File>),
    /// Write to stdout.
    Stdout(Stdout),
    /// No-op sink when `--events` is not specified.
    Noop,
}

/// Output target for NDJSON events.
///
/// When a `session` name is configured (via `--session`), every emitted event
/// is tagged with a `"session"` field. When no session is set, the field is
/// omitted for backward compatibility.
pub struct EventSink {
    writer: SinkWriter,
    session: Option<String>,
}

impl EventSink {
    /// Open an event sink based on the `--events` argument.
    ///
    /// - `Some("-")` → stdout
    /// - `Some(path)` → file opened in append mode (parent dirs created)
    /// - `None` → noop (zero overhead)
    ///
    /// The optional `session` name is injected into every event at emit time.
    pub fn open(target: Option<&str>, session: Option<String>) -> Result<Self, CliError> {
        let writer = match target {
            None => SinkWriter::Noop,
            Some("-") => SinkWriter::Stdout(io::stdout()),
            Some(path) => {
                if let Some(parent) = std::path::Path::new(path).parent() {
                    if !parent.as_os_str().is_empty() && !parent.exists() {
                        fs::create_dir_all(parent).map_err(|e| {
                            CliError::new(format!(
                                "Failed to create parent directories for events file '{}': {e}",
                                path
                            ))
                        })?;
                    }
                }
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .map_err(|e| {
                        CliError::new(format!("Failed to open events file '{path}': {e}"))
                    })?;
                SinkWriter::File(BufWriter::new(file))
            }
        };
        Ok(Self { writer, session })
    }

    /// Create a no-op sink (zero overhead, no session).
    pub fn noop() -> Self {
        Self {
            writer: SinkWriter::Noop,
            session: None,
        }
    }

    /// Emit an event to the sink. Each event is serialized as a single JSON
    /// line terminated by `\n` and flushed immediately.
    ///
    /// If a session name is configured on this sink, the event's `session`
    /// field is set before serialization.
    pub fn emit(&mut self, event: &Event) -> Result<(), CliError> {
        if matches!(self.writer, SinkWriter::Noop) {
            return Ok(());
        }

        // Inject session when configured and the event doesn't already have one.
        let owned;
        let event = if self.session.is_some() && event.session.is_none() {
            owned = Event {
                session: self.session.clone(),
                ..event.clone()
            };
            &owned
        } else {
            event
        };

        match &mut self.writer {
            SinkWriter::File(w) => {
                serde_json::to_writer(&mut *w, event)?;
                w.write_all(b"\n")?;
                w.flush()?;
            }
            SinkWriter::Stdout(w) => {
                serde_json::to_writer(&mut *w, event)?;
                w.write_all(b"\n")?;
                w.flush()?;
            }
            SinkWriter::Noop => unreachable!(),
        }
        Ok(())
    }
}

// ── Event builder helpers (CON-009.2) ───────────────────────

/// Builder context for creating events with shared plan/task/agent fields.
pub struct EventBuilder {
    pub plan: String,
    pub task: Option<String>,
    pub agent: Option<String>,
}

impl EventBuilder {
    /// Create a new builder with the given plan path and optional task/agent.
    pub fn new(
        plan: impl Into<String>,
        task: Option<String>,
        agent: Option<String>,
    ) -> Self {
        Self {
            plan: plan.into(),
            task,
            agent,
        }
    }

    /// Build an event with the builder's plan/task/agent context.
    fn event(&self, name: &str, data: Value) -> Event {
        Event::new(
            name,
            &self.plan,
            self.task.clone(),
            self.agent.clone(),
            data,
        )
    }

    /// Build an event without task scope (for watch-level events).
    fn event_no_task(&self, name: &str, data: Value) -> Event {
        Event::new(name, &self.plan, None, self.agent.clone(), data)
    }

    // ── Spawn lifecycle events ──────────────────────────────

    pub fn spawn_start(&self, worktree: bool, provider: &str, attempt: u32) -> Event {
        self.event(
            "spawn_start",
            serde_json::json!({
                "worktree": worktree,
                "provider": provider,
                "attempt": attempt,
            }),
        )
    }

    pub fn spawn_claimed(&self, claim_id: &str) -> Event {
        self.event(
            "spawn_claimed",
            serde_json::json!({ "claim_id": claim_id }),
        )
    }

    pub fn worktree_created(&self, path: &str) -> Event {
        self.event(
            "worktree_created",
            serde_json::json!({ "path": path }),
        )
    }

    pub fn provision_file(
        &self,
        from: &str,
        to: &str,
        mode: &str,
        skipped: bool,
    ) -> Event {
        self.event(
            "provision_file",
            serde_json::json!({
                "from": from,
                "to": to,
                "mode": mode,
                "skipped": skipped,
            }),
        )
    }

    pub fn context_assembled(&self, token_count: u64, layers: &[&str]) -> Event {
        self.event(
            "context_assembled",
            serde_json::json!({
                "token_count": token_count,
                "layers": layers,
            }),
        )
    }

    pub fn agent_launched(&self, pid: u32, command: &str) -> Event {
        self.event(
            "agent_launched",
            serde_json::json!({
                "pid": pid,
                "command": command,
            }),
        )
    }

    pub fn agent_exited(&self, exit_code: Option<i32>, duration_secs: f64) -> Event {
        self.event(
            "agent_exited",
            serde_json::json!({
                "exit_code": exit_code,
                "duration_secs": duration_secs,
            }),
        )
    }

    pub fn evaluation_complete(
        &self,
        confidence: f64,
        checks_passed: u32,
        checks_failed: u32,
    ) -> Event {
        self.event(
            "evaluation_complete",
            serde_json::json!({
                "confidence": confidence,
                "checks_passed": checks_passed,
                "checks_failed": checks_failed,
            }),
        )
    }

    pub fn merge_complete(&self, branch: &str, commit: &str) -> Event {
        self.event(
            "merge_complete",
            serde_json::json!({
                "branch": branch,
                "commit": commit,
            }),
        )
    }

    pub fn spawn_complete(&self, outcome: &str) -> Event {
        self.event(
            "spawn_complete",
            serde_json::json!({ "outcome": outcome }),
        )
    }

    pub fn spawn_failed(&self, error: &str) -> Event {
        self.event(
            "spawn_failed",
            serde_json::json!({ "error": error }),
        )
    }

    pub fn dry_run_complete(&self, token_count: u64, worktree_path: &str) -> Event {
        self.event(
            "dry_run_complete",
            serde_json::json!({
                "token_count": token_count,
                "worktree_path": worktree_path,
            }),
        )
    }

    // ── Watch lifecycle events ──────────────────────────────

    pub fn watch_start(&self, delay_secs: u64, max_tasks: u32, spawn_enabled: bool) -> Event {
        self.event_no_task(
            "watch_start",
            serde_json::json!({
                "delay_secs": delay_secs,
                "max_tasks": max_tasks,
                "spawn_enabled": spawn_enabled,
            }),
        )
    }

    pub fn cycle_start(&self, cycle: u64) -> Event {
        self.event_no_task(
            "cycle_start",
            serde_json::json!({ "cycle": cycle }),
        )
    }

    pub fn state_change(&self, task: &str, previous: &str, current: &str) -> Event {
        Event::new(
            "state_change",
            &self.plan,
            Some(task.to_string()),
            self.agent.clone(),
            serde_json::json!({
                "previous": previous,
                "current": current,
            }),
        )
    }

    pub fn hook_fired(&self, task: &str, pattern: &str, command: &str) -> Event {
        Event::new(
            "hook_fired",
            &self.plan,
            Some(task.to_string()),
            self.agent.clone(),
            serde_json::json!({
                "pattern": pattern,
                "command": command,
            }),
        )
    }

    pub fn watch_complete(&self, cycles: u64, tasks_spawned: u32) -> Event {
        self.event_no_task(
            "watch_complete",
            serde_json::json!({
                "cycles": cycles,
                "tasks_spawned": tasks_spawned,
            }),
        )
    }

    // ── Error events ────────────────────────────────────────

    pub fn error(&self, message: &str, context: &str) -> Event {
        self.event(
            "error",
            serde_json::json!({
                "message": message,
                "context": context,
            }),
        )
    }

    pub fn warning(&self, message: &str, context: &str) -> Event {
        self.event(
            "warning",
            serde_json::json!({
                "message": message,
                "context": context,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_sink_emits_nothing() {
        let mut sink = EventSink::open(None, None).unwrap();
        let builder = EventBuilder::new("plan.spl", Some("auth".into()), Some("claude".into()));
        let event = builder.spawn_start(true, "claude-code", 1);
        assert!(sink.emit(&event).is_ok());
    }

    #[test]
    fn noop_constructor() {
        let mut sink = EventSink::noop();
        let builder = EventBuilder::new("plan.spl", None, None);
        assert!(sink.emit(&builder.cycle_start(1)).is_ok());
    }

    #[test]
    fn event_has_required_fields() {
        let builder = EventBuilder::new("plan.spl", Some("auth".into()), Some("claude".into()));
        let event = builder.spawn_start(true, "claude-code", 1);
        assert_eq!(event.event, "spawn_start");
        assert_eq!(event.plan, "plan.spl");
        assert_eq!(event.task.as_deref(), Some("auth"));
        assert_eq!(event.agent.as_deref(), Some("claude"));
        assert!(event.session.is_none());
        assert!(!event.ts.is_empty());
        assert!(event.data.is_object());
    }

    #[test]
    fn event_serializes_to_valid_json() {
        let builder = EventBuilder::new("plan.spl", Some("auth".into()), Some("claude".into()));
        let event = builder.spawn_claimed("claim-123");
        let json = serde_json::to_string(&event).unwrap();
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["event"], "spawn_claimed");
        assert_eq!(parsed["data"]["claim_id"], "claim-123");
    }

    #[test]
    fn event_without_task_omits_task_field() {
        let builder = EventBuilder::new("plan.spl", None, None);
        let event = builder.watch_start(5, 4, true);
        let json = serde_json::to_string(&event).unwrap();
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.get("task").is_none());
        assert!(parsed.get("agent").is_none());
    }

    #[test]
    fn event_without_session_omits_session_field() {
        let builder = EventBuilder::new("plan.spl", Some("t".into()), None);
        let event = builder.spawn_start(true, "test", 1);
        let json = serde_json::to_string(&event).unwrap();
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.get("session").is_none());
    }

    #[test]
    fn sink_injects_session_into_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.ndjson");
        let mut sink =
            EventSink::open(Some(path.to_str().unwrap()), Some("my-session".into())).unwrap();
        let builder = EventBuilder::new("plan.spl", Some("auth".into()), None);
        sink.emit(&builder.spawn_start(true, "test", 1)).unwrap();
        drop(sink);

        let contents = std::fs::read_to_string(&path).unwrap();
        let parsed: Value = serde_json::from_str(contents.trim()).unwrap();
        assert_eq!(parsed["session"], "my-session");
        assert_eq!(parsed["event"], "spawn_start");
    }

    #[test]
    fn sink_without_session_omits_session_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.ndjson");
        let mut sink = EventSink::open(Some(path.to_str().unwrap()), None).unwrap();
        let builder = EventBuilder::new("plan.spl", Some("auth".into()), None);
        sink.emit(&builder.spawn_start(true, "test", 1)).unwrap();
        drop(sink);

        let contents = std::fs::read_to_string(&path).unwrap();
        let parsed: Value = serde_json::from_str(contents.trim()).unwrap();
        assert!(parsed.get("session").is_none());
    }

    #[test]
    fn ts_is_iso8601_utc_with_ms() {
        let builder = EventBuilder::new("plan.spl", None, None);
        let event = builder.cycle_start(1);
        // Format: 2026-02-22T10:30:00.000Z
        assert!(event.ts.ends_with('Z'));
        assert!(event.ts.contains('T'));
        assert!(event.ts.contains('.'));
        // Verify millisecond precision (3 digits after decimal)
        let dot_pos = event.ts.find('.').unwrap();
        let ms_part = &event.ts[dot_pos + 1..event.ts.len() - 1]; // between . and Z
        assert_eq!(ms_part.len(), 3);
    }

    #[test]
    fn file_sink_creates_parent_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/deep/events.ndjson");
        let mut sink = EventSink::open(Some(path.to_str().unwrap()), None).unwrap();
        let builder = EventBuilder::new("plan.spl", None, None);
        sink.emit(&builder.cycle_start(1)).unwrap();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(!contents.is_empty());
        let parsed: Value = serde_json::from_str(contents.trim()).unwrap();
        assert_eq!(parsed["event"], "cycle_start");
    }

    #[test]
    fn file_sink_appends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.ndjson");
        let builder = EventBuilder::new("plan.spl", Some("t1".into()), None);

        // Write first event
        {
            let mut sink = EventSink::open(Some(path.to_str().unwrap()), None).unwrap();
            sink.emit(&builder.spawn_start(false, "test", 1)).unwrap();
        }
        // Write second event (re-open)
        {
            let mut sink = EventSink::open(Some(path.to_str().unwrap()), None).unwrap();
            sink.emit(&builder.spawn_complete("success")).unwrap();
        }

        let contents = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.trim().lines().collect();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(lines[0]).unwrap();
        let second: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(first["event"], "spawn_start");
        assert_eq!(second["event"], "spawn_complete");
    }

    #[test]
    fn all_spawn_events_have_correct_types() {
        let b = EventBuilder::new("p.spl", Some("t".into()), Some("a".into()));
        assert_eq!(b.spawn_start(true, "p", 1).event, "spawn_start");
        assert_eq!(b.spawn_claimed("c").event, "spawn_claimed");
        assert_eq!(b.worktree_created("/tmp/wt").event, "worktree_created");
        assert_eq!(b.provision_file("/a", "b", "symlink", false).event, "provision_file");
        assert_eq!(b.context_assembled(1000, &["plan", "memory"]).event, "context_assembled");
        assert_eq!(b.agent_launched(1234, "claude").event, "agent_launched");
        assert_eq!(b.agent_exited(Some(0), 10.5).event, "agent_exited");
        assert_eq!(b.evaluation_complete(0.95, 3, 1).event, "evaluation_complete");
        assert_eq!(b.merge_complete("main", "abc123").event, "merge_complete");
        assert_eq!(b.spawn_complete("success").event, "spawn_complete");
        assert_eq!(b.spawn_failed("boom").event, "spawn_failed");
        assert_eq!(b.dry_run_complete(500, "/tmp/wt").event, "dry_run_complete");
    }

    #[test]
    fn dry_run_complete_data_fields() {
        let b = EventBuilder::new("plan.spl", Some("auth".into()), Some("claude".into()));
        let event = b.dry_run_complete(4200, "/tmp/worktree");
        assert_eq!(event.event, "dry_run_complete");
        assert_eq!(event.data["token_count"], 4200);
        assert_eq!(event.data["worktree_path"], "/tmp/worktree");
    }

    #[test]
    fn all_watch_events_have_correct_types() {
        let b = EventBuilder::new("p.spl", None, None);
        assert_eq!(b.watch_start(5, 4, true).event, "watch_start");
        assert_eq!(b.cycle_start(1).event, "cycle_start");
        assert_eq!(b.state_change("auth", "ready", "claimed").event, "state_change");
        assert_eq!(b.hook_fired("auth", "completed(auth)", "notify.sh").event, "hook_fired");
        assert_eq!(b.watch_complete(10, 3).event, "watch_complete");
    }

    #[test]
    fn error_events_have_correct_types() {
        let b = EventBuilder::new("p.spl", Some("t".into()), None);
        assert_eq!(b.error("fail", "spawn").event, "error");
        assert_eq!(b.warning("slow", "perf").event, "warning");
    }

    #[test]
    fn state_change_is_task_scoped() {
        let b = EventBuilder::new("p.spl", None, Some("claude".into()));
        let event = b.state_change("auth", "ready", "claimed");
        assert_eq!(event.task.as_deref(), Some("auth"));
        assert_eq!(event.data["previous"], "ready");
        assert_eq!(event.data["current"], "claimed");
    }

    #[test]
    fn spawn_start_data_fields() {
        let b = EventBuilder::new("plan.spl", Some("auth".into()), Some("claude".into()));
        let event = b.spawn_start(true, "claude-code", 2);
        assert_eq!(event.data["worktree"], true);
        assert_eq!(event.data["provider"], "claude-code");
        assert_eq!(event.data["attempt"], 2);
    }

    #[test]
    fn agent_exited_data_fields() {
        let b = EventBuilder::new("plan.spl", Some("auth".into()), None);
        let event = b.agent_exited(Some(1), 42.7);
        assert_eq!(event.data["exit_code"], 1);
        assert_eq!(event.data["duration_secs"], 42.7);
    }

    #[test]
    fn agent_exited_null_exit_code() {
        let b = EventBuilder::new("plan.spl", Some("auth".into()), None);
        let event = b.agent_exited(None, 0.0);
        assert!(event.data["exit_code"].is_null());
    }
}
