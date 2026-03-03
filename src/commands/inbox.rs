// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;
use crate::task::{self, PendingQuestion};

pub fn run(file: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let pending_questions = task::extract_pending_questions(&result.conclusions, &result.theory);

    let res = if json {
        print_json(&pending_questions)
    } else {
        print_human(&pending_questions)
    };

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}

fn print_human(questions: &[PendingQuestion]) -> Result<(), CliError> {
    if questions.is_empty() {
        println!("No pending questions");
        return Ok(());
    }

    let color = crate::color::use_color();
    let tty = crate::tty::is_stdout_tty();
    let arrow = if tty { "\u{2192}" } else { "->" };

    println!(
        "Pending questions ({}):",
        crate::color::bold(&questions.len().to_string(), color)
    );
    println!();

    for q in questions {
        let label = crate::color::yellow(&q.label, color);
        print!("  {label}");
        if let Some(ref task) = q.for_task {
            print!("  {arrow} {}", crate::color::cyan(task, color));
        }
        println!();
        if !q.question.is_empty() {
            println!(
                "    {}",
                crate::color::dim(&format!("\"{}\"", q.question), color)
            );
        }
    }

    Ok(())
}

fn print_json(questions: &[PendingQuestion]) -> Result<(), CliError> {
    let items: Vec<serde_json::Value> = questions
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
            if !q.context.is_empty() {
                obj["context"] = serde_json::json!(q.context);
            }
            obj
        })
        .collect();

    let output = serde_json::json!({
        "pending_questions": items
    });

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
