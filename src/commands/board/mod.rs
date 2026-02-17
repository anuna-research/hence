// SPDX-License-Identifier: AGPL-3.0-or-later

//! Board command: kanban, tree, DAG, and JSON views of task state.

mod dag;
mod json;
mod kanban;
mod tree;

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::plan;
use crate::task::{self, Task, TaskState};

pub fn run(
    file: &str,
    json: bool,
    verbose: bool,
    tree: bool,
    dag: bool,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let mut tasks = task::build_task_list(&result.conclusions);

    // Filter by agent if specified
    if let Some(name) = agent {
        tasks.retain(|t| t.assigned_to.iter().any(|a| a == name));
    }

    if json {
        if tree || dag {
            return Err(CliError::new(
                "--tree/--dag flags are incompatible with --json output",
            ));
        }
        json::print(&tasks, agent)
    } else if dag {
        dag::print(file, &result.conclusions, &result.theory, &tasks)
    } else if tree {
        tree::print(file, &result.conclusions, &result.theory, &tasks)
    } else {
        kanban::print(&tasks, verbose, &result.conclusions, &result.theory)
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn summary(tasks: &[Task]) -> String {
    let mut counts = [0usize; 5];
    for t in tasks {
        match t.state {
            TaskState::Backlog => counts[0] += 1,
            TaskState::Ready => counts[1] += 1,
            TaskState::InProgress => counts[2] += 1,
            TaskState::Blocked => counts[3] += 1,
            TaskState::Done => counts[4] += 1,
        }
    }
    format!(
        "Tasks: {} backlog, {} ready, {} in-progress, {} blocked, {} done",
        counts[0], counts[1], counts[2], counts[3], counts[4]
    )
}

/// Extract task dependencies from the theory's rules.
/// A task depends on another if its readiness rule requires completed-X.
fn extract_dependencies(
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
) -> HashMap<String, Vec<String>> {
    let all_tasks: HashSet<String> = task::extract_task_names(conclusions).into_iter().collect();
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();

    // Scan rules for patterns like: body contains "completed-X" → head is "ready-Y"
    for rule in theory.rules() {
        for head_lit in rule.head.iter() {
            let head_name = head_lit.name();
            if let Some(target_task) = task::task_from_ready(head_name)
                && all_tasks.contains(&target_task)
            {
                let entry = deps.entry(target_task).or_default();
                for body_lit in rule.body.iter() {
                    let body_name = body_lit.name();
                    if let Some(dep_task) = task::task_from_completed(body_name)
                        && all_tasks.contains(&dep_task)
                        && !entry.contains(&dep_task)
                    {
                        entry.push(dep_task);
                    }
                }
            }
        }
    }

    // Sort deps alphabetically for deterministic output
    for v in deps.values_mut() {
        v.sort();
    }

    deps
}
