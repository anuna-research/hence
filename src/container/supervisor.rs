// SPDX-License-Identifier: AGPL-3.0-or-later

//! Event-driven supervisor loop for agent lifecycle management (REQ-006).
//!
//! Replaces the blocking PTY wait with a single-threaded synchronous polling
//! loop that ticks at 1-second intervals (configurable) and handles:
//!
//! 1. **PTY exit detection** — non-blocking check via mpsc channel
//! 2. **PTY output activity tracking** — via [`TimestampedReader`] in a reader thread
//! 3. **Worktree mtime activity tracking** — via [`ActivityMonitor::poll`]
//! 4. **Idle timer management** — agent killed after sustained inactivity
//! 5. **Wall-clock timer management** — hard cap on total agent runtime
//! 6. **Lease renewal scheduling** — re-append lease claim before TTL expires
//!
//! No async runtime required — all coordination uses `std::sync::mpsc` and
//! `std::thread::sleep`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::container::activity::{ActivityMonitor, TimestampedReader};
use crate::container::pty::{PtyHandle, PtyResult};
use crate::error::CliError;
use crate::hooks;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Default poll interval (1 second).
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Default idle timeout: 20 minutes of no PTY output or worktree changes.
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(1200);

/// Default wall-clock timeout: 2 hours maximum agent runtime.
const DEFAULT_WALL_CLOCK_TIMEOUT: Duration = Duration::from_secs(7200);

/// Lease renewal fires at 50% of the TTL to avoid expiry races.
const LEASE_RENEWAL_FRACTION: f64 = 0.5;

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

/// Configuration for the supervisor polling loop.
pub struct SupervisorConfig {
    /// How often the loop polls for activity and exit status.
    pub poll_interval: Duration,
    /// Kill the agent after this much idle time (no PTY output or worktree changes).
    pub idle_timeout: Duration,
    /// Kill the agent after this much total wall-clock time.
    pub wall_clock_timeout: Duration,
    /// Lease TTL as a duration — renewal fires at [`LEASE_RENEWAL_FRACTION`] of this.
    pub lease_ttl: Duration,
    /// Optional explicit renewal interval. When `None`, defaults to
    /// `lease_ttl * LEASE_RENEWAL_FRACTION` (50% of TTL).
    pub renewal_interval: Option<Duration>,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            poll_interval: DEFAULT_POLL_INTERVAL,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            wall_clock_timeout: DEFAULT_WALL_CLOCK_TIMEOUT,
            lease_ttl: Duration::from_secs(1800), // PT30M
            renewal_interval: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Exit reason
// ---------------------------------------------------------------------------

/// Why the supervisor loop terminated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitReason {
    /// The PTY child process exited normally or with an error code.
    ProcessExited,
    /// The agent exceeded the idle timeout.
    IdleTimeout,
    /// The agent exceeded the wall-clock timeout.
    WallClockTimeout,
}

// ---------------------------------------------------------------------------
// Supervisor result
// ---------------------------------------------------------------------------

/// Result returned by [`run_supervisor_loop`].
pub struct SupervisorResult {
    /// PTY process exit result (exit code + signal).
    pub pty_result: PtyResult,
    /// Why the loop ended.
    pub exit_reason: ExitReason,
    /// Total wall-clock duration of the agent run.
    pub duration: Duration,
    /// Seconds the agent was idle at exit.
    pub idle_secs: f64,
    /// Number of lease renewals performed.
    pub lease_renewals: u32,
}

// ---------------------------------------------------------------------------
// Lease renewal callback
// ---------------------------------------------------------------------------

/// Callback invoked when the lease needs renewal.
///
/// Receives the renewal index (1-based) and must return `Ok(())` on success.
/// If the callback fails, the loop logs a warning but continues.
pub type LeaseRenewFn<'a> = Box<dyn FnMut(u32) -> Result<(), CliError> + 'a>;

/// Callback that checks whether the supervised task is waiting for human input.
///
/// When this returns `Ok(true)`, the supervisor suppresses the idle timeout
/// (the agent is not killed for inactivity while a pending question is open).
/// The check is throttled internally by the supervisor loop.
pub type WaitingCheckFn<'a> = Box<dyn FnMut() -> Result<bool, CliError> + 'a>;

/// Result from the question check callback.
pub struct QuestionCheckResult {
    /// Whether the supervised task is currently waiting for human input.
    pub is_waiting: bool,
    /// All currently pending questions (for diff-based hook detection).
    pub pending_questions: Vec<hooks::QuestionInfo>,
}

/// Callback that checks for pending questions in the plan.
///
/// Returns both the waiting-for-human state and the current set of pending
/// questions. The supervisor uses this for idle timeout suppression and
/// diff-based hook event detection (CON-007).
pub type QuestionCheckFn<'a> = Box<dyn FnMut() -> Result<QuestionCheckResult, CliError> + 'a>;

/// Static context for firing question lifecycle hooks from the supervisor.
#[derive(Debug, Clone)]
pub struct QuestionHookConfig {
    pub plan_file: String,
    pub agent: String,
    pub plan_token: String,
}

/// How often the supervisor re-checks the waiting-for-human state (seconds).
const WAITING_CHECK_INTERVAL: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Supervisor loop
// ---------------------------------------------------------------------------

/// Run the event-driven supervisor loop.
///
/// # Arguments
///
/// * `handle` — non-blocking PTY handle from [`pty::spawn_agent`]
/// * `monitor` — activity monitor initialised with the worktree path
/// * `config` — timing configuration
/// * `on_lease_renew` — callback invoked when the lease should be renewed
/// * `on_waiting_check` — optional callback that checks if the task is
///   waiting for human input; when `Some` and returns `true`, idle timeout
///   is suppressed
///
/// # Flow
///
/// 1. Spawn a reader thread that streams PTY output to stdout via
///    [`TimestampedReader`] (updates the monitor's PTY timestamp).
/// 2. Spawn a waiter thread that blocks on `child.wait()` and sends the
///    result through an mpsc channel.
/// 3. Enter the poll loop: each tick checks (a) child exit, (b) idle timer,
///    (c) wall-clock timer, (d) lease renewal schedule, (e) polls the
///    activity monitor, and (f) periodically checks waiting-for-human state.
/// 4. On exit (process exit, idle timeout, or wall-clock timeout), join the
///    reader thread, drop the PTY master, and return.
pub fn run_supervisor_loop(
    handle: PtyHandle,
    mut monitor: ActivityMonitor,
    config: &SupervisorConfig,
    mut on_lease_renew: LeaseRenewFn<'_>,
    mut on_waiting_check: Option<WaitingCheckFn<'_>>,
    mut on_question_check: Option<(QuestionCheckFn<'_>, QuestionHookConfig)>,
) -> Result<SupervisorResult, CliError> {
    let agent_start = Instant::now();

    // ── Reader thread: stream PTY output to stdout ───────────────────────
    let pty_ts = monitor.pty_timestamp_handle();
    let mut reader = TimestampedReader::new(handle.reader, pty_ts);
    let output_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let stdout = std::io::stdout();
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut out = stdout.lock();
                    let _ = std::io::Write::write_all(&mut out, &buf[..n]);
                    let _ = std::io::Write::flush(&mut out);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    // ── Waiter thread: non-blocking exit detection via channel ────────────
    let mut child = handle.child;
    let (wait_tx, wait_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = child.wait();
        let _ = wait_tx.send(result);
    });

    // ── Timer state ──────────────────────────────────────────────────────
    let renewal_interval = config.renewal_interval.unwrap_or_else(|| {
        Duration::from_secs_f64(config.lease_ttl.as_secs_f64() * LEASE_RENEWAL_FRACTION)
    });
    let mut last_renewal = Instant::now();
    let mut lease_renewals: u32 = 0;
    // Track activity at last renewal to gate future renewals on observed activity.
    let mut last_renewal_activity_ms = monitor.last_activity_epoch_ms();

    // ── Waiting-for-human state ─────────────────────────────────────────
    let mut is_waiting_for_human = false;
    let mut last_waiting_check = Instant::now();

    // ── Question hook diff state (CON-007) ────────────────────────────
    let mut prev_questions: HashMap<String, hooks::QuestionInfo> = HashMap::new();
    let mut last_question_check = Instant::now();

    // ── Poll loop ────────────────────────────────────────────────────────
    let (exit_status, exit_reason) = loop {
        // (1) Check for child exit (non-blocking via timeout).
        match wait_rx.recv_timeout(config.poll_interval) {
            Ok(result) => {
                let status = result
                    .map_err(|e| CliError::new(format!("Failed to wait on agent process: {e}")))?;
                break (status, ExitReason::ProcessExited);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // No exit yet — continue checks.
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(CliError::new(
                    "Agent process monitor terminated unexpectedly",
                ));
            }
        }

        // (2) Poll activity monitor (worktree mtime scan, throttled internally).
        monitor.poll();

        // (3) Periodically check waiting-for-human state (throttled).
        if on_waiting_check.is_some() && last_waiting_check.elapsed() >= WAITING_CHECK_INTERVAL {
            last_waiting_check = Instant::now();
            if let Some(ref mut check_fn) = on_waiting_check {
                match check_fn() {
                    Ok(waiting) => {
                        if waiting != is_waiting_for_human {
                            if waiting {
                                eprintln!(
                                    "Supervisor: task is waiting for human input — idle timeout suppressed"
                                );
                            } else {
                                eprintln!(
                                    "Supervisor: task is no longer waiting for human input — idle timeout resumed"
                                );
                            }
                            is_waiting_for_human = waiting;
                        }
                    }
                    Err(e) => {
                        eprintln!("Warning: waiting-for-human check failed: {e}");
                    }
                }
            }
        }

        // (3b) Periodically check pending questions for hook diff detection (CON-007).
        if on_question_check.is_some() && last_question_check.elapsed() >= WAITING_CHECK_INTERVAL {
            last_question_check = Instant::now();
            if let Some((ref mut check_fn, ref hc)) = on_question_check {
                match check_fn() {
                    Ok(result) => {
                        // Update waiting-for-human state from question check
                        if result.is_waiting != is_waiting_for_human {
                            if result.is_waiting {
                                eprintln!(
                                    "Supervisor: task is waiting for human input — idle timeout suppressed"
                                );
                            } else {
                                eprintln!(
                                    "Supervisor: task is no longer waiting for human input — idle timeout resumed"
                                );
                            }
                            is_waiting_for_human = result.is_waiting;
                        }

                        // Diff-based hook event detection
                        prev_questions = hooks::fire_question_diff_hooks(
                            &prev_questions,
                            result.pending_questions,
                            &hc.plan_file,
                            &hc.agent,
                            &hc.plan_token,
                        );
                    }
                    Err(e) => {
                        eprintln!("Warning: question check failed: {e}");
                    }
                }
            }
        }

        // (4) Idle timer check (suppressed when waiting for human).
        let idle = monitor.idle_seconds();
        if idle >= config.idle_timeout.as_secs_f64() && !is_waiting_for_human {
            // Kill the child via master drop (the waiter thread will
            // eventually receive the exit, but we don't need it).
            drop(handle.master);
            // Drain the exit result if it arrives quickly.
            let status = wait_rx
                .recv_timeout(Duration::from_secs(5))
                .ok()
                .and_then(|r| r.ok());
            let pty_result = match status {
                Some(s) => PtyResult {
                    exit_code: s.exit_code() as i32,
                    signal: None,
                },
                None => PtyResult {
                    exit_code: -1,
                    signal: None,
                },
            };
            let _ = output_thread.join();
            return Ok(SupervisorResult {
                pty_result,
                exit_reason: ExitReason::IdleTimeout,
                duration: agent_start.elapsed(),
                idle_secs: idle,
                lease_renewals,
            });
        }

        // (5) Wall-clock timer check.
        let elapsed = agent_start.elapsed();
        if elapsed >= config.wall_clock_timeout {
            drop(handle.master);
            let status = wait_rx
                .recv_timeout(Duration::from_secs(5))
                .ok()
                .and_then(|r| r.ok());
            let pty_result = match status {
                Some(s) => PtyResult {
                    exit_code: s.exit_code() as i32,
                    signal: None,
                },
                None => PtyResult {
                    exit_code: -1,
                    signal: None,
                },
            };
            let _ = output_thread.join();
            return Ok(SupervisorResult {
                pty_result,
                exit_reason: ExitReason::WallClockTimeout,
                duration: elapsed,
                idle_secs: idle,
                lease_renewals,
            });
        }

        // (6) Lease renewal check — only renew if activity observed since last renewal.
        if last_renewal.elapsed() >= renewal_interval {
            let current_activity_ms = monitor.last_activity_epoch_ms();
            if current_activity_ms > last_renewal_activity_ms {
                lease_renewals += 1;
                if let Err(e) = on_lease_renew(lease_renewals) {
                    eprintln!("Warning: lease renewal #{lease_renewals} failed: {e}");
                }
                last_renewal_activity_ms = current_activity_ms;
                last_renewal = Instant::now();
            }
            // If no activity since last renewal, don't reset the timer —
            // we'll check again on the next tick so renewal fires as soon
            // as activity resumes.
        }
    };

    // ── Normal process exit ──────────────────────────────────────────────

    // Final activity poll to capture late worktree changes.
    monitor.poll();
    let idle_secs = monitor.idle_seconds();

    // Wait for the output thread to finish flushing.
    let _ = output_thread.join();

    // Keep the master alive until here so the PTY stays open during output drain.
    drop(handle.master);

    let pty_result = PtyResult {
        exit_code: exit_status.exit_code() as i32,
        signal: None,
    };

    Ok(SupervisorResult {
        pty_result,
        exit_reason,
        duration: agent_start.elapsed(),
        idle_secs,
        lease_renewals,
    })
}

// ---------------------------------------------------------------------------
// Lease renewal SPL generation
// ---------------------------------------------------------------------------

/// Generate SPL for a lease renewal claim (REQ-006.3).
///
/// Appends a new `(during (leased-v{ver}-{task}) ...)` fact with updated
/// temporal bounds. The renewal extends the lease from "now" for the full
/// TTL duration.
#[allow(clippy::too_many_arguments)]
pub fn generate_lease_renewal_spl(
    supervisor_id: &str,
    task: &str,
    ver: u32,
    agent_short: &str,
    fmt: crate::plan::Format,
    renewal_index: u32,
    timestamp: &str,
    lease_end: &str,
) -> String {
    let s = crate::lifecycle::sep(fmt);
    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    lines.push(format!(
        "  (given (during (leased{s}v{ver}{s}{task}) (moment \"{timestamp}\") (moment \"{lease_end}\")))"
    ));
    lines.push(format!(
        "  (given lease{s}renewal{s}v{ver}{s}{task}{s}by{s}{agent_short}{s}r{renewal_index})"
    ));
    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Format;

    #[test]
    fn default_config_values() {
        let cfg = SupervisorConfig::default();
        assert_eq!(cfg.poll_interval, Duration::from_secs(1));
        assert_eq!(cfg.idle_timeout, Duration::from_secs(1200));
        assert_eq!(cfg.wall_clock_timeout, Duration::from_secs(7200));
        assert_eq!(cfg.lease_ttl, Duration::from_secs(1800));
        assert!(cfg.renewal_interval.is_none());
    }

    #[test]
    fn lease_renewal_interval_is_half_ttl() {
        let cfg = SupervisorConfig::default();
        let interval = cfg.renewal_interval.unwrap_or_else(|| {
            Duration::from_secs_f64(cfg.lease_ttl.as_secs_f64() * LEASE_RENEWAL_FRACTION)
        });
        assert_eq!(interval, Duration::from_secs(900)); // 15 minutes
    }

    #[test]
    fn custom_renewal_interval_overrides_default() {
        let cfg = SupervisorConfig {
            renewal_interval: Some(Duration::from_secs(120)),
            ..SupervisorConfig::default()
        };
        let interval = cfg.renewal_interval.unwrap_or_else(|| {
            Duration::from_secs_f64(cfg.lease_ttl.as_secs_f64() * LEASE_RENEWAL_FRACTION)
        });
        assert_eq!(interval, Duration::from_secs(120));
    }

    #[test]
    fn generate_lease_renewal_spl_basic() {
        let spl = generate_lease_renewal_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            1,
            "2026-01-15T10:15:00Z",
            "2026-01-15T10:45:00Z",
        );

        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains(":at \"2026-01-15T10:15:00Z\""));
        assert!(spl.contains(
            "(given (during (leased-v1-auth) (moment \"2026-01-15T10:15:00Z\") (moment \"2026-01-15T10:45:00Z\")))"
        ));
        assert!(spl.contains("(given lease-renewal-v1-auth-by-agent-ab-r1)"));
    }

    #[test]
    fn generate_lease_renewal_spl_version_2() {
        let spl = generate_lease_renewal_spl(
            "ed25519:xyz12345",
            "tests",
            2,
            "agent-xy",
            Format::Spl,
            3,
            "2026-02-01T12:00:00Z",
            "2026-02-01T12:30:00Z",
        );

        assert!(spl.contains("leased-v2-tests"));
        assert!(spl.contains("lease-renewal-v2-tests-by-agent-xy-r3"));
    }

    #[test]
    fn generate_lease_renewal_spl_dfl_format() {
        let spl = generate_lease_renewal_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent_ab",
            Format::Dfl,
            2,
            "2026-01-15T10:30:00Z",
            "2026-01-15T11:00:00Z",
        );

        assert!(spl.contains("leased_v1_auth"));
        assert!(spl.contains("lease_renewal_v1_auth_by_agent_ab_r2"));
    }

    #[test]
    fn generate_lease_renewal_spl_consecutive_renewals_are_distinct() {
        let r1 = generate_lease_renewal_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            1,
            "2026-01-15T10:15:00Z",
            "2026-01-15T10:45:00Z",
        );
        let r2 = generate_lease_renewal_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            2,
            "2026-01-15T10:30:00Z",
            "2026-01-15T11:00:00Z",
        );

        // Each renewal produces a unique trigger fact via the renewal index.
        assert!(r1.contains("lease-renewal-v1-auth-by-agent-ab-r1"));
        assert!(r2.contains("lease-renewal-v1-auth-by-agent-ab-r2"));

        // The most recent (during ...) fact determines the active lease window.
        assert!(r1.contains("(moment \"2026-01-15T10:45:00Z\")"));
        assert!(r2.contains("(moment \"2026-01-15T11:00:00Z\")"));
    }

    #[test]
    fn lease_renewal_fraction_is_fifty_percent() {
        assert!((LEASE_RENEWAL_FRACTION - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn renewal_interval_scales_with_custom_ttl() {
        let cfg = SupervisorConfig {
            lease_ttl: Duration::from_secs(600), // 10 minutes
            ..SupervisorConfig::default()
        };
        let interval = cfg.renewal_interval.unwrap_or_else(|| {
            Duration::from_secs_f64(cfg.lease_ttl.as_secs_f64() * LEASE_RENEWAL_FRACTION)
        });
        assert_eq!(interval, Duration::from_secs(300)); // 5 minutes
    }

    #[test]
    fn exit_reason_variants() {
        assert_eq!(ExitReason::ProcessExited, ExitReason::ProcessExited);
        assert_ne!(ExitReason::ProcessExited, ExitReason::IdleTimeout);
        assert_ne!(ExitReason::IdleTimeout, ExitReason::WallClockTimeout);
    }
}
