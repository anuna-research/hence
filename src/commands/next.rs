// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;
use crate::task;

pub fn run(file: &str, json: bool, agent: Option<&str>) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let actions = task::extract_next_actions(&result.conclusions, &result.theory);

    let filtered: Vec<_> = match agent {
        Some(name) => actions
            .into_iter()
            .filter(|a| a.agent == name)
            .collect(),
        None => actions,
    };

    if json {
        print_json(&filtered, agent)
    } else {
        print_human(&filtered, agent)
    }
}

fn print_human(actions: &[task::Assignment], agent: Option<&str>) -> Result<(), CliError> {
    if let Some(name) = agent {
        println!("Next actions for {name}:");
    } else {
        println!("Next actions:");
    }

    if actions.is_empty() {
        println!("  (no actions available)");
    } else {
        for (i, a) in actions.iter().enumerate() {
            println!("  {}. {}", i + 1, a.literal_name);
        }
    }

    Ok(())
}

fn print_json(actions: &[task::Assignment], agent: Option<&str>) -> Result<(), CliError> {
    let action_names: Vec<&str> = actions.iter().map(|a| a.literal_name.as_str()).collect();

    let output = if let Some(name) = agent {
        serde_json::json!({
            "agent": name,
            "next_actions": action_names
        })
    } else {
        serde_json::json!({
            "next_actions": action_names
        })
    };

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
