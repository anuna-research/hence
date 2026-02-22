// SPDX-License-Identifier: AGPL-3.0-or-later

//! Supervisor claim generation — lease, renewal, stale, timeout, delegation,
//! and failure propagation SPL patterns (REQ-006).
//!
//! Claims are signed by the supervisor's Ed25519 key for auditability. The
//! signing identity determines attribution (who signed what), not access
//! control. All roles run with the same filesystem permissions.

use crate::lifecycle;
use crate::plan::Format;

// ---------------------------------------------------------------------------
// Lease claims (REQ-006.3, REQ-006.4)
// ---------------------------------------------------------------------------

/// Generate the initial lease claim with temporal bounds and delegation record.
///
/// SPL form:
/// ```lisp
/// (claims supervisor:{id}
///   :at "{timestamp}"
///   (given (during (leased-{task}-v{N})
///     "{start}" "{end}"))
///   (given delegated-{task}-v{N}-to-agent:{agent_short})
///   (given claim-v{N}-{task}-by-{agent_short})
///   (normally r-cl-state-v{N}-{task}-by-{agent_short} ...)
///   (normally r-cl-chain-v{N}-{task}-by-{agent_short} ...))
/// ```
pub fn generate_lease_claim(
    supervisor_id: &str,
    agent_short: &str,
    task: &str,
    version: u32,
    timestamp: &str,
    lease_end: &str,
    fmt: Format,
) -> String {
    let s = lifecycle::sep(fmt);
    let n = version;

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims {supervisor_id}\n  :at \"{timestamp}\""
    ));

    // Temporal lease bound
    lines.push(format!(
        "  (given (during (leased{s}{task}{s}v{n})\n    \"{timestamp}\"\n    \"{lease_end}\"))"
    ));

    // Delegation record (REQ-006.2)
    lines.push(format!(
        "  (given delegated{s}{task}{s}v{n}{s}to{s}agent:{agent_short})"
    ));

    // Claim trigger fact
    lines.push(format!(
        "  (given claim{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));

    // State rule: trigger -> state-claimed
    lines.push(format!(
        "  (normally r{s}cl{s}state{s}v{n}{s}{task}{s}by{s}{agent_short} claim{s}v{n}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));

    // Chain rule: state-claimed -> claimed-task
    lines.push(format!(
        "  (normally r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{n}{s}{task}{s}by{s}{agent_short} claimed{s}{task})"
    ));

    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

/// Generate a lease renewal claim with new temporal bounds.
///
/// Only appended when the supervisor has evidence of agent activity since
/// the last renewal (REQ-006.4).
pub fn generate_lease_renewal(
    supervisor_id: &str,
    task: &str,
    version: u32,
    new_start: &str,
    new_end: &str,
    fmt: Format,
) -> String {
    let s = lifecycle::sep(fmt);
    let n = version;

    format!(
        "\n(claims {supervisor_id}\n  :at \"{new_start}\"\n  (given (during (leased{s}{task}{s}v{n})\n    \"{new_start}\"\n    \"{new_end}\")))\n"
    )
}

// ---------------------------------------------------------------------------
// Stale assertion (REQ-006.6, REQ-006.9)
// ---------------------------------------------------------------------------

/// Generate a stale assertion that defeats the active claim via defeasible logic.
///
/// SPL form:
/// ```lisp
/// (claims supervisor:{id}
///   :at "{timestamp}"
///   (given stale-{task}-v{N})
///   (normally r-stale-{task}-v{N} stale-{task}-v{N} (not claimed-{task}))
///   (prefer r-stale-{task}-v{N} r-cl-chain-v{N}-{task}-by-{agent_short}))
/// ```
pub fn generate_stale_assertion(
    supervisor_id: &str,
    task: &str,
    version: u32,
    agent_short: &str,
    timestamp: &str,
    fmt: Format,
) -> String {
    let s = lifecycle::sep(fmt);
    let n = version;

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims {supervisor_id}\n  :at \"{timestamp}\""
    ));

    // Stale fact
    lines.push(format!("  (given stale{s}{task}{s}v{n})"));

    // Defeasible rule: stale defeats claimed
    lines.push(format!(
        "  (normally r{s}stale{s}{task}{s}v{n} stale{s}{task}{s}v{n} (not claimed{s}{task}))"
    ));

    // Preference: stale rule beats the claim chain rule
    lines.push(format!(
        "  (prefer r{s}stale{s}{task}{s}v{n} r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));

    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

// ---------------------------------------------------------------------------
// Timeout assertion (REQ-006.7)
// ---------------------------------------------------------------------------

/// Generate a timeout assertion (distinct from stale — different failure reason).
pub fn generate_timeout_assertion(
    supervisor_id: &str,
    task: &str,
    version: u32,
    agent_short: &str,
    timestamp: &str,
    fmt: Format,
) -> String {
    let s = lifecycle::sep(fmt);
    let n = version;

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims {supervisor_id}\n  :at \"{timestamp}\""
    ));

    // Timeout fact
    lines.push(format!("  (given timeout{s}{task}{s}v{n})"));

    // Defeasible rule: timeout defeats claimed
    lines.push(format!(
        "  (normally r{s}timeout{s}{task}{s}v{n} timeout{s}{task}{s}v{n} (not claimed{s}{task}))"
    ));

    // Preference: timeout rule beats the claim chain rule
    lines.push(format!(
        "  (prefer r{s}timeout{s}{task}{s}v{n} r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));

    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

// ---------------------------------------------------------------------------
// Failure propagation (REQ-006.10)
// ---------------------------------------------------------------------------

/// Generate failure propagation rules for a task's dependents.
///
/// When a task fails, stales, or times out, downstream tasks that depend on it
/// are concluded as `upstream-blocked-{dependent}`. This prevents them from
/// being selected for spawning.
///
/// `dependents` is the list of tasks that depend on `failed_task`.
#[allow(dead_code)]
pub fn generate_propagation_rules(
    failed_task: &str,
    dependents: &[String],
    fmt: Format,
) -> String {
    let s = lifecycle::sep(fmt);
    let mut lines = Vec::new();

    for dep in dependents {
        // Rule: if failed-task OR stale-task-vN OR timeout-task-vN → upstream-blocked-dep
        lines.push(format!(
            "(normally r{s}propagate{s}{dep}{s}from{s}{failed_task} failed{s}{failed_task} upstream{s}blocked{s}{dep})"
        ));
        // Also propagate from stale (uses the generic stale-{task} pattern)
        lines.push(format!(
            "(normally r{s}propagate{s}stale{s}{dep}{s}from{s}{failed_task} stale{s}{failed_task} upstream{s}blocked{s}{dep})"
        ));
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!("\n{}\n", lines.join("\n"))
    }
}

// ---------------------------------------------------------------------------
// Timestamp helpers
// ---------------------------------------------------------------------------

/// Calculate a lease end timestamp by adding a duration to a start timestamp.
///
/// Parses the ISO 8601 start time, adds the duration, and returns the result
/// as an ISO 8601 string.
pub fn lease_end_timestamp(start: &str, ttl: std::time::Duration) -> String {
    use chrono::{DateTime, Utc};

    if let Ok(start_dt) = start.parse::<DateTime<Utc>>() {
        let end_dt = start_dt + chrono::Duration::from_std(ttl).unwrap_or_default();
        end_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        // Fallback: just return start (shouldn't happen with valid timestamps)
        start.to_string()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_lease_claim_spl() {
        let spl = generate_lease_claim(
            "supervisor:a1b2c3d4",
            "agent-ab",
            "auth",
            1,
            "2026-02-19T10:00:00Z",
            "2026-02-19T10:30:00Z",
            Format::Spl,
        );

        assert!(spl.contains("claims supervisor:a1b2c3d4"));
        assert!(spl.contains(":at \"2026-02-19T10:00:00Z\""));
        assert!(spl.contains("(during (leased-auth-v1)"));
        assert!(spl.contains("\"2026-02-19T10:30:00Z\""));
        assert!(spl.contains("delegated-auth-v1-to-agent:agent-ab"));
        assert!(spl.contains("claim-v1-auth-by-agent-ab"));
        assert!(spl.contains("claimed-auth"));
    }

    #[test]
    fn test_generate_lease_renewal_spl() {
        let spl = generate_lease_renewal(
            "supervisor:a1b2c3d4",
            "auth",
            1,
            "2026-02-19T10:08:00Z",
            "2026-02-19T10:38:00Z",
            Format::Spl,
        );

        assert!(spl.contains("claims supervisor:a1b2c3d4"));
        assert!(spl.contains("(during (leased-auth-v1)"));
        assert!(spl.contains("\"2026-02-19T10:38:00Z\""));
    }

    #[test]
    fn test_generate_stale_assertion_spl() {
        let spl = generate_stale_assertion(
            "supervisor:a1b2c3d4",
            "auth",
            1,
            "agent-ab",
            "2026-02-19T10:35:00Z",
            Format::Spl,
        );

        assert!(spl.contains("stale-auth-v1"));
        assert!(spl.contains("(not claimed-auth)"));
        assert!(spl.contains("(prefer r-stale-auth-v1 r-cl-chain-v1-auth-by-agent-ab)"));
    }

    #[test]
    fn test_generate_timeout_assertion_spl() {
        let spl = generate_timeout_assertion(
            "supervisor:a1b2c3d4",
            "auth",
            1,
            "agent-ab",
            "2026-02-19T11:00:00Z",
            Format::Spl,
        );

        assert!(spl.contains("timeout-auth-v1"));
        assert!(spl.contains("(not claimed-auth)"));
        assert!(spl.contains("(prefer r-timeout-auth-v1 r-cl-chain-v1-auth-by-agent-ab)"));
    }

    #[test]
    fn test_generate_propagation_rules() {
        let rules = generate_propagation_rules(
            "auth",
            &["impl".to_string(), "api".to_string()],
            Format::Spl,
        );

        assert!(rules.contains("r-propagate-impl-from-auth"));
        assert!(rules.contains("upstream-blocked-impl"));
        assert!(rules.contains("r-propagate-api-from-auth"));
        assert!(rules.contains("upstream-blocked-api"));
    }

    #[test]
    fn test_propagation_empty_dependents() {
        let rules = generate_propagation_rules("auth", &[], Format::Spl);
        assert!(rules.is_empty());
    }

    #[test]
    fn test_lease_end_timestamp() {
        let end = lease_end_timestamp(
            "2026-02-19T10:00:00Z",
            std::time::Duration::from_secs(30 * 60),
        );
        assert_eq!(end, "2026-02-19T10:30:00Z");
    }

    #[test]
    fn test_lease_end_timestamp_hour() {
        let end = lease_end_timestamp(
            "2026-02-19T23:30:00Z",
            std::time::Duration::from_secs(60 * 60),
        );
        assert_eq!(end, "2026-02-20T00:30:00Z");
    }
}
