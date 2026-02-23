// SPDX-License-Identifier: AGPL-3.0-or-later

//! Review command — invoke a headless agent to review a plan for issues and ambiguities.
//!
//! Pipeline:
//! 1. Load and parse plan via spindle-parser (reject invalid SPL before agent invocation)
//! 2. Extract task list and metadata
//! 3. Assemble review prompt (full plan SPL + task summary + ambiguity checklist +
//!    CON-013.1 JSON schema + optional --context)
//! 4. Invoke agent via invoke_headless() (REQ-011)
//! 5. Parse JSON findings from response
//! 6. Display findings grouped by severity
//! 7. Print summary and exit code

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::error::CliError;
use crate::headless::{HeadlessInvocation, invoke_headless};
use crate::plan;
use crate::providers::custom;
#[allow(unused_imports)]
use crate::status;
use crate::task;

// ---------------------------------------------------------------------------
// JSON schema for review findings (CON-013.1)
// ---------------------------------------------------------------------------

/// A single review finding from the agent.
#[derive(Debug, Deserialize)]
struct Finding {
    severity: String,
    #[serde(default)]
    task: Option<String>,
    message: String,
}

/// Top-level review response from the agent.
#[derive(Debug, Deserialize)]
struct ReviewResponse {
    findings: Vec<Finding>,
    summary: String,
    ready: bool,
}

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Run the review pipeline.
pub fn run(
    file: &str,
    agent: Option<&str>,
    context: Option<&str>,
    json: bool,
) -> Result<(), CliError> {
    // ── 1. Require agent ────────────────────────────────────────────────
    let provider_id = agent.ok_or_else(|| {
        CliError::validation(
            "Review requires an agent provider. Use --agent <provider> or set HENCE_AGENT.",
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

    // ── 2. Load and parse plan (reject invalid SPL before agent invocation)
    status!("Loading plan: {file}");
    let plan_result = plan::load_and_reason(file)?;

    // ── 3. Extract task list and metadata ────────────────────────────────
    let tasks = task::build_task_list(&plan_result.conclusions);
    let task_names = task::extract_task_names(&plan_result.conclusions);

    // ── 4. Load raw plan text for the prompt ─────────────────────────────
    let plan_text = load_plan_text(file)?;

    // ── 5. Build task summary ────────────────────────────────────────────
    let task_summary = build_task_summary(&tasks);

    // ── 6. Assemble review prompt ────────────────────────────────────────
    let prompt = assemble_prompt(&plan_text, &task_summary, &task_names, context);

    // ── 7. Invoke agent headlessly (REQ-011) ─────────────────────────────
    let cwd = std::env::current_dir()
        .map_err(|e| CliError::new(format!("Failed to get current directory: {e}")))?;

    status!("Invoking {provider_id} for plan review...");
    let inv = HeadlessInvocation {
        provider: provider_id,
        prompt: &prompt,
        cwd: &cwd,
        timeout: Duration::from_secs(300),
    };
    let result = invoke_headless(&inv)?;

    if let Some(code) = result.exit_code
        && code != 0
    {
        eprintln!("Warning: agent exited with code {code}");
    }

    // ── 8. Parse JSON findings from response ─────────────────────────────
    let output = result.output.trim();
    if output.is_empty() {
        eprintln!("Warning: agent returned empty output");
        return Err(CliError::silent(1));
    }

    match parse_review_response(output) {
        Ok(response) => {
            if json {
                display_json(&response)?;
            } else {
                display_findings(&response);
            }

            if response.ready {
                Ok(())
            } else {
                Err(CliError::silent(1))
            }
        }
        Err(_) => {
            // Invalid JSON falls back to raw text display with parse warning
            eprintln!("Warning: could not parse agent response as JSON (CON-013.1 schema)");
            eprintln!("Displaying raw agent output:\n");
            println!("{output}");
            Err(CliError::silent(1))
        }
    }
}

// ---------------------------------------------------------------------------
// Plan text loading
// ---------------------------------------------------------------------------

/// Load the raw SPL text from a plan locator (file, URL, or P2P passphrase).
fn load_plan_text(file_or_url: &str) -> Result<String, CliError> {
    use crate::locator::PlanLocator;

    let locator = PlanLocator::parse(file_or_url)?;

    match &locator {
        PlanLocator::P2P { passphrase, .. } => load_p2p_text(passphrase),
        PlanLocator::Remote { url } => load_remote_text(url),
        PlanLocator::File { path } => {
            let p = Path::new(path);
            if !p.exists() {
                return Err(CliError::new(format!("File not found: {path}")));
            }
            std::fs::read_to_string(p)
                .map_err(|e| CliError::new(format!("Failed to read {path}: {e}")))
        }
    }
}

/// Load raw text from a P2P plan replica.
fn load_p2p_text(passphrase: &str) -> Result<String, CliError> {
    use crate::storage;

    let entry = storage::lookup_plan(passphrase)?
        .ok_or_else(|| CliError::validation(format!("Unknown P2P plan: {passphrase}")))?;

    let enc_key = storage::derive_encryption_key(passphrase);
    let replica_path = Path::new(&entry.replica_path);

    if !replica_path.exists() {
        return Ok(String::new());
    }

    if storage::is_encrypted(replica_path)? {
        let (text, _) = storage::load_encrypted_text(&enc_key, replica_path)?;
        Ok(text)
    } else {
        std::fs::read_to_string(replica_path)
            .map_err(|e| CliError::new(format!("Failed to read replica: {e}")))
    }
}

/// Load raw text from a remote hence.run plan.
fn load_remote_text(url: &str) -> Result<String, CliError> {
    use crate::commands::remote::client;

    let token = client::extract_token(url)
        .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;

    let forms = client::fetch_log(&token)?;
    Ok(forms.join("\n"))
}

// ---------------------------------------------------------------------------
// Task summary
// ---------------------------------------------------------------------------

/// Build a human-readable task summary from the task list.
fn build_task_summary(tasks: &[task::Task]) -> String {
    if tasks.is_empty() {
        return "No tasks found in plan.".to_string();
    }

    let mut lines = Vec::new();
    lines.push(format!("Tasks ({} total):", tasks.len()));

    for t in tasks {
        let state = match t.state {
            task::TaskState::Backlog => "backlog",
            task::TaskState::Ready => "ready",
            task::TaskState::InProgress => "in-progress",
            task::TaskState::Blocked => "blocked",
            task::TaskState::UpstreamBlocked => "upstream-blocked",
            task::TaskState::Done => "done",
        };
        let agents = if t.assigned_to.is_empty() {
            String::new()
        } else {
            format!(" (assigned: {})", t.assigned_to.join(", "))
        };
        lines.push(format!("  - {}: {}{}", t.name, state, agents));
    }

    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Prompt assembly
// ---------------------------------------------------------------------------

/// Assemble the full review prompt for the agent.
fn assemble_prompt(
    plan_text: &str,
    task_summary: &str,
    task_names: &[String],
    context: Option<&str>,
) -> String {
    let mut parts = Vec::new();

    parts.push("You are a plan reviewer for SPL (Spindle Planning Language) plans used in multi-agent LLM coordination.\n\
                 Your job is to review the plan for issues, ambiguities, and potential problems.\n".to_string());

    // Full plan SPL
    parts.push("## Plan SPL\n".to_string());
    parts.push(format!("```spl\n{plan_text}\n```\n"));

    // Task summary
    parts.push(format!("## Task Summary\n\n{task_summary}\n"));

    // Ambiguity checklist (REQ-013.2)
    parts.push("## Ambiguity Detection Checklist (REQ-013.2)\n\
                 Examine the plan for each of the following ambiguity categories:\n\
                 1. **Specific objectives** — Are all task objectives specific enough to implement without clarification? Flag vague objectives as warnings.\n\
                 2. **Acceptance criteria** — Do all tasks have acceptance criteria (explicit or inferrable from metadata)? Flag missing acceptance criteria as warnings.\n\
                 3. **Complete dependencies** — Are dependency relationships complete (no missing edges)? Flag missing dependencies as errors.\n\
                 4. **Missing edges** — Are there tasks that should depend on each other but don't? Flag missing edges as errors.\n\
                 5. **Undeclared external deps** — Are there external dependencies (APIs, services, databases) that are assumed but not declared? Flag undeclared external dependencies as warnings.\n\
                 6. **Contradictions** — Are there contradictory objectives between tasks? Flag contradictions as errors.\n\
                 7. **Appropriate evaluate-checks** — Are `evaluate-checks` commands (from task metadata) appropriate for the task objectives? Flag inappropriate or missing checks as warnings.\n".to_string());

    // Task names for reference
    if !task_names.is_empty() {
        parts.push(format!(
            "## Known Task Names\n\n{}\n",
            task_names
                .iter()
                .map(|t| format!("- {t}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }

    // Optional user context
    if let Some(ctx) = context {
        parts.push(format!("## Additional Context\n\n{ctx}\n"));
    }

    // CON-013.1 JSON schema
    parts.push("## Response Format (CON-013.1)\n\n\
                 You MUST respond with ONLY a JSON object matching this schema. No markdown, no explanation outside the JSON.\n\n\
                 ```json\n\
                 {\n\
                 \x20 \"findings\": [\n\
                 \x20   {\n\
                 \x20     \"severity\": \"error\" | \"warning\" | \"info\",\n\
                 \x20     \"task\": \"task-name or null if plan-level\",\n\
                 \x20     \"message\": \"Description of the issue\"\n\
                 \x20   }\n\
                 \x20 ],\n\
                 \x20 \"summary\": \"Brief overall assessment of the plan\",\n\
                 \x20 \"ready\": true | false\n\
                 }\n\
                 ```\n\n\
                 - Set `ready` to `true` only if there are no errors and the plan is ready for execution.\n\
                 - Set `ready` to `false` if there are any errors or critical issues.\n\
                 - Use severity \"error\" for blocking issues, \"warning\" for non-blocking concerns, \"info\" for suggestions.\n".to_string());

    parts.join("\n")
}

// ---------------------------------------------------------------------------
// Response parsing
// ---------------------------------------------------------------------------

/// Parse the review response from agent output.
/// Tries to extract JSON from the output, handling cases where the agent
/// wraps JSON in markdown code fences.
fn parse_review_response(output: &str) -> Result<ReviewResponse, CliError> {
    // Try direct parse first
    if let Ok(response) = serde_json::from_str::<ReviewResponse>(output) {
        return Ok(response);
    }

    // Try extracting JSON from markdown code fences
    if let Some(json_str) = extract_json_block(output)
        && let Ok(response) = serde_json::from_str::<ReviewResponse>(json_str)
    {
        return Ok(response);
    }

    // Try finding the first { ... } block
    if let Some(start) = output.find('{')
        && let Some(end) = output.rfind('}')
    {
        let candidate = &output[start..=end];
        if let Ok(response) = serde_json::from_str::<ReviewResponse>(candidate) {
            return Ok(response);
        }
    }

    Err(CliError::parse("Failed to parse review response as JSON"))
}

/// Extract content from a ```json ... ``` or ``` ... ``` code fence.
fn extract_json_block(output: &str) -> Option<&str> {
    let start_markers = ["```json\n", "```json\r\n", "```\n", "```\r\n"];

    for marker in &start_markers {
        if let Some(start) = output.find(marker) {
            let content_start = start + marker.len();
            if let Some(end) = output[content_start..].find("```") {
                return Some(output[content_start..content_start + end].trim());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Display
// ---------------------------------------------------------------------------

/// Display findings grouped by severity.
fn display_findings(response: &ReviewResponse) {
    let errors: Vec<_> = response
        .findings
        .iter()
        .filter(|f| f.severity == "error")
        .collect();
    let warnings: Vec<_> = response
        .findings
        .iter()
        .filter(|f| f.severity == "warning")
        .collect();
    let infos: Vec<_> = response
        .findings
        .iter()
        .filter(|f| f.severity == "info")
        .collect();

    if !errors.is_empty() {
        println!("Errors ({}):", errors.len());
        for f in &errors {
            print_finding(f, "  ");
        }
        println!();
    }

    if !warnings.is_empty() {
        println!("Warnings ({}):", warnings.len());
        for f in &warnings {
            print_finding(f, "  ");
        }
        println!();
    }

    if !infos.is_empty() {
        println!("Info ({}):", infos.len());
        for f in &infos {
            print_finding(f, "  ");
        }
        println!();
    }

    // Summary
    println!("Summary: {}", response.summary);
    println!(
        "Ready: {} ({} errors, {} warnings, {} info)",
        if response.ready { "yes" } else { "no" },
        errors.len(),
        warnings.len(),
        infos.len(),
    );
}

/// Print a single finding with indentation.
fn print_finding(finding: &Finding, indent: &str) {
    let task_label = finding
        .task
        .as_deref()
        .map(|t| format!("[{t}] "))
        .unwrap_or_default();
    println!("{indent}{task_label}{}", finding.message);
}

/// Display the review response as JSON.
fn display_json(response: &ReviewResponse) -> Result<(), CliError> {
    let json = serde_json::json!({
        "findings": response.findings.iter().map(|f| {
            serde_json::json!({
                "severity": f.severity,
                "task": f.task,
                "message": f.message,
            })
        }).collect::<Vec<_>>(),
        "summary": response.summary,
        "ready": response.ready,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&json)
            .map_err(|e| CliError::new(format!("JSON serialization error: {e}")))?
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_review_response() {
        let json = r#"{
            "findings": [
                {"severity": "error", "task": "auth", "message": "Missing dependency"},
                {"severity": "warning", "task": null, "message": "No description"},
                {"severity": "info", "message": "Consider adding tests"}
            ],
            "summary": "Plan has issues",
            "ready": false
        }"#;

        let response = parse_review_response(json).unwrap();
        assert!(!response.ready);
        assert_eq!(response.findings.len(), 3);
        assert_eq!(response.findings[0].severity, "error");
        assert_eq!(response.findings[0].task.as_deref(), Some("auth"));
        assert_eq!(response.findings[1].task, None);
        assert_eq!(response.findings[2].task, None);
        assert_eq!(response.summary, "Plan has issues");
    }

    #[test]
    fn parse_ready_response() {
        let json = r#"{"findings": [], "summary": "Plan looks good", "ready": true}"#;
        let response = parse_review_response(json).unwrap();
        assert!(response.ready);
        assert!(response.findings.is_empty());
    }

    #[test]
    fn parse_response_from_code_fence() {
        let output = "Here is my review:\n\n```json\n{\"findings\": [], \"summary\": \"OK\", \"ready\": true}\n```\n";
        let response = parse_review_response(output).unwrap();
        assert!(response.ready);
    }

    #[test]
    fn parse_response_embedded_json() {
        let output = "The review results are: {\"findings\": [{\"severity\": \"warning\", \"message\": \"test\"}], \"summary\": \"OK\", \"ready\": false} end";
        let response = parse_review_response(output).unwrap();
        assert!(!response.ready);
        assert_eq!(response.findings.len(), 1);
    }

    #[test]
    fn parse_response_invalid_json() {
        let output = "This is not JSON at all";
        assert!(parse_review_response(output).is_err());
    }

    #[test]
    fn extract_json_block_from_markdown() {
        let output = "```json\n{\"ready\": true}\n```";
        let block = extract_json_block(output).unwrap();
        assert_eq!(block, "{\"ready\": true}");
    }

    #[test]
    fn extract_json_block_bare_fence() {
        let output = "```\n{\"ready\": true}\n```";
        let block = extract_json_block(output).unwrap();
        assert_eq!(block, "{\"ready\": true}");
    }

    #[test]
    fn extract_json_block_none() {
        assert!(extract_json_block("no code fence here").is_none());
    }

    #[test]
    fn build_task_summary_empty() {
        let summary = build_task_summary(&[]);
        assert_eq!(summary, "No tasks found in plan.");
    }

    #[test]
    fn build_task_summary_with_tasks() {
        let tasks = vec![
            task::Task {
                name: "auth".to_string(),
                state: task::TaskState::Ready,
                assigned_to: vec!["coder".to_string()],
                supervision: Default::default(),
            },
            task::Task {
                name: "tests".to_string(),
                state: task::TaskState::Backlog,
                assigned_to: vec![],
                supervision: Default::default(),
            },
        ];
        let summary = build_task_summary(&tasks);
        assert!(summary.contains("Tasks (2 total):"));
        assert!(summary.contains("auth: ready (assigned: coder)"));
        assert!(summary.contains("tests: backlog"));
    }

    #[test]
    fn prompt_contains_ambiguity_checklist() {
        let plan_text = "task(auth). task(deploy).";
        let task_summary = "Tasks (2 total):\n  - auth: ready\n  - deploy: backlog";
        let task_names = vec!["auth".to_string(), "deploy".to_string()];

        let prompt = assemble_prompt(plan_text, task_summary, &task_names, None);

        // REQ-013.2: all 7 checklist items must be present
        assert!(prompt.contains("Ambiguity Detection Checklist"));
        assert!(prompt.contains("Specific objectives"));
        assert!(prompt.contains("Acceptance criteria"));
        assert!(prompt.contains("Complete dependencies"));
        assert!(prompt.contains("Missing edges"));
        assert!(prompt.contains("Undeclared external deps"));
        assert!(prompt.contains("Contradictions"));
        assert!(prompt.contains("Appropriate evaluate-checks"));
    }

    // ── TEST-013.1: Prompt assembly ──────────────────────────

    #[test]
    fn prompt_includes_plan_text() {
        let plan_text = "(given task-auth)\n(normally r-auth task-auth ready-auth)";
        let prompt = assemble_prompt(plan_text, "Tasks (1 total):", &[], None);
        assert!(
            prompt.contains(plan_text),
            "prompt must include full plan SPL text"
        );
    }

    #[test]
    fn prompt_includes_task_summary() {
        let summary = "Tasks (2 total):\n  - auth: ready (assigned: coder)\n  - deploy: blocked";
        let prompt = assemble_prompt("(given task-auth)", summary, &[], None);
        assert!(prompt.contains(summary), "prompt must include task summary");
    }

    #[test]
    fn prompt_includes_context_when_provided() {
        let prompt = assemble_prompt("plan", "summary", &[], Some("Rust + Axum web framework"));
        assert!(prompt.contains("Additional Context"));
        assert!(prompt.contains("Rust + Axum web framework"));
    }

    #[test]
    fn prompt_excludes_context_when_none() {
        let prompt = assemble_prompt("plan", "summary", &[], None);
        assert!(
            !prompt.contains("Additional Context"),
            "no context section when context is None"
        );
    }

    #[test]
    fn prompt_includes_json_schema() {
        let prompt = assemble_prompt("plan", "summary", &[], None);
        assert!(prompt.contains("CON-013.1"));
        assert!(prompt.contains("\"findings\""));
        assert!(prompt.contains("\"severity\""));
        assert!(prompt.contains("\"summary\""));
        assert!(prompt.contains("\"ready\""));
    }

    #[test]
    fn prompt_includes_task_names() {
        let names = vec![
            "auth".to_string(),
            "deploy".to_string(),
            "tests".to_string(),
        ];
        let prompt = assemble_prompt("plan", "summary", &names, None);
        assert!(prompt.contains("Known Task Names"));
        assert!(prompt.contains("- auth"));
        assert!(prompt.contains("- deploy"));
        assert!(prompt.contains("- tests"));
    }

    #[test]
    fn prompt_omits_task_names_when_empty() {
        let prompt = assemble_prompt("plan", "summary", &[], None);
        assert!(!prompt.contains("Known Task Names"));
    }

    // ── TEST-013.2: Finding severity categorization ─────────

    #[test]
    fn parse_findings_all_severities_and_tasks() {
        let json = r#"{
            "findings": [
                {"severity": "error", "task": "auth", "message": "Circular dependency"},
                {"severity": "warning", "task": "deploy", "message": "Vague objective"},
                {"severity": "warning", "message": "Undeclared database dependency"},
                {"severity": "info", "task": "tests", "message": "Consider integration tests"}
            ],
            "summary": "Plan needs work",
            "ready": false
        }"#;
        let response = parse_review_response(json).unwrap();
        assert!(!response.ready);
        assert_eq!(response.findings.len(), 4);

        let errors: Vec<_> = response
            .findings
            .iter()
            .filter(|f| f.severity == "error")
            .collect();
        let warnings: Vec<_> = response
            .findings
            .iter()
            .filter(|f| f.severity == "warning")
            .collect();
        let infos: Vec<_> = response
            .findings
            .iter()
            .filter(|f| f.severity == "info")
            .collect();

        assert_eq!(errors.len(), 1);
        assert_eq!(warnings.len(), 2);
        assert_eq!(infos.len(), 1);

        assert_eq!(errors[0].task.as_deref(), Some("auth"));
        assert_eq!(warnings[0].task.as_deref(), Some("deploy"));
        assert!(warnings[1].task.is_none());
        assert_eq!(infos[0].task.as_deref(), Some("tests"));
    }
}
