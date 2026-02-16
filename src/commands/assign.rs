// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;
use crate::task;

pub fn run(file: &str, json: bool, agent: Option<&str>) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let completed = task::extract_completed(&result.conclusions);
    let assignments = task::extract_parsed_assignments(&result.conclusions);
    let assignments = task::filter_completed(assignments, &completed);

    let filtered: Vec<_> = match agent {
        Some(name) => assignments
            .into_iter()
            .filter(|a| a.agent == name)
            .collect(),
        None => assignments,
    };

    if json {
        print_json(&filtered, agent)
    } else {
        print_human(&filtered, agent)
    }
}

fn print_human(assignments: &[task::Assignment], agent: Option<&str>) -> Result<(), CliError> {
    if let Some(name) = agent {
        println!("Assignments for {name}:");
    } else {
        println!("Agent assignments:");
    }

    if assignments.is_empty() {
        println!("  (no assignments)");
    } else {
        for a in assignments {
            println!("  +d {}", a.literal_name);
        }
    }

    Ok(())
}

fn print_json(assignments: &[task::Assignment], agent: Option<&str>) -> Result<(), CliError> {
    let names: Vec<&str> = assignments
        .iter()
        .map(|a| a.literal_name.as_str())
        .collect();

    let output = if let Some(name) = agent {
        serde_json::json!({
            "agent": name,
            "assignments": names
        })
    } else {
        serde_json::json!({
            "assignments": names
        })
    };

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
