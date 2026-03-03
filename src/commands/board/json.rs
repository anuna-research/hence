// SPDX-License-Identifier: AGPL-3.0-or-later

//! JSON output for the board command.

use crate::error::CliError;
use crate::task::{Task, TaskState};

/// Build supervision metadata JSON for a task (returns None if no supervision info).
fn build_supervision_json(t: &Task) -> Option<serde_json::Value> {
    let si = &t.supervision;
    if !si.has_info() && t.state != TaskState::UpstreamBlocked {
        return None;
    }

    let mut sup = serde_json::Map::new();

    if si.attempt_count > 0 {
        sup.insert("attempts".to_string(), serde_json::json!(si.attempt_count));
    }
    if let Some(max) = si.max_retries {
        sup.insert("max_retries".to_string(), serde_json::json!(max));
    }
    if !si.stale_versions.is_empty() {
        sup.insert(
            "stale_versions".to_string(),
            serde_json::json!(si.stale_versions),
        );
    }
    if !si.timeout_versions.is_empty() {
        sup.insert(
            "timeout_versions".to_string(),
            serde_json::json!(si.timeout_versions),
        );
    }
    if si.permanently_failed {
        sup.insert("permanently_failed".to_string(), serde_json::json!(true));
    }
    if si.failed {
        sup.insert("failed".to_string(), serde_json::json!(true));
    }
    if si.needs_review {
        sup.insert("needs_review".to_string(), serde_json::json!(true));
    }
    if let Some(conf) = si.confidence {
        sup.insert("confidence".to_string(), serde_json::json!(conf));
    }
    if si.lease_active {
        sup.insert("lease_active".to_string(), serde_json::json!(true));
    }
    if let Some(ref agent) = si.delegated_to {
        sup.insert("delegated_to".to_string(), serde_json::json!(agent));
    }
    if !si.blocking_reasons.is_empty() {
        let reasons: Vec<serde_json::Value> = si
            .blocking_reasons
            .iter()
            .map(|b| {
                serde_json::json!({
                    "dependency": b.dependency,
                    "reason": b.reason,
                })
            })
            .collect();
        sup.insert("blocked_by".to_string(), serde_json::json!(reasons));
    }

    if sup.is_empty() {
        None
    } else {
        Some(serde_json::Value::Object(sup))
    }
}

/// Build the JSON representation of the board (used by both print and external formatters).
pub fn build_json(tasks: &[Task], agent: Option<&str>) -> Result<serde_json::Value, CliError> {
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut decomposed = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        let mut obj = serde_json::json!({"task": t.name});

        // Add assignee if present
        if let Some(agent_name) = t.assigned_to.first() {
            obj["assignee"] = serde_json::json!(agent_name);
        }

        // Add supervision metadata if present
        if let Some(sup) = build_supervision_json(t) {
            obj["supervision"] = sup;
        }

        match t.state {
            TaskState::Backlog => backlog.push(obj),
            TaskState::Ready => ready.push(obj),
            TaskState::InProgress => in_progress.push(obj),
            TaskState::Decomposed => decomposed.push(obj),
            TaskState::Blocked => {
                obj["block_type"] = serde_json::json!("blocked");
                blocked.push(obj);
            }
            TaskState::UpstreamBlocked => {
                obj["block_type"] = serde_json::json!("upstream_blocked");
                blocked.push(obj);
            }
            TaskState::Done => done.push(obj),
        }
    }

    let mut output = serde_json::json!({
        "backlog": backlog,
        "ready": ready,
        "in_progress": in_progress,
        "decomposed": decomposed,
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
