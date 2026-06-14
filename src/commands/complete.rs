// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle;
use crate::plan;

pub fn run(file: &str, task_raw: &str, agent: Option<&str>) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    let task_literal = lifecycle::format_literal("task", &task, fmt);
    let completed_literal = lifecycle::format_literal("completed", &task, fmt);

    // Check if task exists
    if !lifecycle::task_exists(&result.conclusions, &task, fmt) {
        eprintln!("Error: Task '{task}' not found in plan.");
        eprintln!("Expected fact: {task_literal}");
        eprintln!();
        eprintln!("Available tasks:");
        for t in lifecycle::available_tasks(&result.conclusions, fmt) {
            eprintln!("  task{}{t}", lifecycle::sep(fmt));
        }
        return Err(CliError::validation(format!("Task '{task}' not found")));
    }

    // Check if already completed (idempotent)
    if lifecycle::is_concluded(&result.conclusions, &completed_literal) {
        eprintln!("Task '{task}' is already completed.");
        eprintln!();
        return lifecycle::show_next(file, Some(&agent));
    }

    // Append completion fact
    let timestamp = lifecycle::iso_timestamp();
    let content =
        format!("\n(claims agent:{agent}\n  :at \"{timestamp}\"\n  (given {completed_literal}))\n");

    lifecycle::append_to_plan(file, &content)?;
    eprintln!("Added: (claims agent:{agent} :at \"{timestamp}\" (given {completed_literal}))");

    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostComplete,
        &crate::hooks::HookContext {
            plan_file: file,
            task: &task,
            agent: &agent,
        },
    );

    // Check if all tasks are now completed → fire post-plan-complete hook
    let updated = plan::load_and_reason(file)?;
    let all_tasks = crate::task::extract_task_names(&updated.conclusions);
    let completed_tasks = crate::task::extract_completed(&updated.conclusions);
    if !all_tasks.is_empty() && all_tasks.iter().all(|t| completed_tasks.contains(t)) {
        eprintln!("All tasks completed — plan is done!");
        crate::hooks::run_hooks(
            crate::hooks::HookEvent::PostPlanComplete,
            &crate::hooks::HookContext {
                plan_file: file,
                task: &task,
                agent: &agent,
            },
        );
    }

    let sync_status = crate::p2p::maybe_post_sync(file)?;

    eprintln!();
    let res = lifecycle::show_next(file, Some(&agent));

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}
