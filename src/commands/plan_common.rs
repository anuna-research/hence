// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared infrastructure for agent-driven plan pipelines (translate, review).
//!
//! Extracts common patterns:
//! - [`extract_fenced`] / [`extract_spl`]: extract content from fenced code blocks
//! - [`CheckLevel`] / [`Check`] / [`run_sanity_checks`]: CON-012.3 plan sanity checks
//! - [`detect_cycles`] / [`find_unresolved_deps`]: dependency graph analysis
//! - [`RetryLoop`]: retry loop with error-context accumulation
//! - Error context builders for retry feedback

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::task;

// ---------------------------------------------------------------------------
// Fenced block extraction
// ---------------------------------------------------------------------------

/// Extract content between a fence start marker and the closing ```.
pub fn extract_fenced(output: &str, marker: &str) -> Option<String> {
    let start = output.find(marker)?;
    let content_start = start + marker.len();
    let end = output[content_start..].find("```")?;
    let extracted = output[content_start..content_start + end].trim();
    if extracted.is_empty() {
        return None;
    }
    Some(extracted.to_string())
}

/// Extract SPL content from agent output.
/// Tries: ```spl fence, ```lisp fence, bare ``` fence, raw SPL starting with '('.
pub fn extract_spl(output: &str) -> Option<String> {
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

// ---------------------------------------------------------------------------
// Sanity checks (CON-012.3)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum CheckLevel {
    Error,
    Warning,
}

pub struct Check {
    pub level: CheckLevel,
    pub message: String,
}

/// Run CON-012.3 sanity checks on a generated/loaded plan.
pub fn run_sanity_checks(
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

// ---------------------------------------------------------------------------
// Cycle detection
// ---------------------------------------------------------------------------

/// Detect cycles in the task dependency graph extracted from readiness rules.
///
/// Readiness rules have the form:
///   (normally r-ready-X (and task-X completed-Y ...) ready-X)
///
/// A dependency edge is: X depends on Y (for each completed-Y in the body).
pub fn detect_cycles(theory: &spindle_core::theory::Theory) -> Option<String> {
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
// Error context builders for retry feedback (REQ-012.3)
// ---------------------------------------------------------------------------

/// Build error context when SPL could not be extracted from agent output.
pub fn build_extraction_error_context(raw_output: &str) -> String {
    format!(
        "## Previous Attempt Failed\n\n\
         Could not extract SPL from your previous response. \
         Expected SPL inside a ```spl code fence.\n\n\
         Your raw output was:\n```\n{raw_output}\n```\n\n\
         Please fix your response. Respond with ONLY the SPL inside a ```spl code fence.\n"
    )
}

/// Build error context when SPL failed to parse.
pub fn build_parse_error_context(parse_error: &str, raw_output: &str) -> String {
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
pub fn build_sanity_error_context(errors: &[&str], spl_text: &str) -> String {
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
// Retry loop
// ---------------------------------------------------------------------------

/// Outcome of a single attempt in the retry loop.
pub enum AttemptOutcome<T> {
    /// The attempt succeeded with a value.
    Success(T),
    /// The attempt failed; include error context for the next attempt and the error.
    Retry {
        error_context: String,
        error: CliError,
    },
    /// A fatal error that should not be retried.
    Fatal(CliError),
}

/// Run a closure up to `max_attempts` times, threading error context between attempts.
///
/// On each attempt, the closure receives the base prompt augmented with any
/// error context from the previous attempt. If all attempts fail, the last
/// error is returned.
pub fn retry_loop<T, F>(
    max_attempts: u32,
    base_prompt: &str,
    mut attempt_fn: F,
) -> Result<T, CliError>
where
    F: FnMut(u32, &str) -> AttemptOutcome<T>,
{
    let mut error_context: Option<String> = None;
    let mut last_error: Option<CliError> = None;

    for attempt in 1..=max_attempts {
        if attempt > 1 {
            crate::status!(
                "\nRetry {}/{} (attempt {}/{})...",
                attempt - 1,
                max_attempts - 1,
                attempt,
                max_attempts
            );
        }

        // Build prompt: base + any error context from previous attempt
        let prompt = match &error_context {
            Some(ctx) => format!("{base_prompt}\n{ctx}"),
            None => base_prompt.to_string(),
        };

        match attempt_fn(attempt, &prompt) {
            AttemptOutcome::Success(value) => {
                if attempt > 1 {
                    crate::status!("Self-correction succeeded on attempt {attempt}.");
                }
                return Ok(value);
            }
            AttemptOutcome::Retry {
                error_context: ctx,
                error,
            } => {
                error_context = Some(ctx);
                last_error = Some(error);
                continue;
            }
            AttemptOutcome::Fatal(e) => return Err(e),
        }
    }

    Err(last_error.unwrap_or_else(|| CliError::new("Operation failed after all retries")))
}

// ---------------------------------------------------------------------------
// Provider validation
// ---------------------------------------------------------------------------

/// Validate that a provider is specified and exists. Returns the provider ID.
pub fn require_provider<'a>(
    agent: Option<&'a str>,
    command_name: &str,
) -> Result<&'a str, CliError> {
    let provider_id = agent.ok_or_else(|| {
        CliError::validation(format!(
            "{command_name} requires an agent provider. Use --agent <provider> or set HENCE_AGENT."
        ))
    })?;

    crate::providers::custom::init_custom_providers();

    crate::providers::custom::get_provider(provider_id).ok_or_else(|| {
        let available: Vec<&str> = crate::providers::custom::all_providers()
            .iter()
            .map(|p| p.id)
            .collect();
        CliError::validation(format!(
            "Unknown provider: '{provider_id}'. Available: {}",
            available.join(", ")
        ))
    })?;

    Ok(provider_id)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan;
    use spindle_core::reason;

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

    // ── Fenced extraction tests ─────────────────────────────────────────

    #[test]
    fn extract_fenced_json() {
        let output = "```json\n{\"ready\": true}\n```";
        let block = extract_fenced(output, "```json\n").unwrap();
        assert_eq!(block, "{\"ready\": true}");
    }

    #[test]
    fn extract_fenced_bare() {
        let output = "```\n{\"ready\": true}\n```";
        let block = extract_fenced(output, "```\n").unwrap();
        assert_eq!(block, "{\"ready\": true}");
    }

    #[test]
    fn extract_fenced_none() {
        assert!(extract_fenced("no code fence here", "```json\n").is_none());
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

    // ── Error context builder tests (REQ-012.3) ─────────────────────────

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

    // ── Retry loop tests ────────────────────────────────────────────────

    #[test]
    fn retry_loop_succeeds_first_attempt() {
        let result: Result<i32, CliError> =
            retry_loop(3, "prompt", |_attempt, _prompt| AttemptOutcome::Success(42));
        assert_eq!(result.unwrap(), 42);
    }

    #[test]
    fn retry_loop_succeeds_after_retry() {
        let result: Result<i32, CliError> = retry_loop(3, "prompt", |attempt, _prompt| {
            if attempt < 2 {
                AttemptOutcome::Retry {
                    error_context: "try again".to_string(),
                    error: CliError::new("failed"),
                }
            } else {
                AttemptOutcome::Success(42)
            }
        });
        assert_eq!(result.unwrap(), 42);
    }

    #[test]
    fn retry_loop_exhausts_attempts() {
        let result: Result<i32, CliError> =
            retry_loop(3, "prompt", |_attempt, _prompt| AttemptOutcome::Retry {
                error_context: "try again".to_string(),
                error: CliError::new("always fails"),
            });
        assert!(result.is_err());
    }

    #[test]
    fn retry_loop_fatal_stops_immediately() {
        let mut call_count = 0u32;
        let result: Result<i32, CliError> = retry_loop(3, "prompt", |_attempt, _prompt| {
            call_count += 1;
            AttemptOutcome::Fatal(CliError::new("fatal"))
        });
        assert!(result.is_err());
        assert_eq!(call_count, 1);
    }

    #[test]
    fn retry_loop_threads_error_context() {
        let result: Result<i32, CliError> = retry_loop(3, "base", |attempt, prompt| {
            if attempt == 1 {
                AttemptOutcome::Retry {
                    error_context: "CORRECTION_HINT".to_string(),
                    error: CliError::new("failed"),
                }
            } else {
                // On retry, prompt should contain the error context
                assert!(
                    prompt.contains("CORRECTION_HINT"),
                    "retry prompt should contain error context"
                );
                AttemptOutcome::Success(42)
            }
        });
        assert_eq!(result.unwrap(), 42);
    }
}
