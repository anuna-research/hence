// SPDX-License-Identifier: AGPL-3.0-or-later

//! Read and execute `.hence.json` project lifecycle configuration (REQ-005.8).
//!
//! The `.hence.json` file lives at the worktree root and declares setup, run,
//! teardown, evaluate, and preserve-files directives that the spawn subsystem
//! uses to manage an agent's container lifecycle.

use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::error::CliError;

// ---------------------------------------------------------------------------
// Config types (CON-005.4)
// ---------------------------------------------------------------------------

/// Top-level `.hence.json` lifecycle configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleConfig {
    /// Shell command executed once during container setup (blocking).
    pub setup: Option<String>,
    /// Shell command started as a long-running background process.
    pub run: Option<String>,
    /// Shell command executed during container teardown (blocking).
    pub teardown: Option<String>,
    /// Extra environment variables injected into every lifecycle command.
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// Evaluation checks used to score the agent's work.
    pub evaluate: Option<EvaluateConfig>,
    /// Glob patterns for files that must be preserved across worktree resets.
    #[serde(default, rename = "preserveFiles")]
    pub preserve_files: Vec<String>,
}

/// Configuration for the `evaluate` lifecycle phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluateConfig {
    /// Ordered list of checks to run.
    pub checks: Vec<EvaluateCheck>,
    /// Minimum weighted score (0.0–1.0) for the evaluation to pass.
    #[serde(default = "default_threshold")]
    pub threshold: f64,
}

fn default_threshold() -> f64 {
    0.7
}

/// A single evaluation check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluateCheck {
    /// Human-readable name shown in reports.
    pub name: String,
    /// Shell command whose exit code determines pass/fail.
    pub command: String,
    /// Relative weight when computing the aggregate score.
    #[serde(default = "default_weight")]
    pub weight: f64,
}

fn default_weight() -> f64 {
    1.0
}

/// Result of running a single evaluation check.
#[derive(Debug, Serialize)]
pub struct EvaluateCheckResult {
    pub name: String,
    pub passed: bool,
    pub duration_ms: u128,
}

/// Aggregate result bag returned after a full lifecycle pass.
#[derive(Debug, Serialize)]
pub struct LifecycleResult {
    pub setup_exit_code: Option<i32>,
    pub run_pid: Option<u32>,
    pub teardown_exit_code: Option<i32>,
    pub package_manager: Option<String>,
    pub evaluate_results: Vec<EvaluateCheckResult>,
}

// ---------------------------------------------------------------------------
// Config loading
// ---------------------------------------------------------------------------

/// Read `.hence.json` from `worktree_path`.
///
/// Returns `Ok(None)` when the file does not exist and propagates any I/O or
/// JSON parsing error via `CliError`.
pub fn load_config(worktree_path: &Path) -> Result<Option<LifecycleConfig>, CliError> {
    let config_path = worktree_path.join(".hence.json");
    if !config_path.exists() {
        return Ok(None);
    }
    let contents = std::fs::read_to_string(&config_path).map_err(|e| {
        CliError::new(format!(
            "Failed to read {}: {e}",
            config_path.display()
        ))
    })?;
    let config: LifecycleConfig = serde_json::from_str(&contents).map_err(|e| {
        CliError::new(format!(
            "Failed to parse {}: {e}",
            config_path.display()
        ))
    })?;
    Ok(Some(config))
}

// ---------------------------------------------------------------------------
// Package-manager detection
// ---------------------------------------------------------------------------

/// Detect the project's package manager by looking for well-known lock files.
///
/// Checked in order: pnpm, yarn, npm, bun.  Returns `None` when no lock file
/// is found.
pub fn detect_package_manager(worktree_path: &Path) -> Option<String> {
    if worktree_path.join("pnpm-lock.yaml").exists() {
        Some("pnpm".into())
    } else if worktree_path.join("yarn.lock").exists() {
        Some("yarn".into())
    } else if worktree_path.join("package-lock.json").exists() {
        Some("npm".into())
    } else if worktree_path.join("bun.lockb").exists() {
        Some("bun".into())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Build a `Command` that runs `cmd` via the platform shell inside `cwd`,
/// with the merged environment from `env`.
fn shell_command(cmd: &str, cwd: &Path, env: &HashMap<String, String>) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", cmd]);
    c.current_dir(cwd);
    c.envs(env);
    c
}

/// Execute a shell command synchronously and return its exit code.
fn run_blocking(cmd: &str, cwd: &Path, env: &HashMap<String, String>) -> Result<i32, CliError> {
    let status = shell_command(cmd, cwd, env)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| CliError::new(format!("Failed to execute `{cmd}`: {e}")))?;
    Ok(status.code().unwrap_or(1))
}

// ---------------------------------------------------------------------------
// Lifecycle phases
// ---------------------------------------------------------------------------

/// Run the `setup` command (blocking) and return its exit code.
///
/// Returns exit code `0` immediately when no `setup` command is configured.
pub fn run_setup(
    config: &LifecycleConfig,
    worktree_path: &Path,
    env: &HashMap<String, String>,
) -> Result<i32, CliError> {
    match config.setup.as_deref() {
        Some(cmd) => {
            let merged = merge_env(&config.env, env);
            run_blocking(cmd, worktree_path, &merged)
        }
        None => Ok(0),
    }
}

/// Start the `run` command as a background process.
///
/// Returns `Ok(None)` when no `run` command is configured.  The caller owns
/// the returned `Child` and is responsible for killing / waiting on it.
pub fn start_background(
    config: &LifecycleConfig,
    worktree_path: &Path,
    env: &HashMap<String, String>,
) -> Result<Option<Child>, CliError> {
    match config.run.as_deref() {
        Some(cmd) => {
            let merged = merge_env(&config.env, env);
            let child = shell_command(cmd, worktree_path, &merged)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| {
                    CliError::new(format!("Failed to start background command `{cmd}`: {e}"))
                })?;
            Ok(Some(child))
        }
        None => Ok(None),
    }
}

/// Run the `teardown` command (blocking) and return its exit code.
///
/// Returns exit code `0` immediately when no `teardown` command is configured.
pub fn run_teardown(
    config: &LifecycleConfig,
    worktree_path: &Path,
    env: &HashMap<String, String>,
) -> Result<i32, CliError> {
    match config.teardown.as_deref() {
        Some(cmd) => {
            let merged = merge_env(&config.env, env);
            run_blocking(cmd, worktree_path, &merged)
        }
        None => Ok(0),
    }
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

/// Run every check in `checks`, capturing pass/fail and wall-clock duration.
pub fn run_evaluate_checks(
    checks: &[EvaluateCheck],
    worktree_path: &Path,
    env: &HashMap<String, String>,
) -> Result<Vec<EvaluateCheckResult>, CliError> {
    let mut results = Vec::with_capacity(checks.len());
    for check in checks {
        let start = Instant::now();
        let exit_code = run_blocking(&check.command, worktree_path, env)?;
        let duration_ms = start.elapsed().as_millis();
        results.push(EvaluateCheckResult {
            name: check.name.clone(),
            passed: exit_code == 0,
            duration_ms,
        });
    }
    Ok(results)
}

// ---------------------------------------------------------------------------
// Preserve patterns
// ---------------------------------------------------------------------------

/// Returns the default set of file-preserve glob patterns.
pub fn default_preserve_patterns() -> Vec<String> {
    vec![
        ".env".into(),
        ".env.local".into(),
        ".env.*.local".into(),
        "docker-compose.override.yml".into(),
    ]
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Merge the config-level env vars with the caller-supplied overrides.
///
/// Caller-supplied values take precedence over config-level values.
fn merge_env(
    config_env: &HashMap<String, String>,
    caller_env: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut merged = config_env.clone();
    for (k, v) in caller_env {
        merged.insert(k.clone(), v.clone());
    }
    merged
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn load_config_returns_none_when_missing() {
        let dir = TempDir::new().unwrap();
        let result = load_config(dir.path()).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn load_config_parses_minimal() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(".hence.json"),
            r#"{ "setup": "echo hello" }"#,
        )
        .unwrap();
        let config = load_config(dir.path()).unwrap().unwrap();
        assert_eq!(config.setup.as_deref(), Some("echo hello"));
        assert!(config.run.is_none());
        assert!(config.teardown.is_none());
        assert!(config.env.is_empty());
        assert!(config.evaluate.is_none());
        assert!(config.preserve_files.is_empty());
    }

    #[test]
    fn load_config_parses_full() {
        let dir = TempDir::new().unwrap();
        let json = r#"{
            "setup": "pnpm install",
            "run": "pnpm run dev",
            "teardown": "docker-compose down",
            "env": { "NODE_ENV": "development" },
            "evaluate": {
                "checks": [
                    { "name": "lint", "command": "pnpm run lint", "weight": 0.3 },
                    { "name": "test", "command": "pnpm exec vitest run" }
                ],
                "threshold": 0.8
            },
            "preserveFiles": [".env", ".env.local"]
        }"#;
        fs::write(dir.path().join(".hence.json"), json).unwrap();
        let config = load_config(dir.path()).unwrap().unwrap();
        assert_eq!(config.setup.as_deref(), Some("pnpm install"));
        assert_eq!(config.run.as_deref(), Some("pnpm run dev"));
        assert_eq!(config.teardown.as_deref(), Some("docker-compose down"));
        assert_eq!(config.env.get("NODE_ENV").map(|s| s.as_str()), Some("development"));

        let eval = config.evaluate.unwrap();
        assert_eq!(eval.checks.len(), 2);
        assert!((eval.threshold - 0.8).abs() < f64::EPSILON);
        assert!((eval.checks[0].weight - 0.3).abs() < f64::EPSILON);
        // Second check should get the default weight of 1.0
        assert!((eval.checks[1].weight - 1.0).abs() < f64::EPSILON);

        assert_eq!(config.preserve_files, vec![".env", ".env.local"]);
    }

    #[test]
    fn load_config_returns_error_on_invalid_json() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(".hence.json"), "NOT JSON").unwrap();
        assert!(load_config(dir.path()).is_err());
    }

    #[test]
    fn detect_package_manager_pnpm() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(detect_package_manager(dir.path()), Some("pnpm".into()));
    }

    #[test]
    fn detect_package_manager_yarn() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("yarn.lock"), "").unwrap();
        assert_eq!(detect_package_manager(dir.path()), Some("yarn".into()));
    }

    #[test]
    fn detect_package_manager_npm() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("package-lock.json"), "").unwrap();
        assert_eq!(detect_package_manager(dir.path()), Some("npm".into()));
    }

    #[test]
    fn detect_package_manager_bun() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("bun.lockb"), "").unwrap();
        assert_eq!(detect_package_manager(dir.path()), Some("bun".into()));
    }

    #[test]
    fn detect_package_manager_none() {
        let dir = TempDir::new().unwrap();
        assert_eq!(detect_package_manager(dir.path()), None);
    }

    #[test]
    fn detect_package_manager_priority() {
        // When multiple lock files exist, pnpm wins.
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        fs::write(dir.path().join("yarn.lock"), "").unwrap();
        assert_eq!(detect_package_manager(dir.path()), Some("pnpm".into()));
    }

    #[test]
    fn default_preserve_patterns_content() {
        let patterns = default_preserve_patterns();
        assert_eq!(patterns.len(), 4);
        assert!(patterns.contains(&".env".to_string()));
        assert!(patterns.contains(&".env.local".to_string()));
        assert!(patterns.contains(&".env.*.local".to_string()));
        assert!(patterns.contains(&"docker-compose.override.yml".to_string()));
    }

    #[test]
    fn run_setup_no_command() {
        let config = LifecycleConfig {
            setup: None,
            run: None,
            teardown: None,
            env: HashMap::new(),
            evaluate: None,
            preserve_files: vec![],
        };
        let dir = TempDir::new().unwrap();
        let code = run_setup(&config, dir.path(), &HashMap::new()).unwrap();
        assert_eq!(code, 0);
    }

    #[test]
    fn run_setup_runs_command() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("setup_ran");
        let config = LifecycleConfig {
            setup: Some(format!("touch {}", marker.display())),
            run: None,
            teardown: None,
            env: HashMap::new(),
            evaluate: None,
            preserve_files: vec![],
        };
        let code = run_setup(&config, dir.path(), &HashMap::new()).unwrap();
        assert_eq!(code, 0);
        assert!(marker.exists());
    }

    #[test]
    fn run_teardown_runs_command() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("teardown_ran");
        let config = LifecycleConfig {
            setup: None,
            run: None,
            teardown: Some(format!("touch {}", marker.display())),
            env: HashMap::new(),
            evaluate: None,
            preserve_files: vec![],
        };
        let code = run_teardown(&config, dir.path(), &HashMap::new()).unwrap();
        assert_eq!(code, 0);
        assert!(marker.exists());
    }

    #[test]
    fn start_background_returns_none_when_no_run() {
        let config = LifecycleConfig {
            setup: None,
            run: None,
            teardown: None,
            env: HashMap::new(),
            evaluate: None,
            preserve_files: vec![],
        };
        let dir = TempDir::new().unwrap();
        let child = start_background(&config, dir.path(), &HashMap::new()).unwrap();
        assert!(child.is_none());
    }

    #[test]
    fn start_background_spawns_process() {
        let config = LifecycleConfig {
            setup: None,
            run: Some("sleep 60".into()),
            teardown: None,
            env: HashMap::new(),
            evaluate: None,
            preserve_files: vec![],
        };
        let dir = TempDir::new().unwrap();
        let mut child = start_background(&config, dir.path(), &HashMap::new())
            .unwrap()
            .unwrap();
        // Process should be running
        assert!(child.try_wait().unwrap().is_none());
        child.kill().ok();
        child.wait().ok();
    }

    #[test]
    fn run_evaluate_checks_captures_results() {
        let checks = vec![
            EvaluateCheck {
                name: "pass".into(),
                command: "true".into(),
                weight: 0.5,
            },
            EvaluateCheck {
                name: "fail".into(),
                command: "false".into(),
                weight: 0.5,
            },
        ];
        let dir = TempDir::new().unwrap();
        let results =
            run_evaluate_checks(&checks, dir.path(), &HashMap::new()).unwrap();
        assert_eq!(results.len(), 2);
        assert!(results[0].passed);
        assert_eq!(results[0].name, "pass");
        assert!(!results[1].passed);
        assert_eq!(results[1].name, "fail");
    }

    #[test]
    fn env_merging_caller_overrides_config() {
        let mut config_env = HashMap::new();
        config_env.insert("A".into(), "from_config".into());
        config_env.insert("B".into(), "only_config".into());

        let mut caller_env = HashMap::new();
        caller_env.insert("A".into(), "from_caller".into());
        caller_env.insert("C".into(), "only_caller".into());

        let merged = merge_env(&config_env, &caller_env);
        assert_eq!(merged.get("A").unwrap(), "from_caller");
        assert_eq!(merged.get("B").unwrap(), "only_config");
        assert_eq!(merged.get("C").unwrap(), "only_caller");
    }

    #[test]
    fn setup_injects_config_env() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("env_check");
        let config = LifecycleConfig {
            setup: Some(format!(
                "echo $MY_VAR > {}",
                marker.display()
            )),
            run: None,
            teardown: None,
            env: {
                let mut m = HashMap::new();
                m.insert("MY_VAR".into(), "lifecycle_value".into());
                m
            },
            evaluate: None,
            preserve_files: vec![],
        };
        run_setup(&config, dir.path(), &HashMap::new()).unwrap();
        let content = fs::read_to_string(&marker).unwrap();
        assert_eq!(content.trim(), "lifecycle_value");
    }

    #[test]
    fn default_threshold_value() {
        let json = r#"{ "checks": [] }"#;
        let eval: EvaluateConfig = serde_json::from_str(json).unwrap();
        assert!((eval.threshold - 0.7).abs() < f64::EPSILON);
    }
}
