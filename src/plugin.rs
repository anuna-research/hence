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
                if let Some(subcommand) = name.strip_prefix("hence-")
                    && !subcommand.is_empty()
                    && is_executable(&entry.path())
                {
                    commands.insert(subcommand.to_string());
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
        .map_err(|e| CliError::new(format!("Failed to execute {}: {e}", bin_path.display())))?;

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

    #[cfg(unix)]
    #[test]
    fn discover_finds_hence_prefixed() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("hence-foo");
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let orig_path = std::env::var("PATH").unwrap_or_default();
        let new_path = format!("{}:{}", dir.path().display(), orig_path);
        // SAFETY: test is single-threaded for this env var usage
        unsafe { std::env::set_var("PATH", &new_path) };

        let cmds = discover_external_commands();
        assert!(
            cmds.contains(&"foo".to_string()),
            "expected 'foo' in {cmds:?}"
        );

        unsafe { std::env::set_var("PATH", &orig_path) };
    }

    #[cfg(unix)]
    #[test]
    fn discover_ignores_nonexecutable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("hence-bar");
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        // Explicitly no execute permission
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();

        let orig_path = std::env::var("PATH").unwrap_or_default();
        let new_path = format!("{}:{}", dir.path().display(), orig_path);
        unsafe { std::env::set_var("PATH", &new_path) };

        let cmds = discover_external_commands();
        assert!(
            !cmds.contains(&"bar".to_string()),
            "non-executable 'bar' should not appear in {cmds:?}"
        );

        unsafe { std::env::set_var("PATH", &orig_path) };
    }

    #[cfg(unix)]
    #[test]
    fn discover_deduplicates_across_path_dirs() {
        use std::os::unix::fs::PermissionsExt;

        let dir1 = tempfile::tempdir().unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        for dir in [dir1.path(), dir2.path()] {
            let script = dir.join("hence-duptest");
            std::fs::write(&script, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let orig_path = std::env::var("PATH").unwrap_or_default();
        let new_path = format!(
            "{}:{}:{}",
            dir1.path().display(),
            dir2.path().display(),
            orig_path
        );
        unsafe { std::env::set_var("PATH", &new_path) };

        let cmds = discover_external_commands();
        let count = cmds.iter().filter(|c| *c == "duptest").count();
        assert_eq!(count, 1, "expected exactly 1 'duptest', got {count}");

        unsafe { std::env::set_var("PATH", &orig_path) };
    }
}
