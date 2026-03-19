// SPDX-License-Identifier: AGPL-3.0-or-later

//! PTY management for agent container sessions (REQ-005.6).
//!
//! Provides PTY spawning via `portable_pty`, real-time output streaming,
//! environment variable injection, and terminal resize handling.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::error::CliError;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Configuration for spawning an agent in a PTY.
pub struct PtyConfig {
    /// CLI binary name, e.g. "claude".
    pub command: String,
    /// CLI arguments.
    pub args: Vec<String>,
    /// Worktree path (CWD for the agent).
    pub working_dir: PathBuf,
    /// HENCE_* and custom environment variables.
    pub env_vars: HashMap<String, String>,
    /// Terminal width (default 120).
    pub cols: u16,
    /// Terminal height (default 40).
    pub rows: u16,
}

impl Default for PtyConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            args: Vec::new(),
            working_dir: PathBuf::new(),
            env_vars: HashMap::new(),
            cols: 120,
            rows: 40,
        }
    }
}

/// Result of a PTY session.
pub struct PtyResult {
    /// Process exit code.
    pub exit_code: i32,
    /// Signal that terminated the process, if any.
    #[allow(dead_code)]
    pub signal: Option<i32>,
}

/// Non-blocking handle to a running PTY agent process (REQ-006.8).
///
/// Returned by [`spawn_agent`] so the caller can poll exit status, read
/// output, and enforce timeouts concurrently instead of blocking.
pub struct PtyHandle {
    /// The spawned child process.
    pub child: Box<dyn portable_pty::Child + Send>,
    /// Readable stream of PTY output (cloned from the master).
    pub reader: Box<dyn Read + Send>,
    /// The PTY master — retained for resize and kill operations.
    pub master: Box<dyn MasterPty>,
}

/// Environment variables injected into agent PTY sessions (REQ-005.9).
pub struct HenceEnvVars {
    /// Unique task identifier.
    pub task_id: String,
    /// Human-readable task name.
    pub task_name: String,
    /// File path or redacted URL (token replaced with ***).
    pub plan_ref: String,
    /// Path to the worktree on disk.
    pub worktree_path: String,
    /// Ed25519 fingerprint of the agent identity.
    pub agent_id: String,
    /// Absolute path to the plan file (HENCE_PLAN).
    pub plan_path: Option<String>,
    /// Human-readable plan name derived from filename or metadata (HENCE_PLAN_NAME).
    pub plan_name: Option<String>,
    /// Experiment metric name from plan metadata (HENCE_EXPERIMENT_METRIC).
    pub experiment_metric: Option<String>,
    /// Metric optimization direction from plan metadata (HENCE_METRIC_DIRECTION).
    pub metric_direction: Option<String>,
    /// Time budget from plan metadata (HENCE_TIME_BUDGET).
    pub time_budget: Option<String>,
    /// File the agent is allowed to modify (HENCE_MODIFIABLE_FILE).
    pub modifiable_file: Option<String>,
}

// ---------------------------------------------------------------------------
// Environment helpers
// ---------------------------------------------------------------------------

/// Build the HENCE_* environment variable map from structured env vars.
pub fn build_hence_env(env: &HenceEnvVars) -> HashMap<String, String> {
    let mut map = HashMap::new();
    map.insert("HENCE_TASK_ID".into(), env.task_id.clone());
    map.insert("HENCE_TASK_NAME".into(), env.task_name.clone());
    map.insert("HENCE_PLAN_REF".into(), redact_plan_ref(&env.plan_ref));
    map.insert("HENCE_WORKTREE_PATH".into(), env.worktree_path.clone());
    map.insert("HENCE_AGENT_ID".into(), env.agent_id.clone());
    if let Some(ref v) = env.plan_path {
        map.insert("HENCE_PLAN".into(), v.clone());
    }
    if let Some(ref v) = env.plan_name {
        map.insert("HENCE_PLAN_NAME".into(), v.clone());
    }
    if let Some(ref v) = env.experiment_metric {
        map.insert("HENCE_EXPERIMENT_METRIC".into(), v.clone());
    }
    if let Some(ref v) = env.metric_direction {
        map.insert("HENCE_METRIC_DIRECTION".into(), v.clone());
    }
    if let Some(ref v) = env.time_budget {
        map.insert("HENCE_TIME_BUDGET".into(), v.clone());
    }
    if let Some(ref v) = env.modifiable_file {
        map.insert("HENCE_MODIFIABLE_FILE".into(), v.clone());
    }
    map
}

/// Redact the token portion of a hence.run URL, leaving local paths unchanged.
///
/// If `plan_ref` contains "hence.run", the last path segment (the token) is
/// replaced with `***`.  Otherwise the string is returned as-is.
pub fn redact_plan_ref(plan_ref: &str) -> String {
    if plan_ref.contains("hence.run") {
        // Replace the last path segment (token) with ***
        if let Some(last_slash) = plan_ref.rfind('/') {
            let mut redacted = plan_ref[..last_slash].to_string();
            redacted.push_str("/***");
            redacted
        } else {
            plan_ref.to_string()
        }
    } else {
        plan_ref.to_string()
    }
}

impl PtyHandle {
    /// Block until the child process exits and return the result.
    #[allow(dead_code)]
    pub fn wait(mut self) -> Result<PtyResult, CliError> {
        let status = self
            .child
            .wait()
            .map_err(|e| CliError::new(format!("Failed to wait on agent process: {e}")))?;

        Ok(PtyResult {
            exit_code: status.exit_code() as i32,
            signal: None, // portable_pty ExitStatus exposes signal as String, not i32
        })
    }
}

// ---------------------------------------------------------------------------
// PTY spawning
// ---------------------------------------------------------------------------

/// Spawn an agent command in a PTY and return a non-blocking handle.
///
/// The caller receives a [`PtyHandle`] containing the child process, a
/// readable output stream, and the PTY master.  The caller is responsible
/// for reading output, polling exit status, and enforcing timeouts.
pub fn spawn_agent(config: &PtyConfig) -> Result<PtyHandle, CliError> {
    let pty_system = native_pty_system();

    let pair = pty_system
        .openpty(PtySize {
            rows: config.rows,
            cols: config.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| CliError::new(format!("Failed to open PTY: {e}")))?;

    let mut cmd = CommandBuilder::new(&config.command);
    cmd.args(&config.args);
    cmd.cwd(&config.working_dir);
    // Remove nesting-guard env vars so agents don't refuse to start
    // when spawned from within another agent session (e.g. CLAUDECODE).
    cmd.env_remove("CLAUDECODE");
    for (k, v) in &config.env_vars {
        cmd.env(k, v);
    }

    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| CliError::new(format!("Failed to spawn agent `{}`: {e}", config.command)))?;

    // Drop the slave side so that the PTY properly signals EOF when the child
    // exits.
    drop(pair.slave);

    // Clone a reader from the PTY master for output consumption.
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| CliError::new(format!("Failed to clone PTY reader: {e}")))?;

    Ok(PtyHandle {
        child,
        reader,
        master: pair.master,
    })
}

// ---------------------------------------------------------------------------
// Terminal resize
// ---------------------------------------------------------------------------

/// Resize the PTY in response to a SIGWINCH event.
#[allow(dead_code)]
pub fn handle_sigwinch(master: &dyn MasterPty, cols: u16, rows: u16) -> Result<(), CliError> {
    master
        .resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| CliError::new(format!("Failed to resize PTY: {e}")))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_hence_env_populates_all_keys() {
        let vars = HenceEnvVars {
            task_id: "task-001".into(),
            task_name: "implement-feature".into(),
            plan_ref: "/home/user/plan.md".into(),
            worktree_path: "/tmp/worktree/task-001".into(),
            agent_id: "SHA256:abc123def456".into(),
            plan_path: None,
            plan_name: None,
            experiment_metric: None,
            metric_direction: None,
            time_budget: None,
            modifiable_file: None,
        };
        let env = build_hence_env(&vars);

        assert_eq!(env.get("HENCE_TASK_ID").unwrap(), "task-001");
        assert_eq!(env.get("HENCE_TASK_NAME").unwrap(), "implement-feature");
        assert_eq!(env.get("HENCE_PLAN_REF").unwrap(), "/home/user/plan.md");
        assert_eq!(
            env.get("HENCE_WORKTREE_PATH").unwrap(),
            "/tmp/worktree/task-001"
        );
        assert_eq!(env.get("HENCE_AGENT_ID").unwrap(), "SHA256:abc123def456");
        assert_eq!(env.len(), 5);
    }

    #[test]
    fn build_hence_env_includes_metadata_vars() {
        let vars = HenceEnvVars {
            task_id: "t1".into(),
            task_name: "n1".into(),
            plan_ref: "/tmp/plan.spl".into(),
            worktree_path: "/tmp/wt".into(),
            agent_id: "id1".into(),
            plan_path: Some("/tmp/plan.spl".into()),
            plan_name: Some("my-experiment".into()),
            experiment_metric: Some("accuracy".into()),
            metric_direction: Some("higher".into()),
            time_budget: Some("PT30M".into()),
            modifiable_file: Some("model.py".into()),
        };
        let env = build_hence_env(&vars);

        assert_eq!(env.get("HENCE_PLAN").unwrap(), "/tmp/plan.spl");
        assert_eq!(env.get("HENCE_PLAN_NAME").unwrap(), "my-experiment");
        assert_eq!(env.get("HENCE_EXPERIMENT_METRIC").unwrap(), "accuracy");
        assert_eq!(env.get("HENCE_METRIC_DIRECTION").unwrap(), "higher");
        assert_eq!(env.get("HENCE_TIME_BUDGET").unwrap(), "PT30M");
        assert_eq!(env.get("HENCE_MODIFIABLE_FILE").unwrap(), "model.py");
        assert_eq!(env.len(), 11);
    }

    #[test]
    fn build_hence_env_omits_none_metadata_vars() {
        let vars = HenceEnvVars {
            task_id: "t1".into(),
            task_name: "n1".into(),
            plan_ref: "/tmp/plan.spl".into(),
            worktree_path: "/tmp/wt".into(),
            agent_id: "id1".into(),
            plan_path: None,
            plan_name: None,
            experiment_metric: Some("latency".into()),
            metric_direction: None,
            time_budget: None,
            modifiable_file: None,
        };
        let env = build_hence_env(&vars);

        assert_eq!(env.get("HENCE_EXPERIMENT_METRIC").unwrap(), "latency");
        assert!(env.get("HENCE_PLAN").is_none());
        assert!(env.get("HENCE_PLAN_NAME").is_none());
        assert!(env.get("HENCE_METRIC_DIRECTION").is_none());
        assert!(env.get("HENCE_TIME_BUDGET").is_none());
        assert!(env.get("HENCE_MODIFIABLE_FILE").is_none());
        assert_eq!(env.len(), 6); // 5 base + 1 experiment_metric
    }

    #[test]
    fn build_hence_env_redacts_url() {
        let vars = HenceEnvVars {
            task_id: "t1".into(),
            task_name: "n1".into(),
            plan_ref: "https://hence.run/plans/secret-token-abc123".into(),
            worktree_path: "/tmp/wt".into(),
            agent_id: "id1".into(),
            plan_path: None,
            plan_name: None,
            experiment_metric: None,
            metric_direction: None,
            time_budget: None,
            modifiable_file: None,
        };
        let env = build_hence_env(&vars);
        assert_eq!(
            env.get("HENCE_PLAN_REF").unwrap(),
            "https://hence.run/plans/***"
        );
    }

    #[test]
    fn redact_plan_ref_url_with_hence_run() {
        let url = "https://hence.run/plans/abc123token";
        assert_eq!(redact_plan_ref(url), "https://hence.run/plans/***");
    }

    #[test]
    fn redact_plan_ref_url_with_subdomain() {
        let url = "https://api.hence.run/v1/plans/secret";
        assert_eq!(redact_plan_ref(url), "https://api.hence.run/v1/plans/***");
    }

    #[test]
    fn redact_plan_ref_local_path_unchanged() {
        let path = "/home/user/project/plan.md";
        assert_eq!(redact_plan_ref(path), path);
    }

    #[test]
    fn redact_plan_ref_relative_path_unchanged() {
        let path = "./plans/my-plan.spindle";
        assert_eq!(redact_plan_ref(path), path);
    }

    #[test]
    fn redact_plan_ref_other_url_unchanged() {
        let url = "https://example.com/plans/token";
        assert_eq!(redact_plan_ref(url), url);
    }

    #[test]
    fn pty_config_defaults() {
        let config = PtyConfig::default();
        assert_eq!(config.cols, 120);
        assert_eq!(config.rows, 40);
        assert!(config.command.is_empty());
        assert!(config.args.is_empty());
        assert!(config.env_vars.is_empty());
    }
}
