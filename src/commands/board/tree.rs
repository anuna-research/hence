// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tree view of task dependencies.

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::task::{Task, TaskState};

use super::{extract_dependencies, summary};

pub fn print(
    file: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    tasks: &[Task],
) -> Result<(), CliError> {
    println!(
        "Legend: \u{2713} done  \u{25cf} ready  \u{25b6} in-progress  \u{2717} blocked  \u{25cb} backlog"
    );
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
            let task_deps = deps.get(name).is_none_or(|d| d.is_empty());
            task_deps
                || deps
                    .get(name)
                    .is_none_or(|d| d.iter().all(|dep| completed.contains(dep.as_str())))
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
        let status = format_status_with_agent(status_map.get(task));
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
        Some(TaskState::Ready) => "\u{25cf}",
        Some(TaskState::InProgress) => "\u{25b6}",
        Some(TaskState::Blocked) => "\u{2717}",
        Some(TaskState::Backlog) | None => "\u{25cb}",
    }
}

fn format_status_with_agent(task: Option<&&Task>) -> String {
    let icon = format_status_icon(task);
    match task {
        Some(t) if !t.assigned_to.is_empty() && t.state != TaskState::Done => {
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
