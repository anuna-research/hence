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
    format: Option<&str>,
) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason_with_options(file, plan::now_options())?;
    let mut tasks = task::build_task_list_with_supervision(&result.conclusions, &result.theory);

    // Filter by agent if specified
    if let Some(name) = agent {
        tasks.retain(|t| t.assigned_to.iter().any(|a| a == name));
    }

    // External formatter plugin: hence-board-{format}
    let res = if let Some(fmt_name) = format {
        // Built-in formats take precedence
        match fmt_name {
            "json" => json::print(&tasks, agent),
            "kanban" => kanban::print(&tasks, verbose, &result.conclusions, &result.theory),
            "tree" => tree::print(file, &result.conclusions, &result.theory, &tasks),
            "dag" => dag::print(file, &result.conclusions, &result.theory, &tasks),
            _ => run_external_formatter(fmt_name, &tasks, agent),
        }
    } else if json {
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
    };

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}

/// Run an external formatter plugin by piping board JSON to its stdin.
fn run_external_formatter(
    format: &str,
    tasks: &[Task],
    agent: Option<&str>,
) -> Result<(), CliError> {
    let bin_name = format!("hence-board-{format}");

    // Find the formatter in PATH
    let bin_path =
        crate::plugin::find_external_command(&format!("board-{format}")).ok_or_else(|| {
            CliError::new(format!(
                "Unknown board format: '{format}'. No '{bin_name}' found in PATH.\n\
                 Built-in formats: json, kanban, tree, dag"
            ))
        })?;

    // Generate JSON representation
    let json_data = json::build_json(tasks, agent)?;
    let json_str = serde_json::to_string_pretty(&json_data)?;

    // Pipe to formatter
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(&bin_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| CliError::new(format!("Failed to execute {}: {e}", bin_path.display())))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(json_str.as_bytes());
    }

    let status = child
        .wait()
        .map_err(|e| CliError::new(format!("Formatter '{format}' wait failed: {e}")))?;

    if !status.success() {
        return Err(CliError::new(format!(
            "Formatter '{format}' failed (exit {})",
            status.code().unwrap_or(-1)
        )));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn summary(tasks: &[Task], color: bool) -> String {
    let mut counts = [0usize; 6];
    for t in tasks {
        match t.state {
            TaskState::Backlog => counts[0] += 1,
            TaskState::Ready => counts[1] += 1,
            TaskState::InProgress => counts[2] += 1,
            TaskState::Decomposed => counts[3] += 1,
            TaskState::Blocked | TaskState::UpstreamBlocked => counts[4] += 1,
            TaskState::Done => counts[5] += 1,
        }
    }
    if counts[3] > 0 {
        format!(
            "Tasks: {} backlog, {} ready, {} in-progress, {} decomposed, {} blocked, {} done",
            crate::color::state(&counts[0].to_string(), TaskState::Backlog, color),
            crate::color::state(&counts[1].to_string(), TaskState::Ready, color),
            crate::color::state(&counts[2].to_string(), TaskState::InProgress, color),
            crate::color::state(&counts[3].to_string(), TaskState::Decomposed, color),
            crate::color::state(&counts[4].to_string(), TaskState::Blocked, color),
            crate::color::state(&counts[5].to_string(), TaskState::Done, color),
        )
    } else {
        format!(
            "Tasks: {} backlog, {} ready, {} in-progress, {} blocked, {} done",
            crate::color::state(&counts[0].to_string(), TaskState::Backlog, color),
            crate::color::state(&counts[1].to_string(), TaskState::Ready, color),
            crate::color::state(&counts[2].to_string(), TaskState::InProgress, color),
            crate::color::state(&counts[4].to_string(), TaskState::Blocked, color),
            crate::color::state(&counts[5].to_string(), TaskState::Done, color),
        )
    }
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
