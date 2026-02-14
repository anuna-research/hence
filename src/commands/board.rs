// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::plan;
use crate::task::{self, Task, TaskState};

pub fn run(
    file: &str,
    json: bool,
    verbose: bool,
    tree: bool,
    _dag: bool,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let mut tasks = task::build_task_list(&result.conclusions);

    // Filter by agent if specified
    if let Some(name) = agent {
        tasks.retain(|t| t.assigned_to.iter().any(|a| a == name));
    }

    if json {
        print_json(&tasks, agent)
    } else if tree {
        print_tree(file, &result.conclusions, &result.theory, &tasks)
    } else {
        print_kanban(&tasks, verbose)
    }
}

// ---------------------------------------------------------------------------
// Summary line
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

// ---------------------------------------------------------------------------
// Kanban (flat) view
// ---------------------------------------------------------------------------

fn print_kanban(tasks: &[Task], _verbose: bool) -> Result<(), CliError> {
    let col_width = 14;

    // Categorize into columns
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        let label = format_task_cell(t);
        match t.state {
            TaskState::Backlog => backlog.push(label),
            TaskState::Ready => ready.push(label),
            TaskState::InProgress => in_progress.push(label),
            TaskState::Blocked => blocked.push(label),
            TaskState::Done => done.push(label),
        }
    }

    // Header
    println!("┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐");
    println!(
        "│{}│{}│{}│{}│{}│",
        pad("  BACKLOG", col_width),
        pad("   READY", col_width),
        pad(" IN PROGRESS", col_width),
        pad("  BLOCKED", col_width),
        pad("    DONE", col_width),
    );
    println!("├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤");

    // Rows
    let max_rows = [
        backlog.len(),
        ready.len(),
        in_progress.len(),
        blocked.len(),
        done.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
    .max(1);

    for i in 0..max_rows {
        println!(
            "│{}│{}│{}│{}│{}│",
            pad(backlog.get(i).map_or("", |s| s), col_width),
            pad(ready.get(i).map_or("", |s| s), col_width),
            pad(in_progress.get(i).map_or("", |s| s), col_width),
            pad(blocked.get(i).map_or("", |s| s), col_width),
            pad(done.get(i).map_or("", |s| s), col_width),
        );
    }

    println!("└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘");
    println!();
    println!("{}", summary(tasks));

    Ok(())
}

fn format_task_cell(t: &Task) -> String {
    if let Some(agent) = t.assigned_to.first() {
        format!("{} @{}", t.name, agent)
    } else {
        t.name.clone()
    }
}

fn pad(s: &str, width: usize) -> String {
    if s.len() > width {
        format!("{}..", &s[..width - 2])
    } else {
        format!("{:width$}", s, width = width)
    }
}

// ---------------------------------------------------------------------------
// Tree view
// ---------------------------------------------------------------------------

fn print_tree(
    file: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    tasks: &[Task],
) -> Result<(), CliError> {
    println!("Legend: \u{2713} done  \u{25cf} ready  \u{25b6} in-progress  \u{2717} blocked  \u{25cb} backlog");
    println!();

    // Build status map
    let status_map: HashMap<&str, &Task> = tasks.iter().map(|t| (t.name.as_str(), t)).collect();

    // Extract dependencies from the theory's rules
    let deps = extract_dependencies(conclusions, theory);

    // Build dependents map (inverse)
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for (task, task_deps) in &deps {
        for dep in task_deps {
            dependents.entry(dep.as_str()).or_default().push(task);
        }
    }

    // Root tasks: those with no uncompleted dependencies
    let all_task_names: Vec<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
    let completed: HashSet<&str> = tasks
        .iter()
        .filter(|t| t.state == TaskState::Done)
        .map(|t| t.name.as_str())
        .collect();

    let root_tasks: Vec<&str> = all_task_names
        .iter()
        .filter(|&&name| {
            let task_deps = deps.get(name).map_or(true, |d| d.is_empty());
            task_deps
                || deps
                    .get(name)
                    .map_or(true, |d| d.iter().all(|dep| completed.contains(dep.as_str())))
        })
        .copied()
        .collect();

    // Plan name from file path
    let plan_name = std::path::Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);

    println!("{plan_name}");

    let mut printed: HashSet<&str> = HashSet::new();
    let root_count = root_tasks.len();

    for (i, &task) in root_tasks.iter().enumerate() {
        let is_last = i == root_count - 1;
        let branch = if is_last { "└── " } else { "├── " };
        let status = format_status_icon(status_map.get(task));
        println!("{branch}{status} {task}");
        printed.insert(task);

        let child_prefix = if is_last { "    " } else { "│   " };
        if let Some(children) = dependents.get(task) {
            let child_count = children.len();
            for (j, &child) in children.iter().enumerate() {
                let child_is_last = j == child_count - 1;
                print_subtree(
                    child,
                    child_prefix,
                    child_is_last,
                    1,
                    &status_map,
                    &dependents,
                    &mut printed,
                );
            }
        }
    }

    println!();
    println!("{}", summary(tasks));

    Ok(())
}

fn format_status_icon(task: Option<&&Task>) -> &'static str {
    match task.map(|t| t.state) {
        Some(TaskState::Done) => "\u{2713}",
        Some(TaskState::Ready) => {
            // Check if has agent assignment
            if task.map_or(false, |t| !t.assigned_to.is_empty()) {
                // We can't embed the agent name in a static str, handle in caller
                "\u{25cf}"
            } else {
                "\u{25cf}"
            }
        }
        Some(TaskState::InProgress) => "\u{25b6}",
        Some(TaskState::Blocked) => "\u{2717}",
        Some(TaskState::Backlog) | None => "\u{25cb}",
    }
}

fn format_status_with_agent(task: Option<&&Task>) -> String {
    let icon = format_status_icon(task);
    match task {
        Some(t) if !t.assigned_to.is_empty() => {
            format!("{icon} @{}", t.assigned_to[0])
        }
        _ => icon.to_string(),
    }
}

fn print_subtree<'a>(
    task: &'a str,
    prefix: &str,
    is_last: bool,
    depth: usize,
    status_map: &HashMap<&str, &Task>,
    dependents: &HashMap<&'a str, Vec<&'a str>>,
    printed: &mut HashSet<&'a str>,
) {
    let branch = if is_last { "└── " } else { "├── " };
    let status = format_status_with_agent(status_map.get(task));

    if printed.contains(task) {
        let icon = format_status_icon(status_map.get(task));
        println!("{prefix}{branch}{icon} {task} (\u{2192} see above)");
        return;
    }

    if depth >= 10 {
        println!("{prefix}{branch}... (max depth)");
        return;
    }

    printed.insert(task);
    println!("{prefix}{branch}{status} {task}");

    let child_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
    if let Some(children) = dependents.get(task) {
        let child_count = children.len();
        for (j, &child) in children.iter().enumerate() {
            let child_is_last = j == child_count - 1;
            print_subtree(
                child,
                &child_prefix,
                child_is_last,
                depth + 1,
                status_map,
                dependents,
                printed,
            );
        }
    }
}

/// Extract task dependencies from the theory's rules.
/// A task depends on another if its readiness rule requires completed-X.
fn extract_dependencies(
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
) -> HashMap<String, Vec<String>> {
    let all_tasks: HashSet<String> = task::extract_task_names(conclusions)
        .into_iter()
        .collect();
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();

    // Scan rules for patterns like: body contains "completed-X" → head is "ready-Y"
    for rule in theory.rules() {
        for head_lit in rule.head.iter() {
            let head_name = head_lit.name();
            if let Some(target_task) = task::task_from_ready(head_name) {
                if all_tasks.contains(&target_task) {
                    let entry = deps.entry(target_task).or_default();
                    for body_lit in rule.body.iter() {
                        let body_name = body_lit.name();
                        if let Some(dep_task) = task::task_from_completed(body_name) {
                            if all_tasks.contains(&dep_task) && !entry.contains(&dep_task) {
                                entry.push(dep_task);
                            }
                        }
                    }
                }
            }
        }
    }

    deps
}

// ---------------------------------------------------------------------------
// JSON output
// ---------------------------------------------------------------------------

fn print_json(tasks: &[Task], agent: Option<&str>) -> Result<(), CliError> {
    let task_list: Vec<_> = tasks
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "state": match t.state {
                    TaskState::Backlog => "backlog",
                    TaskState::Ready => "ready",
                    TaskState::InProgress => "in-progress",
                    TaskState::Blocked => "blocked",
                    TaskState::Done => "done",
                },
                "assigned_to": t.assigned_to,
            })
        })
        .collect();

    let mut output = serde_json::json!({ "tasks": task_list });
    if let Some(name) = agent {
        output["agent"] = serde_json::json!(name);
    }

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
