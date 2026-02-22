// SPDX-License-Identifier: AGPL-3.0-or-later

//! Event-driven supervisor loop (REQ-006.8).
//!
//! Replaces the blocking PTY wait with a polling loop that concurrently:
//! - Monitors PTY status (exit detection)
//! - Tracks agent activity (PTY output + worktree mtime)
//! - Manages lease renewal (append new `(during ...)` claims)
//! - Enforces idle timeout (assert stale, kill PTY)
//! - Enforces wall-clock timeout (assert timeout, kill PTY)
//!
//! The loop is synchronous (no async runtime). It polls at a configurable
//! interval (default 1 second) and handles all events in each cycle.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use crate::container::pty::PtyConfig;
use crate::error::CliError;
use crate::supervisor::monitor::ActivityMonitor;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Why the agent exited the supervisor loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentExitReason {
    /// Agent process exited normally.
    Completed { exit_code: i32 },
    /// Supervisor observed inactivity beyond idle timeout.
    Stale,
    /// Total wall-clock time exceeded the configured maximum.
    Timeout,
    /// Agent process crashed or exited with non-zero code unexpectedly.
    Crashed { exit_code: i32 },
}

/// Configuration for the supervisor loop.
#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    /// How often to poll for events (default: 1 second).
    pub poll_interval: Duration,
    /// Lease time-to-live (default: 30 minutes).
    pub lease_ttl: Duration,
    /// Idle timeout — stale assertion after no activity (default: 5 minutes).
    pub idle_timeout: Duration,
    /// Wall-clock timeout — hard kill after elapsed time (default: 60 minutes).
    pub wall_clock_timeout: Duration,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(1),
            lease_ttl: Duration::from_secs(30 * 60),
            idle_timeout: Duration::from_secs(5 * 60),
            wall_clock_timeout: Duration::from_secs(60 * 60),
        }
    }
}

/// Result of the supervisor loop.
#[derive(Debug)]
pub struct SupervisorResult {
    /// Why the agent exited.
    pub exit_reason: AgentExitReason,
    /// Process exit code (if the process exited).
    pub exit_code: Option<i32>,
    /// Number of lease renewals performed.
    pub renewals: u32,
}

// ---------------------------------------------------------------------------
// Supervisor loop
// ---------------------------------------------------------------------------

/// Spawn an agent via PTY and supervise it with lease management, liveness
/// monitoring, and timeout enforcement.
///
/// This replaces the blocking `pty::spawn_agent()` call. The supervisor loop
/// polls at `config.poll_interval` and handles:
/// 1. PTY exit detection
/// 2. Activity tracking (PTY output + worktree mtime)
/// 3. Idle timeout → stale assertion + PTY kill
/// 4. Wall-clock timeout → timeout assertion + PTY kill
/// 5. Lease renewal when remaining TTL < 50% and activity observed
///
/// The `on_lease_renew` callback is invoked when a lease renewal is due.
/// The `on_stale` callback is invoked when idle timeout triggers.
/// The `on_timeout` callback is invoked when wall-clock timeout triggers.
pub fn run_supervised<FR, FS, FT>(
    pty_config: &PtyConfig,
    supervisor_config: &SupervisorConfig,
    mut on_lease_renew: FR,
    mut on_stale: FS,
    mut on_timeout: FT,
) -> Result<SupervisorResult, CliError>
where
    FR: FnMut(u32) -> Result<(), CliError>,
    FS: FnMut() -> Result<(), CliError>,
    FT: FnMut() -> Result<(), CliError>,
{
    // ── Spawn PTY ────────────────────────────────────────────────────────
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: pty_config.rows,
            cols: pty_config.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| CliError::new(format!("Failed to open PTY: {e}")))?;

    let mut cmd = CommandBuilder::new(&pty_config.command);
    cmd.args(&pty_config.args);
    cmd.cwd(&pty_config.working_dir);
    cmd.env_remove("CLAUDECODE");
    for (k, v) in &pty_config.env_vars {
        cmd.env(k, v);
    }

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| {
            CliError::new(format!(
                "Failed to spawn agent `{}`: {e}",
                pty_config.command
            ))
        })?;

    drop(pair.slave);

    // ── Set up activity monitor ──────────────────────────────────────────
    let mut monitor = ActivityMonitor::new(&pty_config.working_dir);
    let pty_activity_flag = monitor.pty_activity_flag();

    // ── PTY reader thread ────────────────────────────────────────────────
    // Reads PTY output, forwards to stdout, and sets the activity flag.
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| CliError::new(format!("Failed to clone PTY reader: {e}")))?;

    let reader_done = Arc::new(AtomicBool::new(false));
    let reader_done_clone = Arc::clone(&reader_done);
    let pty_flag = Arc::clone(&pty_activity_flag);

    let output_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let stdout = io::stdout();
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    pty_flag.store(true, Ordering::Relaxed);
                    let mut handle = stdout.lock();
                    let _ = handle.write_all(&buf[..n]);
                    let _ = handle.flush();
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        reader_done_clone.store(true, Ordering::Relaxed);
    });

    // ── Timers ───────────────────────────────────────────────────────────
    let start = Instant::now();
    let mut last_renewal = Instant::now();
    let mut renewals: u32 = 0;
    let mut activity_since_last_renewal = false;

    // ── Supervisor loop ──────────────────────────────────────────────────
    let exit_reason = loop {
        std::thread::sleep(supervisor_config.poll_interval);

        // 1. Check PTY exit
        if let Some(status) = child.try_wait().map_err(|e| {
            CliError::new(format!("Failed to check agent status: {e}"))
        })? {
            let code = status.exit_code() as i32;
            break if code == 0 {
                AgentExitReason::Completed { exit_code: code }
            } else {
                AgentExitReason::Crashed { exit_code: code }
            };
        }

        // 2–3. Check PTY output and worktree changes
        if monitor.check_activity() {
            activity_since_last_renewal = true;
        }

        // 4. Check idle timeout
        if monitor.idle_duration() >= supervisor_config.idle_timeout {
            eprintln!(
                "Supervisor: agent idle for {:?}, asserting stale",
                monitor.idle_duration()
            );
            if let Err(e) = on_stale() {
                eprintln!("Warning: failed to assert stale: {e}");
            }
            child.kill().ok();
            break AgentExitReason::Stale;
        }

        // 5. Check wall-clock timeout
        if start.elapsed() >= supervisor_config.wall_clock_timeout {
            eprintln!(
                "Supervisor: wall-clock timeout ({:?} elapsed), killing agent",
                start.elapsed()
            );
            if let Err(e) = on_timeout() {
                eprintln!("Warning: failed to assert timeout: {e}");
            }
            child.kill().ok();
            break AgentExitReason::Timeout;
        }

        // 6. Check lease renewal (when remaining TTL < 50%)
        let elapsed_since_renewal = last_renewal.elapsed();
        let renewal_threshold = supervisor_config.lease_ttl / 2;
        if elapsed_since_renewal >= renewal_threshold && activity_since_last_renewal {
            renewals += 1;
            if let Err(e) = on_lease_renew(renewals) {
                eprintln!("Warning: failed to renew lease: {e}");
            }
            last_renewal = Instant::now();
            activity_since_last_renewal = false;
        }
    };

    // Wait for the reader thread to finish flushing.
    let _ = output_thread.join();

    let exit_code = match &exit_reason {
        AgentExitReason::Completed { exit_code } | AgentExitReason::Crashed { exit_code } => {
            Some(*exit_code)
        }
        AgentExitReason::Stale | AgentExitReason::Timeout => None,
    };

    Ok(SupervisorResult {
        exit_reason,
        exit_code,
        renewals,
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_values() {
        let config = SupervisorConfig::default();
        assert_eq!(config.poll_interval, Duration::from_secs(1));
        assert_eq!(config.lease_ttl, Duration::from_secs(30 * 60));
        assert_eq!(config.idle_timeout, Duration::from_secs(5 * 60));
        assert_eq!(config.wall_clock_timeout, Duration::from_secs(60 * 60));
    }

    #[test]
    fn agent_exit_reason_equality() {
        assert_eq!(
            AgentExitReason::Completed { exit_code: 0 },
            AgentExitReason::Completed { exit_code: 0 }
        );
        assert_ne!(AgentExitReason::Stale, AgentExitReason::Timeout);
    }

    #[test]
    fn supervisor_config_custom() {
        let config = SupervisorConfig {
            poll_interval: Duration::from_millis(500),
            lease_ttl: Duration::from_secs(10 * 60),
            idle_timeout: Duration::from_secs(2 * 60),
            wall_clock_timeout: Duration::from_secs(30 * 60),
        };
        assert_eq!(config.lease_ttl, Duration::from_secs(600));
    }
}
