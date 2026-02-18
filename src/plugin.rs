// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plugin discovery and execution for hence external commands.
//!
//! Follows the git-style pattern: any executable named `hence-{name}` in PATH
//! becomes available as `hence {name} [args...]`.

use std::path::PathBuf;
use std::process::Command;

use crate::error::CliError;

/// Discover all external commands by scanning PATH for `hence-*` executables.
/// Returns a sorted, deduplicated list of subcommand names (without the `hence-` prefix).
#[allow(dead_code)]
pub fn discover_external_commands() -> Vec<String> {
    let path_var = match std::env::var("PATH") {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };

    let mut commands = std::collections::BTreeSet::new();
    for dir in std::env::split_paths(&path_var) {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if let Some(subcommand) = name.strip_prefix("hence-") {
                    if !subcommand.is_empty() && is_executable(&entry.path()) {
                        commands.insert(subcommand.to_string());
                    }
                }
            }
        }
    }

    commands.into_iter().collect()
}

/// Find the full path of an external command `hence-{name}` in PATH.
pub fn find_external_command(name: &str) -> Option<PathBuf> {
    let bin_name = format!("hence-{name}");
    let path_var = std::env::var("PATH").ok()?;

    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(&bin_name);
        if candidate.exists() && is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Execute an external command, passing through all arguments, environment, and stdio.
/// Returns the exit code.
pub fn exec_external_command(name: &str, args: &[String]) -> Result<(), CliError> {
    let bin_path = find_external_command(name).ok_or_else(|| {
        CliError::new(format!("External command 'hence-{name}' not found in PATH"))
    })?;

    let status = Command::new(&bin_path)
        .args(args)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .status()
        .map_err(|e| {
            CliError::new(format!(
                "Failed to execute {}: {e}",
                bin_path.display()
            ))
        })?;

    if status.success() {
        Ok(())
    } else {
        Err(CliError::silent(status.code().unwrap_or(1)))
    }
}

/// Check if a path is executable (Unix).
#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Check if a path is executable (non-Unix fallback).
#[cfg(not(unix))]
fn is_executable(path: &std::path::Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_returns_sorted() {
        let cmds = discover_external_commands();
        let mut sorted = cmds.clone();
        sorted.sort();
        assert_eq!(cmds, sorted);
    }

    #[test]
    fn find_nonexistent_returns_none() {
        assert!(find_external_command("__nonexistent_test_command_12345__").is_none());
    }
}
