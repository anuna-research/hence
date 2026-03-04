// SPDX-License-Identifier: AGPL-3.0-or-later

//! Headless (non-interactive) invocation of coding-agent CLIs.
//!
//! Spawns a provider CLI as a plain subprocess with stdout/stderr piped,
//! delivering the prompt via CLI flag or stdin. TUI-based providers that
//! require keystroke injection are rejected — they need the full PTY path
//! provided by the spawn subsystem instead.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::error::CliError;
use crate::providers::custom;
use crate::providers::registry::ProviderDefinition;

/// Parameters for a headless agent invocation.
pub struct HeadlessInvocation<'a> {
    /// Provider id (resolved against custom + built-in registry).
    pub provider: &'a str,
    /// The prompt to deliver to the agent.
    pub prompt: &'a str,
    /// Working directory for the spawned process.
    pub cwd: &'a Path,
    /// Maximum wall-clock time before the process is killed.
    pub timeout: Duration,
}

/// Result of a headless invocation.
#[derive(Debug)]
pub struct HeadlessResult {
    /// Captured stdout.
    pub output: String,
    /// Process exit code (None if killed by signal).
    pub exit_code: Option<i32>,
    /// Captured stderr.
    pub stderr: String,
}

/// Invoke a coding-agent CLI headlessly (no PTY, no TUI).
pub fn invoke_headless(inv: &HeadlessInvocation<'_>) -> Result<HeadlessResult, CliError> {
    let provider = resolve_provider(inv.provider)?;

    if provider.use_keystroke_injection {
        return Err(CliError::new(format!(
            "Provider '{}' requires keystroke injection (TUI) and cannot be invoked headlessly. \
             Use `hence agent spawn` instead, which provides full PTY support.",
            provider.id,
        )));
    }

    let mut cmd = Command::new(provider.cli);
    cmd.current_dir(inv.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Remove env vars that prevent nested agent sessions (e.g. Claude Code
    // sets CLAUDECODE and CLAUDE_CODE_ENTRYPOINT which block child invocations).
    cmd.env_remove("CLAUDECODE");
    cmd.env_remove("CLAUDE_CODE_ENTRYPOINT");

    // Default args (e.g. goose: ["run", "-s"])
    for arg in provider.default_args {
        cmd.arg(arg);
    }

    // Auto-approve flag (e.g. claude: "--dangerously-skip-permissions")
    if let Some(flag) = provider.auto_approve_flag {
        for part in flag.split_whitespace() {
            cmd.arg(part);
        }
    }

    // Prompt delivery: prefer CLI flag, fall back to stdin
    let use_stdin = if let Some(flag) = provider.initial_prompt_flag {
        for part in flag.split_whitespace() {
            cmd.arg(part);
        }
        cmd.arg(inv.prompt);
        cmd.stdin(Stdio::null());
        false
    } else {
        cmd.stdin(Stdio::piped());
        true
    };

    let mut child = cmd
        .spawn()
        .map_err(|e| CliError::new(format!("Failed to spawn '{}': {e}", provider.cli)))?;

    // Deliver prompt via stdin when no CLI flag is available
    if use_stdin && let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        // Best-effort write; ignore errors (process may have exited)
        let _ = stdin.write_all(inv.prompt.as_bytes());
        let _ = stdin.write_all(b"\n");
        // Drop closes the pipe, signalling EOF
    }

    // Wait with timeout
    let result = wait_with_timeout(&mut child, inv.timeout)?;
    Ok(result)
}

/// Resolve a provider id to its definition, checking custom providers first.
fn resolve_provider(id: &str) -> Result<&'static ProviderDefinition, CliError> {
    custom::get_provider(id).ok_or_else(|| CliError::new(format!("Unknown provider: '{id}'")))
}

/// Wait for a child process with a timeout. Kills the process if it exceeds the deadline.
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<HeadlessResult, CliError> {
    let start = std::time::Instant::now();
    let poll_interval = Duration::from_millis(100);

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(collect_output(child, status.code()));
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait(); // Reap zombie
                    return Ok(collect_output(child, None));
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => {
                return Err(CliError::new(format!("Failed to wait on child: {e}")));
            }
        }
    }
}

/// Read remaining stdout/stderr from a finished child process.
fn collect_output(child: &mut std::process::Child, exit_code: Option<i32>) -> HeadlessResult {
    let mut stdout = String::new();
    let mut stderr = String::new();

    if let Some(ref mut out) = child.stdout {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(ref mut err) = child.stderr {
        let _ = err.read_to_string(&mut stderr);
    }

    HeadlessResult {
        output: stdout,
        exit_code,
        stderr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn rejects_keystroke_provider() {
        // amp uses keystroke injection
        crate::providers::custom::init_custom_providers();
        let inv = HeadlessInvocation {
            provider: "amp",
            prompt: "hello",
            cwd: &PathBuf::from("."),
            timeout: Duration::from_secs(5),
        };
        let err = invoke_headless(&inv).unwrap_err();
        assert!(
            err.message.contains("keystroke injection"),
            "expected keystroke rejection, got: {}",
            err.message
        );
    }

    #[test]
    fn rejects_unknown_provider() {
        crate::providers::custom::init_custom_providers();
        let inv = HeadlessInvocation {
            provider: "nonexistent-agent-xyz",
            prompt: "hello",
            cwd: &PathBuf::from("."),
            timeout: Duration::from_secs(5),
        };
        let err = invoke_headless(&inv).unwrap_err();
        assert!(err.message.contains("Unknown provider"));
    }

    // TEST-013.3: timeout kills long-running agent process
    #[cfg(unix)]
    #[test]
    fn timeout_kills_long_running_process() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("sleep")
            .arg("60")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let result = wait_with_timeout(&mut child, Duration::from_secs(1)).unwrap();
        // Process killed by timeout → exit code is None (signal death)
        assert!(
            result.exit_code.is_none(),
            "killed process should have no exit code, got: {:?}",
            result.exit_code
        );
        assert!(result.output.is_empty());
    }
}
