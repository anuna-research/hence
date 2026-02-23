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

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use spindle_core::reason;

use crate::error::CliError;
use crate::headless::{HeadlessInvocation, invoke_headless};
use crate::plan;
use crate::providers::custom;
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
    let provider_id = agent.ok_or_else(|| {
        CliError::validation(
            "Translate requires an agent provider. Use --agent <provider> or set HENCE_AGENT.",
        )
    })?;

    // Ensure custom providers are initialized
    custom::init_custom_providers();

    // Validate provider exists before doing any work
    custom::get_provider(provider_id).ok_or_else(|| {
        let available: Vec<&str> = custom::all_providers().iter().map(|p| p.id).collect();
        CliError::validation(format!(
            "Unknown provider: '{provider_id}'. Available: {}",
            available.join(", ")
        ))
    })?;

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
    let mut error_context: Option<String> = None;
    let mut last_error: Option<CliError> = None;

    for attempt in 1..=MAX_ATTEMPTS {
        if attempt > 1 {
            status!(
                "\nRetry {}/{} (attempt {}/{})...",
                attempt - 1,
                MAX_ATTEMPTS - 1,
                attempt,
                MAX_ATTEMPTS
            );
        }

        // Build prompt: base + any error context from previous attempt
        let prompt = match &error_context {
            Some(ctx) => format!("{base_prompt}\n{ctx}"),
            None => base_prompt.clone(),
        };

        // ── Invoke agent headlessly (REQ-011) ───────────────────────
        let sp = crate::progress::spinner(&format!("Invoking {provider_id} for translation..."));
        let inv = HeadlessInvocation {
            provider: provider_id,
            prompt: &prompt,
            cwd: &cwd,
            timeout: Duration::from_secs(300),
        };
        let result = invoke_headless(&inv).inspect_err(|_| crate::progress::abandon(&sp))?;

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
            // Empty output is not retryable — agent fundamentally failed
            return Err(CliError::parse("Agent returned empty output"));
        }

        let spl_text = match extract_spl(&raw_output) {
            Some(spl) => spl,
            None => {
                eprintln!("Raw agent output:\n{raw_output}");
                let err_msg = "Could not extract SPL from agent response. \
                     Expected SPL in a ```spl or ```lisp code fence, or raw SPL starting with '('.";
                eprintln!("  ERROR: {err_msg}");
                error_context = Some(build_extraction_error_context(&raw_output));
                last_error = Some(CliError::parse(err_msg));
                continue;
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
                // Dump raw output to stderr for debugging
                eprintln!("Raw agent output:\n{raw_output}");
                error_context = Some(build_parse_error_context(&e.to_string(), &raw_output));
                last_error = Some(CliError::parse(format!(
                    "Generated SPL failed to parse: {e}"
                )));
                continue;
            }
        };

        // ── Sanity checks (CON-012.3) ───────────────────────────────
        let conclusions = reason(&theory).map_err(|e| {
            crate::progress::abandon(&val_sp);
            CliError::new(format!("Reasoning error: {e}"))
        })?;

        let checks = run_sanity_checks(&theory, &conclusions);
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
            error_context = Some(build_sanity_error_context(&error_checks, &spl_text));
            last_error = Some(CliError::validation(
                "Generated plan failed sanity checks (CON-012.3). See errors above.",
            ));
            continue;
        }

        crate::progress::finish(&val_sp, "SPL validation passed");

        // ── Success! Write output ───────────────────────────────────
        if attempt > 1 {
            status!("Self-correction succeeded on attempt {attempt}.");
        }

        return write_output(output, &spl_text, &conclusions, &checks);
    }

    // All attempts exhausted
    eprintln!(
        "\nAll {MAX_ATTEMPTS} translation attempts failed. \
         The agent could not produce valid SPL."
    );
    Err(last_error.unwrap_or_else(|| CliError::new("Translation failed after all retries")))
}

/// Write the translated plan to output file or stdout.
fn write_output(
    output: Option<&Path>,
    spl_text: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    checks: &[Check],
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
// Error context for retries (REQ-012.3)
// ---------------------------------------------------------------------------

/// Build error context when SPL could not be extracted from agent output.
fn build_extraction_error_context(raw_output: &str) -> String {
    format!(
        "## Previous Attempt Failed\n\n\
         Could not extract SPL from your previous response. \
         Expected SPL inside a ```spl code fence.\n\n\
         Your raw output was:\n```\n{raw_output}\n```\n\n\
         Please fix your response. Respond with ONLY the SPL inside a ```spl code fence.\n"
    )
}

/// Build error context when SPL failed to parse.
fn build_parse_error_context(parse_error: &str, raw_output: &str) -> String {
    format!(
        "## Previous Attempt Failed\n\n\
         Your previous SPL output could not be parsed. The parse error was:\n\
         {parse_error}\n\n\
         Your raw output was:\n```\n{raw_output}\n```\n\n\
         Please fix the SPL syntax errors and try again. \
         Respond with ONLY the corrected SPL inside a ```spl code fence.\n"
    )
}

/// Build error context when SPL fails sanity checks.
fn build_sanity_error_context(errors: &[&str], spl_text: &str) -> String {
    let error_list = errors
        .iter()
        .enumerate()
        .map(|(i, msg)| format!("{}. {msg}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "## Previous Attempt Failed\n\n\
         Your previous SPL output failed the following sanity checks:\n\
         {error_list}\n\n\
         The SPL you generated was:\n```spl\n{spl_text}\n```\n\n\
         Please fix these issues and try again. \
         Respond with ONLY the corrected SPL inside a ```spl code fence.\n"
    )
}

// ---------------------------------------------------------------------------
// SPL extraction
// ---------------------------------------------------------------------------

/// Extract SPL content from agent output.
/// Tries: ```spl fence, ```lisp fence, bare ``` fence, raw SPL starting with '('.
fn extract_spl(output: &str) -> Option<String> {
    // Try ```spl or ```lisp fences first
    for marker in &["```spl\n", "```spl\r\n", "```lisp\n", "```lisp\r\n"] {
        if let Some(extracted) = extract_fenced(output, marker) {
            return Some(extracted);
        }
    }

    // Try bare ``` fence
    for marker in &["```\n", "```\r\n"] {
        if let Some(extracted) = extract_fenced(output, marker) {
            // Heuristic: must contain at least one s-expression
            if extracted.contains('(') {
                return Some(extracted);
            }
        }
    }

    // Try raw SPL (starts with comment or s-expression)
    let trimmed = output.trim();
    if trimmed.starts_with('(') || trimmed.starts_with(";;") {
        return Some(trimmed.to_string());
    }

    None
}

/// Extract content between a fence start marker and the closing ```.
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

// ---------------------------------------------------------------------------
// Sanity checks (CON-012.3)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum CheckLevel {
    Error,
    Warning,
}

struct Check {
    level: CheckLevel,
    message: String,
}

/// Run CON-012.3 sanity checks on the generated plan.
fn run_sanity_checks(
    theory: &spindle_core::theory::Theory,
    conclusions: &[spindle_core::conclusion::Conclusion],
) -> Vec<Check> {
    let mut checks = Vec::new();

    let task_names = task::extract_task_names(conclusions);
    let ready = task::extract_ready(conclusions);

    // Check 1: >= 1 task
    if task_names.is_empty() {
        checks.push(Check {
            level: CheckLevel::Error,
            message: "Plan has no tasks (expected at least one task-* fact)".to_string(),
        });
        return checks; // Further checks are meaningless without tasks
    }

    // Check 2: >= 1 initially-ready task
    if ready.is_empty() {
        checks.push(Check {
            level: CheckLevel::Error,
            message: "No initially-ready tasks found. \
                      At least one task needs (given no-deps-NAME) so it can be ready to start."
                .to_string(),
        });
    }

    // Check 3: no cycles in dependency graph
    if let Some(cycle_msg) = detect_cycles(theory) {
        checks.push(Check {
            level: CheckLevel::Error,
            message: cycle_msg,
        });
    }

    // Check 4: all deps resolve (dependency literals in readiness rules
    //          must correspond to either a task fact or a lifecycle literal)
    let unresolved = find_unresolved_deps(theory, &task_names);
    for dep in &unresolved {
        checks.push(Check {
            level: CheckLevel::Warning,
            message: format!(
                "Dependency '{}' in rule '{}' does not correspond to a known task",
                dep.literal, dep.rule_label
            ),
        });
    }

    checks
}

/// Detect cycles in the task dependency graph extracted from readiness rules.
///
/// Readiness rules have the form:
///   (normally r-ready-X (and task-X completed-Y ...) ready-X)
///
/// A dependency edge is: X depends on Y (for each completed-Y in the body).
fn detect_cycles(theory: &spindle_core::theory::Theory) -> Option<String> {
    // Build adjacency list: task -> set of tasks it depends on
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();

    for rule in theory.rules() {
        if rule.is_fact() {
            continue;
        }

        // Look for ready-X in the head to identify the task
        let head_task = rule.head.iter().find_map(|lit| {
            let name = lit.name();
            name.strip_prefix("ready-")
                .or_else(|| name.strip_prefix("ready_"))
                .map(|s| s.to_string())
        });

        if let Some(task_name) = head_task {
            for body_lit in rule.body.iter() {
                let dep_name = body_lit.name();
                // completed-Y means task_name depends on Y
                if let Some(dep_task) = dep_name
                    .strip_prefix("completed-")
                    .or_else(|| dep_name.strip_prefix("completed_"))
                {
                    deps.entry(task_name.clone())
                        .or_default()
                        .push(dep_task.to_string());
                }
            }
        }
    }

    // DFS-based cycle detection
    let all_tasks: HashSet<&str> = deps
        .keys()
        .map(|s| s.as_str())
        .chain(deps.values().flatten().map(|s| s.as_str()))
        .collect();

    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        White,
        Gray,
        Black,
    }

    let mut color: HashMap<&str, Color> = all_tasks.iter().map(|&t| (t, Color::White)).collect();

    fn dfs<'a>(
        node: &'a str,
        deps: &'a HashMap<String, Vec<String>>,
        color: &mut HashMap<&'a str, Color>,
        path: &mut Vec<&'a str>,
    ) -> Option<String> {
        color.insert(node, Color::Gray);
        path.push(node);

        if let Some(neighbors) = deps.get(node) {
            for neighbor in neighbors {
                match color.get(neighbor.as_str()) {
                    Some(Color::Gray) => {
                        // Found a cycle — build the cycle description
                        let cycle_start = path.iter().position(|&n| n == neighbor).unwrap();
                        let cycle: Vec<&str> = path[cycle_start..].to_vec();
                        return Some(format!(
                            "Circular dependency detected: {} -> {}",
                            cycle.join(" -> "),
                            neighbor
                        ));
                    }
                    Some(Color::White) | None => {
                        if let Some(msg) = dfs(neighbor, deps, color, path) {
                            return Some(msg);
                        }
                    }
                    Some(Color::Black) => {} // Already visited, no cycle through here
                }
            }
        }

        path.pop();
        color.insert(node, Color::Black);
        None
    }

    let tasks_sorted: Vec<&str> = {
        let mut v: Vec<&str> = all_tasks.into_iter().collect();
        v.sort();
        v
    };

    for &task in &tasks_sorted {
        if color.get(task) == Some(&Color::White) {
            let mut path = Vec::new();
            if let Some(msg) = dfs(task, &deps, &mut color, &mut path) {
                return Some(msg);
            }
        }
    }

    None
}

struct UnresolvedDep {
    literal: String,
    rule_label: String,
}

/// Find dependency references in readiness rules that don't correspond to known tasks.
fn find_unresolved_deps(
    theory: &spindle_core::theory::Theory,
    task_names: &[String],
) -> Vec<UnresolvedDep> {
    let task_set: HashSet<&str> = task_names.iter().map(|s| s.as_str()).collect();
    let mut unresolved = Vec::new();

    for rule in theory.rules() {
        if rule.is_fact() {
            continue;
        }

        // Only check readiness rules (head contains ready-*)
        let is_readiness_rule = rule.head.iter().any(|lit| {
            let name = lit.name();
            name.starts_with("ready-") || name.starts_with("ready_")
        });

        if !is_readiness_rule {
            continue;
        }

        for body_lit in rule.body.iter() {
            let dep_name = body_lit.name();
            // Check completed-* references
            if let Some(dep_task) = dep_name
                .strip_prefix("completed-")
                .or_else(|| dep_name.strip_prefix("completed_"))
                && !task_set.contains(dep_task)
            {
                unresolved.push(UnresolvedDep {
                    literal: dep_name.to_string(),
                    rule_label: rule.label.clone(),
                });
            }
        }
    }

    unresolved
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // ── SPL extraction tests ────────────────────────────────────────────

    #[test]
    fn extract_spl_from_spl_fence() {
        let output = "Here is the plan:\n\n```spl\n(given task-auth)\n```\n";
        let spl = extract_spl(output).unwrap();
        assert_eq!(spl, "(given task-auth)");
    }

    #[test]
    fn extract_spl_from_lisp_fence() {
        let output = "```lisp\n(given task-auth)\n(given task-tests)\n```";
        let spl = extract_spl(output).unwrap();
        assert!(spl.contains("(given task-auth)"));
        assert!(spl.contains("(given task-tests)"));
    }

    #[test]
    fn extract_spl_from_bare_fence() {
        let output = "```\n(given task-auth)\n```";
        let spl = extract_spl(output).unwrap();
        assert_eq!(spl, "(given task-auth)");
    }

    #[test]
    fn extract_spl_raw() {
        let output = "(given task-auth)\n(normally r1 task-auth ready-auth)";
        let spl = extract_spl(output).unwrap();
        assert!(spl.starts_with("(given"));
    }

    #[test]
    fn extract_spl_raw_comment() {
        let output = ";; Plan\n(given task-auth)";
        let spl = extract_spl(output).unwrap();
        assert!(spl.starts_with(";;"));
    }

    #[test]
    fn extract_spl_none_for_prose() {
        assert!(extract_spl("This is just prose with no SPL.").is_none());
    }

    #[test]
    fn extract_spl_none_for_empty() {
        assert!(extract_spl("").is_none());
    }

    // ── Sanity check tests ──────────────────────────────────────────────

    #[test]
    fn sanity_check_passes_valid_plan() {
        let spl = r#"
            (given task-auth)
            (given task-tests)
            (given no-deps-auth)

            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-tests (and task-tests completed-auth) ready-tests)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        let checks = run_sanity_checks(&theory, &conclusions);

        let errors: Vec<_> = checks
            .iter()
            .filter(|c| c.level == CheckLevel::Error)
            .collect();
        assert!(errors.is_empty(), "valid plan should have no errors");
    }

    #[test]
    fn sanity_check_no_tasks() {
        let spl = "(given bird)\n(normally r1 bird flies)";
        let theory = plan::parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        let checks = run_sanity_checks(&theory, &conclusions);

        assert!(
            checks
                .iter()
                .any(|c| c.level == CheckLevel::Error && c.message.contains("no tasks"))
        );
    }

    #[test]
    fn sanity_check_no_ready_tasks() {
        // task-auth exists but no no-deps-auth, so it can never become ready
        let spl = r#"
            (given task-auth)
            (normally r-ready-auth (and task-auth completed-setup) ready-auth)
            (given task-setup)
            (normally r-ready-setup (and task-setup completed-auth) ready-setup)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        let checks = run_sanity_checks(&theory, &conclusions);

        assert!(
            checks
                .iter()
                .any(|c| c.level == CheckLevel::Error && c.message.contains("initially-ready"))
        );
    }

    #[test]
    fn sanity_check_detects_cycle() {
        // A depends on B, B depends on A
        let spl = r#"
            (given task-a)
            (given task-b)
            (normally r-ready-a (and task-a completed-b) ready-a)
            (normally r-ready-b (and task-b completed-a) ready-b)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        let checks = run_sanity_checks(&theory, &conclusions);

        assert!(
            checks
                .iter()
                .any(|c| c.level == CheckLevel::Error && c.message.contains("Circular dependency"))
        );
    }

    #[test]
    fn sanity_check_unresolved_dep() {
        // task-auth depends on completed-nonexistent
        let spl = r#"
            (given task-auth)
            (normally r-ready-auth (and task-auth completed-nonexistent) ready-auth)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        let checks = run_sanity_checks(&theory, &conclusions);

        assert!(
            checks
                .iter()
                .any(|c| c.level == CheckLevel::Warning && c.message.contains("nonexistent"))
        );
    }

    // ── Cycle detection tests ───────────────────────────────────────────

    #[test]
    fn no_cycle_in_linear_chain() {
        let spl = r#"
            (given task-a)
            (given task-b)
            (given task-c)
            (given no-deps-a)
            (normally r-ready-a (and task-a no-deps-a) ready-a)
            (normally r-ready-b (and task-b completed-a) ready-b)
            (normally r-ready-c (and task-c completed-b) ready-c)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        assert!(detect_cycles(&theory).is_none());
    }

    #[test]
    fn detects_direct_cycle() {
        let spl = r#"
            (given task-a)
            (given task-b)
            (normally r-ready-a (and task-a completed-b) ready-a)
            (normally r-ready-b (and task-b completed-a) ready-b)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let cycle = detect_cycles(&theory);
        assert!(cycle.is_some());
        let msg = cycle.unwrap();
        assert!(msg.contains("Circular dependency"));
    }

    #[test]
    fn detects_transitive_cycle() {
        let spl = r#"
            (given task-a)
            (given task-b)
            (given task-c)
            (normally r-ready-a (and task-a completed-c) ready-a)
            (normally r-ready-b (and task-b completed-a) ready-b)
            (normally r-ready-c (and task-c completed-b) ready-c)
        "#;
        let theory = plan::parse_spl_string(spl).unwrap();
        let cycle = detect_cycles(&theory);
        assert!(cycle.is_some());
    }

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

    #[test]
    fn extraction_error_context_includes_raw_output() {
        let ctx = build_extraction_error_context("I don't know what SPL is");
        assert!(ctx.contains("Previous Attempt Failed"));
        assert!(ctx.contains("I don't know what SPL is"));
        assert!(ctx.contains("```spl code fence"));
    }

    #[test]
    fn parse_error_context_includes_error_and_output() {
        let ctx = build_parse_error_context(
            "unexpected token at line 3",
            "```spl\n(given task-auth\n```",
        );
        assert!(ctx.contains("Previous Attempt Failed"));
        assert!(ctx.contains("unexpected token at line 3"));
        assert!(ctx.contains("(given task-auth"));
        assert!(ctx.contains("fix the SPL syntax errors"));
    }

    #[test]
    fn sanity_error_context_includes_checks_and_spl() {
        let errors = vec![
            "No initially-ready tasks found.",
            "Circular dependency detected: a -> b -> a",
        ];
        let spl = "(given task-a)\n(given task-b)";
        let ctx = build_sanity_error_context(&errors, spl);
        assert!(ctx.contains("Previous Attempt Failed"));
        assert!(ctx.contains("No initially-ready tasks found."));
        assert!(ctx.contains("Circular dependency detected"));
        assert!(ctx.contains("(given task-a)"));
        assert!(ctx.contains("fix these issues"));
    }

    #[test]
    fn sanity_error_context_numbers_errors() {
        let errors = vec!["Error one", "Error two"];
        let ctx = build_sanity_error_context(&errors, "(given task-a)");
        assert!(ctx.contains("1. Error one"));
        assert!(ctx.contains("2. Error two"));
    }
}
