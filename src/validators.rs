// SPDX-License-Identifier: AGPL-3.0-or-later

//! Custom validator plugin discovery and execution.
//!
//! Validator scripts in `~/.hence/validators/` and `.hence/validators/` are
//! executed during `hence validate`. They receive the plan file path as $1
//! and output JSON diagnostics to stdout.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;

use crate::config;

/// A single diagnostic from a validator.
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct Diagnostic {
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub rule: Option<String>,
}

/// Result from running a single validator.
pub struct ValidatorResult {
    pub name: String,
    pub diagnostics: Vec<Diagnostic>,
}

/// Discover all validator scripts from local and global directories.
fn discover_validators() -> Vec<(String, PathBuf)> {
    let mut validators = Vec::new();
    let mut seen_names = std::collections::HashSet::new();

    // Local validators first
    let local_dir = Path::new(".hence").join("validators");
    collect_validators_from(&local_dir, &mut validators, &mut seen_names);

    // Global validators
    if let Some(global_dir) = config::global_config_dir() {
        let global_val_dir = global_dir.join("validators");
        collect_validators_from(&global_val_dir, &mut validators, &mut seen_names);
    }

    validators
}

fn collect_validators_from(
    dir: &Path,
    validators: &mut Vec<(String, PathBuf)>,
    seen: &mut std::collections::HashSet<String>,
) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && is_executable(&path) {
                let name = entry.file_name().to_string_lossy().to_string();
                if seen.insert(name.clone()) {
                    validators.push((name, path));
                }
            }
        }
    }
}

/// Run all discovered validators against a plan file.
/// Returns diagnostics from all validators, prefixed with validator name.
pub fn run_validators(plan_file: &str, strict: bool) -> Vec<ValidatorResult> {
    let validators = discover_validators();
    if validators.is_empty() {
        return Vec::new();
    }

    let cfg = config::load().unwrap_or_default();
    let timeout = Duration::from_secs(cfg.settings.hook_timeout);
    let plan_abs = std::fs::canonicalize(plan_file).unwrap_or_else(|_| PathBuf::from(plan_file));

    let mut results = Vec::new();

    for (name, path) in validators {
        if let Some(result) = run_single_validator(&path, &name, &plan_abs, strict, timeout) {
            results.push(result);
        }
    }

    results
}

fn run_single_validator(
    path: &Path,
    name: &str,
    plan_abs: &Path,
    strict: bool,
    timeout: Duration,
) -> Option<ValidatorResult> {
    let output = Command::new(path)
        .arg(plan_abs)
        .env("HENCE_PLAN", plan_abs)
        .env("HENCE_STRICT", if strict { "true" } else { "false" })
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn();

    let mut child = match output {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Warning: validator '{name}' failed to execute: {e}");
            return None;
        }
    };

    // Wait with timeout
    let start = std::time::Instant::now();
    let poll_interval = Duration::from_millis(100);

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    // Try to parse stdout anyway
                    let stdout = child
                        .stdout
                        .take()
                        .and_then(|mut s| {
                            use std::io::Read;
                            let mut buf = String::new();
                            s.read_to_string(&mut buf).ok().map(|_| buf)
                        })
                        .unwrap_or_default();

                    if stdout.is_empty() {
                        eprintln!(
                            "Warning: validator '{name}' failed (exit {})",
                            status.code().unwrap_or(-1)
                        );
                        return None;
                    }
                    // Parse what we got
                    return parse_validator_output(name, &stdout);
                }

                let stdout = child
                    .stdout
                    .take()
                    .and_then(|mut s| {
                        use std::io::Read;
                        let mut buf = String::new();
                        s.read_to_string(&mut buf).ok().map(|_| buf)
                    })
                    .unwrap_or_default();

                return parse_validator_output(name, &stdout);
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    eprintln!(
                        "Warning: validator '{name}' timed out after {}s",
                        timeout.as_secs()
                    );
                    return None;
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => {
                eprintln!("Warning: validator '{name}' wait failed: {e}");
                return None;
            }
        }
    }
}

fn parse_validator_output(name: &str, stdout: &str) -> Option<ValidatorResult> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Some(ValidatorResult {
            name: name.to_string(),
            diagnostics: Vec::new(),
        });
    }

    match serde_json::from_str::<Vec<Diagnostic>>(trimmed) {
        Ok(diagnostics) => Some(ValidatorResult {
            name: name.to_string(),
            diagnostics,
        }),
        Err(_) => {
            eprintln!("Warning: validator '{name}' output invalid JSON, skipping");
            None
        }
    }
}

/// Check if a path is executable (Unix).
#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.exists()
}
