// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared utilities for task lifecycle commands (claim, unclaim, block, unblock, complete, assert).
//!
//! Key patterns:
//! - Chain cancellation: versioned facts with state intermediates to avoid the "weak teammate"
//!   problem in defeasible logic. E.g. claim-v1 → state-claimed-v1 → claimed, then
//!   unclaim-v2 cancels state-claimed-v1 via superiority.
//! - Claims wrapping: all mutations are wrapped in `(claims agent:NAME :at TIMESTAMP ...)`

use chrono::Utc;
use regex::Regex;
use spindle_core::conclusion::Conclusion;

use crate::plan::Format;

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

/// Format separator for the detected format.
pub fn sep(fmt: Format) -> &'static str {
    match fmt {
        Format::Spl => "-",
        Format::Dfl => "_",
    }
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

/// Append content to a plan (local file or remote hence.run URL).
///
/// For remote URLs, uses the hence.run API to append signed forms.
/// For local files, appends directly to the file.
pub fn append_to_plan(file_or_url: &str, content: &str) -> Result<(), crate::error::CliError> {
    let normalized = crate::plan::normalize_file_arg(file_or_url);
    let file_or_url = normalized.as_str();
    if crate::plan::is_remote_url(file_or_url) {
        use crate::commands::remote::client;
        let token = client::extract_token(file_or_url).ok_or_else(|| {
            crate::error::CliError::new(format!("Invalid hence.run URL: {file_or_url}"))
        })?;
        client::append_forms(&token, &[content.to_string()])?;
        Ok(())
    } else {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(file_or_url)
            .map_err(|e| {
                crate::error::CliError::new(format!("Failed to open {file_or_url}: {e}"))
            })?;
        file.write_all(content.as_bytes()).map_err(|e| {
            crate::error::CliError::new(format!("Failed to write to {file_or_url}: {e}"))
        })?;
        Ok(())
    }
}

/// Show next actions after a lifecycle mutation (calls next::run internally).
pub fn show_next(file: &str, agent: Option<&str>) -> Result<(), crate::error::CliError> {
    crate::commands::next::run(file, false, agent)
}

/// Require an agent name for mutation commands.
/// Returns error if no agent is specified via --agent flag or HENCE_AGENT env var.
pub fn require_agent(agent: Option<&str>) -> Result<String, crate::error::CliError> {
    match agent {
        Some(name) => Ok(name.to_string()),
        None => Err(crate::error::CliError::new(
            "--agent is required for mutations. Set HENCE_AGENT or pass --agent NAME.",
        )),
    }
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
    println!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    println!("  (given {action_name}-v{new_ver}-{task})");
    println!(
        "  (normally r-{p}state-v{new_ver}-{task} {action_name}-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task})"
    );
    println!(
        "  (normally r-{p}chain-v{new_ver}-{task} state-{state_name}-v{new_ver}-{task} {state_name}-{task})"
    );
    if let Some(prev_ver) = prev_counter_ver {
        println!(
            "  (normally r-{p}cancel-v{prev_ver}-{task} {action_name}-v{new_ver}-{task} (not state-{counter_state_name}-v{prev_ver}-{task}))"
        );
        println!("  (prefer r-{p}cancel-v{prev_ver}-{task} r-{cp}state-v{prev_ver}-{task})");
        println!(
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
    println!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    println!("  (given {counter_name}-v{new_ver}-{task})");
    println!(
        "  (normally r-{cp}state-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} state-{counter_state_name}-v{new_ver}-{task})"
    );
    if let Some(prev_ver) = prev_action_ver {
        println!(
            "  (normally r-{cp}cancel-v{prev_ver}-{task} {counter_name}-v{new_ver}-{task} (not state-{action_state_name}-v{prev_ver}-{task}))"
        );
        println!("  (prefer r-{cp}cancel-v{prev_ver}-{task} r-{p}state-v{prev_ver}-{task})");
    }
    println!(
        "  (normally r-{cp}{counter_state_name}-v{new_ver}-{task} {counter_name}-v{new_ver}-{task} (not {negated_literal}-{task}))"
    );
    if let Some(prev_ver) = prev_action_ver {
        println!(
            "  (prefer r-{cp}{counter_state_name}-v{new_ver}-{task} r-{p}chain-v{prev_ver}-{task})"
        );
    }
}
