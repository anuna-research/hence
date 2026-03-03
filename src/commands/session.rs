// SPDX-License-Identifier: AGPL-3.0-or-later

//! Session commands: `hence session <name>` and `hence sessions`.

use crate::error::CliError;
use crate::plan;
use crate::session::{SessionStatus, SessionStore};
use crate::task;

/// Show a single session: load its plan, reason over it, display task states and session metadata.
///
/// Gracefully handles missing plan files by showing session metadata with a
/// warning instead of crashing.
pub fn run_show(name: &str, json: bool) -> Result<(), CliError> {
    let store = SessionStore::open()?;
    let session = store
        .get_by_name(name)?
        .ok_or_else(|| CliError::validation(format!("session not found: {name}")))?;

    // Try to load and reason over the stored plan path.
    // If the plan file is missing (e.g. temp files cleaned up), show metadata only.
    match plan::load_and_reason(&session.plan_path) {
        Ok(plan_result) => {
            let tasks = task::build_task_list(&plan_result.conclusions);
            if json {
                print_show_json(&session, &tasks)
            } else {
                print_show_human(&session, &tasks)
            }
        }
        Err(_) => {
            if json {
                print_show_json(&session, &[])
            } else {
                print_show_human_no_plan(&session)
            }
        }
    }
}

/// List all sessions with status, timestamps, and plan path.
pub fn run_list(json: bool) -> Result<(), CliError> {
    let store = SessionStore::open()?;
    let sessions = store.list()?;

    if json {
        print_list_json(&sessions)
    } else {
        print_list_human(&sessions)
    }
}

// ── Human-readable output ───────────────────────────────

fn print_show_human(
    session: &crate::session::Session,
    tasks: &[task::Task],
) -> Result<(), CliError> {
    println!("Session: {}", session.name);
    println!("  Status:   {}", status_str(session.status));
    println!("  Plan:     {}", session.plan_path);
    println!("  Hash:     {:.12}…", session.plan_hash);
    println!("  Created:  {}", session.created_at);
    println!("  Updated:  {}", session.updated_at);

    if tasks.is_empty() {
        println!("\n  No tasks found in plan.");
    } else {
        println!("\nTasks:");
        for t in tasks {
            let state_label = state_str(t.state);
            let agents = if t.assigned_to.is_empty() {
                String::new()
            } else {
                format!(" ({})", t.assigned_to.join(", "))
            };
            println!("  {:<24} {}{}", t.name, state_label, agents);
        }

        // Summary line
        let (done, total) = count_done(tasks);
        println!("\nProgress: {done}/{total} tasks completed");
    }

    Ok(())
}

fn print_show_human_no_plan(session: &crate::session::Session) -> Result<(), CliError> {
    println!("Session: {}", session.name);
    println!("  Status:   {}", status_str(session.status));
    println!("  Plan:     {}", session.plan_path);
    println!("  Hash:     {:.12}…", session.plan_hash);
    println!("  Created:  {}", session.created_at);
    println!("  Updated:  {}", session.updated_at);
    println!(
        "\n  Warning: plan file not found at {}\n  Task details unavailable.",
        session.plan_path
    );
    Ok(())
}

fn print_show_json(
    session: &crate::session::Session,
    tasks: &[task::Task],
) -> Result<(), CliError> {
    let task_entries: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "state": state_str(t.state),
                "assigned_to": t.assigned_to,
            })
        })
        .collect();

    let (done, total) = count_done(tasks);

    let output = serde_json::json!({
        "name": session.name,
        "status": status_str(session.status),
        "plan_path": session.plan_path,
        "plan_hash": session.plan_hash,
        "created_at": session.created_at,
        "updated_at": session.updated_at,
        "tasks": task_entries,
        "progress": {
            "completed": done,
            "total": total,
        },
    });

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn print_list_human(sessions: &[crate::session::Session]) -> Result<(), CliError> {
    if sessions.is_empty() {
        println!("No sessions found.");
        return Ok(());
    }

    println!("{:<20} {:<12} {:<24} PLAN", "NAME", "STATUS", "UPDATED");
    for s in sessions {
        println!(
            "{:<20} {:<12} {:<24} {}",
            s.name,
            status_str(s.status),
            s.updated_at,
            s.plan_path,
        );
    }

    Ok(())
}

fn print_list_json(sessions: &[crate::session::Session]) -> Result<(), CliError> {
    let entries: Vec<serde_json::Value> = sessions
        .iter()
        .map(|s| {
            serde_json::json!({
                "name": s.name,
                "status": status_str(s.status),
                "plan_path": s.plan_path,
                "plan_hash": s.plan_hash,
                "created_at": s.created_at,
                "updated_at": s.updated_at,
            })
        })
        .collect();

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!(entries))?
    );
    Ok(())
}

// ── Helpers ─────────────────────────────────────────────

fn status_str(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Active => "active",
        SessionStatus::Completed => "completed",
    }
}

fn state_str(state: task::TaskState) -> &'static str {
    match state {
        task::TaskState::Backlog => "backlog",
        task::TaskState::Ready => "ready",
        task::TaskState::InProgress => "in-progress",
        task::TaskState::Decomposed => "decomposed",
        task::TaskState::Blocked => "blocked",
        task::TaskState::UpstreamBlocked => "upstream-blocked",
        task::TaskState::Done => "done",
    }
}

fn count_done(tasks: &[task::Task]) -> (usize, usize) {
    let done = tasks
        .iter()
        .filter(|t| t.state == task::TaskState::Done)
        .count();
    (done, tasks.len())
}

// ── Tests ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::{Task, TaskState};

    #[test]
    fn status_str_values() {
        assert_eq!(status_str(SessionStatus::Active), "active");
        assert_eq!(status_str(SessionStatus::Completed), "completed");
    }

    #[test]
    fn state_str_values() {
        assert_eq!(state_str(TaskState::Backlog), "backlog");
        assert_eq!(state_str(TaskState::Ready), "ready");
        assert_eq!(state_str(TaskState::InProgress), "in-progress");
        assert_eq!(state_str(TaskState::Blocked), "blocked");
        assert_eq!(state_str(TaskState::Done), "done");
    }

    #[test]
    fn count_done_empty() {
        let tasks: Vec<Task> = vec![];
        assert_eq!(count_done(&tasks), (0, 0));
    }

    #[test]
    fn count_done_mixed() {
        let tasks = vec![
            Task {
                name: "a".into(),
                state: TaskState::Done,
                assigned_to: vec![],
                supervision: Default::default(),
            },
            Task {
                name: "b".into(),
                state: TaskState::Ready,
                assigned_to: vec![],
                supervision: Default::default(),
            },
            Task {
                name: "c".into(),
                state: TaskState::Done,
                assigned_to: vec![],
                supervision: Default::default(),
            },
            Task {
                name: "d".into(),
                state: TaskState::InProgress,
                assigned_to: vec![],
                supervision: Default::default(),
            },
        ];
        assert_eq!(count_done(&tasks), (2, 4));
    }
}
