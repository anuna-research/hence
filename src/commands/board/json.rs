// SPDX-License-Identifier: AGPL-3.0-or-later

//! JSON output for the board command.

use crate::error::CliError;
use crate::task::{Task, TaskState};

/// Build the JSON representation of the board (used by both print and external formatters).
pub fn build_json(tasks: &[Task], agent: Option<&str>) -> Result<serde_json::Value, CliError> {
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        match t.state {
            TaskState::Backlog => backlog.push(serde_json::json!(t.name)),
            TaskState::Ready => {
                if let Some(agent_name) = t.assigned_to.first() {
                    ready.push(serde_json::json!({"task": t.name, "assignee": agent_name}));
                } else {
                    ready.push(serde_json::json!({"task": t.name}));
                }
            }
            TaskState::InProgress => {
                if let Some(agent_name) = t.assigned_to.first() {
                    in_progress.push(serde_json::json!({"task": t.name, "assignee": agent_name}));
                } else {
                    in_progress.push(serde_json::json!({"task": t.name}));
                }
            }
            TaskState::Blocked | TaskState::UpstreamBlocked => blocked.push(serde_json::json!(t.name)),
            TaskState::Done => done.push(serde_json::json!(t.name)),
        }
    }

    let mut output = serde_json::json!({
        "backlog": backlog,
        "ready": ready,
        "in_progress": in_progress,
        "blocked": blocked,
        "done": done,
        "plan": serde_json::Value::Null,
    });
    if let Some(name) = agent {
        output["agent"] = serde_json::json!(name);
    }

    Ok(output)
}

pub fn print(tasks: &[Task], agent: Option<&str>) -> Result<(), CliError> {
    let output = build_json(tasks, agent)?;
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
