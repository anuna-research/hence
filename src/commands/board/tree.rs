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
    let tty = crate::tty::is_stdout_tty();
    let color = crate::color::use_color();
    let g = Glyphs::new(tty);

    println!(
        "Legend: {} done  {} ready  {} in-progress  {} decomposed  {} blocked  {} backlog",
        crate::color::state(g.done, TaskState::Done, color),
        crate::color::state(g.ready, TaskState::Ready, color),
        crate::color::state(g.in_progress, TaskState::InProgress, color),
        crate::color::state(g.decomposed, TaskState::Decomposed, color),
        crate::color::state(g.blocked, TaskState::Blocked, color),
        crate::color::state(g.backlog, TaskState::Backlog, color),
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
        let branch = if is_last { g.last_branch } else { g.mid_branch };
        let status = format_status_with_agent(status_map.get(task), &g, color);
        println!("{branch}{status} {task}");
        printed.insert(task);

        let child_prefix = if is_last { "    " } else { g.tree_cont };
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
                    &g,
                    color,
                );
            }
        }
    }

    println!();
    println!("{}", summary(tasks, color));

    Ok(())
}

/// Glyph set that switches between Unicode (TTY) and ASCII (pipe/redirect).
struct Glyphs {
    done: &'static str,
    ready: &'static str,
    in_progress: &'static str,
    decomposed: &'static str,
    blocked: &'static str,
    backlog: &'static str,
    mid_branch: &'static str,
    last_branch: &'static str,
    tree_cont: &'static str,
    see_above: &'static str,
}

impl Glyphs {
    fn new(tty: bool) -> Self {
        if tty {
            Self {
                done: "\u{2713}",                         // ✓
                ready: "\u{25cf}",                        // ●
                in_progress: "\u{25b6}",                  // ▶
                decomposed: "\u{25c6}",                   // ◆
                blocked: "\u{2717}",                      // ✗
                backlog: "\u{25cb}",                      // ○
                mid_branch: "\u{251c}\u{2500}\u{2500} ",  // ├──
                last_branch: "\u{2514}\u{2500}\u{2500} ", // └──
                tree_cont: "\u{2502}   ",                 // │
                see_above: "\u{2192} see above",          // → see above
            }
        } else {
            Self {
                done: "*",
                ready: "o",
                in_progress: ">",
                decomposed: "#",
                blocked: "x",
                backlog: "-",
                mid_branch: "|-- ",
                last_branch: "+-- ",
                tree_cont: "|   ",
                see_above: "-> see above",
            }
        }
    }

    fn status_icon(&self, task: Option<&&Task>) -> &'static str {
        match task.map(|t| t.state) {
            Some(TaskState::Done) => self.done,
            Some(TaskState::Ready) => self.ready,
            Some(TaskState::InProgress) => self.in_progress,
            Some(TaskState::Decomposed) => self.decomposed,
            Some(TaskState::Blocked) | Some(TaskState::UpstreamBlocked) => self.blocked,
            Some(TaskState::Backlog) | None => self.backlog,
        }
    }
}

fn format_status_with_agent(task: Option<&&Task>, g: &Glyphs, color: bool) -> String {
    let icon = g.status_icon(task);
    let task_state = task.map(|t| t.state).unwrap_or(TaskState::Backlog);
    let colored_icon = crate::color::state(icon, task_state, color);
    match task {
        Some(t) => {
            let mut parts = vec![colored_icon];

            // Agent assignment
            if !t.assigned_to.is_empty() && t.state != TaskState::Done {
                parts.push(format!("@{}", t.assigned_to[0]));
            }

            // Supervision annotations
            let si = &t.supervision;
            if si.permanently_failed {
                let total = si.attempt_count.max(1);
                parts.push(crate::color::dim(
                    &format!("(permanently failed, {total} attempts)"),
                    color,
                ));
            } else if si.failed {
                parts.push(crate::color::dim("(failed)", color));
            } else if si.needs_review {
                parts.push(crate::color::dim("(needs review)", color));
            }

            if si.attempt_count > 1
                && !si.permanently_failed
                && let Some(max) = si.max_retries
            {
                parts.push(crate::color::dim(
                    &format!("(attempt {}/{})", si.attempt_count, max + 1),
                    color,
                ));
            }

            if !si.blocking_reasons.is_empty() {
                let deps: Vec<&str> = si
                    .blocking_reasons
                    .iter()
                    .map(|b| b.dependency.as_str())
                    .collect();
                parts.push(crate::color::dim(
                    &format!("(blocked by: {})", deps.join(", ")),
                    color,
                ));
            }

            if si.lease_active {
                parts.push(crate::color::dim("(lease active)", color));
            }

            parts.join(" ")
        }
        _ => colored_icon,
    }
}

#[allow(clippy::too_many_arguments)]
fn print_subtree<'a>(
    task: &'a str,
    prefix: &str,
    is_last: bool,
    depth: usize,
    status_map: &HashMap<&str, &Task>,
    dependents: &HashMap<&'a str, Vec<&'a str>>,
    printed: &mut HashSet<&'a str>,
    g: &Glyphs,
    color: bool,
) {
    let branch = if is_last { g.last_branch } else { g.mid_branch };
    let status = format_status_with_agent(status_map.get(task), g, color);

    if printed.contains(task) {
        let icon = g.status_icon(status_map.get(task));
        let task_state = status_map
            .get(task)
            .map(|t| t.state)
            .unwrap_or(TaskState::Backlog);
        let colored_icon = crate::color::state(icon, task_state, color);
        println!("{prefix}{branch}{colored_icon} {task} ({})", g.see_above);
        return;
    }

    if depth >= 10 {
        println!("{prefix}{branch}... (max depth)");
        return;
    }

    printed.insert(task);
    println!("{prefix}{branch}{status} {task}");

    let child_prefix = format!("{prefix}{}", if is_last { "    " } else { g.tree_cont });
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
                g,
                color,
            );
        }
    }
}
