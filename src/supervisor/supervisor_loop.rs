// SPDX-License-Identifier: AGPL-3.0-or-later

//! Event-driven supervisor loop (REQ-006.8).
//!
//! Replaces the blocking PTY wait in spawn with a polling loop that
//! concurrently monitors PTY status, tracks agent activity, manages
//! lease renewal, and enforces timeouts.
//!
//! The loop operates without an async runtime (synchronous polling at
//! a configurable interval, default 1 second).

use std::io::{self, Read, Write};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use portable_pty::PtySize;

use crate::container::pty::PtyConfig;
use crate::error::CliError;
use crate::supervisor::monitor::ActivityMonitor;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Why the agent exited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentExitReason {
    /// Agent process exited on its own.
    Completed { exit_code: i32 },
    /// Supervisor detected inactivity beyond idle timeout.
    Stale,
    /// Wall-clock timeout exceeded.
    Timeout,
    /// Agent process crashed or was killed unexpectedly.
    Crashed { exit_code: i32 },
}

/// Configuration for the supervisor loop.
pub struct SupervisorConfig {
    /// How often to poll for events (default: 1 second).
    pub poll_interval: Duration,
    /// Lease time-to-live (default: 30 minutes).
    pub lease_ttl: Duration,
    /// Idle timeout before asserting stale (default: 5 minutes).
    pub idle_timeout: Duration,
    /// Maximum wall-clock time (default: 60 minutes).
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

/// Result of a supervised agent execution.
pub struct SupervisorResult {
    /// Why the agent exited.
    pub exit_reason: AgentExitReason,
    /// Process exit code (0 for stale/timeout kills).
    pub exit_code: i32,
    /// Number of lease renewals performed.
    pub renewals: u32,
}

/// Callback for plan mutations (lease renewal, stale/timeout assertions).
/// The supervisor loop calls this when it needs to append SPL to the plan.
pub type PlanAppendFn = Box<dyn FnMut(&str) -> Result<(), CliError>>;

/// Context passed to the supervisor loop for lease management.
pub struct LeaseContext {
    /// Function to append SPL to the plan file.
    pub append_fn: PlanAppendFn,
    /// Supervisor identity (e.g. "supervisor:a1b2c3d4").
    pub supervisor_id: String,
    /// Task being supervised.
    pub task_id: String,
    /// Current claim version.
    pub version: u32,
    /// Agent short ID (for claim labels).
    pub agent_short: String,
}

// ---------------------------------------------------------------------------
// Supervisor loop
// ---------------------------------------------------------------------------

/// Run the supervised agent execution loop.
///
/// Spawns the agent via PTY and monitors it with lease renewal,
/// idle detection, and wall-clock timeout enforcement.
pub fn run_supervised(
    pty_config: &PtyConfig,
    supervisor_config: &SupervisorConfig,
    mut lease_ctx: Option<&mut LeaseContext>,
) -> Result<SupervisorResult, CliError> {
    let pty_system = portable_pty::native_pty_system();

    let pair = pty_system
        .openpty(PtySize {
            rows: pty_config.rows,
            cols: pty_config.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| CliError::new(format!("Failed to open PTY: {e}")))?;

    let mut cmd = portable_pty::CommandBuilder::new(&pty_config.command);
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

    // Set up activity monitor
    let mut monitor = ActivityMonitor::new(pty_config.working_dir.clone());
    let pty_flag = monitor.pty_activity_flag();

    // Read from PTY master and forward to stdout, setting activity flag
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| CliError::new(format!("Failed to clone PTY reader: {e}")))?;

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
    });

    // Timing state
    let start_time = Instant::now();
    let mut last_renewal_at = Instant::now();
    let mut renewals: u32 = 0;

    // ── Supervisor loop ─────────────────────────────────────────────────
    let exit_reason = loop {
        std::thread::sleep(supervisor_config.poll_interval);

        // 1. Check PTY: exited?
        if let Some(status) = child
            .try_wait()
            .map_err(|e| CliError::new(format!("Failed to check agent status: {e}")))?
        {
            let code = status.exit_code() as i32;
            break if code == 0 {
                AgentExitReason::Completed { exit_code: code }
            } else {
                AgentExitReason::Crashed { exit_code: code }
            };
        }

        // 2-3. Check PTY output and worktree changes
        monitor.check_activity();

        // 4. Check idle timeout
        if monitor.idle_duration() >= supervisor_config.idle_timeout {
            eprintln!(
                "Supervisor: agent idle for {:?}, asserting stale",
                monitor.idle_duration()
            );

            // Assert stale in plan
            if let Some(ctx) = lease_ctx.as_deref_mut() {
                let stale_spl = generate_stale_spl(
                    &ctx.supervisor_id,
                    &ctx.task_id,
                    ctx.version,
                    &ctx.agent_short,
                );
                if let Err(e) = (ctx.append_fn)(&stale_spl) {
                    eprintln!("Warning: failed to write stale assertion: {e}");
                }
            }

            // Kill the agent
            let _ = child.kill();
            break AgentExitReason::Stale;
        }

        // 5. Check wall-clock timeout
        if start_time.elapsed() >= supervisor_config.wall_clock_timeout {
            eprintln!(
                "Supervisor: wall-clock timeout ({:?}) exceeded",
                supervisor_config.wall_clock_timeout
            );

            // Assert timeout in plan
            if let Some(ctx) = lease_ctx.as_deref_mut() {
                let timeout_spl = generate_timeout_spl(
                    &ctx.supervisor_id,
                    &ctx.task_id,
                    ctx.version,
                );
                if let Err(e) = (ctx.append_fn)(&timeout_spl) {
                    eprintln!("Warning: failed to write timeout assertion: {e}");
                }
            }

            let _ = child.kill();
            break AgentExitReason::Timeout;
        }

        // 6. Check lease renewal (renew when 50% of TTL has elapsed since last renewal)
        let renewal_threshold = supervisor_config.lease_ttl / 2;
        if last_renewal_at.elapsed() >= renewal_threshold
            && monitor.idle_duration() < supervisor_config.idle_timeout
        {
            if let Some(ctx) = lease_ctx.as_deref_mut() {
                let renewal_spl = generate_renewal_spl(
                    &ctx.supervisor_id,
                    &ctx.task_id,
                    ctx.version,
                    supervisor_config.lease_ttl,
                );
                if let Err(e) = (ctx.append_fn)(&renewal_spl) {
                    eprintln!("Warning: failed to write lease renewal: {e}");
                } else {
                    renewals += 1;
                    last_renewal_at = Instant::now();
                }
            }
        }
    };

    // Wait for output thread to finish
    let _ = output_thread.join();

    let exit_code = match &exit_reason {
        AgentExitReason::Completed { exit_code } => *exit_code,
        AgentExitReason::Crashed { exit_code } => *exit_code,
        AgentExitReason::Stale | AgentExitReason::Timeout => 1,
    };

    Ok(SupervisorResult {
        exit_reason,
        exit_code,
        renewals,
    })
}

// ---------------------------------------------------------------------------
// SPL generation helpers
// ---------------------------------------------------------------------------

/// Generate SPL for a stale assertion that defeats the active claim.
///
/// Emits both the versioned flat atom (for chain cancellation) and a
/// relational `(stale task)` fact (for variable-based propagation).
pub fn generate_stale_spl(
    supervisor_id: &str,
    task: &str,
    version: u32,
    agent_short: &str,
) -> String {
    let timestamp = crate::lifecycle::iso_timestamp();
    format!(
        r#"
(claims {supervisor_id}
  :at "{timestamp}"
  (given stale-{task}-v{version})
  (given (stale {task}))
  (normally r-stale-{task}-v{version} stale-{task}-v{version} (not claimed-{task}))
  (prefer r-stale-{task}-v{version} r-cl-chain-v{version}-{task}-by-{agent_short}))
"#
    )
}

/// Generate SPL for a wall-clock timeout assertion.
///
/// Emits both the versioned flat atom and a relational `(timeout task)` fact.
pub fn generate_timeout_spl(supervisor_id: &str, task: &str, version: u32) -> String {
    let timestamp = crate::lifecycle::iso_timestamp();
    format!(
        r#"
(claims {supervisor_id}
  :at "{timestamp}"
  (given timeout-{task}-v{version})
  (given (timeout {task})))
"#
    )
}

/// Generate SPL for a lease renewal with new temporal bounds.
pub fn generate_renewal_spl(
    supervisor_id: &str,
    task: &str,
    version: u32,
    ttl: Duration,
) -> String {
    let now = chrono::Utc::now();
    let start = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let end = (now + chrono::Duration::seconds(ttl.as_secs() as i64))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    format!(
        r#"
(claims {supervisor_id}
  :at "{start}"
  (given (during (leased-{task}-v{version}) "{start}" "{end}")))
"#
    )
}

/// Generate SPL for the initial lease claim with temporal bounds and delegation.
pub fn generate_lease_claim_spl(
    supervisor_id: &str,
    agent_id: &str,
    task: &str,
    version: u32,
    agent_short: &str,
    ttl: Duration,
) -> String {
    let now = chrono::Utc::now();
    let timestamp = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let end = (now + chrono::Duration::seconds(ttl.as_secs() as i64))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    let s = "-"; // SPL format

    // Include both the versioned agent-scoped claim (for compatibility)
    // and the supervisor lease + delegation
    format!(
        r#"
(claims {supervisor_id}
  :at "{timestamp}"
  (given claim{s}v{version}{s}{task}{s}by{s}{agent_short})
  (normally r{s}cl{s}state{s}v{version}{s}{task}{s}by{s}{agent_short} claim{s}v{version}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{version}{s}{task}{s}by{s}{agent_short})
  (normally r{s}cl{s}chain{s}v{version}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{version}{s}{task}{s}by{s}{agent_short} claimed{s}{task})
  (given (during (leased{s}{task}{s}v{version}) "{timestamp}" "{end}"))
  (given delegated{s}{task}{s}v{version}{s}to{s}agent:{agent_id}))
"#
    )
}

/// Universal failure propagation rules using variables.
///
/// These 4 rules replace O(n×m) concrete per-dependency rules. They use
/// spindle's variable unification: when `(failed auth)` and
/// `(depends-on impl auth)` are both in the theory, the reasoner binds
/// `?dep → auth`, `?task → impl` and concludes `(upstream-blocked impl)`.
///
/// Plans declare dependencies as `(given (depends-on task dep))` facts.
/// These rules are idempotent — safe to include in every claim.
pub const PROPAGATION_RULES: &str = r#"
;; Universal failure propagation (REQ-006.10)
(normally r-propagate-failed (and (failed ?dep) (depends-on ?task ?dep)) (upstream-blocked ?task))
(normally r-propagate-stale (and (stale ?dep) (depends-on ?task ?dep)) (upstream-blocked ?task))
(normally r-propagate-timeout (and (timeout ?dep) (depends-on ?task ?dep)) (upstream-blocked ?task))
(normally r-propagate-permfail (and (permanently-failed ?dep) (depends-on ?task ?dep)) (upstream-blocked ?task))
"#;

/// Generate `(given (depends-on task dep))` facts for a task's dependencies.
pub fn generate_dependency_facts(task: &str, dependencies: &[String]) -> String {
    if dependencies.is_empty() {
        return String::new();
    }
    let facts: Vec<String> = dependencies
        .iter()
        .map(|dep| format!("(given (depends-on {task} {dep}))"))
        .collect();
    format!("\n{}\n", facts.join("\n"))
}

// ---------------------------------------------------------------------------
// Duration parsing
// ---------------------------------------------------------------------------

/// Parse an ISO 8601 duration string (subset: PTnHnMnS).
/// Supports: PT30M, PT1H, PT5M, PT60M, PT1H30M, PT90S, etc.
pub fn parse_iso_duration(s: &str) -> Option<Duration> {
    if !s.starts_with("PT") {
        return None;
    }

    let s = &s[2..]; // Strip "PT"
    let mut total_secs: u64 = 0;
    let mut num_buf = String::new();

    for c in s.chars() {
        match c {
            '0'..='9' => num_buf.push(c),
            'H' | 'h' => {
                total_secs += num_buf.parse::<u64>().ok()? * 3600;
                num_buf.clear();
            }
            'M' | 'm' => {
                total_secs += num_buf.parse::<u64>().ok()? * 60;
                num_buf.clear();
            }
            'S' | 's' => {
                total_secs += num_buf.parse::<u64>().ok()?;
                num_buf.clear();
            }
            _ => return None,
        }
    }

    Some(Duration::from_secs(total_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_iso_duration() {
        assert_eq!(parse_iso_duration("PT30M"), Some(Duration::from_secs(1800)));
        assert_eq!(
            parse_iso_duration("PT1H"),
            Some(Duration::from_secs(3600))
        );
        assert_eq!(parse_iso_duration("PT5M"), Some(Duration::from_secs(300)));
        assert_eq!(
            parse_iso_duration("PT60M"),
            Some(Duration::from_secs(3600))
        );
        assert_eq!(
            parse_iso_duration("PT1H30M"),
            Some(Duration::from_secs(5400))
        );
        assert_eq!(parse_iso_duration("PT90S"), Some(Duration::from_secs(90)));
        assert_eq!(parse_iso_duration("invalid"), None);
        assert_eq!(parse_iso_duration("P1D"), None); // days not supported
    }

    #[test]
    fn test_generate_stale_spl() {
        let spl = generate_stale_spl("supervisor:a1b2c3d4", "auth", 1, "agent-ab");
        assert!(spl.contains("supervisor:a1b2c3d4"));
        assert!(spl.contains("stale-auth-v1"));
        assert!(spl.contains("(stale auth)"));
        assert!(spl.contains("(not claimed-auth)"));
        assert!(spl.contains("r-stale-auth-v1"));
        assert!(spl.contains("r-cl-chain-v1-auth-by-agent-ab"));
    }

    #[test]
    fn test_generate_timeout_spl() {
        let spl = generate_timeout_spl("supervisor:a1b2c3d4", "auth", 1);
        assert!(spl.contains("supervisor:a1b2c3d4"));
        assert!(spl.contains("timeout-auth-v1"));
        assert!(spl.contains("(timeout auth)"));
    }

    #[test]
    fn test_generate_renewal_spl() {
        let spl =
            generate_renewal_spl("supervisor:a1b2c3d4", "auth", 1, Duration::from_secs(1800));
        assert!(spl.contains("supervisor:a1b2c3d4"));
        assert!(spl.contains("leased-auth-v1"));
        assert!(spl.contains("during"));
    }

    #[test]
    fn test_generate_lease_claim_spl() {
        let spl = generate_lease_claim_spl(
            "supervisor:a1b2c3d4",
            "e5f6g7h8",
            "auth",
            1,
            "agent-ab",
            Duration::from_secs(1800),
        );
        assert!(spl.contains("supervisor:a1b2c3d4"));
        assert!(spl.contains("claim-v1-auth-by-agent-ab"));
        assert!(spl.contains("claimed-auth"));
        assert!(spl.contains("leased-auth-v1"));
        assert!(spl.contains("delegated-auth-v1-to-agent:e5f6g7h8"));
    }

    #[test]
    fn test_propagation_rules_use_variables() {
        assert!(PROPAGATION_RULES.contains("(failed ?dep)"));
        assert!(PROPAGATION_RULES.contains("(depends-on ?task ?dep)"));
        assert!(PROPAGATION_RULES.contains("(upstream-blocked ?task)"));
        assert!(PROPAGATION_RULES.contains("(stale ?dep)"));
        assert!(PROPAGATION_RULES.contains("(timeout ?dep)"));
        assert!(PROPAGATION_RULES.contains("(permanently-failed ?dep)"));
    }

    #[test]
    fn test_generate_dependency_facts() {
        let facts = generate_dependency_facts(
            "impl",
            &["auth".to_string(), "tests".to_string()],
        );
        assert!(facts.contains("(depends-on impl auth)"));
        assert!(facts.contains("(depends-on impl tests)"));
    }

    #[test]
    fn test_generate_dependency_facts_empty() {
        let facts = generate_dependency_facts("impl", &[]);
        assert!(facts.is_empty());
    }
}
