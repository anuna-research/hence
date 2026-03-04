// SPDX-License-Identifier: AGPL-3.0-or-later

//! Decompose command — invoke a headless agent to decompose a coarse task
//! into finer-grained subtasks using abduction-guided expansion.
//!
//! Pipeline (REQ-015.1):
//! 1. Load parent plan, reason over it
//! 2. Validate task-{TASK} exists and is not already completed
//! 3. Run `require completed-{TASK}` for abductive analysis
//! 4. Extract task metadata, dependencies, current state
//! 5. Assemble prompt per CON-015.1 (6 components)
//! 6. Invoke agent via invoke_headless() (REQ-011)
//! 7. Extract SPL from response
//! 8. Parse via spindle-parser
//! 9. Run sanity checks (CON-012.3)
//! 10. Run interface checks (CON-015.3: terminal, input, namespace, no-conflict)
//! 11. Output: stdout, file (-o), or merge (--merge)

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use spindle_core::conclusion::Conclusion;
use spindle_core::literal::Literal;
use spindle_core::theory::Theory;

use crate::commands::plan_common::{self, AttemptOutcome, CheckLevel};
use crate::error::CliError;
use crate::filelock::PlanFileLock;
use crate::headless::{HeadlessInvocation, invoke_headless};
use crate::plan;
#[allow(unused_imports)]
use crate::status;
use crate::task;
use crate::translate::spl_reference::SPL_REFERENCE;

/// Maximum total agent invocations per decompose run (1 initial + 2 retries).
const MAX_ATTEMPTS: u32 = 3;

/// Default upper bound on subtasks generated.
const DEFAULT_MAX_SUBTASKS: usize = 8;

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Decompose mode — how the LLM generation step is handled.
enum DecomposeMode<'a> {
    /// Spawn an agent process via invoke_headless().
    Agent(&'a str),
    /// Emit the assembled prompt to stdout and exit.
    PromptOnly,
    /// Read LLM's SPL response from stdin.
    Stdin,
}

/// Run the decompose pipeline.
#[allow(clippy::too_many_arguments)]
pub fn run(
    file: &str,
    task_name: &str,
    agent: Option<&str>,
    output: Option<&Path>,
    merge: bool,
    context: Option<&str>,
    json: bool,
    max_subtasks: Option<usize>,
    prompt_only: bool,
    stdin_mode: bool,
) -> Result<(), CliError> {
    let max_subtasks = max_subtasks.unwrap_or(DEFAULT_MAX_SUBTASKS);

    // ── 1. Determine mode (REQ-013.3) ───────────────────────────────────
    let mode = resolve_mode(agent, prompt_only, stdin_mode)?;

    // ── 2. Flag compatibility checks ────────────────────────────────────
    if let DecomposeMode::PromptOnly = &mode {
        if merge {
            return Err(CliError::validation(
                "--prompt-only and --merge are mutually exclusive. \
                 --prompt-only does not produce a subplan to merge.",
            ));
        }
        if output.is_some() {
            return Err(CliError::validation(
                "--prompt-only and -o/--output are mutually exclusive. \
                 --prompt-only does not produce a subplan to write.",
            ));
        }
    }

    if merge && output.is_some() {
        return Err(CliError::validation(
            "--merge and -o/--output are mutually exclusive. Use one or the other.",
        ));
    }

    // ── 3. Load parent plan ─────────────────────────────────────────────
    status!("Loading plan: {file}");
    let plan_result = plan::load_and_reason(file)?;

    // ── 4. Validate task exists ─────────────────────────────────────────
    let task_fact = format!("task-{task_name}");
    let task_exists = plan_result
        .conclusions
        .iter()
        .any(|c| c.is_positive() && !c.literal.negation && c.literal.name() == task_fact);
    if !task_exists {
        return Err(CliError::validation(format!(
            "Task '{task_name}' not found in plan. \
             Expected fact '(given {task_fact})' to exist."
        )));
    }

    // ── 5. Check task not already completed ──────────────────────────────
    let completed = task::extract_completed(&plan_result.conclusions);
    if completed.contains(task_name) {
        return Err(CliError::validation(format!(
            "Task '{task_name}' is already completed. Cannot decompose a completed task."
        )));
    }

    // ── 6. Read raw plan text for the prompt ────────────────────────────
    let plan_text = std::fs::read_to_string(file)
        .map_err(|e| CliError::new(format!("Failed to read {file}: {e}")))?;

    // ── 7. Abductive analysis ───────────────────────────────────────────
    let completed_literal = format!("completed-{task_name}");
    let target = Literal::simple(&completed_literal);
    let abduce_result = spindle_core::query::abduce(&plan_result.theory, &target, 10)
        .map_err(|e| CliError::new(format!("Abduction error: {e}")))?;

    let abductive_text = format_abductive_analysis(task_name, &abduce_result);

    // ── 8. Extract current state ────────────────────────────────────────
    let ready = task::extract_ready(&plan_result.conclusions);
    let claimed = task::extract_claimed(&plan_result.conclusions);
    let blocked = task::extract_blocked(&plan_result.conclusions);

    let state_text = format_current_state(&completed, &blocked, &ready, &claimed);

    // ── 9. Defeater analysis ────────────────────────────────────────────
    let defeater_text = format_defeater_analysis(&plan_result.theory, task_name);

    // ── 10. Assemble prompt (CON-015.1) ─────────────────────────────────
    let base_prompt = assemble_decompose_prompt(
        task_name,
        max_subtasks,
        &plan_text,
        &state_text,
        &abductive_text,
        &defeater_text,
        context,
    );

    // ── 11. Dispatch by mode ───────────────────────────────────────────
    match mode {
        DecomposeMode::PromptOnly => run_prompt_only(
            task_name,
            &base_prompt,
            &plan_text,
            &state_text,
            &abductive_text,
            context,
            max_subtasks,
            json,
            &completed,
            &blocked,
            &ready,
            &claimed,
        ),
        DecomposeMode::Stdin => run_stdin(
            file,
            task_name,
            &plan_result.theory,
            &plan_result.conclusions,
            output,
            merge,
            json,
        ),
        DecomposeMode::Agent(provider_id) => run_agent(
            file,
            task_name,
            provider_id,
            &base_prompt,
            &plan_result,
            output,
            merge,
            json,
        ),
    }
}

// ---------------------------------------------------------------------------
// Mode resolution (REQ-013.3)
// ---------------------------------------------------------------------------

/// Resolve the decompose mode from CLI flags.
fn resolve_mode<'a>(
    agent: Option<&'a str>,
    prompt_only: bool,
    stdin_mode: bool,
) -> Result<DecomposeMode<'a>, CliError> {
    let count = agent.is_some() as u8 + prompt_only as u8 + stdin_mode as u8;

    if count > 1 {
        return Err(CliError::validation(
            "--agent, --prompt-only, and --stdin are mutually exclusive. Specify exactly one.",
        ));
    }

    if prompt_only {
        return Ok(DecomposeMode::PromptOnly);
    }
    if stdin_mode {
        return Ok(DecomposeMode::Stdin);
    }

    // --agent (or HENCE_AGENT env var) — if agent is None, provide a helpful error
    match agent {
        Some(_) => {
            let provider_id = plan_common::require_provider(agent, "Decompose")?;
            Ok(DecomposeMode::Agent(provider_id))
        }
        None => Err(CliError::validation(
            "Specify one of --agent, --prompt-only, or --stdin.",
        )),
    }
}

// ---------------------------------------------------------------------------
// Prompt-only mode (REQ-013.1)
// ---------------------------------------------------------------------------

/// Emit the assembled prompt and exit — no agent invocation, no validation.
#[allow(clippy::too_many_arguments)]
fn run_prompt_only(
    task_name: &str,
    prompt: &str,
    plan_text: &str,
    state_text: &str,
    abductive_text: &str,
    context: Option<&str>,
    max_subtasks: usize,
    json: bool,
    completed: &HashSet<String>,
    blocked: &HashSet<String>,
    ready: &HashSet<String>,
    claimed: &HashSet<String>,
) -> Result<(), CliError> {
    if json {
        let set_to_json = |set: &HashSet<String>| -> Vec<String> {
            let mut v: Vec<String> = set.iter().cloned().collect();
            v.sort();
            v
        };

        let output = serde_json::json!({
            "mode": "prompt_only",
            "task": task_name,
            "prompt": prompt,
            "components": {
                "role_and_task": format!(
                    "You are decomposing a task in an existing hence plan into subtasks.\n\
                     Your job is to break task-{task_name} into 2-{max_subtasks} subtasks that collectively\n\
                     achieve its completion. You MUST respond with ONLY the SPL code inside a ```spl\n\
                     code fence.\n"
                ),
                "spl_reference": SPL_REFERENCE,
                "parent_plan": format!("```spl\n{plan_text}\n```\n\n{state_text}"),
                "abductive_analysis": abductive_text,
                "instructions": format!(
                    "Break task-{task_name} into 2-{max_subtasks} subtasks with bridging rule, namespace prefixes, and metadata."
                ),
                "user_context": context,
            },
            "parent_state": {
                "completed": set_to_json(completed),
                "blocked": set_to_json(blocked),
                "ready": set_to_json(ready),
                "claimed": set_to_json(claimed),
            },
            "max_subtasks": max_subtasks,
        });

        let json_str = serde_json::to_string_pretty(&output)
            .map_err(|e| CliError::new(format!("JSON serialization error: {e}")))?;
        println!("{json_str}");
    } else {
        print!("{prompt}");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Stdin mode (REQ-013.2)
// ---------------------------------------------------------------------------

/// Read SPL from stdin, validate, and output.
fn run_stdin(
    file: &str,
    task_name: &str,
    parent_theory: &Theory,
    parent_conclusions: &[Conclusion],
    output: Option<&Path>,
    merge: bool,
    json: bool,
) -> Result<(), CliError> {
    use std::io::Read as IoRead;

    // ── Read stdin ──────────────────────────────────────────────────────
    let mut raw_input = String::new();
    std::io::stdin()
        .read_to_string(&mut raw_input)
        .map_err(|e| CliError::new(format!("Failed to read stdin: {e}")))?;

    let raw_input = raw_input.trim().to_string();
    if raw_input.is_empty() {
        if json {
            let err_json = serde_json::json!({
                "mode": "stdin",
                "task": task_name,
                "error": "empty_stdin",
                "message": "No SPL received on stdin",
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&err_json).unwrap_or_default()
            );
        } else {
            eprintln!("Error: No SPL received on stdin");
        }
        std::process::exit(2);
    }

    // ── Extract SPL (CON-013.3) ─────────────────────────────────────────
    let spl_text = match plan_common::extract_spl(&raw_input) {
        Some(spl) => spl,
        None => {
            return stdin_validation_error(
                task_name,
                json,
                "extraction_failed",
                "Could not extract SPL from stdin. \
                 Expected SPL in a ```spl or ```lisp code fence, or raw SPL starting with '('.",
                &raw_input,
                None,
            );
        }
    };

    // ── Parse ───────────────────────────────────────────────────────────
    let sub_theory = match plan::parse_spl_string(&spl_text) {
        Ok(t) => t,
        Err(e) => {
            return stdin_validation_error(
                task_name,
                json,
                "parse_error",
                &format!("SPL parse error: {e}"),
                &raw_input,
                None,
            );
        }
    };

    // ── Reason ──────────────────────────────────────────────────────────
    let sub_conclusions = match spindle_core::reason(&sub_theory) {
        Ok(c) => c,
        Err(e) => {
            return stdin_validation_error(
                task_name,
                json,
                "reasoning_error",
                &format!("Reasoning error: {e}"),
                &raw_input,
                None,
            );
        }
    };

    // ── Sanity checks (CON-012.3) ───────────────────────────────────────
    let checks = plan_common::run_sanity_checks(&sub_theory, &sub_conclusions);
    let error_checks: Vec<&str> = checks
        .iter()
        .filter(|c| c.level == CheckLevel::Error)
        .map(|c| c.message.as_str())
        .collect();

    if !error_checks.is_empty() {
        let check_details = build_check_status_map(
            "pass",                                        // parse passed
            &format!("fail: {}", error_checks.join("; ")), // sanity failed
            None,                                          // interface not run yet
        );
        return stdin_validation_error(
            task_name,
            json,
            "sanity_check_failed",
            &format!("Sanity check failed: {}", error_checks.join("; ")),
            &raw_input,
            Some(&check_details),
        );
    }

    // ── Interface checks (CON-015.3) ────────────────────────────────────
    let interface_errors = run_interface_checks(
        task_name,
        &sub_theory,
        &sub_conclusions,
        parent_theory,
        parent_conclusions,
    );

    if !interface_errors.is_empty() {
        let check_details = build_check_status_map(
            "pass", // parse passed
            "pass", // sanity passed
            Some(&interface_errors),
        );
        return stdin_validation_error(
            task_name,
            json,
            "interface_check_failed",
            &format!("Interface check failed: {}", interface_errors.join("; ")),
            &raw_input,
            Some(&check_details),
        );
    }

    // ── All checks passed — output ──────────────────────────────────────
    let guard_spl = format_decomposition_guard(task_name);
    let source = "stdin";

    if merge {
        write_merge(
            file,
            task_name,
            source,
            &spl_text,
            &guard_spl,
            &sub_conclusions,
            json,
        )?;
    } else if let Some(out_path) = output {
        write_file(
            out_path,
            file,
            task_name,
            source,
            &spl_text,
            &guard_spl,
            &sub_conclusions,
            json,
        )?;
    } else {
        write_stdout(&spl_text, &guard_spl, &sub_conclusions, json, task_name)?;
    }

    Ok(())
}

/// Build a check status map for --stdin --json error output (CON-013.2).
fn build_check_status_map(
    parse_status: &str,
    sanity_status: &str,
    interface_errors: Option<&[String]>,
) -> serde_json::Value {
    let mut checks = serde_json::json!({
        "parse": { "status": parse_status },
        "sanity": { "status": sanity_status },
    });

    if let Some(errors) = interface_errors {
        // Individual interface checks
        let terminal_err = errors
            .iter()
            .find(|e| e.contains("does not conclude completed-"));
        let input_err = errors
            .iter()
            .find(|e| e.contains("not provable in the parent plan"));
        let namespace_err = errors
            .iter()
            .find(|e| e.contains("does not use required prefix"));
        let conflict_err = errors
            .iter()
            .find(|e| e.contains("already exists in the parent plan"));

        let check = |err: Option<&String>| -> serde_json::Value {
            match err {
                Some(msg) => serde_json::json!({"status": "fail", "message": msg}),
                None => serde_json::json!({"status": "pass"}),
            }
        };

        checks["terminal_check"] = check(terminal_err);
        checks["input_check"] = check(input_err);
        checks["namespace_check"] = check(namespace_err);
        checks["no_conflict_check"] = check(conflict_err);
    } else {
        // Interface checks not run
        checks["terminal_check"] = serde_json::json!({"status": "not_run"});
        checks["input_check"] = serde_json::json!({"status": "not_run"});
        checks["namespace_check"] = serde_json::json!({"status": "not_run"});
        checks["no_conflict_check"] = serde_json::json!({"status": "not_run"});
    }

    checks
}

/// Emit a validation error for --stdin mode and exit with code 2.
fn stdin_validation_error(
    task_name: &str,
    json: bool,
    error_type: &str,
    message: &str,
    spl_received: &str,
    checks: Option<&serde_json::Value>,
) -> Result<(), CliError> {
    if json {
        let mut output = serde_json::json!({
            "mode": "stdin",
            "task": task_name,
            "error": error_type,
            "message": message,
            "spl_received": spl_received,
        });
        if let Some(c) = checks {
            output["checks"] = c.clone();
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&output).unwrap_or_default()
        );
    } else {
        eprintln!("Error: {message}");
    }
    std::process::exit(2);
}

// ---------------------------------------------------------------------------
// Agent mode (existing — refactored from inline)
// ---------------------------------------------------------------------------

/// Run the existing agent-based decomposition pipeline.
#[allow(clippy::too_many_arguments)]
fn run_agent(
    file: &str,
    task_name: &str,
    provider_id: &str,
    base_prompt: &str,
    plan_result: &plan::PlanResult,
    output: Option<&Path>,
    merge: bool,
    json: bool,
) -> Result<(), CliError> {
    let cwd = std::env::current_dir()
        .map_err(|e| CliError::new(format!("Failed to get current directory: {e}")))?;

    let (spl_text, sub_conclusions) = plan_common::retry_loop(
        MAX_ATTEMPTS,
        base_prompt,
        |_attempt, prompt| {
            // ── Invoke agent headlessly (REQ-011) ───────────────────
            let sp =
                crate::progress::spinner(&format!("Invoking {provider_id} for decomposition..."));
            let inv = HeadlessInvocation {
                provider: provider_id,
                prompt,
                cwd: &cwd,
                timeout: Duration::from_secs(300),
            };
            let result = match invoke_headless(&inv) {
                Ok(r) => r,
                Err(e) => {
                    crate::progress::abandon(&sp);
                    return AttemptOutcome::Fatal(e);
                }
            };

            if let Some(code) = result.exit_code
                && code != 0
            {
                crate::progress::finish_warn(&sp, &format!("Agent exited with code {code}"));
                let stderr = result.stderr.trim();
                if !stderr.is_empty() {
                    eprintln!("Agent stderr:\n{stderr}");
                }
            } else {
                crate::progress::finish(&sp, &format!("Agent {provider_id} completed"));
            }

            // ── Extract SPL from response ───────────────────────────
            let raw_output = result.output.trim().to_string();
            if raw_output.is_empty() {
                let stderr = result.stderr.trim();
                let detail = if stderr.is_empty() {
                    String::new()
                } else {
                    format!("\nAgent stderr:\n{stderr}")
                };
                return AttemptOutcome::Fatal(CliError::parse(format!(
                    "Agent returned empty output{detail}"
                )));
            }

            let spl_text = match plan_common::extract_spl(&raw_output) {
                Some(spl) => spl,
                None => {
                    eprintln!("Raw agent output:\n{raw_output}");
                    let err_msg = "Could not extract SPL from agent response. \
                         Expected SPL in a ```spl or ```lisp code fence, or raw SPL starting with '('.";
                    eprintln!("  ERROR: {err_msg}");
                    return AttemptOutcome::Retry {
                        error_context: plan_common::build_extraction_error_context(&raw_output),
                        error: CliError::parse(err_msg),
                    };
                }
            };

            // ── Parse via spindle-parser ─────────────────────────────
            let val_sp = crate::progress::spinner("Validating generated SPL...");
            let sub_theory = match plan::parse_spl_string(&spl_text) {
                Ok(t) => t,
                Err(e) => {
                    crate::progress::abandon(&val_sp);
                    eprintln!("Generated SPL:\n{spl_text}");
                    eprintln!("  ERROR: {e}");
                    eprintln!("Raw agent output:\n{raw_output}");
                    return AttemptOutcome::Retry {
                        error_context: plan_common::build_parse_error_context(
                            &e.to_string(),
                            &raw_output,
                        ),
                        error: CliError::parse(format!("Generated SPL failed to parse: {e}")),
                    };
                }
            };

            // ── Sanity checks (CON-012.3) ───────────────────────────
            let sub_conclusions = match spindle_core::reason(&sub_theory) {
                Ok(c) => c,
                Err(e) => {
                    crate::progress::abandon(&val_sp);
                    return AttemptOutcome::Fatal(CliError::new(format!("Reasoning error: {e}")));
                }
            };

            let checks = plan_common::run_sanity_checks(&sub_theory, &sub_conclusions);
            let has_errors = checks.iter().any(|c| c.level == CheckLevel::Error);

            for check in &checks {
                let prefix = match check.level {
                    CheckLevel::Error => "ERROR",
                    CheckLevel::Warning => "WARNING",
                };
                status!("  {prefix}: {}", check.message);
            }

            if has_errors {
                crate::progress::abandon(&val_sp);
                eprintln!("\nGenerated SPL (with errors):\n{spl_text}");
                let error_checks: Vec<&str> = checks
                    .iter()
                    .filter(|c| c.level == CheckLevel::Error)
                    .map(|c| c.message.as_str())
                    .collect();
                return AttemptOutcome::Retry {
                    error_context: plan_common::build_sanity_error_context(
                        &error_checks,
                        &spl_text,
                    ),
                    error: CliError::validation(
                        "Generated subplan failed sanity checks (CON-012.3). See errors above.",
                    ),
                };
            }

            // ── Interface checks (CON-015.3) ────────────────────────
            let interface_errors = run_interface_checks(
                task_name,
                &sub_theory,
                &sub_conclusions,
                &plan_result.theory,
                &plan_result.conclusions,
            );

            if !interface_errors.is_empty() {
                crate::progress::abandon(&val_sp);
                for err in &interface_errors {
                    eprintln!("  INTERFACE ERROR: {err}");
                }
                eprintln!("\nGenerated SPL (with interface errors):\n{spl_text}");
                let err_refs: Vec<&str> = interface_errors.iter().map(|s| s.as_str()).collect();
                return AttemptOutcome::Retry {
                    error_context: build_interface_error_context(
                        &err_refs,
                        &spl_text,
                        &plan_result.conclusions,
                    ),
                    error: CliError::validation(
                        "Generated subplan failed interface checks (CON-015.3). See errors above.",
                    ),
                };
            }

            crate::progress::finish(&val_sp, "SPL validation and interface checks passed");
            AttemptOutcome::Success((spl_text, sub_conclusions))
        },
    )?;

    // ── Output ──────────────────────────────────────────────────────────
    let guard_spl = format_decomposition_guard(task_name);

    if merge {
        write_merge(
            file,
            task_name,
            provider_id,
            &spl_text,
            &guard_spl,
            &sub_conclusions,
            json,
        )?;
    } else if let Some(out_path) = output {
        write_file(
            out_path,
            file,
            task_name,
            provider_id,
            &spl_text,
            &guard_spl,
            &sub_conclusions,
            json,
        )?;
    } else {
        write_stdout(&spl_text, &guard_spl, &sub_conclusions, json, task_name)?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Prompt assembly (CON-015.1)
// ---------------------------------------------------------------------------

/// Assemble the full decompose prompt with 6 components per CON-015.1.
fn assemble_decompose_prompt(
    task_name: &str,
    max_subtasks: usize,
    plan_text: &str,
    state_text: &str,
    abductive_text: &str,
    defeater_text: &str,
    context: Option<&str>,
) -> String {
    let mut parts = Vec::new();

    // Component 1 — Role and task
    parts.push(format!(
        "You are decomposing a task in an existing hence plan into subtasks.\n\
         Your job is to break task-{task_name} into 2-{max_subtasks} subtasks that collectively\n\
         achieve its completion. You MUST respond with ONLY the SPL code inside a ```spl\n\
         code fence.\n"
    ));

    // Component 2 — SPL syntax reference
    parts.push(format!("{SPL_REFERENCE}\n"));

    // Component 3 — Parent plan context
    parts.push(format!(
        "## Parent Plan\n\n\
         ```spl\n{plan_text}\n```\n\n\
         {state_text}\n"
    ));

    // Component 4 — Abductive analysis
    parts.push(format!(
        "## Abductive Analysis for completed-{task_name}\n\n\
         {abductive_text}\n\n\
         Defeaters that could block each path:\n\
         {defeater_text}\n"
    ));

    // Component 5 — Instructions
    parts.push(format!(
        "## Instructions\n\n\
         1. Break task-{task_name} into 2-{max_subtasks} subtasks.\n\
         2. Every subtask identifier MUST be prefixed: task-{task_name}-* (e.g., task-{task_name}-schema).\n\
         3. Every rule label MUST be prefixed: r-{task_name}-* or d-{task_name}-*.\n\
         4. The subplan MUST include a bridging rule that concludes completed-{task_name}\n\
            when all terminal subtasks are completed.\n\
         5. At least one subtask MUST have no internal dependencies (initially ready).\n\
         6. Subtask input dependencies MUST reference only facts provable in the parent plan\n\
            or facts produced by sibling subtasks.\n\
         7. Include (meta task-{task_name}-* (description \"...\")) for each subtask.\n\
         8. Do NOT redefine facts or rules already present in the parent plan.\n\
         9. Respond with ONLY the SPL inside a ```spl code fence.\n"
    ));

    // Component 6 — User context (optional)
    if let Some(ctx) = context {
        parts.push(format!("## Additional Context\n\n{ctx}\n"));
    }

    parts.join("\n")
}

// ---------------------------------------------------------------------------
// State and analysis formatting
// ---------------------------------------------------------------------------

/// Format the current plan state for the prompt.
fn format_current_state(
    completed: &HashSet<String>,
    blocked: &HashSet<String>,
    ready: &HashSet<String>,
    claimed: &HashSet<String>,
) -> String {
    let fmt_set = |set: &HashSet<String>| -> String {
        if set.is_empty() {
            "(none)".to_string()
        } else {
            let mut sorted: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
            sorted.sort();
            sorted.join(", ")
        }
    };

    format!(
        "## Current State\n\
         - Completed tasks: {}\n\
         - Blocked tasks: {}\n\
         - Ready tasks: {}\n\
         - Claimed tasks: {}",
        fmt_set(completed),
        fmt_set(blocked),
        fmt_set(ready),
        fmt_set(claimed),
    )
}

/// Format abductive analysis results for the prompt.
fn format_abductive_analysis(
    task_name: &str,
    abduce_result: &spindle_core::query::AbductionResult,
) -> String {
    if !abduce_result.has_solutions() {
        return format!(
            "The reasoner found no existing paths to derive completed-{task_name}.\n\
             The subplan must define its own bridging rule that concludes completed-{task_name}\n\
             when all terminal subtasks are completed."
        );
    }

    let mut lines = Vec::new();
    lines.push(format!(
        "The reasoner reports the following paths to achieve completed-{task_name}:"
    ));

    for (i, solution) in abduce_result.solutions.iter().enumerate() {
        let facts: Vec<String> = solution.facts.iter().map(|l| l.to_string()).collect();
        if facts.is_empty() {
            lines.push(format!("  Path {} (no additional facts needed)", i + 1));
        } else {
            lines.push(format!(
                "  Path {} ({} fact{}):",
                i + 1,
                facts.len(),
                if facts.len() == 1 { "" } else { "s" }
            ));
            for f in &facts {
                lines.push(format!("    - {f}"));
            }
        }
    }

    lines.join("\n")
}

/// Format defeater analysis for the prompt.
fn format_defeater_analysis(theory: &Theory, task_name: &str) -> String {
    let completed_lit = format!("completed-{task_name}");
    let ready_lit = format!("ready-{task_name}");

    let mut defeaters = Vec::new();

    for rule in theory.rules() {
        if !rule.rule_type.is_defeater() {
            continue;
        }
        // Check if this defeater targets the task's completion or readiness
        let targets_task = rule.head.iter().any(|lit| {
            let name = lit.name();
            name == completed_lit || name == ready_lit
        });
        if targets_task {
            let body_lits: Vec<String> = rule.body.iter().map(|l| l.to_string()).collect();
            defeaters.push(format!(
                "  - Rule '{}': blocks via {}",
                rule.label,
                body_lits.join(", ")
            ));
        }
    }

    if defeaters.is_empty() {
        "No defeaters found that could block this task's completion or readiness.".to_string()
    } else {
        defeaters.join("\n")
    }
}

// ---------------------------------------------------------------------------
// Interface checks (CON-015.3)
// ---------------------------------------------------------------------------

/// Run CON-015.3 interface checks on the subplan against the parent plan.
/// Returns a list of error messages (empty = all checks passed).
fn run_interface_checks(
    task_name: &str,
    sub_theory: &Theory,
    _sub_conclusions: &[Conclusion],
    parent_theory: &Theory,
    parent_conclusions: &[Conclusion],
) -> Vec<String> {
    let mut errors = Vec::new();

    // Terminal check: subplan has >= 1 rule concluding completed-{TASK}
    let completed_lit = format!("completed-{task_name}");
    let has_bridging = sub_theory.rules().any(|r| {
        !r.is_fact()
            && r.head
                .iter()
                .any(|lit| !lit.negation && lit.name() == completed_lit)
    });
    if !has_bridging {
        errors.push(format!(
            "Subplan does not conclude completed-{task_name}. Add a bridging rule."
        ));
    }

    // Input check: leaf dependencies must be provable in parent or sibling subtask completions
    let parent_provable: HashSet<String> = parent_conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .map(|c| c.literal.name().to_string())
        .collect();

    // Collect all head literals from subplan rules (facts and rules)
    let sub_heads: HashSet<String> = sub_theory
        .rules()
        .flat_map(|r| r.head.iter().map(|l| l.name().to_string()))
        .collect();

    let task_prefix = format!("completed-{task_name}-");

    for rule in sub_theory.rules() {
        if rule.is_fact() {
            continue;
        }
        for body_lit in rule.body.iter() {
            let name = body_lit.name();
            // Skip if it's concluded by another rule in the subplan
            if sub_heads.contains(name) {
                continue;
            }
            // Skip if provable in parent
            if parent_provable.contains(name) {
                continue;
            }
            // Skip if it's a sibling subtask completion
            if name.starts_with(&task_prefix) {
                continue;
            }
            // Skip the task fact itself (e.g., task-auth-schema is defined as given)
            let task_fact_prefix = format!("task-{task_name}-");
            if name.starts_with(&task_fact_prefix) {
                continue;
            }
            // Skip no-deps facts (subplan defines its own)
            if name.starts_with("no-deps-") {
                continue;
            }
            errors.push(format!(
                "Subplan references '{name}' which is not provable in the parent plan \
                 and not a sibling subtask completion."
            ));
        }
    }

    // Namespace check: all task-* facts and rule labels use {TASK}- prefix
    let task_fact_prefix = format!("task-{task_name}-");
    for rule in sub_theory.rules() {
        // Check task facts
        if rule.is_fact() {
            for lit in rule.head.iter() {
                let name = lit.name();
                if name.starts_with("task-") && !name.starts_with(&task_fact_prefix) {
                    // Allow the parent task fact itself (task-{task_name})
                    let parent_task_fact = format!("task-{task_name}");
                    if name != parent_task_fact {
                        errors.push(format!(
                            "Identifier '{name}' does not use required prefix '{task_name}-'. \
                             Rename to '{task_name}-{}'.",
                            name.strip_prefix("task-").unwrap_or(name)
                        ));
                    }
                }
            }
        }

        // Check rule labels
        if !rule.is_fact() {
            let label = &rule.label;
            let has_valid_prefix = label.starts_with(&format!("r-{task_name}-"))
                || label.starts_with(&format!("d-{task_name}-"))
                || label.starts_with(&format!("r-ready-{task_name}-"))
                || label.starts_with(&format!("r-assign-{task_name}-"));
            if !has_valid_prefix {
                errors.push(format!(
                    "Identifier '{label}' does not use required prefix '{task_name}-'. \
                     Rename to '{task_name}-{label}'."
                ));
            }
        }
    }

    // No-conflict check: no rule label or fact duplicates one in parent
    // Only check non-fact rule labels (fact labels like "f1" are auto-generated by the parser
    // and not meaningful — fact conflicts are checked by head literal name instead).
    let parent_rule_labels: HashSet<String> = parent_theory
        .rules()
        .filter(|r| !r.is_fact())
        .map(|r| r.label.clone())
        .collect();

    let parent_facts: HashSet<String> = parent_theory
        .rules()
        .filter(|r| r.is_fact())
        .flat_map(|r| r.head.iter().map(|l| l.name().to_string()))
        .collect();

    for rule in sub_theory.rules() {
        if !rule.is_fact() && parent_rule_labels.contains(&rule.label) {
            errors.push(format!(
                "Rule label '{}' already exists in the parent plan. Use a unique label.",
                rule.label
            ));
        }
        if rule.is_fact() {
            for lit in rule.head.iter() {
                let name = lit.name();
                if parent_facts.contains(name) {
                    errors.push(format!(
                        "Fact '{name}' already exists in the parent plan. \
                         Do not redefine parent plan facts."
                    ));
                }
            }
        }
    }

    errors
}

/// Build error context for interface check failures.
fn build_interface_error_context(
    errors: &[&str],
    spl_text: &str,
    parent_conclusions: &[Conclusion],
) -> String {
    let error_list = errors
        .iter()
        .enumerate()
        .map(|(i, msg)| format!("{}. {msg}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");

    // Include provable facts from parent to help the agent self-correct
    let mut provable: Vec<String> = parent_conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .map(|c| c.literal.name().to_string())
        .collect();
    provable.sort();
    provable.dedup();
    let provable_list = provable.join(", ");

    format!(
        "## Previous Attempt Failed\n\n\
         Your previous SPL output failed the following interface checks:\n\
         {error_list}\n\n\
         The SPL you generated was:\n```spl\n{spl_text}\n```\n\n\
         Facts provable in the parent plan: {provable_list}\n\n\
         Please fix these issues and try again. \
         Respond with ONLY the corrected SPL inside a ```spl code fence.\n"
    )
}

// ---------------------------------------------------------------------------
// Decomposition guard (CON-015.2)
// ---------------------------------------------------------------------------

/// Format the decomposition guard SPL.
fn format_decomposition_guard(task_name: &str) -> String {
    format!(
        ";; Guard: defeater blocks ready-{task_name} regardless of which rule derives it\n\
         (given decomposed-{task_name})\n\
         (except d-{task_name}-decomposed decomposed-{task_name} (not ready-{task_name}))"
    )
}

// ---------------------------------------------------------------------------
// Output modes
// ---------------------------------------------------------------------------

/// Write output to stdout.
fn write_stdout(
    spl_text: &str,
    guard_spl: &str,
    conclusions: &[Conclusion],
    json: bool,
    task_name: &str,
) -> Result<(), CliError> {
    if json {
        let json_output = build_json_output(
            task_name,
            spl_text,
            guard_spl,
            conclusions,
            "stdout",
            None,
            false,
        )?;
        println!("{json_output}");
    } else {
        println!("{spl_text}");
        println!();
        println!("{guard_spl}");
    }
    Ok(())
}

/// Write output to a file (CON-015.6).
#[allow(clippy::too_many_arguments)]
fn write_file(
    out_path: &Path,
    parent_file: &str,
    task_name: &str,
    provider_id: &str,
    spl_text: &str,
    guard_spl: &str,
    conclusions: &[Conclusion],
    json: bool,
) -> Result<(), CliError> {
    let timestamp = chrono_timestamp();
    let header = format!(
        ";; Subplan: {task_name} (decomposed from {parent_file})\n\
         ;; Generated: {timestamp} by agent:{provider_id}\n\
         ;; Usage: Merge into parent plan or load alongside it.\n\
         ;;\n\
         ;; This subplan concludes completed-{task_name} when all subtasks complete.\n\
         ;; The decomposition guard prevents the parent task from being spawned directly.\n\
         ;; Parent plan tasks NOT blocked by {task_name} continue to execute in parallel.\n"
    );

    let content = format!("{header}\n{guard_spl}\n\n{spl_text}\n");

    std::fs::write(out_path, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", out_path.display())))?;

    if json {
        let json_output = build_json_output(
            task_name,
            spl_text,
            guard_spl,
            conclusions,
            "file",
            Some(&out_path.display().to_string()),
            false,
        )?;
        println!("{json_output}");
    } else {
        let task_names = task::extract_task_names(conclusions);
        let ready = task::extract_ready(conclusions);
        status!("\nSubplan written to: {}", out_path.display());
        status!(
            "  Subtasks: {} ({} initially ready)",
            task_names.len(),
            ready.len()
        );
    }

    Ok(())
}

/// Compute SHA-256 hash of content for compare-and-swap fallback.
fn content_hash(content: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(content);
    hasher.finalize().into()
}

/// Merge subplan into parent plan file (CON-015.4).
///
/// Performs an atomic read-modify-write:
/// 1. Acquire advisory flock (best-effort; falls back to hash-based CAS)
/// 2. Read parent plan under lock
/// 3. Build combined content with framing comments
/// 4. Post-merge validation: re-parse + re-reason (rollback on failure)
/// 5. Atomic write: temp file + rename
/// 6. Lock released on drop
fn write_merge(
    file: &str,
    task_name: &str,
    provider_id: &str,
    spl_text: &str,
    guard_spl: &str,
    sub_conclusions: &[Conclusion],
    json: bool,
) -> Result<(), CliError> {
    let plan_path = Path::new(file);
    let timestamp = chrono_timestamp();

    // ── 1. Acquire advisory lock (best-effort) ──────────────────────────
    // If flock is unavailable (e.g., unsupported filesystem), fall back to
    // hash-based compare-and-swap to detect concurrent modifications.
    let lock = PlanFileLock::acquire(plan_path);
    let have_lock = lock.is_ok();

    // ── 2. Read parent plan under lock ──────────────────────────────────
    let parent_text = if let Ok(ref lk) = lock {
        lk.read_plan()?
    } else {
        std::fs::read_to_string(file)
            .map_err(|e| CliError::new(format!("Failed to read {file}: {e}")))?
    };

    // Compute hash of original content for CAS fallback.
    let original_hash = content_hash(parent_text.as_bytes());

    // ── 3. Build combined content with framing comments (CON-015.4) ─────
    let merge_block = format!(
        "\n;; ── decompose: {task_name} ({timestamp}, agent:{provider_id}) ──\n\
         ;; Source: hence plan decompose {file} {task_name} --agent {provider_id} --merge\n\n\
         {guard_spl}\n\n\
         {spl_text}\n\n\
         ;; ── end decompose: {task_name} ──\n"
    );

    let combined = format!("{parent_text}{merge_block}");

    // ── 4. Post-merge validation (rollback = don't write) ───────────────
    let val_sp = crate::progress::spinner("Validating merged plan...");
    let combined_theory = match plan::parse_spl_string(&combined) {
        Ok(t) => t,
        Err(e) => {
            crate::progress::abandon(&val_sp);
            return Err(CliError::validation(format!(
                "Post-merge validation failed: {e}. Parent plan file left unchanged."
            )));
        }
    };

    match spindle_core::reason(&combined_theory) {
        Ok(_conclusions) => {}
        Err(e) => {
            crate::progress::abandon(&val_sp);
            return Err(CliError::validation(format!(
                "Post-merge reasoning failed: {e}. Parent plan file left unchanged."
            )));
        }
    };

    crate::progress::finish(&val_sp, "Merged plan validation passed");

    // ── 5. Confirm on interactive TTY (CON-015.5) ───────────────────────
    // --json implies non-interactive: skip the prompt.
    if !json {
        // Display diff on stderr so the author can review.
        eprintln!("\nChanges to be merged into {file}:");
        for line in merge_block.lines() {
            eprintln!("  + {line}");
        }
        eprintln!();

        if !confirm_merge_on_tty()? {
            return Err(CliError::new("Merge aborted by user."));
        }
    }

    // ── 6. Hash-based CAS when lock unavailable ─────────────────────────
    if !have_lock {
        let current = std::fs::read_to_string(file)
            .map_err(|e| CliError::new(format!("Failed to re-read {file}: {e}")))?;
        let current_hash = content_hash(current.as_bytes());
        if current_hash != original_hash {
            return Err(CliError::new(format!(
                "Plan file '{file}' was modified concurrently during merge. \
                 Re-run the merge to retry."
            )));
        }
    }

    // ── 7. Atomic write: temp file + rename ─────────────────────────────
    let tmp_path = plan_path.with_extension("spl.merge-tmp");
    std::fs::write(&tmp_path, &combined).map_err(|e| {
        CliError::new(format!(
            "Failed to write temp file {}: {e}",
            tmp_path.display()
        ))
    })?;

    if let Err(e) = std::fs::rename(&tmp_path, plan_path) {
        // Clean up temp file on rename failure.
        let _ = std::fs::remove_file(&tmp_path);
        return Err(CliError::new(format!(
            "Failed to rename temp file to {file}: {e}"
        )));
    }

    // Lock released on drop (if acquired).
    drop(lock);

    if json {
        let json_output = build_json_output(
            task_name,
            spl_text,
            guard_spl,
            sub_conclusions,
            "merge",
            Some(file),
            true,
        )?;
        println!("{json_output}");
    } else {
        status!("\nSubplan merged into: {file}");
        status!("  Decomposition guard added for task-{task_name}");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// JSON output (CON-015.5)
// ---------------------------------------------------------------------------

/// Build JSON output per CON-015.5.
fn build_json_output(
    task_name: &str,
    spl_text: &str,
    guard_spl: &str,
    conclusions: &[Conclusion],
    output_mode: &str,
    output_path: Option<&str>,
    merged: bool,
) -> Result<String, CliError> {
    // Parse the sub-theory from SPL text to extract metadata and dependencies.
    let sub_theory = plan::parse_spl_string(spl_text).ok();

    let task_names = task::extract_task_names(conclusions);
    let ready = task::extract_ready(conclusions);

    // Extract dependency map: task -> [dep_task, ...]
    let deps_map = sub_theory
        .as_ref()
        .map(|t| task::extract_task_deps(conclusions, t))
        .unwrap_or_default();

    let subtasks: Vec<serde_json::Value> = task_names
        .iter()
        .map(|name| {
            let is_ready = ready.contains(name.as_str());
            // Extract description from metadata: (meta task-{name} (description "..."))
            let description = sub_theory.as_ref().and_then(|t| {
                let meta_label = format!("task-{name}");
                t.get_meta(&meta_label)
                    .and_then(|m| match m.properties.get("description")? {
                        spindle_core::theory::MetaValue::String(s) => Some(s.clone()),
                        spindle_core::theory::MetaValue::List(items) => Some(items.join(", ")),
                    })
            });
            let depends_on: Vec<&str> = deps_map
                .get(name)
                .map(|d| d.iter().map(|s| s.as_str()).collect())
                .unwrap_or_default();
            serde_json::json!({
                "id": name,
                "description": description,
                "depends_on": depends_on,
                "initially_ready": is_ready,
            })
        })
        .collect();

    // Find bridging rule label
    let bridging_label = find_bridging_rule_label(spl_text, task_name);

    let full_spl = format!("{guard_spl}\n\n{spl_text}");

    let output = serde_json::json!({
        "task": task_name,
        "subtasks": subtasks,
        "bridging_rule": bridging_label,
        "spl": full_spl,
        "validation": {
            "terminal_check": "pass",
            "input_check": "pass",
            "namespace_check": "pass",
            "no_conflict_check": "pass",
        },
        "output_mode": output_mode,
        "output_path": output_path,
        "merged": merged,
    });

    serde_json::to_string_pretty(&output)
        .map_err(|e| CliError::new(format!("JSON serialization error: {e}")))
}

/// Find the bridging rule label from SPL text.
fn find_bridging_rule_label(spl_text: &str, task_name: &str) -> Option<String> {
    let completed_lit = format!("completed-{task_name}");
    // Parse to find the rule that concludes completed-{TASK}
    if let Ok(theory) = plan::parse_spl_string(spl_text) {
        for rule in theory.rules() {
            if !rule.is_fact()
                && rule
                    .head
                    .iter()
                    .any(|lit| !lit.negation && lit.name() == completed_lit)
            {
                return Some(rule.label.clone());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Merge confirmation
// ---------------------------------------------------------------------------

/// Prompt the user on an interactive TTY to confirm the merge.
///
/// Returns `true` if the user confirms (or stdin is not a TTY — in that case
/// the merge proceeds without blocking since the user cannot respond).
fn confirm_merge_on_tty() -> Result<bool, CliError> {
    use std::io::{BufRead, IsTerminal, Write};

    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        // Non-interactive (piped input): proceed without prompting.
        return Ok(true);
    }

    eprint!("Proceed with merge? [Y/n] ");
    std::io::stderr()
        .flush()
        .map_err(|e| CliError::new(format!("Failed to flush stderr: {e}")))?;

    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .map_err(|e| CliError::new(format!("Failed to read from stdin: {e}")))?;

    let answer = line.trim().to_lowercase();
    Ok(answer.is_empty() || answer == "y" || answer == "yes")
}

// ---------------------------------------------------------------------------
// Utilities
// ---------------------------------------------------------------------------

/// Get current ISO 8601 timestamp.
fn chrono_timestamp() -> String {
    use std::time::SystemTime;
    let now = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    // Simple ISO 8601 formatting without chrono dependency
    let days = secs / 86400;
    let time_secs = secs % 86400;
    let hours = time_secs / 3600;
    let minutes = (time_secs % 3600) / 60;
    let seconds = time_secs % 60;

    // Days since epoch to date (simplified)
    let mut y = 1970i64;
    let mut remaining_days = days as i64;
    loop {
        let days_in_year = if is_leap(y) { 366 } else { 365 };
        if remaining_days < days_in_year {
            break;
        }
        remaining_days -= days_in_year;
        y += 1;
    }
    let month_days = if is_leap(y) {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    let mut m = 0;
    for (i, &md) in month_days.iter().enumerate() {
        if remaining_days < md as i64 {
            m = i;
            break;
        }
        remaining_days -= md as i64;
    }

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m + 1,
        remaining_days + 1,
        hours,
        minutes,
        seconds
    )
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // ── Prompt assembly tests (CON-015.1) ──────────────────────────────

    #[test]
    fn prompt_includes_role_and_task() {
        let prompt = assemble_decompose_prompt("auth", 8, "(given task-auth)", "", "", "", None);
        assert!(prompt.contains("decomposing a task"));
        assert!(prompt.contains("task-auth"));
        assert!(prompt.contains("2-8 subtasks"));
    }

    #[test]
    fn prompt_includes_spl_reference() {
        let prompt = assemble_decompose_prompt("auth", 8, "(given task-auth)", "", "", "", None);
        assert!(prompt.contains("SPL (Spindle Lisp)"));
        assert!(prompt.contains("given"));
        assert!(prompt.contains("normally"));
    }

    #[test]
    fn prompt_includes_parent_plan() {
        let plan = "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)";
        let prompt = assemble_decompose_prompt("auth", 8, plan, "", "", "", None);
        assert!(prompt.contains("Parent Plan"));
        assert!(prompt.contains(plan));
    }

    #[test]
    fn prompt_includes_current_state() {
        let state = "## Current State\n- Completed tasks: models\n- Blocked tasks: (none)\n- Ready tasks: auth\n- Claimed tasks: (none)";
        let prompt = assemble_decompose_prompt("auth", 8, "", state, "", "", None);
        assert!(prompt.contains("Current State"));
        assert!(prompt.contains("Completed tasks: models"));
    }

    #[test]
    fn prompt_includes_abductive_analysis() {
        let analysis = "The reasoner reports the following paths to achieve completed-auth:";
        let prompt = assemble_decompose_prompt("auth", 8, "", "", analysis, "", None);
        assert!(prompt.contains("Abductive Analysis"));
        assert!(prompt.contains(analysis));
    }

    #[test]
    fn prompt_includes_instructions() {
        let prompt = assemble_decompose_prompt("auth", 8, "", "", "", "", None);
        assert!(prompt.contains("## Instructions"));
        assert!(prompt.contains("task-auth-*"));
        assert!(prompt.contains("r-auth-*"));
        assert!(prompt.contains("bridging rule"));
        assert!(prompt.contains("initially ready"));
    }

    #[test]
    fn prompt_includes_context_when_provided() {
        let prompt =
            assemble_decompose_prompt("auth", 8, "", "", "", "", Some("Rust + Axum framework"));
        assert!(prompt.contains("Additional Context"));
        assert!(prompt.contains("Rust + Axum framework"));
    }

    #[test]
    fn prompt_excludes_context_when_none() {
        let prompt = assemble_decompose_prompt("auth", 8, "", "", "", "", None);
        assert!(!prompt.contains("Additional Context"));
    }

    #[test]
    fn prompt_respects_max_subtasks() {
        let prompt = assemble_decompose_prompt("auth", 5, "", "", "", "", None);
        assert!(prompt.contains("2-5 subtasks"));
        assert!(!prompt.contains("2-8 subtasks"));
    }

    // ── State formatting tests ─────────────────────────────────────────

    #[test]
    fn format_state_empty() {
        let state = format_current_state(
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );
        assert!(state.contains("(none)"));
    }

    #[test]
    fn format_state_with_tasks() {
        let completed: HashSet<String> = ["models"].iter().map(|s| s.to_string()).collect();
        let ready: HashSet<String> = ["auth"].iter().map(|s| s.to_string()).collect();
        let state = format_current_state(&completed, &HashSet::new(), &ready, &HashSet::new());
        assert!(state.contains("models"));
        assert!(state.contains("auth"));
    }

    // ── Abductive analysis formatting tests ────────────────────────────

    #[test]
    fn format_abductive_no_solutions() {
        let result = spindle_core::query::AbductionResult::new(Literal::simple("completed-auth"));
        let text = format_abductive_analysis("auth", &result);
        assert!(text.contains("no existing paths"));
        assert!(text.contains("bridging rule"));
        assert!(
            text.contains("completed-auth"),
            "fallback should reference the specific task"
        );
    }

    #[test]
    fn format_abductive_with_solutions() {
        use std::collections::HashSet as HS;

        let mut result =
            spindle_core::query::AbductionResult::new(Literal::simple("completed-auth"));

        // Path 1: two facts needed
        let mut facts1 = HS::new();
        facts1.insert(Literal::simple("completed-auth-schema"));
        facts1.insert(Literal::simple("completed-auth-endpoints"));
        result
            .solutions
            .push(spindle_core::query::AbductionSolution::new(facts1));

        // Path 2: single fact
        let mut facts2 = HS::new();
        facts2.insert(Literal::simple("completed-auth-monolith"));
        result
            .solutions
            .push(spindle_core::query::AbductionSolution::new(facts2));

        let text = format_abductive_analysis("auth", &result);
        assert!(
            text.contains("The reasoner reports the following paths"),
            "should contain header"
        );
        assert!(text.contains("Path 1"), "should contain Path 1");
        assert!(text.contains("Path 2"), "should contain Path 2");
        assert!(
            text.contains("2 facts"),
            "should show fact count for multi-fact path"
        );
        assert!(
            text.contains("1 fact"),
            "should show singular for single-fact path"
        );
        assert!(
            text.contains("completed-auth-monolith"),
            "should list individual facts"
        );
    }

    #[test]
    fn format_abductive_already_provable_path() {
        use std::collections::HashSet as HS;

        let mut result =
            spindle_core::query::AbductionResult::new(Literal::simple("completed-auth"));

        // Path with no additional facts needed
        result
            .solutions
            .push(spindle_core::query::AbductionSolution::new(HS::new()));

        let text = format_abductive_analysis("auth", &result);
        assert!(
            text.contains("no additional facts needed"),
            "should note when path requires no facts"
        );
    }

    // ── Defeater analysis formatting tests ────────────────────────────

    #[test]
    fn format_defeater_no_defeaters() {
        let spl = "(given task-auth)\n\
                    (normally r-ready-auth task-auth ready-auth)";
        let theory = plan::parse_spl_string(spl).unwrap();
        let text = format_defeater_analysis(&theory, "auth");
        assert!(
            text.contains("No defeaters found"),
            "should report no defeaters when none exist"
        );
    }

    #[test]
    fn format_defeater_with_defeaters() {
        let spl = "(given task-auth)\n\
                    (normally r-ready-auth task-auth ready-auth)\n\
                    (normally r-complete-auth (and auth-implemented auth-tested) completed-auth)\n\
                    (except d-block-auth security-hold (not completed-auth))";
        let theory = plan::parse_spl_string(spl).unwrap();
        let text = format_defeater_analysis(&theory, "auth");
        assert!(
            text.contains("d-block-auth"),
            "should include defeater rule label"
        );
        assert!(
            text.contains("security-hold"),
            "should include defeater body literals"
        );
    }

    #[test]
    fn format_defeater_ignores_unrelated() {
        // Defeater targets a different task — should not appear
        let spl = "(given task-auth)\n\
                    (given task-deploy)\n\
                    (normally r-ready-auth task-auth ready-auth)\n\
                    (except d-block-deploy outage (not completed-deploy))";
        let theory = plan::parse_spl_string(spl).unwrap();
        let text = format_defeater_analysis(&theory, "auth");
        assert!(
            text.contains("No defeaters found"),
            "should not include defeaters for other tasks"
        );
    }

    // ── Abductive analysis in prompt assembly tests ─────────────────

    #[test]
    fn prompt_component4_with_paths_and_defeaters() {
        let abductive_text = "The reasoner reports the following paths to achieve completed-auth:\n\
             Path 1 (2 facts):\n\
               - completed-auth-schema\n\
               - completed-auth-endpoints";
        let defeater_text = "  - Rule 'd-block-auth': blocks via security-hold";
        let prompt = assemble_decompose_prompt(
            "auth",
            8,
            "(given task-auth)",
            "",
            abductive_text,
            defeater_text,
            None,
        );
        assert!(
            prompt.contains("## Abductive Analysis for completed-auth"),
            "prompt should contain Component 4 header"
        );
        assert!(
            prompt.contains("Path 1 (2 facts)"),
            "prompt should contain abductive paths"
        );
        assert!(
            prompt.contains("Defeaters that could block each path:"),
            "prompt should contain defeater section"
        );
        assert!(
            prompt.contains("d-block-auth"),
            "prompt should contain defeater details"
        );
    }

    #[test]
    fn prompt_component4_no_paths_fallback() {
        let fallback = "The reasoner found no existing paths to derive completed-auth.\n\
                        The subplan must define its own bridging rule that concludes completed-auth\n\
                        when all terminal subtasks are completed.";
        let prompt = assemble_decompose_prompt(
            "auth",
            8,
            "(given task-auth)",
            "",
            fallback,
            "No defeaters found that could block this task's completion or readiness.",
            None,
        );
        assert!(
            prompt.contains("no existing paths"),
            "prompt should contain fallback note"
        );
        assert!(
            prompt.contains("must define its own bridging rule"),
            "prompt should instruct agent to create bridging rule"
        );
    }

    // ── End-to-end abductive analysis on a real theory ──────────────

    #[test]
    fn abductive_analysis_end_to_end() {
        // Build a plan where completed-auth requires two subtask completions
        let spl = "(given task-auth)\n\
                    (given task-auth-schema)\n\
                    (given task-auth-endpoints)\n\
                    (normally r-complete-auth (and completed-auth-schema completed-auth-endpoints) completed-auth)";
        let theory = plan::parse_spl_string(spl).unwrap();

        // Run abduction — same as the decompose pipeline does
        let target = Literal::simple("completed-auth");
        let abduce_result = spindle_core::query::abduce(&theory, &target, 10).unwrap();

        // Format and verify
        let abductive_text = format_abductive_analysis("auth", &abduce_result);
        let defeater_text = format_defeater_analysis(&theory, "auth");

        assert!(
            abduce_result.has_solutions(),
            "abduction should find paths for a rule with unsatisfied body"
        );
        assert!(
            abductive_text.contains("completed-auth-schema"),
            "should identify schema completion as required fact"
        );
        assert!(
            abductive_text.contains("completed-auth-endpoints"),
            "should identify endpoints completion as required fact"
        );

        // Assemble full prompt and verify Component 4 presence
        let prompt = assemble_decompose_prompt(
            "auth",
            8,
            spl,
            "## Current State\n- Completed tasks: (none)\n- Blocked tasks: (none)\n- Ready tasks: auth\n- Claimed tasks: (none)",
            &abductive_text,
            &defeater_text,
            None,
        );
        assert!(
            prompt.contains("## Abductive Analysis for completed-auth"),
            "assembled prompt should contain Component 4"
        );
        assert!(
            prompt.contains("completed-auth-schema"),
            "assembled prompt should surface required facts from abduction"
        );
    }

    #[test]
    fn abductive_analysis_end_to_end_trivial_path() {
        // Plan with no rule concluding completed-auth — abduction returns a
        // trivial path (assert the goal fact directly).
        let spl = "(given task-auth)\n\
                    (normally r-ready-auth task-auth ready-auth)";
        let theory = plan::parse_spl_string(spl).unwrap();

        let target = Literal::simple("completed-auth");
        let abduce_result = spindle_core::query::abduce(&theory, &target, 10).unwrap();

        // Abduction finds a trivial path: assert completed-auth as a base fact.
        let abductive_text = format_abductive_analysis("auth", &abduce_result);
        assert!(
            abductive_text.contains("completed-auth"),
            "trivial path should reference the goal literal"
        );
    }

    #[test]
    fn abductive_analysis_no_paths_uses_fallback() {
        // Directly construct an empty AbductionResult to exercise the
        // fallback path (e.g., manual completion pattern).
        let result = spindle_core::query::AbductionResult::new(Literal::simple("completed-auth"));
        assert!(!result.has_solutions());

        let text = format_abductive_analysis("auth", &result);
        assert!(
            text.contains("no existing paths"),
            "should produce fallback text"
        );
        assert!(
            text.contains("bridging rule"),
            "fallback should mention bridging rule requirement"
        );

        // Verify fallback integrates correctly into prompt Component 4
        let defeater_text =
            "No defeaters found that could block this task's completion or readiness.";
        let prompt = assemble_decompose_prompt(
            "auth",
            8,
            "(given task-auth)",
            "",
            &text,
            defeater_text,
            None,
        );
        assert!(
            prompt.contains("no existing paths"),
            "prompt should include fallback text in Component 4"
        );
    }

    // ── Interface check tests (CON-015.3) ──────────────────────────────

    #[test]
    fn interface_terminal_check_fails() {
        // Subplan without bridging rule
        let sub_spl = "(given task-auth-schema)\n(given no-deps-auth-schema)\n(normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("does not conclude completed-auth")),
            "expected terminal check failure, got: {errors:?}"
        );
    }

    #[test]
    fn interface_namespace_check_fails() {
        // Rule label without proper prefix
        let sub_spl = "\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-schema-ready (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-bridging (and completed-auth-schema) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("does not use required prefix")),
            "expected namespace check failure, got: {errors:?}"
        );
    }

    #[test]
    fn interface_no_conflict_check_fails() {
        // Subplan redefines parent fact
        let sub_spl = "\
            (given task-auth)\n\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-bridging (and completed-auth-schema) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("already exists in the parent plan")),
            "expected no-conflict check failure, got: {errors:?}"
        );
    }

    #[test]
    fn interface_input_check_fails() {
        // Subplan references a fact not provable in parent and not a sibling completion
        let sub_spl = "\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-ready-endpoints (and task-auth-endpoints unknown-external-fact) ready-auth-endpoints)\n\
            (given task-auth-endpoints)\n\
            (normally r-auth-bridging (and completed-auth-schema completed-auth-endpoints) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("unknown-external-fact") && e.contains("not provable")),
            "expected input check failure for unknown-external-fact, got: {errors:?}"
        );
    }

    #[test]
    fn interface_input_check_allows_parent_provable() {
        // Subplan references a fact that IS provable in parent — should pass
        let sub_spl = "\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema db-ready) ready-auth-schema)\n\
            (normally r-auth-bridging (and completed-auth-schema) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)\n(given db-ready)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors.is_empty(),
            "expected no errors when referencing parent-provable fact, got: {errors:?}"
        );
    }

    #[test]
    fn interface_no_conflict_rule_label_fails() {
        // Subplan redefines a rule label from the parent
        let sub_spl = "\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-ready-auth (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-bridging (and completed-auth-schema) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors
                .iter()
                .any(|e| e.contains("r-ready-auth") && e.contains("already exists")),
            "expected no-conflict check failure for duplicate rule label, got: {errors:?}"
        );
    }

    #[test]
    fn interface_checks_pass_valid_subplan() {
        let sub_spl = "\
            (given task-auth-schema)\n\
            (given task-auth-endpoints)\n\
            (given no-deps-auth-schema)\n\
            (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-ready-endpoints (and task-auth-endpoints completed-auth-schema) ready-auth-endpoints)\n\
            (normally r-auth-bridging (and completed-auth-schema completed-auth-endpoints) completed-auth)";
        let sub_theory = plan::parse_spl_string(sub_spl).unwrap();
        let sub_conclusions = spindle_core::reason(&sub_theory).unwrap();

        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = run_interface_checks(
            "auth",
            &sub_theory,
            &sub_conclusions,
            &parent_theory,
            &parent_conclusions,
        );
        assert!(
            errors.is_empty(),
            "expected no errors for valid subplan, got: {errors:?}"
        );
    }

    // ── Guard formatting tests ─────────────────────────────────────────

    #[test]
    fn guard_format() {
        let guard = format_decomposition_guard("auth");
        assert!(guard.contains("(given decomposed-auth)"));
        assert!(guard.contains("(except d-auth-decomposed decomposed-auth (not ready-auth))"));
    }

    // ── Error context tests ────────────────────────────────────────────

    #[test]
    fn interface_error_context_includes_provable_facts() {
        let parent_spl = "(given task-auth)\n(given task-models)";
        let parent_theory = plan::parse_spl_string(parent_spl).unwrap();
        let parent_conclusions = spindle_core::reason(&parent_theory).unwrap();

        let errors = vec!["Subplan references 'unknown-fact' which is not provable"];
        let ctx =
            build_interface_error_context(&errors, "(given task-auth-schema)", &parent_conclusions);
        assert!(ctx.contains("Previous Attempt Failed"));
        assert!(ctx.contains("interface checks"));
        assert!(ctx.contains("task-auth"));
        assert!(ctx.contains("task-models"));
    }

    // ── Timestamp tests ────────────────────────────────────────────────

    #[test]
    fn timestamp_format() {
        let ts = chrono_timestamp();
        assert!(ts.ends_with('Z'));
        assert!(ts.contains('T'));
        // Should be ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ
        assert_eq!(ts.len(), 20);
    }

    // ── Max attempts ──────────────────────────────────────────────────

    #[test]
    fn max_attempts_is_three() {
        assert_eq!(MAX_ATTEMPTS, 3);
    }

    #[test]
    fn default_max_subtasks_is_eight() {
        assert_eq!(DEFAULT_MAX_SUBTASKS, 8);
    }

    // ── Content hash tests ──────────────────────────────────────────────

    #[test]
    fn content_hash_deterministic() {
        let data = b"(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n";
        let h1 = content_hash(data);
        let h2 = content_hash(data);
        assert_eq!(h1, h2);
    }

    #[test]
    fn content_hash_differs_on_change() {
        let h1 = content_hash(b"(given task-auth)");
        let h2 = content_hash(b"(given task-auth)\n(given extra-fact)");
        assert_ne!(h1, h2);
    }

    // ── Merge mode tests (CON-015.4) ────────────────────────────────────

    #[test]
    fn merge_framing_comments_format() {
        let task_name = "auth";
        let provider_id = "claude";
        let file = "plan.spl";
        let timestamp = "2026-03-04T12:00:00Z";
        let guard_spl = format_decomposition_guard(task_name);
        let spl_text = "(given task-auth-schema)\n(normally r-auth-bridging completed-auth-schema completed-auth)";

        let merge_block = format!(
            "\n;; ── decompose: {task_name} ({timestamp}, agent:{provider_id}) ──\n\
             ;; Source: hence plan decompose {file} {task_name} --agent {provider_id} --merge\n\n\
             {guard_spl}\n\n\
             {spl_text}\n\n\
             ;; ── end decompose: {task_name} ──\n"
        );

        assert!(merge_block.contains(";; ── decompose: auth ("));
        assert!(merge_block.contains(", agent:claude) ──"));
        assert!(
            merge_block
                .contains(";; Source: hence plan decompose plan.spl auth --agent claude --merge")
        );
        assert!(merge_block.contains("(given decomposed-auth)"));
        assert!(merge_block.contains("(except d-auth-decomposed"));
        assert!(merge_block.contains(";; ── end decompose: auth ──"));
    }

    #[test]
    fn merge_produces_valid_combined_spl() {
        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)";
        let sub_spl = "(given task-auth-schema)\n(given no-deps-auth-schema)\n\
                        (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
                        (normally r-auth-bridging completed-auth-schema completed-auth)";
        let guard_spl = format_decomposition_guard("auth");

        let combined = format!(
            "{parent_spl}\n\n\
             ;; ── decompose: auth (2026-03-04T12:00:00Z, agent:claude) ──\n\
             ;; Source: hence plan decompose plan.spl auth --agent claude --merge\n\n\
             {guard_spl}\n\n\
             {sub_spl}\n\n\
             ;; ── end decompose: auth ──\n"
        );

        // Must parse successfully
        let theory = plan::parse_spl_string(&combined).expect("combined SPL should parse");
        // Must reason without error
        let conclusions = spindle_core::reason(&theory).expect("combined plan should reason");

        // Verify the decomposition guard is effective: ready-auth should NOT be positively derived
        // because the defeater blocks it.
        let ready_auth_positive = conclusions
            .iter()
            .any(|c| c.is_positive() && !c.literal.negation && c.literal.name() == "ready-auth");
        assert!(
            !ready_auth_positive,
            "ready-auth should be defeated by decomposition guard"
        );
    }

    #[cfg(unix)]
    #[test]
    fn merge_write_atomic_and_locked() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");

        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";
        std::fs::write(&plan, parent_spl).unwrap();

        let sub_spl = "(given task-auth-schema)\n(given no-deps-auth-schema)\n\
                        (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
                        (normally r-auth-bridging completed-auth-schema completed-auth)";
        let guard_spl = format_decomposition_guard("auth");

        let file_str = plan.to_str().unwrap();
        // json: true skips interactive TTY confirmation (would block in terminal).
        write_merge(file_str, "auth", "claude", sub_spl, &guard_spl, &[], true).unwrap();

        // Read back and verify
        let result = std::fs::read_to_string(&plan).unwrap();
        assert!(
            result.contains(parent_spl.trim()),
            "should preserve parent plan"
        );
        assert!(
            result.contains(";; ── decompose: auth ("),
            "should have framing start"
        );
        assert!(
            result.contains(";; ── end decompose: auth ──"),
            "should have framing end"
        );
        assert!(
            result.contains("(given decomposed-auth)"),
            "should have guard fact"
        );
        assert!(
            result.contains("(except d-auth-decomposed"),
            "should have guard defeater"
        );
        assert!(result.contains(sub_spl), "should contain subplan");

        // Verify the combined file parses and reasons
        let theory = plan::parse_spl_string(&result).unwrap();
        spindle_core::reason(&theory).unwrap();

        // Temp file should not exist
        let tmp = plan.with_extension("spl.merge-tmp");
        assert!(!tmp.exists(), "temp file should be cleaned up");

        // Lock file should be cleaned up
        let lock = plan.with_extension("spl.lock");
        assert!(!lock.exists(), "lock file should be cleaned up");
    }

    #[cfg(unix)]
    #[test]
    fn merge_rollback_on_parse_failure() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");

        let parent_spl = "(given task-auth)\n";
        std::fs::write(&plan, parent_spl).unwrap();

        // Invalid subplan that would create parse error when combined
        let bad_spl = "(given task-auth-schema)\n(unclosed paren";
        let guard_spl = format_decomposition_guard("auth");

        let file_str = plan.to_str().unwrap();
        let result = write_merge(file_str, "auth", "claude", bad_spl, &guard_spl, &[], false);
        assert!(result.is_err(), "should fail on invalid SPL");

        // Parent plan should be unchanged
        let content = std::fs::read_to_string(&plan).unwrap();
        assert_eq!(
            content, parent_spl,
            "parent plan should be unchanged after rollback"
        );
    }

    #[cfg(unix)]
    #[test]
    fn merge_json_output() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");

        let parent_spl = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";
        std::fs::write(&plan, parent_spl).unwrap();

        let sub_spl = "(given task-auth-schema)\n(given no-deps-auth-schema)\n\
                        (normally r-auth-ready-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
                        (normally r-auth-bridging completed-auth-schema completed-auth)";
        let guard_spl = format_decomposition_guard("auth");

        let file_str = plan.to_str().unwrap();
        // JSON output goes to stdout — just verify merge succeeds
        write_merge(file_str, "auth", "claude", sub_spl, &guard_spl, &[], true).unwrap();

        // Verify the file was still written correctly
        let result = std::fs::read_to_string(&plan).unwrap();
        assert!(result.contains(";; ── decompose: auth ("));
    }

    // ── JSON output schema tests (CON-015.5) ────────────────────────────

    #[test]
    fn json_output_includes_description_and_depends_on() {
        let spl_text = "\
            (given task-auth-schema)\n\
            (given task-auth-endpoints)\n\
            (given no-deps-auth-schema)\n\
            (normally r-ready-auth-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-ready-auth-endpoints (and task-auth-endpoints completed-auth-schema) ready-auth-endpoints)\n\
            (normally r-auth-bridging (and completed-auth-schema completed-auth-endpoints) completed-auth)\n\
            (meta task-auth-schema (description \"Define database schema\"))\n\
            (meta task-auth-endpoints (description \"Implement API endpoints\"))";
        let guard_spl = &format_decomposition_guard("auth");

        // Parse and reason to get conclusions
        let theory = plan::parse_spl_string(spl_text).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let json_str = build_json_output(
            "auth",
            spl_text,
            guard_spl,
            &conclusions,
            "stdout",
            None,
            false,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_str(&json_str).unwrap();

        let subtasks = json["subtasks"].as_array().unwrap();
        assert!(subtasks.len() >= 2, "should have at least 2 subtasks");

        // Find the schema subtask
        let schema = subtasks.iter().find(|s| s["id"] == "auth-schema").unwrap();
        assert_eq!(
            schema["description"].as_str(),
            Some("Define database schema"),
            "description should be extracted from metadata"
        );
        assert_eq!(
            schema["depends_on"].as_array().unwrap().len(),
            0,
            "auth-schema has no dependencies"
        );
        assert_eq!(
            schema["initially_ready"].as_bool(),
            Some(true),
            "auth-schema should be initially ready"
        );

        // Find the endpoints subtask
        let endpoints = subtasks
            .iter()
            .find(|s| s["id"] == "auth-endpoints")
            .unwrap();
        assert_eq!(
            endpoints["description"].as_str(),
            Some("Implement API endpoints"),
            "description should be extracted from metadata"
        );
        let deps = endpoints["depends_on"].as_array().unwrap();
        assert_eq!(deps.len(), 1, "auth-endpoints depends on one task");
        assert_eq!(
            deps[0].as_str(),
            Some("auth-schema"),
            "auth-endpoints depends on auth-schema"
        );
        assert_eq!(
            endpoints["initially_ready"].as_bool(),
            Some(false),
            "auth-endpoints should not be initially ready"
        );
    }

    #[test]
    fn json_output_null_description_when_no_meta() {
        let spl_text = "\
            (given task-auth-schema)\n\
            (given no-deps-auth-schema)\n\
            (normally r-ready-auth-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)\n\
            (normally r-auth-bridging completed-auth-schema completed-auth)";
        let guard_spl = &format_decomposition_guard("auth");

        let theory = plan::parse_spl_string(spl_text).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let json_str = build_json_output(
            "auth",
            spl_text,
            guard_spl,
            &conclusions,
            "stdout",
            None,
            false,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_str(&json_str).unwrap();

        let subtasks = json["subtasks"].as_array().unwrap();
        let schema = subtasks.iter().find(|s| s["id"] == "auth-schema").unwrap();
        assert!(
            schema["description"].is_null(),
            "description should be null when no metadata"
        );
    }

    #[test]
    fn confirm_merge_skipped_in_non_tty() {
        use std::io::IsTerminal;
        // This test verifies the non-TTY fast-path (returns Ok(true) immediately).
        // Skip when stdin IS a terminal — read_line would block waiting for input.
        if std::io::stdin().is_terminal() {
            return;
        }
        assert!(confirm_merge_on_tty().unwrap());
    }
}
