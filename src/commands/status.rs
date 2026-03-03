// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;
use crate::plan;
use crate::task::{self, PendingQuestion, Task, TaskState};

pub fn run(
    file: &str,
    json: bool,
    _trust: bool,
    _at: Option<&str>,
    _policy: Option<&Path>,
    _agent: Option<&str>,
) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason_with_options(file, plan::now_options())?;
    let tasks = task::build_task_list_with_supervision(&result.conclusions, &result.theory);
    let pending_questions = task::extract_pending_questions(&result.conclusions, &result.theory);

    let res = if json {
        print_json(&result.conclusions, &tasks, &pending_questions)
    } else {
        print_human(&result.conclusions, &tasks, &pending_questions)
    };

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}

/// Format a literal name including negation prefix.
fn format_literal(c: &spindle_core::conclusion::Conclusion) -> String {
    let name = c.literal.name();
    if c.literal.negation {
        format!("~{name}")
    } else {
        name.to_string()
    }
}

fn print_human(
    conclusions: &[spindle_core::conclusion::Conclusion],
    tasks: &[Task],
    pending_questions: &[PendingQuestion],
) -> Result<(), CliError> {
    use spindle_core::conclusion::ConclusionType;

    // Task supervision summary (shown first when supervision info is present)
    let has_supervision = tasks.iter().any(|t| t.supervision.has_info());
    if has_supervision {
        print_supervision_summary(tasks);
        println!();
    }

    // Pending questions summary
    if !pending_questions.is_empty() {
        print_pending_questions(pending_questions);
        println!();
    }

    let mut definite = Vec::new();
    let mut defeasible = Vec::new();

    for c in conclusions {
        if !c.is_positive() {
            continue;
        }
        match c.conclusion_type {
            ConclusionType::DefinitelyProvable => definite.push(c),
            ConclusionType::DefeasiblyProvable => defeasible.push(c),
            _ => {}
        }
    }

    if !definite.is_empty() {
        println!("Definite conclusions:");
        for c in &definite {
            println!("  {} {}", c.conclusion_type.symbol(), format_literal(c));
        }
        println!();
    }
    if !defeasible.is_empty() {
        println!("Defeasible conclusions:");
        for c in &defeasible {
            println!("  {} {}", c.conclusion_type.symbol(), format_literal(c));
        }
    }

    Ok(())
}

fn print_pending_questions(questions: &[PendingQuestion]) {
    let color = crate::color::use_color();
    let tty = crate::tty::is_stdout_tty();
    let arrow = if tty { "\u{2192}" } else { "->" };

    println!("Pending questions:");

    for q in questions {
        let label = crate::color::yellow(&q.label, color);
        if let Some(ref task) = q.for_task {
            print!("  {label} {arrow} {task}");
        } else {
            print!("  {label}");
        }
        if !q.question.is_empty() {
            print!("  \"{}\"", q.question);
        }
        println!();
    }
}

fn print_supervision_summary(tasks: &[Task]) {
    let color = crate::color::use_color();
    let tty = crate::tty::is_stdout_tty();
    let arrow = if tty { "\u{2192}" } else { "->" };

    println!("Task supervision:");

    for t in tasks {
        let si = &t.supervision;
        if !si.has_info() && t.state != TaskState::UpstreamBlocked {
            continue;
        }

        let state_label = match t.state {
            TaskState::Done => "done",
            TaskState::InProgress => "in-progress",
            TaskState::Ready => "ready",
            TaskState::Blocked => "blocked",
            TaskState::UpstreamBlocked => "upstream-blocked",
            TaskState::Backlog => "backlog",
        };

        let colored_state = crate::color::state(state_label, t.state, color);
        print!("  {} {arrow} {colored_state}", t.name);

        // Supervision details
        let detail = si.detail_string();
        if !detail.is_empty() {
            print!("  ({detail})");
        }

        // Blocking reasons for upstream-blocked tasks
        if !si.blocking_reasons.is_empty() {
            let reasons: Vec<String> = si
                .blocking_reasons
                .iter()
                .map(|b| format!("{}: {}", b.dependency, b.reason))
                .collect();
            print!("  [blocked by: {}]", reasons.join("; "));
        }

        println!();
    }
}

fn print_json(
    conclusions: &[spindle_core::conclusion::Conclusion],
    tasks: &[Task],
    pending_questions: &[PendingQuestion],
) -> Result<(), CliError> {
    let definite: Vec<String> = conclusions
        .iter()
        .filter(|c| c.is_positive() && c.is_definite())
        .map(format_literal)
        .collect();

    let defeasible: Vec<String> = conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.is_definite())
        .map(format_literal)
        .collect();

    let task_json: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| {
            let mut obj = serde_json::json!({
                "name": t.name,
                "state": format!("{:?}", t.state).to_lowercase(),
            });

            let si = &t.supervision;
            if si.has_info() || t.state == TaskState::UpstreamBlocked {
                let mut sup = serde_json::Map::new();

                if si.attempt_count > 0 {
                    sup.insert("attempts".to_string(), serde_json::json!(si.attempt_count));
                }
                if let Some(max) = si.max_retries {
                    sup.insert("max_retries".to_string(), serde_json::json!(max));
                }
                if !si.stale_versions.is_empty() {
                    sup.insert(
                        "stale_versions".to_string(),
                        serde_json::json!(si.stale_versions),
                    );
                }
                if !si.timeout_versions.is_empty() {
                    sup.insert(
                        "timeout_versions".to_string(),
                        serde_json::json!(si.timeout_versions),
                    );
                }
                if si.permanently_failed {
                    sup.insert("permanently_failed".to_string(), serde_json::json!(true));
                }
                if si.failed {
                    sup.insert("failed".to_string(), serde_json::json!(true));
                }
                if si.needs_review {
                    sup.insert("needs_review".to_string(), serde_json::json!(true));
                }
                if let Some(conf) = si.confidence {
                    sup.insert("confidence".to_string(), serde_json::json!(conf));
                }
                if si.lease_active {
                    sup.insert("lease_active".to_string(), serde_json::json!(true));
                }
                if let Some(ref agent) = si.delegated_to {
                    sup.insert("delegated_to".to_string(), serde_json::json!(agent));
                }
                if si.waiting_for_human {
                    sup.insert("waiting_for_human".to_string(), serde_json::json!(true));
                }
                if !si.blocking_reasons.is_empty() {
                    let reasons: Vec<serde_json::Value> = si
                        .blocking_reasons
                        .iter()
                        .map(|b| {
                            serde_json::json!({
                                "dependency": b.dependency,
                                "reason": b.reason,
                            })
                        })
                        .collect();
                    sup.insert("blocked_by".to_string(), serde_json::json!(reasons));
                }

                obj["supervision"] = serde_json::Value::Object(sup);
            }

            obj
        })
        .collect();

    let pq_json: Vec<serde_json::Value> = pending_questions
        .iter()
        .map(|q| {
            let mut obj = serde_json::json!({
                "label": q.label,
                "ask_label": q.ask_label,
            });
            if !q.question.is_empty() {
                obj["question"] = serde_json::json!(q.question);
            }
            if let Some(ref task) = q.for_task {
                obj["for_task"] = serde_json::json!(task);
            }
            if !q.provides.is_empty() {
                obj["provides"] = serde_json::json!(q.provides);
            }
            obj
        })
        .collect();

    let output = serde_json::json!({
        "definite": definite,
        "defeasible": defeasible,
        "tasks": task_json,
        "pending_questions": pq_json,
    });

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
