// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::error::CliError;
use crate::headless::{HeadlessInvocation, invoke_headless};
use crate::plan;
use crate::providers::custom;
use crate::task::{self, PendingQuestion};
use spindle_core::theory::{Meta, MetaValue, Theory};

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

pub fn run_answer(
    file: &str,
    label: &str,
    answer_text: Option<&str>,
    yes: bool,
    json: bool,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;
    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    let result = plan::load_and_reason(file)?;
    let pending_questions = task::extract_pending_questions(&result.conclusions, &result.theory);
    let question =
        find_pending_question(&pending_questions, label).ok_or_else(|| not_pending_error(label))?;
    let effective_agent = normalize_agent(agent);
    let provider = resolve_transform_provider(effective_agent);

    if json {
        print_context_json(&result.theory, &question)?;
    } else {
        print_context_human(&result.theory, &question);
    }

    let initial_answer = answer_text.map(|s| s.to_string());
    let mut next_answer = initial_answer.clone();

    'answer_loop: loop {
        let answer = match next_answer.take() {
            Some(text) => text.trim().to_string(),
            None => prompt_line("Answer: ")?,
        };
        if answer.is_empty() {
            return Err(CliError::validation("Answer cannot be empty"));
        }

        let mut proposed =
            match propose_spl_with_transform(&result.theory, &question, &answer, provider)? {
                TransformOutcome::Proposal(spl) => spl,
                TransformOutcome::Clarify(msg) => {
                    if initial_answer.is_some() {
                        return Err(transform_error(format!(
                            "Transformer requested clarification: {msg}"
                        )));
                    }
                    eprintln!("Clarification needed: {msg}");
                    next_answer = Some(prompt_line("Answer: ")?);
                    continue 'answer_loop;
                }
            };

        if json {
            print_proposal_json(&question, &proposed)?;
        } else {
            println!();
            println!("Proposed SPL:");
            println!("{proposed}");
        }

        if yes {
            return assert_proposal(file, &question, &proposed, effective_agent);
        }

        loop {
            match prompt_action()? {
                ConfirmationAction::Yes => {
                    return assert_proposal(file, &question, &proposed, effective_agent);
                }
                ConfirmationAction::No => {
                    if initial_answer.is_some() {
                        return Err(CliError::silent(4));
                    }
                    next_answer = None;
                    continue 'answer_loop;
                }
                ConfirmationAction::Edit => {
                    let edited = edit_proposal(&proposed)?;
                    validate_proposed_spl(&result.theory, &question, &edited)?;
                    proposed = edited;
                    if json {
                        print_proposal_json(&question, &proposed)?;
                    } else {
                        println!();
                        println!("Edited SPL:");
                        println!("{proposed}");
                    }
                }
            }
        }
    }
}

enum TransformOutcome {
    Proposal(String),
    Clarify(String),
}

enum ConfirmationAction {
    Yes,
    No,
    Edit,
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
        let label = crate::color::yellow(&q.ask_label, color);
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

fn print_context_human(theory: &Theory, question: &PendingQuestion) {
    println!();
    println!("Question: {}", question.ask_label);
    if !question.question.is_empty() {
        println!("  {}", question.question);
    }

    if let Some(plan_meta) = theory.get_meta("plan") {
        if let Some(title) = meta_string(plan_meta, "title") {
            println!("Plan: {title}");
        }
        if let Some(desc) = meta_string(plan_meta, "description")
            && !desc.is_empty()
        {
            println!("  {desc}");
        }
    }

    if let Some(ref task) = question.for_task {
        let task_label = format!("task-{task}");
        println!("Task: {task_label}");
        if let Some(task_meta) = theory.get_meta(&task_label) {
            if let Some(desc) = meta_string(task_meta, "description") {
                println!("  {desc}");
            }
            if let Some(acc) = meta_string(task_meta, "acceptance")
                && !acc.is_empty()
            {
                println!("  Acceptance: {acc}");
            }
        }
    }

    if !question.context.is_empty() {
        println!("Note: {}", question.context);
    }

    if !question.provides.is_empty() {
        println!("Expected facts:");
        for fact in &question.provides {
            let ty = fact_type(theory, fact);
            let ty_name = fact_type_name(ty);
            let desc = theory
                .get_meta(fact)
                .and_then(|m| meta_string(m, "description"))
                .unwrap_or_default();
            if desc.is_empty() {
                println!("  - {} ({})", fact, ty_name);
            } else {
                println!("  - {} ({}): {}", fact, ty_name, desc);
            }
        }
    }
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

fn print_context_json(theory: &Theory, question: &PendingQuestion) -> Result<(), CliError> {
    let mut provides = Vec::new();
    for fact in &question.provides {
        let ty = fact_type(theory, fact);
        let ty_name = fact_type_name(ty);
        let desc = theory
            .get_meta(fact)
            .and_then(|m| meta_string(m, "description"))
            .unwrap_or_default();
        provides.push(serde_json::json!({
            "fact": fact,
            "type": ty_name,
            "description": desc,
        }));
    }

    let mut context = serde_json::json!({
        "ask_label": question.ask_label,
        "label": question.label,
        "question": question.question,
        "for_task": question.for_task,
        "note": question.context,
        "provides": provides,
    });

    if let Some(plan_meta) = theory.get_meta("plan") {
        context["plan"] = serde_json::json!({
            "title": meta_string(plan_meta, "title"),
            "description": meta_string(plan_meta, "description"),
        });
    }

    println!("{}", serde_json::to_string_pretty(&context)?);
    Ok(())
}

fn print_proposal_json(question: &PendingQuestion, proposed: &str) -> Result<(), CliError> {
    let obj = serde_json::json!({
        "ask_label": question.ask_label,
        "proposed_spl": proposed.lines().collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&obj)?);
    Ok(())
}

fn find_pending_question(questions: &[PendingQuestion], label: &str) -> Option<PendingQuestion> {
    let normalized = label.trim();
    let short = normalized.strip_prefix("ask-").unwrap_or(normalized);
    questions
        .iter()
        .find(|q| q.ask_label == normalized || q.label == normalized || q.label == short)
        .cloned()
}

fn not_pending_error(label: &str) -> CliError {
    CliError {
        message: format!("Question '{label}' is not currently pending"),
        code: crate::error::EXIT_PARSE,
    }
}

fn normalize_agent(agent: Option<&str>) -> Option<&str> {
    let candidate = agent?;
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn resolve_transform_provider(agent: Option<&str>) -> Option<&str> {
    let provider_id = agent?;
    custom::init_custom_providers();
    custom::get_provider(provider_id).map(|_| provider_id)
}

fn prompt_line(prompt: &str) -> Result<String, CliError> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim().to_string())
}

fn prompt_action() -> Result<ConfirmationAction, CliError> {
    loop {
        let choice = prompt_line("Assert these facts? [Y/n/edit]: ")?;
        match choice.trim().to_ascii_lowercase().as_str() {
            "" | "y" | "yes" => return Ok(ConfirmationAction::Yes),
            "n" | "no" => return Ok(ConfirmationAction::No),
            "e" | "edit" => return Ok(ConfirmationAction::Edit),
            _ => eprintln!("Please respond with 'y', 'n', or 'edit'."),
        }
    }
}

fn edit_proposal(current: &str) -> Result<String, CliError> {
    let editor_env = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_string());
    let mut parts = editor_env.split_whitespace();
    let editor_cmd = parts.next().unwrap_or("vi");
    let editor_args: Vec<String> = parts.map(|s| s.to_string()).collect();

    let edit_path = make_edit_path();
    std::fs::write(&edit_path, current)
        .map_err(|e| CliError::new(format!("Failed to create edit buffer: {e}")))?;

    let mut cmd = Command::new(editor_cmd);
    for arg in &editor_args {
        cmd.arg(arg);
    }
    let status = cmd
        .arg(&edit_path)
        .status()
        .map_err(|e| CliError::new(format!("Failed to launch editor '{editor_cmd}': {e}")))?;

    let edited = std::fs::read_to_string(&edit_path)
        .map_err(|e| CliError::new(format!("Failed to read edited buffer: {e}")))?;
    let _ = std::fs::remove_file(&edit_path);

    if !status.success() {
        return Err(CliError::new(format!(
            "Editor exited with status {}",
            status.code().unwrap_or(-1)
        )));
    }

    let trimmed = edited.trim();
    if trimmed.is_empty() {
        return Err(CliError::validation("Edited SPL cannot be empty"));
    }
    Ok(trimmed.to_string())
}

fn make_edit_path() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "hence-inbox-edit-{}-{nanos}.spl",
        std::process::id()
    ))
}

fn propose_spl(
    theory: &Theory,
    question: &PendingQuestion,
    answer_text: &str,
) -> Result<String, CliError> {
    let assignments = parse_key_values(answer_text);
    let single_fact_mode = question.provides.len() == 1;
    let mut lines = Vec::new();

    for fact in &question.provides {
        let raw_value = assignments
            .get(fact)
            .cloned()
            .or_else(|| {
                if single_fact_mode {
                    Some(answer_text.trim().to_string())
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                CliError::validation(format!(
                    "Could not map answer to required fact '{fact}'. \
                     Provide key=value pairs covering all expected facts."
                ))
            })?;

        let ty = fact_type(theory, fact);
        let rendered = render_given_fact(fact, &raw_value, ty)?;
        lines.push(rendered);
    }

    Ok(lines.join("\n"))
}

fn propose_spl_with_transform(
    theory: &Theory,
    question: &PendingQuestion,
    answer_text: &str,
    provider: Option<&str>,
) -> Result<TransformOutcome, CliError> {
    if let Some(provider_id) = provider {
        custom::init_custom_providers();
        custom::get_provider(provider_id).ok_or_else(|| {
            let available: Vec<&str> = custom::all_providers().iter().map(|p| p.id).collect();
            transform_error(format!(
                "Unknown provider '{provider_id}'. Available: {}",
                available.join(", ")
            ))
        })?;

        let prompt = build_transform_prompt(theory, question, answer_text);
        let cwd = std::env::current_dir()
            .map_err(|e| transform_error(format!("Failed to get current directory: {e}")))?;
        let inv = HeadlessInvocation {
            provider: provider_id,
            prompt: &prompt,
            cwd: &cwd,
            timeout: Duration::from_secs(30),
        };
        let result = invoke_headless(&inv).map_err(|e| {
            transform_error(format!("Transformer invocation failed: {}", e.message))
        })?;

        let output = result.output.trim();
        if output.is_empty() {
            return Err(transform_error(format!(
                "Transformer returned empty output{}",
                if result.stderr.trim().is_empty() {
                    String::new()
                } else {
                    format!(" (stderr: {})", result.stderr.trim())
                }
            )));
        }

        if let Some(q) = extract_clarify(output) {
            return Ok(TransformOutcome::Clarify(q));
        }

        let spl = extract_spl(output).ok_or_else(|| {
            transform_error(
                "Transformer output did not contain SPL facts. \
                 Expected raw SPL or fenced ```spl output."
                    .to_string(),
            )
        })?;
        validate_proposed_spl(theory, question, &spl)?;
        return Ok(TransformOutcome::Proposal(spl));
    }

    let proposed = propose_spl(theory, question, answer_text)?;
    validate_proposed_spl(theory, question, &proposed)?;
    Ok(TransformOutcome::Proposal(proposed))
}

fn build_transform_prompt(
    theory: &Theory,
    question: &PendingQuestion,
    answer_text: &str,
) -> String {
    let plan_title = theory
        .get_meta("plan")
        .and_then(|m| meta_string(m, "title"))
        .unwrap_or_else(|| "Untitled plan".to_string());
    let plan_description = theory
        .get_meta("plan")
        .and_then(|m| meta_string(m, "description"))
        .unwrap_or_default();

    let (task_label, task_description, task_acceptance) = if let Some(task) = &question.for_task {
        let label = format!("task-{task}");
        let desc = theory
            .get_meta(&label)
            .and_then(|m| meta_string(m, "description"))
            .unwrap_or_default();
        let acc = theory
            .get_meta(&label)
            .and_then(|m| meta_string(m, "acceptance"))
            .unwrap_or_default();
        (label, desc, acc)
    } else {
        ("(none)".to_string(), String::new(), String::new())
    };

    let mut provides_lines = Vec::new();
    for fact in &question.provides {
        let ty = fact_type_name(fact_type(theory, fact));
        let desc = theory
            .get_meta(fact)
            .and_then(|m| meta_string(m, "description"))
            .unwrap_or_default();
        provides_lines.push(format!("- {fact} ({ty}): {desc}"));
    }
    let provides_block = if provides_lines.is_empty() {
        "- (none)".to_string()
    } else {
        provides_lines.join("\n")
    };

    format!(
        "You are converting a human answer into Spindle Lisp (SPL) facts for a hence plan.\n\
         Output ONLY SPL fact forms. No explanations, no markdown.\n\
         If the answer is ambiguous or insufficient, output exactly one line prefixed with 'CLARIFY:'.\n\n\
         Plan: {plan_title}\n\
         {plan_description}\n\n\
         Task: {task_label}\n\
         Description: {task_description}\n\
         Acceptance: {task_acceptance}\n\n\
         Question: {question_text}\n\
         Note: {question_note}\n\n\
         Expected facts:\n\
         {provides_block}\n\n\
         Human answer: {answer_text}\n",
        question_text = question.question,
        question_note = question.context
    )
}

fn extract_clarify(output: &str) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("CLARIFY:") {
        return Some(trimmed[8..].trim().to_string());
    }
    None
}

fn extract_spl(output: &str) -> Option<String> {
    for marker in &["```spl\n", "```spl\r\n", "```lisp\n", "```lisp\r\n"] {
        if let Some(extracted) = extract_fenced(output, marker) {
            return Some(extracted);
        }
    }

    for marker in &["```\n", "```\r\n"] {
        if let Some(extracted) = extract_fenced(output, marker)
            && extracted.contains('(')
        {
            return Some(extracted);
        }
    }

    let trimmed = output.trim();
    if trimmed.starts_with('(') || trimmed.starts_with(";;") {
        return Some(trimmed.to_string());
    }
    None
}

fn extract_fenced(output: &str, marker: &str) -> Option<String> {
    let start = output.find(marker)?;
    let content_start = start + marker.len();
    let end = output[content_start..].find("```")?;
    let extracted = output[content_start..content_start + end].trim();
    if extracted.is_empty() {
        return None;
    }
    Some(extracted.to_string())
}

fn validate_proposed_spl(
    theory: &Theory,
    question: &PendingQuestion,
    proposed: &str,
) -> Result<(), CliError> {
    let parsed = plan::parse_spl_string(proposed)
        .map_err(|e| transform_error(format!("Proposed SPL failed to parse: {e}")))?;

    if parsed.rules().any(|r| !r.is_fact()) {
        return Err(transform_error(
            "Transformer output must contain only (given ...) facts".to_string(),
        ));
    }

    let got: HashSet<String> = parsed
        .facts()
        .map(|f| f.head_literal().name().to_string())
        .collect();
    if got.is_empty() {
        return Err(transform_error(
            "Transformer output contained no facts".to_string(),
        ));
    }

    let expected: HashSet<String> = question.provides.iter().cloned().collect();
    let mut extras: Vec<String> = got.difference(&expected).cloned().collect();
    let mut missing: Vec<String> = expected.difference(&got).cloned().collect();
    extras.sort();
    missing.sort();

    if !extras.is_empty() {
        return Err(transform_error(format!(
            "Transformer output included facts not in provides: {}",
            extras.join(", ")
        )));
    }
    if !missing.is_empty() {
        return Err(transform_error(format!(
            "Transformer output missing required facts: {}",
            missing.join(", ")
        )));
    }

    // Type sanity checks when metadata is present.
    for fact in &question.provides {
        if let Some(fact_rule) = parsed.facts().find(|f| f.head_literal().name() == fact) {
            let ty = fact_type(theory, fact);
            let rendered = fact_rule.head_literal().to_string();
            match ty {
                FactType::Int if rendered.contains('"') => {
                    return Err(transform_error(format!(
                        "Fact '{fact}' expected int but got quoted value"
                    )));
                }
                FactType::Float if rendered.contains('"') => {
                    return Err(transform_error(format!(
                        "Fact '{fact}' expected float but got quoted value"
                    )));
                }
                FactType::Bool if rendered.contains('"') => {
                    return Err(transform_error(format!(
                        "Fact '{fact}' expected bool but got quoted value"
                    )));
                }
                _ => {}
            }
        }
    }

    Ok(())
}

fn assert_proposal(
    file: &str,
    question: &PendingQuestion,
    proposed: &str,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let latest = plan::load_and_reason(file)?;
    let latest_pending = task::extract_pending_questions(&latest.conclusions, &latest.theory);
    if find_pending_question(&latest_pending, &question.ask_label).is_none() {
        return Err(not_pending_error(&question.ask_label));
    }

    let effective_agent = agent.unwrap_or("human");
    crate::commands::assert::run(
        file,
        proposed,
        Some(effective_agent),
        question.for_task.as_deref(),
    )
}

fn transform_error(message: String) -> CliError {
    CliError {
        message,
        code: crate::error::EXIT_VALIDATION,
    }
}

fn parse_key_values(answer: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for token in answer.split([',', ';', '\n']) {
        let part = token.trim();
        if part.is_empty() {
            continue;
        }
        let kv = part.split_once('=').or_else(|| part.split_once(':'));
        if let Some((k, v)) = kv {
            let key = k.trim().to_string();
            let value = v.trim().trim_matches('"').to_string();
            if !key.is_empty() {
                map.insert(key, value);
            }
        }
    }
    map
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FactType {
    Atom,
    String,
    Int,
    Float,
    Bool,
}

fn fact_type(theory: &Theory, fact: &str) -> FactType {
    theory
        .get_meta(fact)
        .and_then(|m| meta_string(m, "type"))
        .map(|s| match s.to_ascii_lowercase().as_str() {
            "int" => FactType::Int,
            "float" => FactType::Float,
            "bool" => FactType::Bool,
            "string" => FactType::String,
            _ => FactType::String,
        })
        .unwrap_or(FactType::Atom)
}

fn fact_type_name(ty: FactType) -> &'static str {
    match ty {
        FactType::Atom => "atom",
        FactType::String => "string",
        FactType::Int => "int",
        FactType::Float => "float",
        FactType::Bool => "bool",
    }
}

fn render_given_fact(fact: &str, raw_value: &str, ty: FactType) -> Result<String, CliError> {
    match ty {
        FactType::Atom => Ok(format!("(given {fact})")),
        FactType::Int => {
            let parsed = raw_value.trim().parse::<i64>().map_err(|_| {
                CliError::validation(format!("Expected int for '{fact}', got '{raw_value}'"))
            })?;
            Ok(format!("(given {fact} {parsed})"))
        }
        FactType::Float => {
            let parsed = raw_value.trim().parse::<f64>().map_err(|_| {
                CliError::validation(format!("Expected float for '{fact}', got '{raw_value}'"))
            })?;
            Ok(format!("(given {fact} {parsed})"))
        }
        FactType::Bool => {
            let value = match raw_value.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "y" | "1" => "true",
                "false" | "no" | "n" | "0" => "false",
                _ => {
                    return Err(CliError::validation(format!(
                        "Expected bool for '{fact}', got '{raw_value}'"
                    )));
                }
            };
            Ok(format!("(given {fact} {value})"))
        }
        FactType::String => {
            let escaped = raw_value.replace('\\', "\\\\").replace('"', "\\\"");
            Ok(format!("(given {fact} \"{escaped}\")"))
        }
    }
}

fn meta_string(meta: &Meta, key: &str) -> Option<String> {
    match meta.properties.get(key) {
        Some(MetaValue::String(s)) => Some(s.clone()),
        Some(MetaValue::List(items)) if items.len() == 1 => items.first().cloned(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_key_values_extracts_pairs() {
        let pairs = parse_key_values("db-host=prod.internal, db-port: 5432");
        assert_eq!(pairs.get("db-host"), Some(&"prod.internal".to_string()));
        assert_eq!(pairs.get("db-port"), Some(&"5432".to_string()));
    }

    #[test]
    fn render_given_fact_string_escapes_quotes() {
        let spl = render_given_fact("db-host", "prod\"db", FactType::String).unwrap();
        assert_eq!(spl, "(given db-host \"prod\\\"db\")");
    }
}
