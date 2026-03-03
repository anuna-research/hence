// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;
use crate::task::{self, TaskState};

use spindle_core::theory::MetaValue;

/// Extract a string value from plan metadata by key.
fn meta_string(meta: &spindle_core::theory::Meta, key: &str) -> Option<String> {
    match meta.properties.get(key)? {
        MetaValue::String(s) => Some(s.clone()),
        MetaValue::List(items) => Some(items.join(", ")),
    }
}

pub fn run(file: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let tasks = task::build_task_list(&result.conclusions);

    let mut backlog = 0u32;
    let mut ready = 0u32;
    let mut in_progress = 0u32;
    let mut blocked = 0u32;
    let mut done = 0u32;

    for t in &tasks {
        match t.state {
            TaskState::Backlog => backlog += 1,
            TaskState::Ready => ready += 1,
            TaskState::InProgress => in_progress += 1,
            TaskState::Decomposed => {} // counted separately if needed
            TaskState::Blocked | TaskState::UpstreamBlocked => blocked += 1,
            TaskState::Done => done += 1,
        }
    }

    let total = tasks.len() as u32;

    // Extract plan metadata
    let plan_meta = result.theory.get_meta("plan");
    let title = plan_meta.and_then(|m| meta_string(m, "title"));
    let status = plan_meta.and_then(|m| meta_string(m, "status"));
    let created = plan_meta.and_then(|m| meta_string(m, "created"));

    // Count per-agent stats
    let mut agent_done: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut agent_in_progress: std::collections::HashMap<String, u32> =
        std::collections::HashMap::new();
    for t in &tasks {
        for agent in &t.assigned_to {
            if agent.is_empty() {
                continue;
            }
            match t.state {
                TaskState::Done => *agent_done.entry(agent.clone()).or_default() += 1,
                TaskState::InProgress => *agent_in_progress.entry(agent.clone()).or_default() += 1,
                _ => {}
            }
        }
    }

    if json {
        let output = serde_json::json!({
            "title": title,
            "status": status,
            "created": created,
            "tasks": {
                "total": total,
                "backlog": backlog,
                "ready": ready,
                "in_progress": in_progress,
                "blocked": blocked,
                "done": done,
            },
            "progress_pct": if total > 0 { (done as f64 / total as f64 * 100.0).round() as u32 } else { 0 },
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        // Plan info
        if let Some(t) = &title {
            println!("Plan: {t}");
        }
        if let Some(s) = &status {
            println!("Status: {s}");
        }
        if let Some(c) = &created {
            println!("Created: {c}");
        }
        println!();

        // Progress
        let pct = if total > 0 { done * 100 / total } else { 0 };
        println!("Progress: {done}/{total} tasks done ({pct}%)");
        println!(
            "  Backlog: {backlog} | Ready: {ready} | In Progress: {in_progress} | Blocked: {blocked} | Done: {done}"
        );

        // Agent stats
        let mut all_agents: std::collections::HashSet<&String> = std::collections::HashSet::new();
        for a in agent_done.keys() {
            all_agents.insert(a);
        }
        for a in agent_in_progress.keys() {
            all_agents.insert(a);
        }

        if !all_agents.is_empty() {
            println!();
            println!("Agents:");
            let mut agents: Vec<&&String> = all_agents.iter().collect();
            agents.sort();
            for agent in agents {
                let d = agent_done.get(*agent).copied().unwrap_or(0);
                let ip = agent_in_progress.get(*agent).copied().unwrap_or(0);
                let mut parts = Vec::new();
                if d > 0 {
                    parts.push(format!("{d} done"));
                }
                if ip > 0 {
                    parts.push(format!("{ip} in-progress"));
                }
                println!("  {}: {}", agent, parts.join(", "));
            }
        }
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}
