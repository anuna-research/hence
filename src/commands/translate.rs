// SPDX-License-Identifier: AGPL-3.0-or-later

//! Translate command — invoke a headless agent to translate a markdown
//! specification into an SPL plan.
//!
//! Pipeline:
//! 1. Read markdown specification file
//! 2. Assemble prompt (SPL reference + markdown spec + optional --context)
//! 3. Invoke agent via invoke_headless() (REQ-011)
//! 4. Extract SPL from response
//! 5. Validate via spindle-parser
//! 6. Run sanity checks (CON-012.3: >= 1 task, >= 1 initially-ready task,
//!    no cycles, all deps resolve)
//! 7. Display translated plan for human confirmation
//! 8. Write to -o file or stdout

use std::path::Path;
use std::time::Duration;

use crate::commands::plan_common::{self, AttemptOutcome, CheckLevel};
use crate::error::CliError;
use crate::headless::{HeadlessInvocation, invoke_headless};
use crate::plan;
#[allow(unused_imports)]
use crate::status;
use crate::task;
use crate::translate::spl_reference::SPL_REFERENCE;

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Maximum total agent invocations per translate run (1 initial + 2 retries).
const MAX_ATTEMPTS: u32 = 3;

/// Run the translate pipeline.
pub fn run(
    spec: &Path,
    agent: Option<&str>,
    output: Option<&Path>,
    context: Option<&str>,
) -> Result<(), CliError> {
    // ── 1. Require agent ────────────────────────────────────────────────
    let provider_id = plan_common::require_provider(agent, "Translate")?;

    // ── 2. Read markdown spec ───────────────────────────────────────────
    if !spec.exists() {
        return Err(CliError::new(format!(
            "Specification file not found: {}",
            spec.display()
        )));
    }

    status!("Reading specification: {}", spec.display());
    let spec_text = std::fs::read_to_string(spec)
        .map_err(|e| CliError::new(format!("Failed to read {}: {e}", spec.display())))?;

    if spec_text.trim().is_empty() {
        return Err(CliError::parse("Specification file is empty"));
    }

    // ── 3. Assemble translation prompt ──────────────────────────────────
    let base_prompt = assemble_prompt(&spec_text, context);

    let cwd = std::env::current_dir()
        .map_err(|e| CliError::new(format!("Failed to get current directory: {e}")))?;

    // ── 4-7. Invoke agent with retry loop (REQ-012.3) ───────────────────
    let (spl_text, conclusions, checks) = plan_common::retry_loop(
        MAX_ATTEMPTS,
        &base_prompt,
        |_attempt, prompt| {
            // ── Invoke agent headlessly (REQ-011) ───────────────────────
            let sp =
                crate::progress::spinner(&format!("Invoking {provider_id} for translation..."));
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
            } else {
                crate::progress::finish(&sp, &format!("Agent {provider_id} completed"));
            }

            // ── Extract SPL from response ───────────────────────────────
            let raw_output = result.output.trim().to_string();
            if raw_output.is_empty() {
                return AttemptOutcome::Fatal(CliError::parse("Agent returned empty output"));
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

            // ── Validate via spindle-parser ─────────────────────────────
            let val_sp = crate::progress::spinner("Validating generated SPL...");
            let theory = match plan::parse_spl_string(&spl_text) {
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

            // ── Sanity checks (CON-012.3) ───────────────────────────────
            let conclusions = match spindle_core::reason(&theory) {
                Ok(c) => c,
                Err(e) => {
                    crate::progress::abandon(&val_sp);
                    return AttemptOutcome::Fatal(CliError::new(format!("Reasoning error: {e}")));
                }
            };

            let checks = plan_common::run_sanity_checks(&theory, &conclusions);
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
                        "Generated plan failed sanity checks (CON-012.3). See errors above.",
                    ),
                };
            }

            crate::progress::finish(&val_sp, "SPL validation passed");
            AttemptOutcome::Success((spl_text, conclusions, checks))
        },
    )?;

    // ── Success! Write output ───────────────────────────────────────────
    write_output(output, &spl_text, &conclusions, &checks)
}

/// Write the translated plan to output file or stdout.
fn write_output(
    output: Option<&Path>,
    spl_text: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    checks: &[plan_common::Check],
) -> Result<(), CliError> {
    match output {
        Some(path) => {
            // Write to file, display summary to stderr
            std::fs::write(path, spl_text)
                .map_err(|e| CliError::new(format!("Failed to write {}: {e}", path.display())))?;

            let task_names = task::extract_task_names(conclusions);
            let ready = task::extract_ready(conclusions);

            status!("\nTranslated plan written to: {}", path.display());
            status!(
                "  Tasks: {} ({} initially ready)",
                task_names.len(),
                ready.len()
            );
            if !checks.is_empty() {
                status!(
                    "  Warnings: {}",
                    checks
                        .iter()
                        .filter(|c| c.level == CheckLevel::Warning)
                        .count()
                );
            }
        }
        None => {
            // Write SPL to stdout
            println!("{spl_text}");
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Prompt assembly
// ---------------------------------------------------------------------------

/// Assemble the full translation prompt for the agent.
fn assemble_prompt(spec_text: &str, context: Option<&str>) -> String {
    let mut parts = Vec::new();

    parts.push(
        "You are a plan translator for the `hence` multi-agent LLM plan coordinator.\n\
         Your job is to translate a markdown specification into a valid SPL (Spindle Lisp) plan.\n\n\
         You MUST respond with ONLY the SPL code inside a ```spl code fence. No other text.\n"
            .to_string(),
    );

    // SPL syntax reference
    parts.push(format!("{SPL_REFERENCE}\n"));

    // Markdown specification
    parts.push("## Specification to Translate\n".to_string());
    parts.push(format!("```markdown\n{spec_text}\n```\n"));

    // Optional user context
    if let Some(ctx) = context {
        parts.push(format!("## Additional Context\n\n{ctx}\n"));
    }

    // Output instructions
    parts.push(
        "## Instructions\n\n\
         1. Translate the specification above into valid SPL following the reference.\n\
         2. Include `(meta plan ...)` with id, title, version, status, created, author, description.\n\
         3. Define all tasks with `(given task-NAME)` facts.\n\
         4. Define dependency facts: `(given no-deps-NAME)` for tasks with no blockers.\n\
         5. Add `(meta task-NAME ...)` with description and acceptance criteria for each task.\n\
         6. Write readiness rules: `(normally r-ready-NAME (and task-NAME DEPS...) ready-NAME)`.\n\
         7. Write assignment rules if agents are specified.\n\
         8. Add superiority relations and defeaters for constraints.\n\
         9. Use kebab-case for all identifiers.\n\
         10. Ensure at least one task has no dependencies (initially ready).\n\
         11. Ensure the dependency graph is acyclic (a DAG).\n\
         12. Respond with ONLY the SPL inside a ```spl code fence.\n"
            .to_string(),
    );

    parts.join("\n")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // ── Prompt assembly tests ───────────────────────────────────────────

    #[test]
    fn prompt_includes_spl_reference() {
        let prompt = assemble_prompt("# My Plan\n\nDo things.", None);
        assert!(prompt.contains("SPL (Spindle Lisp)"));
        assert!(prompt.contains("given"));
        assert!(prompt.contains("normally"));
    }

    #[test]
    fn prompt_includes_spec_text() {
        let spec = "# Authentication System\n\nBuild JWT auth.";
        let prompt = assemble_prompt(spec, None);
        assert!(prompt.contains("Authentication System"));
        assert!(prompt.contains("Build JWT auth"));
    }

    #[test]
    fn prompt_includes_context_when_provided() {
        let prompt = assemble_prompt("spec", Some("Rust + Axum framework"));
        assert!(prompt.contains("Additional Context"));
        assert!(prompt.contains("Rust + Axum framework"));
    }

    #[test]
    fn prompt_excludes_context_when_none() {
        let prompt = assemble_prompt("spec", None);
        assert!(!prompt.contains("Additional Context"));
    }

    #[test]
    fn prompt_requests_spl_code_fence() {
        let prompt = assemble_prompt("spec", None);
        assert!(prompt.contains("```spl"));
    }

    // ── Error recovery context tests (REQ-012.3) ─────────────────────────

    #[test]
    fn max_attempts_is_three() {
        assert_eq!(MAX_ATTEMPTS, 3);
    }
}
