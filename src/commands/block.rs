// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle::{self, ActionKind};
use crate::plan;

pub fn run(file: &str, task_raw: &str, _reason: &str, agent: Option<&str>) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    // Prevent blocking a completed task
    let completed_literal = lifecycle::format_literal("completed", &task, fmt);
    if lifecycle::is_concluded(&result.conclusions, &completed_literal) {
        eprintln!("Error: Task '{task}' is already completed. Cannot block.");
        return Err(CliError::validation(format!(
            "Task '{task}' is completed, cannot block"
        )));
    }

    // Find block/unblock versions
    let versions = lifecycle::find_versions(&result.conclusions, "block", "unblock", &task, fmt);
    let new_ver = versions.max_ver + 1;

    // Already blocked?
    if versions.last_action == Some(ActionKind::Action) {
        eprintln!("Task '{task}' is already blocked (v{}).", versions.max_ver);
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Find most recent unblock version (if any)
    let prev_unblock_ver = versions.counter_versions.iter().max().copied();

    let timestamp = lifecycle::iso_timestamp();
    let content = lifecycle::generate_action_spl(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_unblock_ver,
        "block",
        "blocked",
        "unblocked",
        "unblock",
    );

    lifecycle::append_to_plan(file, &content)?;
    lifecycle::print_action_added(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_unblock_ver,
        "block",
        "blocked",
        "unblocked",
        "unblock",
    );

    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostBlock,
        &crate::hooks::HookContext {
            plan_file: file,
            task: &task,
            agent: &agent,
        },
    );

    let sync_status = crate::p2p::maybe_post_sync(file)?;

    eprintln!();
    let res = lifecycle::show_next(file, Some(&agent));

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}
