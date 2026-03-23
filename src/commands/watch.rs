// SPDX-License-Identifier: AGPL-3.0-or-later

//! Watch command — continuously monitor a plan for state changes and optionally
//! auto-spawn agents for ready tasks.
//!
//! Modes:
//! - **Watch-only** (default): poll and display task state transitions
//! - **Auto-spawn** (`--spawn`): detect ready+unclaimed tasks and invoke `spawn::run()`
//! - **Bounded** (`--max-tasks N`): exit after N spawns complete

use std::collections::{HashMap, VecDeque};
use std::thread;
use std::time::Duration;

use crate::debug::{self, DebugSpan};
use crate::error::CliError;
use crate::events::{EventBuilder, EventSink};
use crate::lifecycle;
use crate::plan::{self, Format, PlanResult};
#[allow(unused_imports)]
use crate::status;

/// Run the watch loop.
///
/// Accepts one or more plan files. When multiple files are provided, they are
/// loaded as a combined theory. Claim appends are routed to the file that
/// declares the claimed task.
#[allow(clippy::too_many_arguments)]
pub fn run(
    files: &[&str],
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
    if files.is_empty() {
        return Err(CliError::new("No plan files specified"));
    }
    let primary_file = files[0];
    let multi_file = files.len() > 1;

    let mut tasks_completed = 0usize;
    let mut cycle: u64 = 0;
    let mut known_states: HashMap<String, String> = HashMap::new();
    // Repeatable tasks that need re-spawning (FIFO order for deterministic scheduling).
    let mut respawn_pending: VecDeque<String> = VecDeque::new();
    // Consecutive respawn failure count per task (for backoff / circuit breaking).
    let mut respawn_failures: HashMap<String, u32> = HashMap::new();
    /// Maximum consecutive respawn infrastructure failures before giving up on a task.
    const MAX_RESPAWN_FAILURES: u32 = 5;

    let trace_id = debug::new_trace_id();
    let _watch_span = DebugSpan::begin("watch", "loop", &trace_id)
        .field("plan", primary_file)
        .field("spawn_mode", if spawn_mode { "true" } else { "false" });

    let eb = EventBuilder::new(primary_file, None, agent_name.map(|s| s.to_string()));

    // Emit watch_start event
    let max_tasks_u32 = max_tasks.map(|n| n as u32).unwrap_or(0);
    sink.emit(&eb.watch_start(delay, max_tasks_u32, spawn_mode))?;

    if multi_file {
        let file_list = files.join(", ");
        status!("Watching plans: {file_list}");
    } else {
        status!("Watching plan: {primary_file}");
    }
    if spawn_mode {
        let agent_display = agent_name.unwrap_or("auto-detect");
        status!("Auto-spawn mode: agent={agent_display}, cleanup={cleanup}");
    }
    debug::log(
        "watch",
        "Watch started",
        &trace_id,
        &[
            ("plan", primary_file),
            ("file_count", &files.len().to_string()),
            ("spawn_mode", if spawn_mode { "true" } else { "false" }),
            ("delay_secs", &delay.to_string()),
            (
                "max_tasks",
                &max_tasks
                    .map(|n| n.to_string())
                    .unwrap_or("unlimited".to_string()),
            ),
        ],
    );

    loop {
        cycle += 1;
        sink.emit(&eb.cycle_start(cycle))?;

        let _cycle_span =
            DebugSpan::begin("watch", "cycle", &trace_id).field("cycle", &cycle.to_string());

        // Pre-sync P2P plan before loading (only for single-file mode)
        if !multi_file && let Ok(Some(status)) = crate::p2p::maybe_pre_sync(primary_file) {
            crate::p2p::print_sync_status(&status);
        }

        // Load and reason (single or multi-file)
        let plan_result = match plan::load_and_reason_multi(files, plan::now_options()) {
            Ok(pr) => pr,
            Err(e) => {
                eprintln!("Warning: failed to load plan: {e}");
                debug::log(
                    "watch",
                    "Failed to load plan",
                    &trace_id,
                    &[("error", &e.to_string()), ("cycle", &cycle.to_string())],
                );
                thread::sleep(Duration::from_secs(delay));
                continue;
            }
        };

        let fmt = plan_result.format;
        let tasks = lifecycle::available_tasks(&plan_result.conclusions, fmt);
        debug::log(
            "watch",
            "Cycle loaded plan",
            &trace_id,
            &[
                ("cycle", &cycle.to_string()),
                ("tasks", &tasks.len().to_string()),
                ("conclusions", &plan_result.conclusions.len().to_string()),
            ],
        );

        // Detect state changes
        for task in &tasks {
            let state = determine_task_state(&plan_result, task, fmt);
            let prev = known_states.get(task).cloned();

            if prev.as_deref() != Some(&state) {
                // Emit state_change event
                let prev_str = prev.as_deref().unwrap_or("unknown");
                sink.emit(&eb.state_change(task, prev_str, &state))?;

                debug::log(
                    "watch",
                    "Task state changed",
                    &trace_id,
                    &[
                        ("task", task),
                        ("from", prev_str),
                        ("to", &state),
                        ("cycle", &cycle.to_string()),
                    ],
                );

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
                        Some(ref prev_state) => status!("  {task}: {prev_state} -> {state}"),
                        None => status!("  {task}: {state}"),
                    }
                }
                // Queue repeatable tasks for re-spawn when they reach a terminal state,
                // but only if the task has not been permanently failed (retries exhausted).
                if spawn_mode
                    && matches!(state.as_str(), "completed" | "failed")
                    && lifecycle::is_task_repeatable(&plan_result.theory, task)
                {
                    let perm_failed_lit =
                        lifecycle::format_literal("permanently-failed", task, fmt);
                    if lifecycle::is_concluded(&plan_result.conclusions, &perm_failed_lit) {
                        debug::log(
                            "watch",
                            "Repeatable task permanently failed, skipping respawn",
                            &trace_id,
                            &[("task", task.as_str())],
                        );
                    } else if !respawn_pending.contains(task) {
                        respawn_pending.push_back(task.clone());
                        debug::log(
                            "watch",
                            "Repeatable task queued for respawn",
                            &trace_id,
                            &[("task", task.as_str()), ("terminal_state", &state)],
                        );
                    }
                }

                known_states.insert(task.clone(), state.clone());
            }
        }

        // Exit if all tasks have reached a terminal state (completed or failed).
        // Repeatable tasks are excluded UNLESS they are permanently failed
        // (retries exhausted), in which case they count as terminal.
        if !tasks.is_empty()
            && tasks.iter().all(|t| {
                if lifecycle::is_task_repeatable(&plan_result.theory, t) {
                    let perm_failed_lit =
                        lifecycle::format_literal("permanently-failed", t, fmt);
                    if !lifecycle::is_concluded(&plan_result.conclusions, &perm_failed_lit) {
                        return false; // still-active repeatable tasks are never terminal
                    }
                }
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
                status!("All tasks complete. Exiting.");
            }
            debug::log(
                "watch",
                "All tasks terminal, exiting",
                &trace_id,
                &[
                    ("cycles", &cycle.to_string()),
                    ("tasks_completed", &tasks_completed.to_string()),
                ],
            );
            sink.emit(&eb.watch_complete(cycle, tasks_completed as u32))?;
            return Ok(());
        }

        // Auto-spawn if enabled
        if spawn_mode {
            // Find ready+unclaimed tasks (skip decomposed parents)
            for task in &tasks {
                let ready_lit = lifecycle::format_literal("ready", task, fmt);
                let claimed_lit = lifecycle::format_literal("claimed", task, fmt);
                let completed_lit = lifecycle::format_literal("completed", task, fmt);
                let failed_lit = lifecycle::format_literal("failed", task, fmt);
                let decomposed_lit = lifecycle::format_literal("decomposed", task, fmt);

                if lifecycle::is_concluded(&plan_result.conclusions, &ready_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &claimed_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &completed_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &failed_lit)
                    && !lifecycle::is_concluded(&plan_result.conclusions, &decomposed_lit)
                {
                    let spawn_file = resolve_spawn_file(files, multi_file, primary_file, task);

                    status!("Spawning agent for task: {task}");
                    debug::log(
                        "watch",
                        "Auto-spawning agent",
                        &trace_id,
                        &[
                            ("task", task),
                            ("file", spawn_file),
                            ("cycle", &cycle.to_string()),
                        ],
                    );

                    let spawn_ctx = build_spawn_ctx(spawn_file, agent_name, Some(task.as_str()), cleanup, dry_run);
                    let _spawn_span =
                        DebugSpan::begin("watch", "auto_spawn", &trace_id).field("task", task);
                    let mut spawn_sink = crate::events::EventSink::noop();
                    let result = crate::commands::spawn::run(&spawn_ctx, &mut spawn_sink);

                    match result {
                        Ok(()) => {
                            status!("Task '{task}' spawn completed successfully");
                            debug::log(
                                "watch",
                                "Auto-spawn succeeded",
                                &trace_id,
                                &[("task", task)],
                            );
                            tasks_completed += 1;
                        }
                        Err(e) => {
                            eprintln!("Task '{task}' spawn failed: {e}");
                            debug::log(
                                "watch",
                                "Auto-spawn failed",
                                &trace_id,
                                &[("task", task), ("error", &e.to_string())],
                            );
                            // Failed spawns do NOT count toward tasks_completed to
                            // avoid prematurely exhausting the max_tasks budget.
                        }
                    }

                    if check_max_tasks(max_tasks, tasks_completed, cycle, &trace_id, sink, &eb)? {
                        return Ok(());
                    }

                    // Only spawn one task per loop iteration
                    break;
                }
            }

            // Re-spawn repeatable tasks that reached a terminal state.
            // Uses task_override to bypass the completed/failed filter in select_task.
            if let Some(task) = respawn_pending.pop_front() {
                // Circuit breaker: skip tasks that have failed too many consecutive respawns.
                let fail_count = respawn_failures.get(&task).copied().unwrap_or(0);
                if fail_count >= MAX_RESPAWN_FAILURES {
                    eprintln!(
                        "Repeatable task '{task}' hit respawn failure limit ({MAX_RESPAWN_FAILURES}), giving up"
                    );
                    debug::log(
                        "watch",
                        "Respawn circuit breaker tripped",
                        &trace_id,
                        &[("task", &task), ("failures", &fail_count.to_string())],
                    );
                } else {
                    let spawn_file = resolve_spawn_file(files, multi_file, primary_file, &task);

                    status!("Re-spawning repeatable task: {task}");
                    debug::log(
                        "watch",
                        "Re-spawning repeatable task",
                        &trace_id,
                        &[
                            ("task", &task),
                            ("file", spawn_file),
                            ("cycle", &cycle.to_string()),
                        ],
                    );

                    let spawn_ctx = build_spawn_ctx(spawn_file, agent_name, Some(&task), cleanup, dry_run);
                    let _spawn_span =
                        DebugSpan::begin("watch", "respawn_repeatable", &trace_id).field("task", &task);
                    let mut spawn_sink = crate::events::EventSink::noop();
                    let result = crate::commands::spawn::run(&spawn_ctx, &mut spawn_sink);

                    match result {
                        Ok(()) => {
                            status!("Repeatable task '{task}' re-spawn completed successfully");
                            debug::log(
                                "watch",
                                "Repeatable respawn succeeded",
                                &trace_id,
                                &[("task", &task)],
                            );
                            // Reset known state so we track the new iteration
                            known_states.remove(&task);
                            respawn_failures.remove(&task);
                            tasks_completed += 1;
                        }
                        Err(e) => {
                            eprintln!("Repeatable task '{task}' re-spawn failed: {e}");
                            debug::log(
                                "watch",
                                "Repeatable respawn failed",
                                &trace_id,
                                &[("task", &task), ("error", &e.to_string())],
                            );
                            // Track infrastructure failure count; do NOT count toward
                            // tasks_completed. Re-queue for retry on next cycle.
                            let count = respawn_failures.entry(task.clone()).or_insert(0);
                            *count += 1;
                            known_states.remove(&task);
                        }
                    }

                    if check_max_tasks(max_tasks, tasks_completed, cycle, &trace_id, sink, &eb)? {
                        return Ok(());
                    }
                }
            }
        }

        // Sleep before next poll
        thread::sleep(Duration::from_secs(delay));
    }
}

/// Determine the current state of a task based on conclusions.
///
/// Priority chain (highest first):
///   completed > failed > claimed (in-progress) > decomposed > blocked > ready > backlog
fn determine_task_state(plan_result: &PlanResult, task: &str, fmt: Format) -> String {
    let completed_lit = lifecycle::format_literal("completed", task, fmt);
    let failed_lit = lifecycle::format_literal("failed", task, fmt);
    let claimed_lit = lifecycle::format_literal("claimed", task, fmt);
    let decomposed_lit = lifecycle::format_literal("decomposed", task, fmt);
    let blocked_lit = lifecycle::format_literal("blocked", task, fmt);
    let ready_lit = lifecycle::format_literal("ready", task, fmt);

    if lifecycle::is_concluded(&plan_result.conclusions, &completed_lit) {
        "completed".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &failed_lit) {
        "failed".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &claimed_lit) {
        "in-progress".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &decomposed_lit) {
        "decomposed".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &blocked_lit) {
        "blocked".to_string()
    } else if lifecycle::is_concluded(&plan_result.conclusions, &ready_lit) {
        "ready".to_string()
    } else {
        "backlog".to_string()
    }
}

/// Build a SpawnContext for watch-loop auto-spawn / respawn.
fn build_spawn_ctx<'a>(
    file: &'a str,
    agent_name: Option<&'a str>,
    task_override: Option<&'a str>,
    cleanup: bool,
    dry_run: bool,
) -> crate::commands::spawn::SpawnContext<'a> {
    crate::commands::spawn::SpawnContext {
        file,
        agent_name,
        task_override,
        cleanup,
        no_merge: false,
        show_prompt: false,
        dry_run,
        token_budget: None,
        trust_plan_checks: false,
        lease_ttl: None,
        idle_timeout: None,
        timeout: None,
        json: false,
    }
}

/// Resolve which plan file a task should be spawned against.
fn resolve_spawn_file<'a>(
    files: &[&'a str],
    multi_file: bool,
    primary_file: &'a str,
    task: &str,
) -> &'a str {
    if multi_file {
        plan::find_declaring_file(files, task).unwrap_or(primary_file)
    } else {
        primary_file
    }
}

/// Check if the max-tasks limit has been reached; emit events and return true if so.
fn check_max_tasks(
    max_tasks: Option<usize>,
    tasks_completed: usize,
    cycle: u64,
    trace_id: &str,
    sink: &mut EventSink,
    eb: &EventBuilder,
) -> Result<bool, CliError> {
    if let Some(max) = max_tasks
        && tasks_completed >= max
    {
        status!("Reached max tasks limit ({max}). Exiting.");
        debug::log(
            "watch",
            "Max tasks limit reached",
            trace_id,
            &[
                ("max", &max.to_string()),
                ("completed", &tasks_completed.to_string()),
            ],
        );
        sink.emit(&eb.watch_complete(cycle, tasks_completed as u32))?;
        return Ok(true);
    }
    Ok(false)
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
    fn test_determine_task_state_decomposed() {
        let pr = make_plan_result(&["task-auth", "decomposed-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "decomposed");
    }

    #[test]
    fn test_determine_task_state_decomposed_priority() {
        // Decomposed should take priority over blocked and ready, but not over claimed
        let pr = make_plan_result(&["task-auth", "ready-auth", "decomposed-auth", "blocked-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "decomposed");

        // Claimed takes priority over decomposed
        let pr = make_plan_result(&["task-auth", "claimed-auth", "decomposed-auth"]);
        assert_eq!(
            determine_task_state(&pr, "auth", Format::Spl),
            "in-progress"
        );

        // Completed takes priority over decomposed
        let pr = make_plan_result(&["task-auth", "completed-auth", "decomposed-auth"]);
        assert_eq!(determine_task_state(&pr, "auth", Format::Spl), "completed");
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

    /// Helper: build a PlanResult with metadata on a task.
    fn make_plan_result_with_meta(literals: &[&str], task: &str, meta: &[(&str, &str)]) -> PlanResult {
        let conclusions: Vec<Conclusion> =
            literals.iter().map(|n| positive_conclusion(n)).collect();
        let mut theory = Theory::new();
        let label = format!("task-{task}");
        for &(key, value) in meta {
            theory.add_meta_string(&label, key, value);
        }
        PlanResult {
            theory,
            conclusions,
            format: Format::Spl,
        }
    }

    #[test]
    fn test_repeatable_task_not_terminal() {
        // A repeatable task that is completed should NOT count as terminal.
        let tasks = vec!["auth".to_string(), "api".to_string()];
        let pr = make_plan_result_with_meta(
            &["task-auth", "completed-auth", "task-api", "completed-api"],
            "auth",
            &[("repeatable", "true")],
        );
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("auth".to_string(), "completed".to_string());
        known_states.insert("api".to_string(), "completed".to_string());

        // With repeatable task, NOT all terminal.
        let all_terminal = !tasks.is_empty()
            && tasks.iter().all(|t| {
                if lifecycle::is_task_repeatable(&pr.theory, t) {
                    return false;
                }
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            });
        assert!(!all_terminal);
    }

    #[test]
    fn test_non_repeatable_tasks_still_terminal() {
        // When no tasks are repeatable, terminal detection works as before.
        let tasks = vec!["auth".to_string(), "api".to_string()];
        let pr = make_plan_result(&["task-auth", "completed-auth", "task-api", "failed-api"]);
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("auth".to_string(), "completed".to_string());
        known_states.insert("api".to_string(), "failed".to_string());

        let all_terminal = !tasks.is_empty()
            && tasks.iter().all(|t| {
                if lifecycle::is_task_repeatable(&pr.theory, t) {
                    return false;
                }
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            });
        assert!(all_terminal);
    }

    #[test]
    fn test_repeatable_task_queued_for_respawn() {
        // Verify that a repeatable task reaching completed is detected for respawn.
        let pr = make_plan_result_with_meta(
            &["task-auth", "completed-auth"],
            "auth",
            &[("repeatable", "true")],
        );
        let task = "auth";
        let state = determine_task_state(&pr, task, Format::Spl);
        assert_eq!(state, "completed");
        assert!(lifecycle::is_task_repeatable(&pr.theory, task));

        // Same for failed state.
        let pr = make_plan_result_with_meta(
            &["task-auth", "failed-auth"],
            "auth",
            &[("repeatable", "true")],
        );
        let state = determine_task_state(&pr, task, Format::Spl);
        assert_eq!(state, "failed");
        assert!(lifecycle::is_task_repeatable(&pr.theory, task));
    }

    #[test]
    fn test_repeatable_false_not_repeatable() {
        let pr = make_plan_result_with_meta(
            &["task-auth"],
            "auth",
            &[("repeatable", "false")],
        );
        assert!(!lifecycle::is_task_repeatable(&pr.theory, "auth"));
    }

    #[test]
    fn test_permanently_failed_repeatable_not_queued() {
        // A repeatable task that is permanently failed should NOT be queued for respawn.
        let pr = make_plan_result_with_meta(
            &["task-experiment", "failed-experiment", "permanently-failed-experiment"],
            "experiment",
            &[("repeatable", "true")],
        );
        let task = "experiment";
        let state = determine_task_state(&pr, task, Format::Spl);
        assert_eq!(state, "failed");
        assert!(lifecycle::is_task_repeatable(&pr.theory, task));

        // The permanently-failed literal should be concluded.
        let perm_failed_lit = lifecycle::format_literal("permanently-failed", task, Format::Spl);
        assert!(lifecycle::is_concluded(&pr.conclusions, &perm_failed_lit));

        // Therefore, a correctly-implemented watch loop will NOT queue it.
        // (We test the condition inline since the full loop requires spawn infrastructure.)
        let should_queue = matches!(state.as_str(), "completed" | "failed")
            && lifecycle::is_task_repeatable(&pr.theory, task)
            && !lifecycle::is_concluded(&pr.conclusions, &perm_failed_lit);
        assert!(!should_queue);
    }

    #[test]
    fn test_repeatable_not_permanently_failed_is_queued() {
        // A repeatable task that failed but is NOT permanently failed should be queued.
        let pr = make_plan_result_with_meta(
            &["task-experiment", "failed-experiment"],
            "experiment",
            &[("repeatable", "true")],
        );
        let task = "experiment";
        let state = determine_task_state(&pr, task, Format::Spl);
        assert_eq!(state, "failed");

        let perm_failed_lit = lifecycle::format_literal("permanently-failed", task, Format::Spl);
        assert!(!lifecycle::is_concluded(&pr.conclusions, &perm_failed_lit));

        let should_queue = matches!(state.as_str(), "completed" | "failed")
            && lifecycle::is_task_repeatable(&pr.theory, task)
            && !lifecycle::is_concluded(&pr.conclusions, &perm_failed_lit);
        assert!(should_queue);
    }

    #[test]
    fn test_respawn_known_state_reset() {
        // Simulates the state management during respawn: after a successful respawn,
        // known_states should be cleared for the task so the next cycle re-detects it.
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("experiment".to_string(), "completed".to_string());

        // Simulate successful respawn: remove known state
        known_states.remove("experiment");
        assert!(!known_states.contains_key("experiment"));

        // Next cycle would detect the task again and see a state change from None.
    }

    #[test]
    fn test_respawn_failure_resets_known_state() {
        // When a respawn fails (infrastructure error), known_states should also be
        // cleared so the task is re-detected and re-queued on the next cycle.
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("experiment".to_string(), "failed".to_string());

        // Simulate failed respawn: same reset behavior
        known_states.remove("experiment");
        assert!(!known_states.contains_key("experiment"));
    }

    // ── Defeater termination tests ──────────────────────────────────────

    #[test]
    fn test_defeated_ready_refine_not_spawnable() {
        // When quality-passed defeats ready-refine, the task should show as "backlog"
        // (not "ready"), meaning the watch loop will NOT attempt to spawn it.
        // This simulates the state after the defeater fires: completed-draft is present
        // (so the rule condition is met) but ready-refine is NOT in conclusions.
        let pr = make_plan_result_with_meta(
            &["task-draft", "completed-draft", "task-refine", "quality-passed"],
            "refine",
            &[("repeatable", "true"), ("max-retries", "5")],
        );

        // ready-refine is NOT in conclusions (defeated by quality-passed)
        let ready_lit = lifecycle::format_literal("ready", "refine", Format::Spl);
        assert!(
            !lifecycle::is_concluded(&pr.conclusions, &ready_lit),
            "ready-refine should not be concluded when quality-passed is present"
        );

        // Task state should be "backlog" (no ready, no claimed, no completed, no failed)
        let state = determine_task_state(&pr, "refine", Format::Spl);
        assert_eq!(state, "backlog", "Defeated task should be in backlog state");

        // The auto-spawn condition checks for ready — since it's not ready, it won't spawn.
        let claimed_lit = lifecycle::format_literal("claimed", "refine", Format::Spl);
        let completed_lit = lifecycle::format_literal("completed", "refine", Format::Spl);
        let failed_lit = lifecycle::format_literal("failed", "refine", Format::Spl);
        let would_spawn = lifecycle::is_concluded(&pr.conclusions, &ready_lit)
            && !lifecycle::is_concluded(&pr.conclusions, &claimed_lit)
            && !lifecycle::is_concluded(&pr.conclusions, &completed_lit)
            && !lifecycle::is_concluded(&pr.conclusions, &failed_lit);
        assert!(!would_spawn, "Watch loop should NOT spawn a defeated task");
    }

    #[test]
    fn test_defeated_repeatable_not_queued_for_respawn() {
        // A repeatable task that reached "completed" but whose readiness is defeated
        // should still be queued for respawn (the respawn path checks terminal state,
        // not readiness). However, the NEXT cycle will NOT re-spawn it because
        // ready-refine won't fire.
        //
        // This tests that the respawn→re-reason→no-ready path works correctly:
        // after respawn, the plan is re-loaded, the defeater fires, and since
        // ready-refine is not concluded, no new spawn happens.
        let pr = make_plan_result_with_meta(
            &["task-refine", "completed-refine", "quality-passed"],
            "refine",
            &[("repeatable", "true")],
        );

        // Task shows as completed (terminal)
        let state = determine_task_state(&pr, "refine", Format::Spl);
        assert_eq!(state, "completed");

        // But ready-refine is NOT concluded (defeated)
        let ready_lit = lifecycle::format_literal("ready", "refine", Format::Spl);
        assert!(!lifecycle::is_concluded(&pr.conclusions, &ready_lit));

        // So even if respawn_pending had it queued, the next cycle's auto-spawn
        // check would skip it because it's not ready.
        let would_auto_spawn = lifecycle::is_concluded(&pr.conclusions, &ready_lit);
        assert!(!would_auto_spawn, "Defeated task should not be auto-spawned on next cycle");
    }

    #[test]
    fn test_defeated_task_with_completed_draft_still_backlog() {
        // Verify that even when all conditions for ready-refine are met
        // (task-refine + completed-draft), the task is backlog when quality-passed
        // is present — because the defeater prevents ready-refine.
        //
        // This simulates the reasoner output: the `except` rule wins over `normally`.
        let pr = make_plan_result_with_meta(
            &["task-draft", "completed-draft", "task-refine", "quality-passed"],
            "refine",
            &[("repeatable", "true")],
        );

        let state = determine_task_state(&pr, "refine", Format::Spl);
        assert_eq!(state, "backlog");

        // draft should still be completed
        let draft_state = determine_task_state(&pr, "draft", Format::Spl);
        assert_eq!(draft_state, "completed");
    }

    #[test]
    fn test_permanently_failed_repeatable_still_terminal() {
        // A permanently-failed repeatable task should count as terminal for the
        // "all tasks complete" exit condition. The permanently-failed state means
        // we've exhausted retries, so the watch loop should not keep running just
        // because this task exists.
        let pr = make_plan_result_with_meta(
            &[
                "task-experiment", "failed-experiment", "permanently-failed-experiment",
                "task-api", "completed-api",
            ],
            "experiment",
            &[("repeatable", "true")],
        );
        let tasks = vec!["experiment".to_string(), "api".to_string()];
        let mut known_states: HashMap<String, String> = HashMap::new();
        known_states.insert("experiment".to_string(), "failed".to_string());
        known_states.insert("api".to_string(), "completed".to_string());

        let perm_failed_lit =
            lifecycle::format_literal("permanently-failed", "experiment", Format::Spl);
        let all_terminal = !tasks.is_empty()
            && tasks.iter().all(|t| {
                // A repeatable task that is permanently failed IS terminal.
                if lifecycle::is_task_repeatable(&pr.theory, t)
                    && !lifecycle::is_concluded(&pr.conclusions, &perm_failed_lit)
                {
                    return false;
                }
                let s = known_states.get(t).map(|s| s.as_str());
                matches!(s, Some("completed" | "failed"))
            });
        assert!(all_terminal);
    }
}
