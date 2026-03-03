// SPDX-License-Identifier: AGPL-3.0-or-later

//! Kanban (flat table) view of the task board.

use crate::error::CliError;
use crate::task::{Task, TaskState};

use super::{extract_dependencies, summary};

pub fn print(
    tasks: &[Task],
    verbose: bool,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
) -> Result<(), CliError> {
    let col_width = 14;

    // Categorize into columns
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut decomposed = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        let label = format_task_cell(t);
        match t.state {
            TaskState::Backlog => backlog.push(label),
            TaskState::Ready => ready.push(label),
            TaskState::InProgress => in_progress.push(label),
            TaskState::Decomposed => decomposed.push(label),
            TaskState::Blocked | TaskState::UpstreamBlocked => blocked.push(label),
            TaskState::Done => done.push(label),
        }
    }

    // Sort columns alphabetically for deterministic output
    backlog.sort();
    ready.sort();
    in_progress.sort();
    decomposed.sort();
    blocked.sort();
    done.sort();

    let tty = crate::tty::is_stdout_tty();
    let color = crate::color::use_color();

    // Box-drawing characters: Unicode for TTY, ASCII for pipes/redirects
    let (h, v, tl, tr, bl, br, tj, bj, lj, rj, cross) = if tty {
        ("─", "│", "┌", "┐", "└", "┘", "┬", "┴", "├", "┤", "┼")
    } else {
        ("-", "|", "+", "+", "+", "+", "+", "+", "+", "+", "+")
    };

    // Only show DECOMPOSED column if any tasks are decomposed
    let show_decomposed = !decomposed.is_empty();

    let bar = h.repeat(col_width);

    // Header
    if show_decomposed {
        println!("{tl}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tr}");
        println!(
            "{v}{}{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
            pad_colored("  BACKLOG", col_width, TaskState::Backlog, color),
            pad_colored("   READY", col_width, TaskState::Ready, color),
            pad_colored(" IN PROGRESS", col_width, TaskState::InProgress, color),
            pad_colored(" DECOMPOSED", col_width, TaskState::Decomposed, color),
            pad_colored("  BLOCKED", col_width, TaskState::Blocked, color),
            pad_colored("    DONE", col_width, TaskState::Done, color),
        );
        println!("{lj}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{rj}");
    } else {
        println!("{tl}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tr}");
        println!(
            "{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
            pad_colored("  BACKLOG", col_width, TaskState::Backlog, color),
            pad_colored("   READY", col_width, TaskState::Ready, color),
            pad_colored(" IN PROGRESS", col_width, TaskState::InProgress, color),
            pad_colored("  BLOCKED", col_width, TaskState::Blocked, color),
            pad_colored("    DONE", col_width, TaskState::Done, color),
        );
        println!("{lj}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{rj}");
    }

    // Rows
    let max_rows = [
        backlog.len(),
        ready.len(),
        in_progress.len(),
        decomposed.len(),
        blocked.len(),
        done.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
    .max(1);

    for i in 0..max_rows {
        if show_decomposed {
            println!(
                "{v}{}{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
                pad(backlog.get(i).map_or("", |s| s), col_width),
                pad(ready.get(i).map_or("", |s| s), col_width),
                pad(in_progress.get(i).map_or("", |s| s), col_width),
                pad(decomposed.get(i).map_or("", |s| s), col_width),
                pad(blocked.get(i).map_or("", |s| s), col_width),
                pad(done.get(i).map_or("", |s| s), col_width),
            );
        } else {
            println!(
                "{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
                pad(backlog.get(i).map_or("", |s| s), col_width),
                pad(ready.get(i).map_or("", |s| s), col_width),
                pad(in_progress.get(i).map_or("", |s| s), col_width),
                pad(blocked.get(i).map_or("", |s| s), col_width),
                pad(done.get(i).map_or("", |s| s), col_width),
            );
        }
    }

    if show_decomposed {
        println!("{bl}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{br}");
    } else {
        println!("{bl}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{br}");
    }
    println!();
    println!("{}", summary(tasks, color));

    // Verbose: show backlog dependencies and assignments
    if verbose {
        let deps = extract_dependencies(conclusions, theory);
        let backlog_tasks: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.state == TaskState::Backlog)
            .collect();

        if !backlog_tasks.is_empty() {
            println!();
            println!("BACKLOG (waiting on):");
            for t in &backlog_tasks {
                if let Some(task_deps) = deps.get(&t.name)
                    && !task_deps.is_empty()
                {
                    println!("  {} - needs: {}", t.name, task_deps.join(", "));
                }
            }
        }

        let assigned: Vec<&Task> = tasks
            .iter()
            .filter(|t| !t.assigned_to.is_empty() && t.state != TaskState::Done)
            .collect();
        if !assigned.is_empty() {
            let arrow = if tty { "\u{2192}" } else { "->" };
            println!();
            println!("ASSIGNMENTS:");
            for t in &assigned {
                for agent in &t.assigned_to {
                    println!("  {} {arrow} {}", t.name, agent);
                }
            }
        }

        // Supervision state for tasks with supervision info
        let supervised: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.supervision.has_info() || t.state == TaskState::UpstreamBlocked)
            .collect();
        if !supervised.is_empty() {
            let arrow = if tty { "\u{2192}" } else { "->" };
            println!();
            println!("SUPERVISION:");
            for t in &supervised {
                let detail = t.supervision.detail_string();
                if !detail.is_empty() {
                    println!("  {} {arrow} {detail}", t.name);
                }
                for b in &t.supervision.blocking_reasons {
                    println!(
                        "  {} {arrow} blocked by {} ({})",
                        t.name, b.dependency, b.reason
                    );
                }
            }
        }
    }

    Ok(())
}

/// Format a task for the kanban cell. Done tasks don't show agent.
fn format_task_cell(t: &Task) -> String {
    if t.state == TaskState::Done {
        t.name.clone()
    } else if let Some(agent) = t.assigned_to.first() {
        format!("{} @{}", t.name, agent)
    } else {
        t.name.clone()
    }
}

fn pad(s: &str, width: usize) -> String {
    if s.len() > width {
        format!("{}..", &s[..width - 2])
    } else {
        format!("{s:width$}")
    }
}

/// Pad a string and wrap with state color (color applied after padding so
/// ANSI codes don't affect width calculations).
fn pad_colored(s: &str, width: usize, task_state: TaskState, color: bool) -> String {
    let padded = pad(s, width);
    crate::color::state(&padded, task_state, color)
}
