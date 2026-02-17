// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle::{self, ActionKind};
use crate::plan;

pub fn run(file: &str, task_raw: &str, _reason: &str, agent: Option<&str>) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let result = plan::load_and_reason(file)?;
    let fmt = result.format;
    let task = lifecycle::strip_task_prefix(task_raw, fmt);

    // Find block/unblock versions
    let versions = lifecycle::find_versions(&result.conclusions, "block", "unblock", &task, fmt);
    let new_ver = versions.max_ver + 1;

    // Already blocked?
    if versions.last_action == Some(ActionKind::Action) {
        println!("Task '{task}' is already blocked (v{}).", versions.max_ver);
        println!();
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

    lifecycle::append_to_file(file, &content)?;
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
    println!();
    lifecycle::show_next(file, Some(&agent))
}
