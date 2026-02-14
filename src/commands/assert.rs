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
    let wrapped = format!(
        "\n(claims agent:{agent}\n  :at \"{timestamp}\"\n  {spl_content})\n"
    );

    // Validate by parsing original + new content together
    let original = std::fs::read_to_string(file)
        .map_err(|e| CliError::new(format!("Failed to read {file}: {e}")))?;
    let combined = format!("{original}{wrapped}");

    plan::parse_spl_string(&combined).map_err(|_| {
        eprintln!("Error: Invalid SPL syntax in discovery.");
        eprintln!();
        eprintln!("Your input was:");
        eprintln!("  {spl_content}");
        CliError::new("Invalid SPL syntax")
    })?;

    // Validation passed — append to file
    lifecycle::append_to_file(file, &wrapped)?;
    println!("Added: (claims agent:{agent} :at \"{timestamp}\" ...)");
    println!("  {spl_content}");
    println!();
    lifecycle::show_next(file, Some(agent))
}
