// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared utilities for task lifecycle commands (claim, unclaim, block, unblock, complete, assert).
//!
//! Key patterns:
//! - Chain cancellation: versioned facts with state intermediates to avoid the "weak teammate"
//!   problem in defeasible logic. E.g. claim-v1 → state-claimed-v1 → claimed, then
//!   unclaim-v2 cancels state-claimed-v1 via superiority.
//! - Claims wrapping: mutations are wrapped in claims blocks with identity attribution:
//!   - `(claims agent:NAME :at TIMESTAMP ...)` — manual CLI agent claims
//!   - `(claims supervisor:NAME :at TIMESTAMP ...)` — spawn lifecycle claims (REQ-006.1)

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use spindle_core::conclusion::Conclusion;
use spindle_core::theory::Theory;

use crate::error::CliError;
use crate::plan::Format;
use crate::task;

/// Result of scanning for versioned action/counter-action facts.
#[derive(Debug)]
pub struct VersionInfo {
    pub max_ver: u32,
    pub last_action: Option<ActionKind>,
    pub action_versions: Vec<u32>,
    pub counter_versions: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Action,
    Counter,
}

/// Generate ISO 8601 timestamp (UTC).
pub fn iso_timestamp() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Default lease TTL (30 minutes) as an ISO 8601 duration string.
pub const DEFAULT_LEASE_TTL: &str = "PT30M";

/// Default idle timeout (20 minutes) as an ISO 8601 duration string.
pub const DEFAULT_IDLE_TIMEOUT: &str = "PT20M";

/// Default wall-clock timeout (60 minutes) as an ISO 8601 duration string.
pub const DEFAULT_WALL_CLOCK_TIMEOUT: &str = "PT60M";

/// Default maximum retries per task (2 retries = 3 total attempts: v1, v2, v3).
pub const DEFAULT_MAX_RETRIES: u32 = 2;

/// Parse a simple ISO 8601 duration string into a [`chrono::Duration`].
///
/// Supports a subset of ISO 8601 durations: `PT{N}H`, `PT{N}M`, `PT{N}S`,
/// and combinations like `PT1H30M`. Full calendar durations (years, months,
/// days) are not supported since lease TTLs are short-lived.
pub fn parse_iso8601_duration(s: &str) -> Result<Duration, CliError> {
    let s = s.trim();
    if !s.starts_with("PT") {
        return Err(CliError::validation(format!(
            "Invalid ISO 8601 duration (must start with PT): {s}"
        )));
    }
    let body = &s[2..];
    if body.is_empty() {
        return Err(CliError::validation(format!(
            "Invalid ISO 8601 duration (empty after PT): {s}"
        )));
    }

    let mut total_secs: i64 = 0;
    let mut num_buf = String::new();

    for ch in body.chars() {
        match ch {
            '0'..='9' => num_buf.push(ch),
            'H' | 'h' => {
                let n: i64 = num_buf
                    .parse()
                    .map_err(|_| CliError::validation(format!("Invalid hours in duration: {s}")))?;
                total_secs += n * 3600;
                num_buf.clear();
            }
            'M' | 'm' => {
                let n: i64 = num_buf.parse().map_err(|_| {
                    CliError::validation(format!("Invalid minutes in duration: {s}"))
                })?;
                total_secs += n * 60;
                num_buf.clear();
            }
            'S' | 's' => {
                let n: i64 = num_buf.parse().map_err(|_| {
                    CliError::validation(format!("Invalid seconds in duration: {s}"))
                })?;
                total_secs += n;
                num_buf.clear();
            }
            _ => {
                return Err(CliError::validation(format!(
                    "Unexpected character '{ch}' in duration: {s}"
                )));
            }
        }
    }

    if !num_buf.is_empty() {
        return Err(CliError::validation(format!(
            "Trailing digits without unit in duration: {s}"
        )));
    }

    Ok(Duration::seconds(total_secs))
}

/// Compute lease end timestamp by adding a duration to a start timestamp.
///
/// Both `start_timestamp` and the returned value use the `YYYY-MM-DDTHH:MM:SSZ` format.
pub fn compute_lease_end(start_timestamp: &str, duration: Duration) -> Result<String, CliError> {
    let start = DateTime::parse_from_rfc3339(start_timestamp)
        .map_err(|e| CliError::validation(format!("Invalid start timestamp: {e}")))?;
    let end = start + duration;
    Ok(end.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Resolve the effective lease TTL from the precedence chain:
/// plan metadata > CLI flag > default (PT30M).
pub fn resolve_lease_ttl<'a>(meta_ttl: Option<&'a str>, flag_ttl: Option<&'a str>) -> &'a str {
    meta_ttl.or(flag_ttl).unwrap_or(DEFAULT_LEASE_TTL)
}

/// Resolve the effective idle timeout from the precedence chain:
/// plan metadata idle-timeout > CLI --idle-timeout flag > default (PT5M).
pub fn resolve_idle_timeout<'a>(meta_idle: Option<&'a str>, flag_idle: Option<&'a str>) -> &'a str {
    meta_idle.or(flag_idle).unwrap_or(DEFAULT_IDLE_TIMEOUT)
}

/// Resolve the effective wall-clock timeout from the precedence chain:
/// plan metadata timeout > CLI --timeout flag > default (PT60M).
pub fn resolve_wall_clock_timeout<'a>(
    meta_timeout: Option<&'a str>,
    flag_timeout: Option<&'a str>,
) -> &'a str {
    meta_timeout
        .or(flag_timeout)
        .unwrap_or(DEFAULT_WALL_CLOCK_TIMEOUT)
}

/// Format separator for the detected format.
pub fn sep(fmt: Format) -> &'static str {
    match fmt {
        Format::Spl => "-",
        Format::Dfl => "_",
    }
}

/// Check if a task has `(repeatable "true")` in its metadata.
pub fn is_task_repeatable(theory: &Theory, task: &str) -> bool {
    use spindle_core::theory::MetaValue;
    let label = format!("task-{task}");
    if let Some(meta_block) = theory.get_meta(&label) {
        if let Some(MetaValue::String(val)) = meta_block.properties.get("repeatable") {
            return val.eq_ignore_ascii_case("true");
        }
    }
    false
}

/// Check if a task has `(auto-merge "false")` in its metadata.
///
/// Returns `true` (merge enabled) by default; only returns `false` when the
/// metadata explicitly sets `auto-merge` to `"false"`.
#[allow(dead_code)]
pub fn is_auto_merge(theory: &Theory, task: &str) -> bool {
    use spindle_core::theory::MetaValue;
    let label = format!("task-{task}");
    if let Some(meta_block) = theory.get_meta(&label) {
        if let Some(MetaValue::String(val)) = meta_block.properties.get("auto-merge") {
            return !val.eq_ignore_ascii_case("false");
        }
    }
    true
}

/// Strip `task-` or `task_` prefix if present.
pub fn strip_task_prefix(task: &str, fmt: Format) -> String {
    let s = sep(fmt);
    let prefix = format!("task{s}");
    task.strip_prefix(&prefix).unwrap_or(task).to_string()
}

/// Format a literal name with prefix, task, and format-appropriate separator.
/// E.g. format_literal("completed", "auth", Spl) → "completed-auth"
pub fn format_literal(prefix: &str, task: &str, fmt: Format) -> String {
    format!("{prefix}{}{task}", sep(fmt))
}

/// Check if a task exists in conclusions (i.e. `task-X` or `task_X` is positively concluded).
pub fn task_exists(conclusions: &[Conclusion], task: &str, fmt: Format) -> bool {
    let literal = format_literal("task", task, fmt);
    conclusions
        .iter()
        .any(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal)
}

/// Check if a specific literal is positively concluded (non-negated).
pub fn is_concluded(conclusions: &[Conclusion], literal: &str) -> bool {
    conclusions
        .iter()
        .any(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal)
}

/// List all available task names (without the `task-`/`task_` prefix).
pub fn available_tasks(conclusions: &[Conclusion], fmt: Format) -> Vec<String> {
    let prefix = format!("task{}", sep(fmt));
    let mut tasks = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();
        if let Some(task) = name.strip_prefix(&prefix)
            && seen.insert(task.to_string())
        {
            tasks.push(task.to_string());
        }
    }
    tasks
}

/// Find all version numbers for action/counter-action facts.
///
/// For claim/unclaim: action="claim", counter="unclaim"
/// For block/unblock:  action="block",  counter="unblock"
///
/// Scans for patterns like `claim-v1-taskname`, `unclaim-v2-taskname` etc.
pub fn find_versions(
    conclusions: &[Conclusion],
    action: &str,
    counter: &str,
    task: &str,
    fmt: Format,
) -> VersionInfo {
    let s = sep(fmt);
    // Anchor patterns: ^action-vN-task$, ^counter-vN-task$
    let action_pat =
        Regex::new(&format!(r"^{action}{s}v(\d+){s}{}$", regex::escape(task))).unwrap();
    let counter_pat =
        Regex::new(&format!(r"^{counter}{s}v(\d+){s}{}$", regex::escape(task))).unwrap();

    let mut max_ver: u32 = 0;
    let mut last_action: Option<ActionKind> = None;
    let mut action_versions = Vec::new();
    let mut counter_versions = Vec::new();

    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();

        if let Some(caps) = action_pat.captures(name)
            && let Ok(ver) = caps[1].parse::<u32>()
        {
            action_versions.push(ver);
            if ver > max_ver {
                max_ver = ver;
                last_action = Some(ActionKind::Action);
            }
        }

        if let Some(caps) = counter_pat.captures(name)
            && let Ok(ver) = caps[1].parse::<u32>()
        {
            counter_versions.push(ver);
            if ver > max_ver {
                max_ver = ver;
                last_action = Some(ActionKind::Counter);
            }
        }
    }

    VersionInfo {
        max_ver,
        last_action,
        action_versions,
        counter_versions,
    }
}

/// Append content to a plan (local file, remote hence.run URL, or P2P passphrase).
///
/// For P2P passphrases, decrypts the replica, appends content, and re-encrypts.
/// For remote URLs, uses the hence.run API to append signed forms.
/// For local files, appends directly to the file.
pub fn append_to_plan(file_or_url: &str, content: &str) -> Result<(), crate::error::CliError> {
    use crate::locator::PlanLocator;

    let locator = PlanLocator::parse(file_or_url)
        .map_err(|e| crate::error::CliError::parse(e.to_string()))?;

    match &locator {
        PlanLocator::P2P { passphrase, .. } => append_to_p2p(passphrase, content),
        PlanLocator::Remote { url } => {
            use crate::commands::remote::client;
            let token = client::extract_token(url).ok_or_else(|| {
                crate::error::CliError::validation(format!("Invalid hence.run URL: {url}"))
            })?;
            client::append_forms(&token, &[content.to_string()])?;
            Ok(())
        }
        PlanLocator::File { path } => {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        crate::error::CliError::permission(format!("Failed to open {path}: {e}"))
                    } else {
                        crate::error::CliError::new(format!("Failed to open {path}: {e}"))
                    }
                })?;
            file.write_all(content.as_bytes()).map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    crate::error::CliError::permission(format!("Failed to write to {path}: {e}"))
                } else {
                    crate::error::CliError::new(format!("Failed to write to {path}: {e}"))
                }
            })?;
            Ok(())
        }
    }
}

/// Append SPL content to a P2P plan's encrypted replica.
///
/// Decrypts the existing replica, appends the new content, and re-encrypts.
/// The content is appended as raw text, preserving multi-line s-expressions.
fn append_to_p2p(passphrase: &str, content: &str) -> Result<(), crate::error::CliError> {
    use crate::storage;

    let entry = storage::lookup_plan(passphrase)?.ok_or_else(|| {
        crate::error::CliError::validation(format!("P2P plan not found: {passphrase}"))
    })?;

    let enc_key = storage::derive_encryption_key(passphrase);
    let discovery_id = storage::derive_discovery_id(passphrase);
    let replica_path = std::path::Path::new(&entry.replica_path);

    // Load existing SPL text
    let existing = if replica_path.exists() {
        if storage::is_encrypted(replica_path)? {
            let (text, _) = storage::load_encrypted_text(&enc_key, replica_path)?;
            text
        } else {
            std::fs::read_to_string(replica_path)
                .map_err(|e| crate::error::CliError::new(format!("Failed to read replica: {e}")))?
        }
    } else {
        String::new()
    };

    // Append new content
    let combined = format!("{existing}{content}");

    // Save updated replica encrypted
    let disc_hex = storage::hex_encode(&discovery_id);
    storage::save_encrypted_text(&disc_hex, &discovery_id, &enc_key, &combined)?;

    Ok(())
}

/// Show next actions after a lifecycle mutation (calls next::run internally).
pub fn show_next(file: &str, agent: Option<&str>) -> Result<(), crate::error::CliError> {
    crate::commands::next::run(file, false, agent)
}

/// Require an agent name for mutation commands.
///
/// Resolution order:
/// 1. Explicit `--agent` flag or `HENCE_AGENT` env var
/// 2. Ed25519 public key prefix from `~/.config/hence/identity.json` (REQ-007.4)
///
/// The fallback ensures SPL `(claims agent:X ...)` forms use the same identity
/// as the libp2p PeerId when no explicit agent name is provided.
pub fn require_agent(agent: Option<&str>) -> Result<String, crate::error::CliError> {
    match agent {
        Some(name) => Ok(name.to_string()),
        None => {
            let signing_key = crate::identity::load_or_create_identity()?;
            let pub_id = crate::identity::public_key_id(&signing_key);
            let short_id = &pub_id[..pub_id.len().min(8)];
            Ok(format!("ed25519:{short_id}"))
        }
    }
}

/// Resolve the evaluator identity for result assessment claims (REQ-006).
///
/// The evaluator identity uses the `evaluator:{ed25519-pubkey-prefix}` format
/// with its own Ed25519 keypair (distinct from both supervisor and agent).
/// This ensures that only the evaluator can sign assessment claims — the agent
/// cannot claim its own work is complete.
pub fn require_evaluator() -> Result<String, crate::error::CliError> {
    let signing_key = crate::identity::load_or_create_evaluator_identity()?;
    let pub_id = crate::identity::public_key_id(&signing_key);
    let short_id = &pub_id[..pub_id.len().min(8)];
    Ok(format!("ed25519:{short_id}"))
}

/// Resolve the supervisor identity for lifecycle claims (REQ-006.1).
///
/// The supervisor identity uses the `supervisor:{ed25519-pubkey-prefix}` format
/// to distinguish lifecycle claims (lease, renewal, stale, delegation) from
/// agent claims (worktree commits). The identity is derived from the spawn
/// process's Ed25519 keypair at `~/.config/hence/identity.json`.
pub fn require_supervisor() -> Result<String, crate::error::CliError> {
    let signing_key = crate::identity::load_or_create_identity()?;
    let pub_id = crate::identity::public_key_id(&signing_key);
    let short_id = &pub_id[..pub_id.len().min(8)];
    Ok(format!("ed25519:{short_id}"))
}

// ---------------------------------------------------------------------------
// Dependency graph extraction and failure propagation rules
// ---------------------------------------------------------------------------

/// Extract the dependency graph from the theory's readiness rules.
///
/// Scans `(normally r-ready-{task} (and task-{task} completed-{dep}) ready-{task})`
/// rules and returns a map: dep → vec of tasks that depend on dep.
///
/// This is the reverse mapping: given a dependency, find all tasks blocked by it.
pub fn extract_reverse_dependencies(theory: &Theory) -> HashMap<String, Vec<String>> {
    let mut reverse: HashMap<String, Vec<String>> = HashMap::new();

    for rule in theory.rules() {
        if rule.is_fact() {
            continue;
        }

        // Find ready-{task} in head
        let head_task = rule
            .head
            .iter()
            .find_map(|lit| task::task_from_ready(lit.name()));

        if let Some(target_task) = head_task {
            // Find completed-{dep} in body — these are the dependencies
            for body_lit in rule.body.iter() {
                if let Some(dep_task) = task::task_from_completed(body_lit.name()) {
                    reverse
                        .entry(dep_task)
                        .or_default()
                        .push(target_task.clone());
                }
            }
        }
    }

    // Deduplicate
    for dependents in reverse.values_mut() {
        dependents.sort();
        dependents.dedup();
    }

    reverse
}

/// Generate failure propagation rules for a task being claimed.
///
/// When `claimed_task` is claimed at `claim_ver`, generates defeasible rules
/// so that if `claimed_task` fails (via any mechanism), all downstream tasks
/// that depend on it are concluded as `upstream-blocked-{dependent}`.
///
/// For each **direct** dependent task, generates rules for:
/// - `failed-{dep}` → `upstream-blocked-{dependent}` (evaluator failure)
/// - `permanently-failed-{dep}` → `upstream-blocked-{dependent}` (permanent failure)
/// - `stale-v{N}-{dep}` → `upstream-blocked-{dependent}` (lease expiry)
/// - `timeout-v{N}-{dep}` → `upstream-blocked-{dependent}` (wall-clock timeout)
/// - `upstream-blocked-{dep}` → `upstream-blocked-{dependent}` (transitive propagation)
///
/// Additionally, performs a BFS through the dependency graph to generate
/// **transitive** `upstream-blocked-{X}` → `upstream-blocked-{Y}` rules for
/// every downstream edge beyond the direct dependents.  This ensures that a
/// failure propagates through the entire chain even when intermediate tasks
/// have not yet been claimed (e.g. A fails → B upstream-blocked → C
/// upstream-blocked, without B ever being claimed).
///
/// Rule labels are deterministic and idempotent — re-generating for the same
/// edge and version produces identical rules, which the reasoner deduplicates.
pub fn generate_propagation_rules(
    theory: &Theory,
    claimed_task: &str,
    claim_ver: u32,
    fmt: Format,
) -> String {
    let reverse_deps = extract_reverse_dependencies(theory);
    let s = sep(fmt);

    let dependents = match reverse_deps.get(claimed_task) {
        Some(deps) => deps,
        None => return String::new(), // No tasks depend on this one
    };

    // Collect existing rule labels so we never emit duplicates.  Version-
    // independent rules (-failed, -permanently-failed, -blocked) and transitive
    // blocked rules are identical across claim versions, so a prior claim of
    // an upstream task may have already generated them.
    let existing_labels: HashSet<String> = theory.rules().map(|r| r.label.clone()).collect();

    let mut lines = Vec::new();
    lines.push(format!(
        "\n;; Propagation rules: failures in '{claimed_task}' block downstream tasks"
    ));

    for dependent in dependents {
        // 1. failed-{dep} → upstream-blocked-{dependent}
        let label = format!("r{s}propagate{s}{dependent}{s}from{s}{claimed_task}{s}failed");
        if !existing_labels.contains(&label) {
            lines.push(format!(
                "(normally {label} \
                 failed{s}{claimed_task} \
                 upstream{s}blocked{s}{dependent})"
            ));
        }

        // 2. permanently-failed-{dep} → upstream-blocked-{dependent}
        let label =
            format!("r{s}propagate{s}{dependent}{s}from{s}{claimed_task}{s}permanently{s}failed");
        if !existing_labels.contains(&label) {
            lines.push(format!(
                "(normally {label} \
                 permanently{s}failed{s}{claimed_task} \
                 upstream{s}blocked{s}{dependent})"
            ));
        }

        // 3. stale-v{N}-{dep} → upstream-blocked-{dependent}
        lines.push(format!(
            "(normally r{s}propagate{s}{dependent}{s}from{s}{claimed_task}{s}stale{s}v{claim_ver} \
             stale{s}v{claim_ver}{s}{claimed_task} \
             upstream{s}blocked{s}{dependent})"
        ));

        // 4. timeout-v{N}-{dep} → upstream-blocked-{dependent}
        lines.push(format!(
            "(normally r{s}propagate{s}{dependent}{s}from{s}{claimed_task}{s}timeout{s}v{claim_ver} \
             timeout{s}v{claim_ver}{s}{claimed_task} \
             upstream{s}blocked{s}{dependent})"
        ));

        // 5. upstream-blocked-{dep} → upstream-blocked-{dependent} (transitive)
        let label = format!("r{s}propagate{s}{dependent}{s}from{s}{claimed_task}{s}blocked");
        if !existing_labels.contains(&label) {
            lines.push(format!(
                "(normally {label} \
                 upstream{s}blocked{s}{claimed_task} \
                 upstream{s}blocked{s}{dependent})"
            ));
        }
    }

    // Transitive propagation: BFS through the dependency graph to generate
    // upstream-blocked-{X} → upstream-blocked-{Y} rules for every downstream
    // edge beyond the direct dependents.  This ensures that if an intermediate
    // task (e.g. B in A→B→C) is never claimed, the chain still propagates.
    let mut visited: HashSet<&str> = HashSet::new();
    visited.insert(claimed_task);
    for dep in dependents {
        visited.insert(dep.as_str());
    }
    let mut queue: VecDeque<&str> = dependents.iter().map(|d| d.as_str()).collect();
    let mut transitive_lines = Vec::new();

    while let Some(current) = queue.pop_front() {
        if let Some(next_deps) = reverse_deps.get(current) {
            for next_dep in next_deps {
                let label = format!("r{s}propagate{s}{next_dep}{s}from{s}{current}{s}blocked");
                if !existing_labels.contains(&label) {
                    transitive_lines.push(format!(
                        "(normally {label} \
                         upstream{s}blocked{s}{current} \
                         upstream{s}blocked{s}{next_dep})"
                    ));
                }
                if visited.insert(next_dep.as_str()) {
                    queue.push_back(next_dep.as_str());
                }
            }
        }
    }

    if !transitive_lines.is_empty() {
        lines.push(String::from(
            "\n;; Transitive propagation: upstream-blocked cascades through dependency chain",
        ));
        lines.extend(transitive_lines);
    }

    lines.join("\n") + "\n"
}

// ---------------------------------------------------------------------------
// SPL generation helpers for chain cancellation pattern
// ---------------------------------------------------------------------------

/// Short prefix for rule labels to namespace by action type.
/// "claim" → "cl-", "unclaim" → "ucl-", "block" → "bl-", "unblock" → "ubl-"
fn label_prefix(action: &str) -> &str {
    match action {
        "claim" => "cl-",
        "unclaim" => "ucl-",
        "block" => "bl-",
        "unblock" => "ubl-",
        _ => "",
    }
}

/// Generate SPL for a "claim" action (claim or block) with chain cancellation.
///
/// action_name: "claim" or "block"
/// state_name: "claimed" or "blocked"
/// counter_state_name: "unclaimed" or "unblocked"
/// counter_action: "unclaim" or "unblock" (the opposite action to cancel)
///
/// Rule labels are namespaced by action_name to avoid collisions when the same
/// task is both claimed and blocked (e.g., `r-cl-state-v1-X` vs `r-bl-state-v1-X`).
#[allow(clippy::too_many_arguments)]
pub fn generate_action_spl(
    agent: &str,
    timestamp: &str,
    task: &str,
    new_ver: u32,
    prev_counter_ver: Option<u32>,
    action_name: &str,
    state_name: &str,
    counter_state_name: &str,
    counter_action: &str,
) -> String {
    let p = label_prefix(action_name);
    let cp = label_prefix(counter_action);
    let mut lines = Vec::new();
    lines.push(format!("\n(claims agent:{agent}\n  :at \"{timestamp}\""));
    // Fact: action-vN-task
    lines.push(format!("  (given {action_name}-v{new_ver}-{task})"));
    // State rule: action-vN => state-X-vN
    lines.push(format!(
        "  (normally r-{p}state-v{new_ver}-{task} {action_name}-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task})"
    ));
    // Chain rule: state-X-vN => X-task
    lines.push(format!(
        "  (normally r-{p}chain-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task} {state_name}-{task})"
    ));

    if let Some(prev_ver) = prev_counter_ver {
        // Cancel rule: action-vN => (not state-counter-vM)
        lines.push(format!(
            "  (normally r-{p}cancel-v{prev_ver}-{task} {action_name}-v{new_ver}-{task} (not state-{counter_state_name}-v{prev_ver}-{task}))"
        ));
        // Prefer cancel over counter's state rule
        lines.push(format!(
            "  (prefer r-{p}cancel-v{prev_ver}-{task} r-{cp}state-v{prev_ver}-{task})"
        ));
        // Prefer chain over counter-action's negate rule
        lines.push(format!(
            "  (prefer r-{p}chain-v{new_ver}-{task} r-{cp}{counter_state_name}-v{prev_ver}-{task})"
        ));
    }

    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

/// Generate SPL for a "counter" action (unclaim or unblock) with chain cancellation.
///
/// counter_name: "unclaim" or "unblock"
/// counter_state_name: "unclaimed" or "unblocked"
/// action_state_name: "claimed" or "blocked"
/// negated_literal: "claimed" or "blocked" (what gets negated)
/// action_name: "claim" or "block" (the original action we're countering)
#[allow(clippy::too_many_arguments)]
pub fn generate_counter_spl(
    agent: &str,
    timestamp: &str,
    task: &str,
    new_ver: u32,
    prev_action_ver: Option<u32>,
    counter_name: &str,
    counter_state_name: &str,
    action_state_name: &str,
    negated_literal: &str,
    action_name: &str,
) -> String {
    let cp = label_prefix(counter_name);
    let p = label_prefix(action_name);
    let mut lines = Vec::new();
    lines.push(format!("\n(claims agent:{agent}\n  :at \"{timestamp}\""));
    // Fact
    lines.push(format!("  (given {counter_name}-v{new_ver}-{task})"));
    // State rule
    lines.push(format!(
        "  (normally r-{cp}state-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} state-{counter_state_name}-v{new_ver}-{task})"
    ));

    if let Some(prev_ver) = prev_action_ver {
        // Cancel previous action state
        lines.push(format!(
            "  (normally r-{cp}cancel-v{prev_ver}-{task} {counter_name}-v{new_ver}-{task} (not state-{action_state_name}-v{prev_ver}-{task}))"
        ));
        lines.push(format!(
            "  (prefer r-{cp}cancel-v{prev_ver}-{task} r-{p}state-v{prev_ver}-{task})"
        ));
    }

    // Negate the main literal
    lines.push(format!(
        "  (normally r-{cp}{counter_state_name}-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} (not {negated_literal}-{task}))"
    ));

    if let Some(prev_ver) = prev_action_ver {
        // Prefer counter over previous chain rule
        lines.push(format!(
            "  (prefer r-{cp}{counter_state_name}-v{new_ver}-{task} r-{p}chain-v{prev_ver}-{task})"
        ));
    }

    lines.push(")".to_string());
    lines.join("\n") + "\n"
}

/// Print what was added (action variant).
#[allow(clippy::too_many_arguments)]
pub fn print_action_added(
    agent: &str,
    timestamp: &str,
    task: &str,
    new_ver: u32,
    prev_counter_ver: Option<u32>,
    action_name: &str,
    state_name: &str,
    counter_state_name: &str,
    counter_action: &str,
) {
    let p = label_prefix(action_name);
    let cp = label_prefix(counter_action);
    eprintln!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    eprintln!("  (given {action_name}-v{new_ver}-{task})");
    eprintln!(
        "  (normally r-{p}state-v{new_ver}-{task} {action_name}-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task})"
    );
    eprintln!(
        "  (normally r-{p}chain-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task} {state_name}-{task})"
    );
    if let Some(prev_ver) = prev_counter_ver {
        eprintln!(
            "  (normally r-{p}cancel-v{prev_ver}-{task} {action_name}-v{new_ver}-{task} (not state-{counter_state_name}-v{prev_ver}-{task}))"
        );
        eprintln!("  (prefer r-{p}cancel-v{prev_ver}-{task} r-{cp}state-v{prev_ver}-{task})");
        eprintln!(
            "  (prefer r-{p}chain-v{new_ver}-{task} r-{cp}{counter_state_name}-v{prev_ver}-{task})"
        );
    }
}

/// Print what was added (counter variant).
#[allow(clippy::too_many_arguments)]
pub fn print_counter_added(
    agent: &str,
    timestamp: &str,
    task: &str,
    new_ver: u32,
    prev_action_ver: Option<u32>,
    counter_name: &str,
    counter_state_name: &str,
    action_state_name: &str,
    negated_literal: &str,
    action_name: &str,
) {
    let cp = label_prefix(counter_name);
    let p = label_prefix(action_name);
    eprintln!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    eprintln!("  (given {counter_name}-v{new_ver}-{task})");
    eprintln!(
        "  (normally r-{cp}state-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} state-{counter_state_name}-v{new_ver}-{task})"
    );
    if let Some(prev_ver) = prev_action_ver {
        eprintln!(
            "  (normally r-{cp}cancel-v{prev_ver}-{task} {counter_name}-v{new_ver}-{task} (not state-{action_state_name}-v{prev_ver}-{task}))"
        );
        eprintln!("  (prefer r-{cp}cancel-v{prev_ver}-{task} r-{p}state-v{prev_ver}-{task})");
    }
    eprintln!(
        "  (normally r-{cp}{counter_state_name}-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} (not {negated_literal}-{task}))"
    );
    if let Some(prev_ver) = prev_action_ver {
        eprintln!(
            "  (prefer r-{cp}{counter_state_name}-v{new_ver}-{task} r-{p}chain-v{prev_ver}-{task})"
        );
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_iso8601_duration_minutes() {
        let d = parse_iso8601_duration("PT30M").unwrap();
        assert_eq!(d.num_seconds(), 30 * 60);
    }

    #[test]
    fn test_parse_iso8601_duration_hours() {
        let d = parse_iso8601_duration("PT2H").unwrap();
        assert_eq!(d.num_seconds(), 2 * 3600);
    }

    #[test]
    fn test_parse_iso8601_duration_seconds() {
        let d = parse_iso8601_duration("PT90S").unwrap();
        assert_eq!(d.num_seconds(), 90);
    }

    #[test]
    fn test_parse_iso8601_duration_combined() {
        let d = parse_iso8601_duration("PT1H30M").unwrap();
        assert_eq!(d.num_seconds(), 3600 + 30 * 60);
    }

    #[test]
    fn test_parse_iso8601_duration_invalid_prefix() {
        assert!(parse_iso8601_duration("P30M").is_err());
        assert!(parse_iso8601_duration("30M").is_err());
    }

    #[test]
    fn test_parse_iso8601_duration_trailing_digits() {
        assert!(parse_iso8601_duration("PT30").is_err());
    }

    #[test]
    fn test_compute_lease_end() {
        let end = compute_lease_end("2026-02-20T10:00:00Z", Duration::seconds(30 * 60)).unwrap();
        assert_eq!(end, "2026-02-20T10:30:00Z");
    }

    #[test]
    fn test_compute_lease_end_hour() {
        let end = compute_lease_end("2026-02-20T23:30:00Z", Duration::seconds(3600)).unwrap();
        assert_eq!(end, "2026-02-21T00:30:00Z");
    }

    #[test]
    fn test_resolve_lease_ttl_default() {
        assert_eq!(resolve_lease_ttl(None, None), DEFAULT_LEASE_TTL);
    }

    #[test]
    fn test_resolve_lease_ttl_flag_overrides_default() {
        assert_eq!(resolve_lease_ttl(None, Some("PT15M")), "PT15M");
    }

    #[test]
    fn test_resolve_lease_ttl_meta_overrides_flag() {
        assert_eq!(resolve_lease_ttl(Some("PT5M"), Some("PT15M")), "PT5M");
    }

    #[test]
    fn test_resolve_lease_ttl_meta_overrides_default() {
        assert_eq!(resolve_lease_ttl(Some("PT1H"), None), "PT1H");
    }

    #[test]
    fn test_resolve_idle_timeout_default() {
        assert_eq!(resolve_idle_timeout(None, None), DEFAULT_IDLE_TIMEOUT);
    }

    #[test]
    fn test_resolve_idle_timeout_flag_overrides_default() {
        assert_eq!(resolve_idle_timeout(None, Some("PT10M")), "PT10M");
    }

    #[test]
    fn test_resolve_idle_timeout_meta_overrides_flag() {
        assert_eq!(resolve_idle_timeout(Some("PT3M"), Some("PT10M")), "PT3M");
    }

    #[test]
    fn test_resolve_idle_timeout_meta_overrides_default() {
        assert_eq!(resolve_idle_timeout(Some("PT15M"), None), "PT15M");
    }

    #[test]
    fn test_resolve_wall_clock_timeout_default() {
        assert_eq!(
            resolve_wall_clock_timeout(None, None),
            DEFAULT_WALL_CLOCK_TIMEOUT
        );
    }

    #[test]
    fn test_resolve_wall_clock_timeout_flag_overrides_default() {
        assert_eq!(resolve_wall_clock_timeout(None, Some("PT2H")), "PT2H");
    }

    #[test]
    fn test_resolve_wall_clock_timeout_meta_overrides_flag() {
        assert_eq!(
            resolve_wall_clock_timeout(Some("PT45M"), Some("PT2H")),
            "PT45M"
        );
    }

    #[test]
    fn test_resolve_wall_clock_timeout_meta_overrides_default() {
        assert_eq!(resolve_wall_clock_timeout(Some("PT90M"), None), "PT90M");
    }

    // -----------------------------------------------------------------------
    // Propagation rules tests
    // -----------------------------------------------------------------------

    #[test]
    fn test_extract_reverse_dependencies_linear_chain() {
        // auth (no deps) → impl (depends on auth) → api (depends on impl)
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given task-api)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-ready-api (and task-api completed-impl) ready-api)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let reverse = extract_reverse_dependencies(&theory);

        // auth is depended on by impl
        assert_eq!(reverse.get("auth").unwrap(), &vec!["impl".to_string()]);
        // impl is depended on by api
        assert_eq!(reverse.get("impl").unwrap(), &vec!["api".to_string()]);
        // api has no dependents
        assert!(reverse.get("api").is_none());
    }

    #[test]
    fn test_extract_reverse_dependencies_diamond() {
        // setup → [frontend, backend] → deploy
        let spl = r#"
            (given task-setup)
            (given task-frontend)
            (given task-backend)
            (given task-deploy)
            (given no-deps-setup)
            (normally r-ready-setup (and task-setup no-deps-setup) ready-setup)
            (normally r-ready-frontend (and task-frontend completed-setup) ready-frontend)
            (normally r-ready-backend (and task-backend completed-setup) ready-backend)
            (normally r-ready-deploy (and task-deploy completed-frontend completed-backend) ready-deploy)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let reverse = extract_reverse_dependencies(&theory);

        let mut setup_deps = reverse.get("setup").unwrap().clone();
        setup_deps.sort();
        assert_eq!(setup_deps, vec!["backend", "frontend"]);

        assert_eq!(
            reverse.get("frontend").unwrap(),
            &vec!["deploy".to_string()]
        );
        assert_eq!(reverse.get("backend").unwrap(), &vec!["deploy".to_string()]);
    }

    #[test]
    fn test_extract_reverse_dependencies_no_deps() {
        let spl = r#"
            (given task-auth)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let reverse = extract_reverse_dependencies(&theory);
        assert!(reverse.is_empty());
    }

    #[test]
    fn test_generate_propagation_rules_basic() {
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let result = generate_propagation_rules(&theory, "auth", 1, Format::Spl);

        // Should contain rules for impl (which depends on auth)
        assert!(result.contains("r-propagate-impl-from-auth-failed"));
        assert!(result.contains("failed-auth"));
        assert!(result.contains("upstream-blocked-impl"));

        assert!(result.contains("r-propagate-impl-from-auth-permanently-failed"));
        assert!(result.contains("permanently-failed-auth"));

        assert!(result.contains("r-propagate-impl-from-auth-stale-v1"));
        assert!(result.contains("stale-v1-auth"));

        assert!(result.contains("r-propagate-impl-from-auth-timeout-v1"));
        assert!(result.contains("timeout-v1-auth"));

        assert!(result.contains("r-propagate-impl-from-auth-blocked"));
        assert!(result.contains("upstream-blocked-auth"));
    }

    #[test]
    fn test_generate_propagation_rules_no_dependents() {
        let spl = r#"
            (given task-auth)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let result = generate_propagation_rules(&theory, "auth", 1, Format::Spl);
        assert!(result.is_empty());
    }

    #[test]
    fn test_generate_propagation_rules_version_in_stale_timeout() {
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();

        // Version 3 claim
        let result = generate_propagation_rules(&theory, "auth", 3, Format::Spl);
        assert!(result.contains("stale-v3-auth"));
        assert!(result.contains("timeout-v3-auth"));
        assert!(!result.contains("stale-v1-auth"));
        assert!(!result.contains("timeout-v1-auth"));
    }

    #[test]
    fn test_generate_propagation_rules_transitive_chain() {
        // auth → impl → api: claiming auth should generate direct rules for impl
        // AND transitive rules for the impl→api edge
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given task-api)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-ready-api (and task-api completed-impl) ready-api)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();

        // Claiming auth: generates direct rules for impl AND transitive rules
        // that propagate upstream-blocked through the impl→api edge
        let auth_rules = generate_propagation_rules(&theory, "auth", 1, Format::Spl);
        assert!(auth_rules.contains("upstream-blocked-impl"));
        assert!(
            auth_rules.contains("upstream-blocked-api"),
            "auth rules must include transitive upstream-blocked-api"
        );
        assert!(
            auth_rules.contains("r-propagate-api-from-impl-blocked"),
            "auth rules must include transitive rule for impl→api edge"
        );

        // Claiming impl: also generates direct rules for api (including same
        // transitive rule label, which the reasoner deduplicates)
        let impl_rules = generate_propagation_rules(&theory, "impl", 1, Format::Spl);
        assert!(impl_rules.contains("upstream-blocked-api"));
        assert!(impl_rules.contains("r-propagate-api-from-impl-blocked"));
    }

    #[test]
    fn test_propagation_rules_end_to_end() {
        // Full end-to-end 3-level chain: auth → impl → api
        // Only auth is claimed — impl is never claimed. Verify that when auth
        // fails, BOTH impl and api become upstream-blocked via transitive rules.
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given task-api)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-ready-api (and task-api completed-impl) ready-api)

            ;; Rules generated when auth is claimed (direct dependents)
            (normally r-propagate-impl-from-auth-failed failed-auth upstream-blocked-impl)

            ;; Transitive rule generated when auth is claimed (impl→api edge)
            (normally r-propagate-api-from-impl-blocked upstream-blocked-impl upstream-blocked-api)

            ;; Auth fails
            (given failed-auth)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        // impl should be upstream-blocked (direct propagation from auth)
        assert!(is_concluded(&conclusions, "upstream-blocked-impl"));
        // api should be upstream-blocked (transitive: auth→impl→api)
        assert!(is_concluded(&conclusions, "upstream-blocked-api"));
        // auth should NOT be upstream-blocked
        assert!(!is_concluded(&conclusions, "upstream-blocked-auth"));
    }

    #[test]
    fn test_propagation_rules_stale_triggers_block() {
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)

            ;; Propagation rules for stale
            (normally r-propagate-impl-from-auth-stale-v1 stale-v1-auth upstream-blocked-impl)

            ;; Auth goes stale
            (given stale-v1-auth)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        assert!(is_concluded(&conclusions, "upstream-blocked-impl"));
    }

    #[test]
    fn test_transitive_propagation_generated_rules_end_to_end() {
        // Verify generate_propagation_rules output actually works in the reasoner
        // for a 3-level chain where only the root task is claimed.
        let base_spl = r#"
            (given task-auth)
            (given task-impl)
            (given task-api)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-ready-api (and task-api completed-impl) ready-api)
        "#;
        let theory = crate::plan::parse_spl_string(base_spl).unwrap();

        // Only auth is claimed — generate its propagation rules
        let prop_rules = generate_propagation_rules(&theory, "auth", 1, Format::Spl);

        // Combine base plan + generated rules + failure assertion
        let full_spl = format!("{base_spl}\n{prop_rules}\n(given failed-auth)\n");
        let full_theory = crate::plan::parse_spl_string(&full_spl).unwrap();
        let conclusions = spindle_core::reason(&full_theory).unwrap();

        assert!(is_concluded(&conclusions, "upstream-blocked-impl"));
        assert!(
            is_concluded(&conclusions, "upstream-blocked-api"),
            "api must be transitively upstream-blocked even though impl was never claimed"
        );
    }

    #[test]
    fn test_transitive_propagation_4_level_chain() {
        // 4-level chain: db → auth → impl → api
        // Only db is claimed. Verify all downstream tasks are blocked.
        let base_spl = r#"
            (given task-db)
            (given task-auth)
            (given task-impl)
            (given task-api)
            (given no-deps-db)
            (normally r-ready-db (and task-db no-deps-db) ready-db)
            (normally r-ready-auth (and task-auth completed-db) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-ready-api (and task-api completed-impl) ready-api)
        "#;
        let theory = crate::plan::parse_spl_string(base_spl).unwrap();

        let prop_rules = generate_propagation_rules(&theory, "db", 1, Format::Spl);

        // Verify transitive rules cover all 3 downstream edges
        assert!(prop_rules.contains("r-propagate-auth-from-db-failed"));
        assert!(prop_rules.contains("r-propagate-impl-from-auth-blocked"));
        assert!(prop_rules.contains("r-propagate-api-from-impl-blocked"));

        let full_spl = format!("{base_spl}\n{prop_rules}\n(given failed-db)\n");
        let full_theory = crate::plan::parse_spl_string(&full_spl).unwrap();
        let conclusions = spindle_core::reason(&full_theory).unwrap();

        assert!(is_concluded(&conclusions, "upstream-blocked-auth"));
        assert!(is_concluded(&conclusions, "upstream-blocked-impl"));
        assert!(
            is_concluded(&conclusions, "upstream-blocked-api"),
            "api must be transitively blocked through db→auth→impl→api chain"
        );
    }

    #[test]
    fn test_transitive_propagation_diamond() {
        // Diamond: setup → [frontend, backend] → deploy
        // Claiming setup should generate transitive rules for both paths to deploy.
        let base_spl = r#"
            (given task-setup)
            (given task-frontend)
            (given task-backend)
            (given task-deploy)
            (given no-deps-setup)
            (normally r-ready-setup (and task-setup no-deps-setup) ready-setup)
            (normally r-ready-frontend (and task-frontend completed-setup) ready-frontend)
            (normally r-ready-backend (and task-backend completed-setup) ready-backend)
            (normally r-ready-deploy (and task-deploy completed-frontend completed-backend) ready-deploy)
        "#;
        let theory = crate::plan::parse_spl_string(base_spl).unwrap();

        let prop_rules = generate_propagation_rules(&theory, "setup", 1, Format::Spl);

        // Direct: setup → frontend, setup → backend
        assert!(prop_rules.contains("r-propagate-frontend-from-setup-failed"));
        assert!(prop_rules.contains("r-propagate-backend-from-setup-failed"));
        // Transitive: frontend → deploy, backend → deploy
        assert!(prop_rules.contains("r-propagate-deploy-from-frontend-blocked"));
        assert!(prop_rules.contains("r-propagate-deploy-from-backend-blocked"));

        let full_spl = format!("{base_spl}\n{prop_rules}\n(given failed-setup)\n");
        let full_theory = crate::plan::parse_spl_string(&full_spl).unwrap();
        let conclusions = spindle_core::reason(&full_theory).unwrap();

        assert!(is_concluded(&conclusions, "upstream-blocked-frontend"));
        assert!(is_concluded(&conclusions, "upstream-blocked-backend"));
        assert!(
            is_concluded(&conclusions, "upstream-blocked-deploy"),
            "deploy must be blocked via transitive diamond propagation"
        );
    }

    #[test]
    fn test_upstream_blocked_excluded_from_next_actions() {
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given agent-coder-available)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (normally r-assign-auth (and ready-auth agent-coder-available) assign-to-auth-coder)
            (normally r-assign-impl (and ready-impl agent-coder-available) assign-to-impl-coder)

            ;; impl is ready (auth completed) but upstream-blocked
            (given completed-auth)
            (given upstream-blocked-impl)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let actions = task::extract_next_actions(&conclusions, &theory);
        // impl should be excluded because it's upstream-blocked
        assert!(
            !actions.iter().any(|a| a.task == "impl"),
            "upstream-blocked task should be excluded from next actions"
        );
    }

    #[test]
    fn test_is_task_repeatable_true() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-loop", "repeatable", "true");
        assert!(is_task_repeatable(&theory, "loop"));
    }

    #[test]
    fn test_is_task_repeatable_false() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-once", "repeatable", "false");
        assert!(!is_task_repeatable(&theory, "once"));
    }

    #[test]
    fn test_is_task_repeatable_missing() {
        let theory = spindle_core::theory::Theory::new();
        assert!(!is_task_repeatable(&theory, "nope"));
    }

    #[test]
    fn test_is_task_repeatable_case_insensitive() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-loop", "repeatable", "True");
        assert!(is_task_repeatable(&theory, "loop"));

        let mut theory2 = spindle_core::theory::Theory::new();
        theory2.add_meta_string("task-loop", "repeatable", "TRUE");
        assert!(is_task_repeatable(&theory2, "loop"));
    }

    #[test]
    fn test_is_auto_merge_default_true() {
        let theory = spindle_core::theory::Theory::new();
        assert!(is_auto_merge(&theory, "auth"));
    }

    #[test]
    fn test_is_auto_merge_false() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-auth", "auto-merge", "false");
        assert!(!is_auto_merge(&theory, "auth"));
    }

    #[test]
    fn test_is_auto_merge_true_explicit() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-auth", "auto-merge", "true");
        assert!(is_auto_merge(&theory, "auth"));
    }

    #[test]
    fn test_is_auto_merge_case_insensitive() {
        let mut theory = spindle_core::theory::Theory::new();
        theory.add_meta_string("task-auth", "auto-merge", "False");
        assert!(!is_auto_merge(&theory, "auth"));

        let mut theory2 = spindle_core::theory::Theory::new();
        theory2.add_meta_string("task-auth", "auto-merge", "FALSE");
        assert!(!is_auto_merge(&theory2, "auth"));
    }
}
