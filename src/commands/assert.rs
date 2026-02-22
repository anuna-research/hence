// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle;
use crate::plan;

pub fn run(
    file: &str,
    spl_content: &str,
    agent: Option<&str>,
    _task: Option<&str>,
) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let timestamp = lifecycle::iso_timestamp();

    // Wrap content in claims block
    let wrapped = format!("\n(claims agent:{agent}\n  :at \"{timestamp}\"\n  {spl_content})\n");

    // Validate the wrapped content parses as valid SPL on its own
    plan::parse_spl_string(&wrapped).map_err(|_| {
        eprintln!("Error: Invalid SPL syntax in discovery.");
        eprintln!();
        eprintln!("Your input was:");
        eprintln!("  {spl_content}");
        CliError::parse("Invalid SPL syntax")
    })?;

    // Validation passed — append to plan (local or remote)
    lifecycle::append_to_plan(file, &wrapped)?;
    eprintln!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    eprintln!("  {spl_content}");

    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostAssert,
        &crate::hooks::HookContext {
            plan_file: file,
            task: _task.unwrap_or(""),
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
