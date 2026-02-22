// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;
use crate::task;

pub fn run(file: &str, json: bool, agent: Option<&str>) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let actions = task::extract_next_actions(&result.conclusions, &result.theory);

    let filtered: Vec<_> = match agent {
        Some(name) => actions.into_iter().filter(|a| a.agent == name).collect(),
        None => actions,
    };

    let res = if json {
        print_json(&filtered, agent, file)
    } else {
        print_human(&filtered, agent, file)
    };

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}

fn print_human(
    actions: &[task::Assignment],
    agent: Option<&str>,
    file: &str,
) -> Result<(), CliError> {
    if let Some(name) = agent {
        println!("Next actions for {name}:");
    } else {
        println!("Next actions:");
    }

    if actions.is_empty() {
        println!("  (no actions available)");
    } else {
        for (i, a) in actions.iter().enumerate() {
            println!(
                "  {}. {} @{} \u{2014} hence task claim {} {} --agent {}",
                i + 1,
                a.task,
                a.agent,
                file,
                a.task,
                a.agent
            );
        }
    }

    Ok(())
}

fn print_json(
    actions: &[task::Assignment],
    agent: Option<&str>,
    file: &str,
) -> Result<(), CliError> {
    let structured: Vec<serde_json::Value> = actions
        .iter()
        .map(|a| {
            serde_json::json!({
                "task": a.task,
                "agent": a.agent,
                "literal": a.literal_name,
                "command": format!("hence task claim {} {} --agent {}", file, a.task, a.agent)
            })
        })
        .collect();

    let output = if let Some(name) = agent {
        serde_json::json!({
            "agent": name,
            "next_actions": structured
        })
    } else {
        serde_json::json!({
            "next_actions": structured
        })
    };

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
