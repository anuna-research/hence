// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle::{self, ActionKind};
use crate::plan;

pub fn run(file: &str, task_raw: &str, agent: Option<&str>) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    let claimed_literal = lifecycle::format_literal("claimed", &task, fmt);
    let completed_literal = lifecycle::format_literal("completed", &task, fmt);

    // Prevent unclaiming a completed task
    if lifecycle::is_concluded(&result.conclusions, &completed_literal) {
        eprintln!("Error: Task '{task}' is already completed. Cannot unclaim.");
        return Err(CliError::validation(format!(
            "Task '{task}' is completed, cannot unclaim"
        )));
    }

    // Find claim/unclaim versions
    let versions = lifecycle::find_versions(&result.conclusions, "claim", "unclaim", &task, fmt);
    let new_ver = versions.max_ver + 1;

    // Already unclaimed?
    if versions.last_action == Some(ActionKind::Counter) {
        eprintln!(
            "Task '{task}' is already unclaimed (v{}).",
            versions.max_ver
        );
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Not claimed at all?
    if !lifecycle::is_concluded(&result.conclusions, &claimed_literal) && versions.max_ver == 0 {
        eprintln!("Task '{task}' is not currently claimed.");
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Find most recent claim version (if any)
    let prev_claim_ver = versions.action_versions.iter().max().copied();

    let timestamp = lifecycle::iso_timestamp();
    let content = lifecycle::generate_counter_spl(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_claim_ver,
        "unclaim",
        "unclaimed",
        "claimed",
        "claimed",
        "claim",
    );

    lifecycle::append_to_plan(file, &content)?;
    lifecycle::print_counter_added(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_claim_ver,
        "unclaim",
        "unclaimed",
        "claimed",
        "claimed",
        "claim",
    );

    // Note: unclaim hooks not fired (unclaim is an undo, not a lifecycle event)

    let sync_status = crate::p2p::maybe_post_sync(file)?;

    eprintln!();
    let res = lifecycle::show_next(file, Some(&agent));

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}
