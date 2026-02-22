// SPDX-License-Identifier: AGPL-3.0-or-later

//! Watch command — continuously monitor a plan for state changes and optionally
//! auto-spawn agents for ready tasks.
//!
//! Modes:
//! - **Watch-only** (default): poll and display task state transitions
//! - **Auto-spawn** (`--spawn`): detect ready+unclaimed tasks and invoke `spawn::run()`
//! - **Bounded** (`--max-tasks N`): exit after N spawns complete

use std::collections::HashMap;
use std::thread;
use std::time::Duration;

use crate::error::CliError;
use crate::events::{EventBuilder, EventSink};
use crate::lifecycle;
use crate::plan::{self, Format, PlanResult};

/// Run the watch loop.
#[allow(clippy::too_many_arguments)]
pub fn run(
    file: &str,
    spawn_mode: bool,
    agent_name: Option<&str>,
    cleanup: bool,
    max_tasks: Option<usize>,
    delay: u64,
    _pool: bool,
    dry_run: bool,
    json: bool,
    sink: &mut EventSink,
) -> Result<(), CliError> {
    let mut tasks_completed = 0usize;
    let mut cycle: u64 = 0;
    let mut known_states: HashMap<String, String> = HashMap::new();

    let eb = EventBuilder::new(
        file,
        None,
        agent_name.map(|s| s.to_string()),
    );

    // Emit watch_start event
    let max_tasks_u32 = max_tasks.map(|n| n as u32).unwrap_or(0);
    sink.emit(&eb.watch_start(delay, max_tasks_u32, spawn_mode))?;

    eprintln!("Watching plan: {file}");
    if spawn_mode {
        let agent_display = agent_name.unwrap_or("auto-detect");
        eprintln!("Auto-spawn mode: agent={agent_display}, cleanup={cleanup}");
    }

    loop {
        cycle += 1;
        sink.emit(&eb.cycle_start(cycle))?;

        // Pre-sync P2P plan before loading
        if let Ok(Some(status)) = crate::p2p::maybe_pre_sync(file) {
            crate::p2p::print_sync_status(&status);
        }

        // Load and reason
        let plan_result = match plan::load_and_reason(file) {
            Ok(pr) => pr,
            Err(e) => {
                eprintln!("Warning: failed to load plan: {e}");
                thread::sleep(Duration::from_secs(delay));
                continue;
            }
        };

        let fmt = plan_result.format;
        let tasks = lifecycle::available_tasks(&plan_result.conclusions, fmt);

        // Detect state changes
        for task in &tasks {
            let state = determine_task_state(&plan_result, task, fmt);
            let prev = known_states.get(task).cloned();

            if prev.as_deref() != Some(&state) {
                // Emit state_change event
                let prev_str = prev.as_deref().unwrap_or("unknown");
                sink.emit(&eb.state_change(task, prev_str, &state))?;

                if json {
                    let change = serde_json::json!({
                        "task": task,
                        "state": state,
                        "previous": prev,
                        "timestamp": lifecycle::iso_timestamp(),
                    });
                    println!("{change}");
                } else {
                    match prev {
                        Some(ref prev_state) => eprintln!("  {task}: {prev_state} -> {state}"),
                        None => eprintln!("  {task}: {state}"),
                    }
                }
                known_states.insert(task.clone(), state.clone());
            }
        }

        // Exit if all tasks have reached a terminal state (completed or failed).
        if !tasks.is_empty()
            && tasks.iter().all(|t| {
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            })
        {
            if json {
                let msg = serde_json::json!({
                    "event": "plan_complete",
                    "timestamp": lifecycle::iso_timestamp(),
                });
                println!("{msg}");
            } else {
                eprintln!("All tasks complete. Exiting.");
            }
            sink.emit(&eb.watch_complete(cycle, tasks_completed as u32))?;
            return Ok(());
        }

        // Auto-spawn if enabled
        if spawn_mode {
            // Find ready+unclaimed tasks
            for task in &tasks {
                let ready_lit = lifecycle::format_literal("ready", task, fmt);
                let claimed_lit = lifecycle::format_literal("claimed", task, fmt);
                let completed_lit = lifecycle::format_literal("completed", task, fmt);
                let failed_lit = lifecycle::format_literal("failed", task, fmt);

                if lifecycle::is_concluded(&plan_result.conclusions, &ready_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &claimed_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &completed_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &failed_lit)
                {
                    eprintln!("Spawning agent for task: {task}");

                    let mut spawn_sink = crate::events::EventSink::noop();
                    let spawn_ctx = crate::commands::spawn::SpawnContext {
                        file,
                        agent_name,
                        task_override: Some(task.as_str()),
                        cleanup,
                        no_merge: false,
                        show_prompt: false,
                        dry_run,
                        token_budget: None,
                        trust_plan_checks: false,
                        json: false,
                    };
                    let result = crate::commands::spawn::run(&spawn_ctx, &mut spawn_sink);

                    match result {
                        Ok(()) => {
                            eprintln!("Task '{task}' spawn completed successfully");
                            tasks_completed += 1;
                        }
                        Err(e) => {
                            eprintln!("Task '{task}' spawn failed: {e}");
                            tasks_completed += 1;
                        }
                    }

                    // Check if we've hit the max tasks limit
                    if let Some(max) = max_tasks
                        && tasks_completed >= max
                    {
                        eprintln!("Reached max tasks limit ({max}). Exiting.");
                        sink.emit(&eb.watch_complete(cycle, tasks_completed as u32))?;
                        return Ok(());
                    }

                    // Only spawn one task per loop iteration
                    break;
                }
            }
        }

        // Sleep before next poll
        thread::sleep(Duration::from_secs(delay));
    }
}

/// Determine the current state of a task based on conclusions.
fn determine_task_state(plan_result: &PlanResult, task: &str, fmt: Format) -> String {
    let completed_lit = lifecycle::format_literal("completed", task, fmt);
    let failed_lit = lifecycle::format_literal("failed", task, fmt);
    let claimed_lit = lifecycle::format_literal("claimed", task, fmt);
    let blocked_lit = lifecycle::format_literal("blocked", task, fmt);
    let ready_lit = lifecycle::format_literal("ready", task, fmt);

    if lifecycle::is_concluded(&plan_result.conclusions, &completed_lit) {
        "completed".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &failed_lit) {
        "failed".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &claimed_lit) {
        "in-progress".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &blocked_lit) {
        "blocked".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &ready_lit) {
        "ready".to_string()
    } else {
        "backlog".to_string()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use spindle_core::conclusion::Conclusion;
    use spindle_core::literal::Literal;
    use spindle_core::theory::Theory;

    /// Helper: build a positive, non-negated conclusion for a given literal name.
    fn positive_conclusion(name: &str) -> Conclusion {
        Conclusion::definitely_provable(Literal::simple(name))
    }

    fn make_plan_result(literals: &[&str]) -> PlanResult {
        let conclusions: Vec<Conclusion> =
            literals.iter().map(|n| positive_conclusion(n)).collect();
        PlanResult {
            theory: Theory::new(),
            conclusions,
            format: Format::Spl,
        }
    }

    #[test]
    fn test_determine_task_state_completed() {
        let pr = make_plan_result(&["task-auth", "ready-auth", "claimed-auth", "completed-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "completed");
    }

    #[test]
    fn test_determine_task_state_failed() {
        let pr = make_plan_result(&["task-auth", "ready-auth", "failed-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "failed");
    }

    #[test]
    fn test_determine_task_state_in_progress() {
        let pr = make_plan_result(&["task-auth", "ready-auth", "claimed-auth"]);
        assert_eq!(
            determine_task_state(&pr, "auth", Format::Spl),
            "in-progress"
        );
    }

    #[test]
    fn test_determine_task_state_blocked() {
        let pr = make_plan_result(&["task-auth", "blocked-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "blocked");
    }

    #[test]
    fn test_determine_task_state_ready() {
        let pr = make_plan_result(&["task-auth", "ready-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "ready");
    }

    #[test]
    fn test_determine_task_state_backlog() {
        let pr = make_plan_result(&["task-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "backlog");
    }

    #[test]
    fn test_all_terminal_detection() {
        // Simulate known_states after all tasks reach terminal states.
        let tasks = vec!["auth".to_string(), "api".to_string()];
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("auth".to_string(), "completed".to_string());
        known_states.insert("api".to_string(), "failed".to_string());

        let all_terminal = !tasks.is_empty()
            && tasks.iter().all(|t| {
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            });
        assert!(all_terminal);

        // One task still in progress — not terminal.
        known_states.insert("api".to_string(), "in-progress".to_string());
        let all_terminal = !tasks.is_empty()
            && tasks.iter().all(|t| {
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            });
        assert!(!all_terminal);
    }
}
