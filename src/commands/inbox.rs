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
    if find_declared_ask_label(&result.theory, label).is_none() {
        return Err(CliError::new(format!(
            "Question '{label}' not found in plan"
        )));
    }
    let question =
        find_pending_question(&pending_questions, label).ok_or_else(|| not_pending_error(label))?;
    let effective_agent = normalize_agent(agent);
    let cli_provider = resolve_transform_provider(effective_agent);
    let config_provider = if cli_provider.is_none() {
        resolve_configured_transform_provider()?
    } else {
        None
    };
    let provider = cli_provider.or(config_provider.as_deref());
    let context = assemble_context(file, &result.theory, &question)?;

    if json {
        print_context_json(&question, &context)?;
    } else {
        print_context_human(&question, &context);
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

        let mut proposed = match propose_spl_with_transform(
            &result.theory,
            &question,
            &context,
            &answer,
            provider,
        )? {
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

struct ExpectedFact {
    name: String,
    type_name: &'static str,
    description: String,
}

struct ShowFact {
    fact: String,
    value: Option<String>,
    description: String,
}

struct AssembledContext {
    plan_title: String,
    plan_description: String,
    task_label: Option<String>,
    task_description: String,
    task_acceptance: String,
    note: String,
    expected_facts: Vec<ExpectedFact>,
    recent_findings: Vec<String>,
    show_facts: Vec<ShowFact>,
}

fn assemble_context(
    file: &str,
    theory: &Theory,
    question: &PendingQuestion,
) -> Result<AssembledContext, CliError> {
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
        (Some(label), desc, acc)
    } else {
        (None, String::new(), String::new())
    };

    let expected_facts = question
        .provides
        .iter()
        .map(|fact| {
            let ty = fact_type(theory, fact);
            let type_name = fact_type_name(ty);
            let description = theory
                .get_meta(fact)
                .and_then(|m| meta_string(m, "description"))
                .unwrap_or_default();
            ExpectedFact {
                name: fact.clone(),
                type_name,
                description,
            }
        })
        .collect();

    Ok(AssembledContext {
        plan_title,
        plan_description,
        task_label,
        task_description,
        task_acceptance,
        note: question.context.clone(),
        expected_facts,
        recent_findings: extract_recent_findings_from_claims(file)?,
        show_facts: extract_show_facts(theory, question),
    })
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

fn print_context_human(question: &PendingQuestion, context: &AssembledContext) {
    println!();
    println!("Question: {}", question.ask_label);
    if !question.question.is_empty() {
        println!("  {}", question.question);
    }

    println!("Plan: {}", context.plan_title);
    if !context.plan_description.is_empty() {
        println!("  {}", context.plan_description);
    }

    if let Some(task_label) = &context.task_label {
        println!("Task: {task_label}");
        if !context.task_description.is_empty() {
            println!("  {}", context.task_description);
        }
        if !context.task_acceptance.is_empty() {
            println!("  Acceptance: {}", context.task_acceptance);
        }
    }

    if !context.note.is_empty() {
        println!("Note: {}", context.note);
    }

    if !context.recent_findings.is_empty() {
        println!("Recent findings by agent:");
        for finding in &context.recent_findings {
            println!("  - {finding}");
        }
    }

    if !context.show_facts.is_empty() {
        println!("Show facts:");
        for shown in &context.show_facts {
            if let Some(value) = &shown.value {
                if shown.description.is_empty() {
                    println!("  - {} = {}", shown.fact, value);
                } else {
                    println!("  - {} = {} ({})", shown.fact, value, shown.description);
                }
            } else if shown.description.is_empty() {
                println!("  - {} (not present)", shown.fact);
            } else {
                println!("  - {} (not present, {})", shown.fact, shown.description);
            }
        }
    }

    if !context.expected_facts.is_empty() {
        println!("Expected facts:");
        for fact in &context.expected_facts {
            if fact.description.is_empty() {
                println!("  - {} ({})", fact.name, fact.type_name);
            } else {
                println!(
                    "  - {} ({}): {}",
                    fact.name, fact.type_name, fact.description
                );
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

fn print_context_json(question: &PendingQuestion, ctx: &AssembledContext) -> Result<(), CliError> {
    let provides: Vec<serde_json::Value> = ctx
        .expected_facts
        .iter()
        .map(|f| {
            serde_json::json!({
                "fact": f.name,
                "type": f.type_name,
                "description": f.description,
            })
        })
        .collect();
    let shown_facts: Vec<serde_json::Value> = ctx
        .show_facts
        .iter()
        .map(|f| {
            serde_json::json!({
                "fact": f.fact,
                "value": f.value,
                "description": f.description,
            })
        })
        .collect();
    let mut obj = serde_json::json!({
        "ask_label": question.ask_label,
        "label": question.label,
        "question": question.question,
        "for_task": question.for_task,
        "note": ctx.note,
        "provides": provides,
        "recent_findings": ctx.recent_findings,
        "show_facts": shown_facts,
        "task": {
            "label": ctx.task_label,
            "description": ctx.task_description,
            "acceptance": ctx.task_acceptance,
        }
    });

    obj["plan"] = serde_json::json!({
        "title": ctx.plan_title,
        "description": ctx.plan_description,
    });

    println!("{}", serde_json::to_string_pretty(&obj)?);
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

fn find_declared_ask_label(theory: &Theory, label: &str) -> Option<String> {
    let normalized = label.trim();
    let short = normalized.strip_prefix("ask-").unwrap_or(normalized);
    let candidates = if normalized.starts_with("ask-") {
        vec![normalized.to_string()]
    } else {
        vec![normalized.to_string(), format!("ask-{short}")]
    };

    for candidate in candidates {
        if let Some(meta) = theory.get_meta(&candidate)
            && meta.properties.contains_key("question")
        {
            return Some(candidate);
        }
        if theory.facts().any(|f| f.head_literal().name() == candidate) {
            return Some(candidate);
        }
    }
    None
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

fn resolve_configured_transform_provider() -> Result<Option<String>, CliError> {
    let cfg = crate::config::load()
        .map_err(|e| transform_error(format!("Failed to load config.toml: {}", e.message)))?;
    let Some(raw) = cfg.settings.transform_provider else {
        return Ok(None);
    };
    let provider_id = raw.trim();
    if provider_id.is_empty() {
        return Ok(None);
    }

    custom::init_custom_providers();
    custom::get_provider(provider_id).ok_or_else(|| {
        let available: Vec<&str> = custom::all_providers().iter().map(|p| p.id).collect();
        transform_error(format!(
            "Configured transform provider '{}' not found. Available: {}",
            provider_id,
            available.join(", ")
        ))
    })?;

    Ok(Some(provider_id.to_string()))
}

fn extract_show_facts(theory: &Theory, question: &PendingQuestion) -> Vec<ShowFact> {
    let names = question_show_facts(theory, question);
    names
        .into_iter()
        .map(|fact| {
            let description = theory
                .get_meta(&fact)
                .and_then(|m| meta_string(m, "description"))
                .unwrap_or_default();
            let value = theory
                .facts()
                .find(|f| f.head_literal().name() == fact)
                .map(|f| render_literal_value(f.head_literal()));
            ShowFact {
                fact,
                value,
                description,
            }
        })
        .collect()
}

fn question_show_facts(theory: &Theory, question: &PendingQuestion) -> Vec<String> {
    let Some(meta) = theory.get_meta(&question.ask_label) else {
        return Vec::new();
    };
    match meta.properties.get("show-facts") {
        Some(MetaValue::String(s)) => vec![s.clone()],
        Some(MetaValue::List(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn extract_recent_findings_from_claims(file: &str) -> Result<Vec<String>, CliError> {
    let path = std::path::Path::new(file);
    if !path.exists() {
        return Ok(Vec::new());
    }

    let content = std::fs::read_to_string(path)
        .map_err(|e| CliError::new(format!("Failed to read {file}: {e}")))?;
    let mut findings = Vec::new();
    let mut seen = HashSet::new();

    for top_level in forms_at_depth(&content, 0) {
        if !top_level.trim_start().starts_with("(claims ") {
            continue;
        }
        for form in forms_at_depth(top_level, 1) {
            let trimmed = form.trim_start();
            if !trimmed.starts_with("(given ") {
                continue;
            }
            if let Some(rendered) = parse_finding_form(trimmed)
                && seen.insert(rendered.clone())
            {
                findings.push(rendered);
            }
        }
    }

    findings.sort();
    Ok(findings)
}

fn parse_finding_form(form: &str) -> Option<String> {
    let parsed = plan::parse_spl_string(form).ok()?;
    let fact = parsed.facts().next()?;
    let literal = fact.head_literal();
    if is_lifecycle_literal_name(literal.name()) {
        return None;
    }
    Some(render_literal(literal))
}

fn render_literal(literal: &spindle_core::literal::Literal) -> String {
    let args = literal.predicate_args();
    if args.is_empty() {
        literal.name().to_string()
    } else {
        let rendered: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        format!("{} {}", literal.name(), rendered.join(" "))
    }
}

fn render_literal_value(literal: &spindle_core::literal::Literal) -> String {
    let args = literal.predicate_args();
    if args.is_empty() {
        "true".to_string()
    } else if args.len() == 1 {
        args[0].to_string()
    } else {
        args.iter()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn forms_at_depth(input: &str, target_depth: usize) -> Vec<&str> {
    let mut forms = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut start: Option<usize> = None;

    for (idx, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '(' => {
                if depth == target_depth {
                    start = Some(idx);
                }
                depth += 1;
            }
            ')' => {
                if depth == 0 {
                    continue;
                }
                depth -= 1;
                if depth == target_depth
                    && let Some(s) = start.take()
                {
                    forms.push(&input[s..idx + ch.len_utf8()]);
                }
            }
            _ => {}
        }
    }

    forms
}

fn is_lifecycle_literal_name(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "task-",
        "agent-",
        "ready-",
        "assign-to-",
        "claim-v",
        "unclaim-v",
        "state-claimed-",
        "delegated-v",
        "leased-v",
        "lease-renewal-v",
        "stale-v",
        "timeout-v",
        "eval-result-v",
        "eval-confidence-v",
        "completed-",
        "failed-",
        "permanently-failed-",
        "blocked-",
        "unblocked-",
        "upstream-blocked-",
        "ask-",
        "pending-question-",
        "pending_question_",
        "waiting-for-human-",
        "waiting_for_human_",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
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
    context: &AssembledContext,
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

        let prompt = build_transform_prompt(context, question, answer_text);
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
    context: &AssembledContext,
    question: &PendingQuestion,
    answer_text: &str,
) -> String {
    let task_label = context
        .task_label
        .clone()
        .unwrap_or_else(|| "(none)".to_string());

    let provides_lines: Vec<String> = context
        .expected_facts
        .iter()
        .map(|f| format!("- {} ({}): {}", f.name, f.type_name, f.description))
        .collect();
    let provides_block = if provides_lines.is_empty() {
        "- (none)".to_string()
    } else {
        provides_lines.join("\n")
    };
    let findings_block = if context.recent_findings.is_empty() {
        "- (none)".to_string()
    } else {
        context
            .recent_findings
            .iter()
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let shown_facts_block = if context.show_facts.is_empty() {
        "- (none)".to_string()
    } else {
        context
            .show_facts
            .iter()
            .map(|f| {
                let value = f
                    .value
                    .clone()
                    .unwrap_or_else(|| "(not present)".to_string());
                if f.description.is_empty() {
                    format!("- {} = {}", f.fact, value)
                } else {
                    format!("- {} = {} ({})", f.fact, value, f.description)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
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
         Recent findings by agent:\n\
         {findings_block}\n\n\
         Show facts:\n\
         {shown_facts_block}\n\n\
         Question: {question_text}\n\
         Note: {question_note}\n\n\
         Expected facts:\n\
         {provides_block}\n\n\
         Human answer: {answer_text}\n",
        plan_title = context.plan_title,
        plan_description = context.plan_description,
        task_description = context.task_description,
        task_acceptance = context.task_acceptance,
        findings_block = findings_block,
        shown_facts_block = shown_facts_block,
        question_text = question.question,
        question_note = context.note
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
