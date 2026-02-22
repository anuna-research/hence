// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle::{self, ActionKind};
use crate::plan;

pub fn run(file: &str, task_raw: &str, agent: Option<&str>) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    let blocked_literal = lifecycle::format_literal("blocked", &task, fmt);

    // Find block/unblock versions
    let versions = lifecycle::find_versions(&result.conclusions, "block", "unblock", &task, fmt);
    let new_ver = versions.max_ver + 1;

    // Already unblocked?
    if versions.last_action == Some(ActionKind::Counter) {
        eprintln!(
            "Task '{task}' is already unblocked (v{}).",
            versions.max_ver
        );
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Not blocked at all?
    if !lifecycle::is_concluded(&result.conclusions, &blocked_literal) && versions.max_ver == 0 {
        eprintln!("Task '{task}' is not currently blocked.");
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Find most recent block version (if any)
    let prev_block_ver = versions.action_versions.iter().max().copied();

    let timestamp = lifecycle::iso_timestamp();
    let content = lifecycle::generate_counter_spl(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_block_ver,
        "unblock",
        "unblocked",
        "blocked",
        "blocked",
        "block",
    );

    lifecycle::append_to_plan(file, &content)?;
    lifecycle::print_counter_added(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_block_ver,
        "unblock",
        "unblocked",
        "blocked",
        "blocked",
        "block",
    );

    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostUnblock,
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
