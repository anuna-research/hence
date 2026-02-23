// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle::{self, ActionKind};
use crate::plan;

pub fn run(file: &str, task_raw: &str, agent: Option<&str>, force: bool) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    // Check task exists
    if !lifecycle::task_exists(&result.conclusions, &task, fmt) {
        let task_literal = lifecycle::format_literal("task", &task, fmt);
        eprintln!("Error: Task '{task}' not found in plan.");
        eprintln!("Expected fact: {task_literal}");
        eprintln!();
        eprintln!("Available tasks:");
        for t in lifecycle::available_tasks(&result.conclusions, fmt) {
            eprintln!("  task{}{t}", lifecycle::sep(fmt));
        }
        return Err(CliError::validation(format!("Task '{task}' not found")));
    }

    // Check task is ready (unless --force)
    let ready_literal = lifecycle::format_literal("ready", &task, fmt);
    if !force && !lifecycle::is_concluded(&result.conclusions, &ready_literal) {
        eprintln!("Error: Task '{task}' is not ready.");
        eprintln!("Use 'hence query why-not {ready_literal} {file}' to see why.");
        eprintln!("Use --force to claim anyway.");
        return Err(CliError::validation(format!("Task '{task}' is not ready")));
    }

    // Find claim/unclaim versions
    let versions = lifecycle::find_versions(&result.conclusions, "claim", "unclaim", &task, fmt);
    let new_ver = versions.max_ver + 1;

    // Already claimed?
    if versions.last_action == Some(ActionKind::Action) {
        eprintln!("Task '{task}' is already claimed (v{}).", versions.max_ver);
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Find most recent unclaim version (if any)
    let prev_unclaim_ver = versions.counter_versions.iter().max().copied();

    let timestamp = lifecycle::iso_timestamp();
    let content = lifecycle::generate_action_spl(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_unclaim_ver,
        "claim",
        "claimed",
        "unclaimed",
        "unclaim",
    );

    // Generate failure propagation rules for the claimed task's dependents
    let propagation_spl = lifecycle::generate_propagation_rules(
        &result.theory, &task, new_ver, fmt,
    );
    let combined = if propagation_spl.is_empty() {
        content
    } else {
        format!("{content}{propagation_spl}")
    };

    lifecycle::append_to_plan(file, &combined)?;
    lifecycle::print_action_added(
        &agent,
        &timestamp,
        &task,
        new_ver,
        prev_unclaim_ver,
        "claim",
        "claimed",
        "unclaimed",
        "unclaim",
    );

    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostClaim,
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
