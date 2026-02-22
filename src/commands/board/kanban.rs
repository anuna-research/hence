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

    // Sort columns alphabetically for deterministic output
    backlog.sort();
    ready.sort();
    in_progress.sort();
    blocked.sort();
    done.sort();

    let tty = crate::tty::is_stdout_tty();

    // Box-drawing characters: Unicode for TTY, ASCII for pipes/redirects
    let (h, v, tl, tr, bl, br, tj, bj, lj, rj, cross) = if tty {
        ("─", "│", "┌", "┐", "└", "┘", "┬", "┴", "├", "┤", "┼")
    } else {
        ("-", "|", "+", "+", "+", "+", "+", "+", "+", "+", "+")
    };

    let bar = h.repeat(col_width);

    // Header
    println!("{tl}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tr}");
    println!(
        "{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
        pad("  BACKLOG", col_width),
        pad("   READY", col_width),
        pad(" IN PROGRESS", col_width),
        pad("  BLOCKED", col_width),
        pad("    DONE", col_width),
    );
    println!("{lj}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{rj}");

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
            "{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
            pad(backlog.get(i).map_or("", |s| s), col_width),
            pad(ready.get(i).map_or("", |s| s), col_width),
            pad(in_progress.get(i).map_or("", |s| s), col_width),
            pad(blocked.get(i).map_or("", |s| s), col_width),
            pad(done.get(i).map_or("", |s| s), col_width),
        );
    }

    println!("{bl}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{br}");
    println!();
    println!("{}", summary(tasks));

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
