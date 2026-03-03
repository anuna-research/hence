// SPDX-License-Identifier: AGPL-3.0-or-later

//! Kanban (flat table) view of the task board.

use std::collections::HashMap;

use crate::error::CliError;
use crate::task::{PendingQuestion, Task, TaskState};

use super::{extract_dependencies, summary};

pub fn print(
    tasks: &[Task],
    verbose: bool,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    pending_questions: &[PendingQuestion],
) -> Result<(), CliError> {
    let col_width = 14;

    // Build map: task name → first question text (for WAITING column display)
    let question_for_task: HashMap<&str, &str> = pending_questions
        .iter()
        .filter_map(|q| q.for_task.as_deref().map(|t| (t, q.question.as_str())))
        .collect();

    // Categorize into columns — waiting tasks go to WAITING instead of their state bucket
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut blocked = Vec::new();
    let mut waiting = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        if t.supervision.waiting_for_human {
            waiting.push(t.name.clone());
        } else {
            let label = format_task_cell(t);
            match t.state {
                TaskState::Backlog => backlog.push(label),
                TaskState::Ready => ready.push(label),
                TaskState::InProgress => in_progress.push(label),
                TaskState::Blocked | TaskState::UpstreamBlocked => blocked.push(label),
                TaskState::Done => done.push(label),
            }
        }
    }

    // Sort columns alphabetically for deterministic output
    backlog.sort();
    ready.sort();
    in_progress.sort();
    blocked.sort();
    waiting.sort();
    done.sort();

    let tty = crate::tty::is_stdout_tty();
    let color = crate::color::use_color();

    // Box-drawing characters: Unicode for TTY, ASCII for pipes/redirects
    let (h, v, tl, tr, bl, br, tj, bj, lj, rj, cross) = if tty {
        ("─", "│", "┌", "┐", "└", "┘", "┬", "┴", "├", "┤", "┼")
    } else {
        ("-", "|", "+", "+", "+", "+", "+", "+", "+", "+", "+")
    };

    let bar = h.repeat(col_width);

    // Header (6 columns)
    println!("{tl}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tj}{bar}{tr}");
    println!(
        "{v}{}{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
        pad_colored("  BACKLOG", col_width, TaskState::Backlog, color),
        pad_colored("   READY", col_width, TaskState::Ready, color),
        pad_colored(" IN PROGRESS", col_width, TaskState::InProgress, color),
        pad_colored("  BLOCKED", col_width, TaskState::Blocked, color),
        pad_magenta("  WAITING", col_width, color),
        pad_colored("    DONE", col_width, TaskState::Done, color),
    );
    println!("{lj}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{cross}{bar}{rj}");

    // Rows
    let max_rows = [
        backlog.len(),
        ready.len(),
        in_progress.len(),
        blocked.len(),
        waiting.len(),
        done.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
    .max(1);

    for i in 0..max_rows {
        println!(
            "{v}{}{v}{}{v}{}{v}{}{v}{}{v}{}{v}",
            pad(backlog.get(i).map_or("", |s| s), col_width),
            pad(ready.get(i).map_or("", |s| s), col_width),
            pad(in_progress.get(i).map_or("", |s| s), col_width),
            pad(blocked.get(i).map_or("", |s| s), col_width),
            pad(waiting.get(i).map_or("", |s| s), col_width),
            pad(done.get(i).map_or("", |s| s), col_width),
        );
    }

    println!("{bl}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{bj}{bar}{br}");
    println!();
    println!("{}", summary(tasks, color));

    // Show WAITING details with question text (always, not just verbose)
    if !waiting.is_empty() {
        let arrow = if tty { "\u{2192}" } else { "->" };
        println!();
        println!("WAITING (questions for human):");
        for task_name in &waiting {
            if let Some(&question) = question_for_task.get(task_name.as_str()) {
                println!("  {task_name} {arrow} \"{question}\"");
            } else {
                println!("  {task_name} {arrow} (waiting for human)");
            }
        }
    }

    // Verbose: show backlog dependencies and assignments
    if verbose {
        let deps = extract_dependencies(conclusions, theory);
        let backlog_tasks: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.state == TaskState::Backlog && !t.supervision.waiting_for_human)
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

/// Pad a string and wrap with magenta color (for WAITING column header).
fn pad_magenta(s: &str, width: usize, color: bool) -> String {
    let padded = pad(s, width);
    crate::color::magenta(&padded, color)
}
