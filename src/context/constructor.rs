// SPDX-License-Identifier: AGPL-3.0-or-later

//! Context Constructor — assembles an agent prompt from the 4-layer context model.
//!
//! Layers (in priority order):
//! 1. **Plan Meta** — description, depends-context, note from `(meta task-X ...)`
//! 2. **Agent Memory** — high-confidence entries from the agent's memory store
//! 3. **Repo Context** — CLAUDE.md / .cursorrules from the worktree
//! 4. **Live Events** — (reserved for future use via the Context Updater)
//!
//! Each element is tracked with an estimated token cost (`content.len() / 4`).
//! When the cumulative cost exceeds the token budget the remaining candidates
//! are recorded as excluded and the assembly stops.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::CliError;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Default token budget when neither the task meta nor the CLI flag specifies one.
const DEFAULT_TOKEN_BUDGET: usize = 8000;

/// Default number of most-recent results rows to include from `results.tsv`.
const DEFAULT_EXPERIMENT_RESULTS_COUNT: usize = 10;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// A single context element selected for inclusion in the prompt.
#[derive(Debug, Clone, Serialize)]
pub struct ContextElement {
    pub source: String,
    pub content: String,
    pub token_cost: usize,
    pub priority: ContextLayer,
}

/// The four context layers, ordered from highest to lowest priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ContextLayer {
    PlanMeta = 0,
    AgentMemory = 1,
    RepoContext = 2,
    #[allow(dead_code)]
    LiveEvents = 3,
}

/// Manifest recording what was included and what was excluded from the prompt.
#[derive(Debug, Clone, Serialize)]
pub struct ContextManifest {
    pub task_id: String,
    pub token_budget: usize,
    pub tokens_used: usize,
    pub elements_selected: Vec<ContextElement>,
    pub elements_excluded: Vec<ExcludedElement>,
    pub constructed_at: String,
}

/// An element that was considered but not included in the prompt.
#[derive(Debug, Clone, Serialize)]
pub struct ExcludedElement {
    pub source: String,
    pub reason: String,
    pub token_cost: usize,
}

/// Plan-level metadata extracted from `(meta task-X ...)`.
#[derive(Debug, Clone)]
pub struct TaskMeta {
    pub description: Option<String>,
    pub context_files: Vec<String>,
    pub token_budget: Option<usize>,
    pub provider: Option<String>,
    pub depends_context: Option<String>,
    pub note: Option<String>,
    pub evaluate_checks: Vec<String>,
    pub evaluate_threshold: Option<f64>,
    pub lease_ttl: Option<String>,
    pub idle_timeout: Option<String>,
    pub timeout: Option<String>,
    pub max_retries: Option<u32>,
    pub repeatable: bool,
    /// When false, the evaluator skips branch merge, preserving the branch for
    /// downstream inspection. Defaults to true.
    pub auto_merge: bool,
    /// Experiment metric name (e.g. "accuracy", "latency").
    pub experiment_metric: Option<String>,
    /// Metric optimization direction: "higher"/"maximize" or "lower"/"minimize".
    pub metric_direction: Option<String>,
    /// Time budget for the task as an ISO 8601 duration (e.g. "PT30M").
    pub time_budget: Option<String>,
    /// File the agent is allowed/expected to modify.
    pub modifiable_file: Option<String>,
}

impl Default for TaskMeta {
    fn default() -> Self {
        Self {
            description: None,
            context_files: Vec::new(),
            token_budget: None,
            provider: None,
            depends_context: None,
            note: None,
            evaluate_checks: Vec::new(),
            evaluate_threshold: None,
            lease_ttl: None,
            idle_timeout: None,
            timeout: None,
            max_retries: None,
            repeatable: false,
            auto_merge: true,
            experiment_metric: None,
            metric_direction: None,
            time_budget: None,
            modifiable_file: None,
        }
    }
}

/// Configuration passed to [`assemble_prompt`].
pub struct ConstructorConfig {
    pub task_id: String,
    pub worktree_path: PathBuf,
    #[allow(dead_code)]
    pub agent_fingerprint: String,
    pub token_budget: Option<usize>,
    pub task_meta: TaskMeta,
    pub memory_entries: Vec<MemoryContext>,
    #[allow(dead_code)]
    pub plan_ref: String,
}

/// A pre-queried memory entry for context inclusion.
#[derive(Debug, Clone)]
pub struct MemoryContext {
    pub key: String,
    pub content: String,
    pub memory_type: String,
    pub confidence: f64,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Assemble the agent prompt from the 4-layer context model.
///
/// Returns `(prompt_text, manifest)`.
pub fn assemble_prompt(config: &ConstructorConfig) -> Result<(String, ContextManifest), CliError> {
    // Determine effective token budget (task meta > CLI flag > default).
    let budget = config
        .task_meta
        .token_budget
        .or(config.token_budget)
        .unwrap_or(DEFAULT_TOKEN_BUDGET);

    let mut selected: Vec<ContextElement> = Vec::new();
    let mut excluded: Vec<ExcludedElement> = Vec::new();
    let mut tokens_used: usize = 0;

    // Collect all candidate elements in priority order, then filter by budget.

    // ----- Layer 0: Plan Meta -----
    let mut candidates: Vec<(String, String, ContextLayer)> = Vec::new();

    if let Some(ref desc) = config.task_meta.description {
        candidates.push((
            "plan-meta/description".to_string(),
            desc.clone(),
            ContextLayer::PlanMeta,
        ));
    }
    if let Some(ref dep) = config.task_meta.depends_context {
        candidates.push((
            "plan-meta/depends-context".to_string(),
            dep.clone(),
            ContextLayer::PlanMeta,
        ));
    }
    if let Some(ref note) = config.task_meta.note {
        candidates.push((
            "plan-meta/note".to_string(),
            note.clone(),
            ContextLayer::PlanMeta,
        ));
    }

    // ----- Layer 1: Agent Memory (sorted by confidence descending) -----
    let mut memories = config.memory_entries.clone();
    memories.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for mem in &memories {
        candidates.push((
            format!("memory/{}/{}", mem.memory_type, mem.key),
            mem.content.clone(),
            ContextLayer::AgentMemory,
        ));
    }

    // ----- Layer 2: Repo Context (CLAUDE.md or .cursorrules) -----
    let repo_files = ["CLAUDE.md", ".cursorrules"];
    for name in &repo_files {
        let path = config.worktree_path.join(name);
        if let Ok(content) = std::fs::read_to_string(&path) {
            candidates.push((
                format!("repo-context/{name}"),
                content,
                ContextLayer::RepoContext,
            ));
        }
    }

    // ----- Plan meta context-files (read from worktree) -----
    for cf in &config.task_meta.context_files {
        let path = config.worktree_path.join(cf);
        match std::fs::read_to_string(&path) {
            Ok(content) => {
                candidates.push((
                    format!("context-file/{cf}"),
                    content,
                    ContextLayer::RepoContext,
                ));
            }
            Err(_) => {
                excluded.push(ExcludedElement {
                    source: format!("context-file/{cf}"),
                    reason: "file not found".to_string(),
                    token_cost: 0,
                });
            }
        }
    }

    // ----- Refinement-loop context (when task is repeatable with evaluate checks) -----
    if config.task_meta.repeatable && !config.task_meta.evaluate_checks.is_empty() {
        // Iteration number and history from refinement-log.tsv
        let log_path = config.worktree_path.join("refinement-log.tsv");
        let iteration: usize;
        if let Ok(content) = std::fs::read_to_string(&log_path) {
            let lines: Vec<&str> = content.lines().collect();
            let data_rows = if lines.len() > 1 { &lines[1..] } else { &[] };
            iteration = data_rows.len() + 1;

            if !data_rows.is_empty() {
                let mut table = String::new();
                table.push_str(lines[0]); // header
                table.push('\n');
                for row in data_rows {
                    table.push_str(row);
                    table.push('\n');
                }
                candidates.push((
                    "refinement/history".to_string(),
                    table,
                    ContextLayer::PlanMeta,
                ));
            }
        } else {
            iteration = 1;
        }

        candidates.push((
            "refinement/iteration".to_string(),
            format!("Refinement iteration: **{iteration}**"),
            ContextLayer::PlanMeta,
        ));

        // Quality criteria from evaluate-checks
        let checks: Vec<&str> = config
            .task_meta
            .evaluate_checks
            .iter()
            .map(|s| s.as_str())
            .collect();
        candidates.push((
            "refinement/quality-criteria".to_string(),
            format!(
                "Quality criteria: your work will be evaluated by: {}",
                checks.join(", ")
            ),
            ContextLayer::PlanMeta,
        ));

        // Quality feedback from previous iteration
        let feedback_path = config.worktree_path.join("quality-feedback.txt");
        if let Ok(feedback) = std::fs::read_to_string(&feedback_path) {
            let feedback = feedback.trim();
            if !feedback.is_empty() {
                candidates.push((
                    "refinement/quality-feedback".to_string(),
                    format!(
                        "**Quality feedback from previous iteration:**\n{feedback}"
                    ),
                    ContextLayer::PlanMeta,
                ));
            }
        }

        // Targeted improvement guidance
        if iteration > 1 {
            candidates.push((
                "refinement/guidance".to_string(),
                "Focus on addressing the quality feedback above. \
                 Review the refinement history to avoid repeating past approaches that failed."
                    .to_string(),
                ContextLayer::PlanMeta,
            ));
        } else {
            candidates.push((
                "refinement/guidance".to_string(),
                "This is your first iteration. Produce a complete draft that meets the quality criteria."
                    .to_string(),
                ContextLayer::PlanMeta,
            ));
        }
    }

    // ----- Experiment-loop context (when experiment_metric is set) -----
    if let Some(ref metric_name) = config.task_meta.experiment_metric {
        let direction = config
            .task_meta
            .metric_direction
            .as_deref()
            .unwrap_or("higher");

        // Metric name and direction
        candidates.push((
            "experiment/metric-info".to_string(),
            format!("Metric: **{metric_name}** (optimize: {direction})"),
            ContextLayer::PlanMeta,
        ));

        // Modifiable file
        if let Some(ref mf) = config.task_meta.modifiable_file {
            candidates.push((
                "experiment/modifiable-file".to_string(),
                format!("Modifiable file: `{mf}`"),
                ContextLayer::PlanMeta,
            ));
        }

        // Current best metric from best-metric.txt
        let best_path = config.worktree_path.join("best-metric.txt");
        match std::fs::read_to_string(&best_path) {
            Ok(content) => {
                let best_val = content.trim().to_string();
                candidates.push((
                    "experiment/best-metric".to_string(),
                    format!("Current best {metric_name}: **{best_val}**"),
                    ContextLayer::PlanMeta,
                ));
            }
            Err(_) => {
                candidates.push((
                    "experiment/best-metric".to_string(),
                    "No baseline metric recorded yet.".to_string(),
                    ContextLayer::PlanMeta,
                ));
            }
        }

        // Last N results from results.tsv
        let results_path = config.worktree_path.join("results.tsv");
        if let Ok(content) = std::fs::read_to_string(&results_path) {
            let lines: Vec<&str> = content.lines().collect();
            if lines.len() > 1 {
                // Keep header + last N data rows
                let header = lines[0];
                let data_rows = &lines[1..];
                let n = DEFAULT_EXPERIMENT_RESULTS_COUNT;
                let start = data_rows.len().saturating_sub(n);
                let recent: Vec<&str> = data_rows[start..].to_vec();
                let mut table = String::new();
                table.push_str(header);
                table.push('\n');
                for row in &recent {
                    table.push_str(row);
                    table.push('\n');
                }
                candidates.push((
                    "experiment/recent-results".to_string(),
                    table,
                    ContextLayer::PlanMeta,
                ));
            }
        }

        // Agent guidance
        let modifiable_desc = config
            .task_meta
            .modifiable_file
            .as_deref()
            .unwrap_or("the target file");
        candidates.push((
            "experiment/guidance".to_string(),
            format!(
                "Your goal is to modify `{modifiable_desc}` to {verb} **{metric_name}**. \
                 The evaluate-check will compare your result against the current best. \
                 Only improvements are kept.",
                verb = if matches!(direction, "minimize" | "lower") {
                    "reduce"
                } else {
                    "improve"
                },
            ),
            ContextLayer::PlanMeta,
        ));
    }

    // Apply token budget.
    for (source, content, layer) in candidates {
        let cost = estimate_tokens(&content);
        if tokens_used + cost <= budget {
            tokens_used += cost;
            selected.push(ContextElement {
                source,
                content,
                token_cost: cost,
                priority: layer,
            });
        } else {
            excluded.push(ExcludedElement {
                source,
                reason: "token budget exceeded".to_string(),
                token_cost: cost,
            });
        }
    }

    let prompt = format_prompt(&config.task_id, &selected);

    let manifest = ContextManifest {
        task_id: config.task_id.clone(),
        token_budget: budget,
        tokens_used,
        elements_selected: selected,
        elements_excluded: excluded,
        constructed_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    };

    Ok((prompt, manifest))
}

/// Estimate the number of tokens in a text string.
///
/// Uses a simple heuristic: `text.len() / 4`.
pub fn estimate_tokens(text: &str) -> usize {
    text.len() / 4
}

/// Format the assembled context elements into a structured prompt.
pub fn format_prompt(task_id: &str, elements: &[ContextElement]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Task: {task_id}\n"));

    // Description
    if let Some(el) = elements
        .iter()
        .find(|e| e.source == "plan-meta/description")
    {
        out.push_str("\n## Description\n");
        out.push_str(&el.content);
        out.push('\n');
    }

    // Dependency context
    if let Some(el) = elements
        .iter()
        .find(|e| e.source == "plan-meta/depends-context")
    {
        out.push_str("\n## Dependency Context\n");
        out.push_str(&el.content);
        out.push('\n');
    }

    // Note
    if let Some(el) = elements.iter().find(|e| e.source == "plan-meta/note") {
        out.push_str("\n## Note\n");
        out.push_str(&el.content);
        out.push('\n');
    }

    // Agent memory
    let memory_elements: Vec<&ContextElement> = elements
        .iter()
        .filter(|e| e.priority == ContextLayer::AgentMemory)
        .collect();
    if !memory_elements.is_empty() {
        out.push_str("\n## Agent Memory\n");
        for el in &memory_elements {
            out.push_str(&format!("- **{}**: {}\n", el.source, el.content));
        }
    }

    // Project instructions (CLAUDE.md, .cursorrules)
    let project_elements: Vec<&ContextElement> = elements
        .iter()
        .filter(|e| e.source.starts_with("repo-context/"))
        .collect();
    if !project_elements.is_empty() {
        out.push_str("\n## Project Instructions\n");
        for el in &project_elements {
            out.push_str(&el.content);
            out.push('\n');
        }
    }

    // Relevant files (context-files)
    let file_elements: Vec<&ContextElement> = elements
        .iter()
        .filter(|e| e.source.starts_with("context-file/"))
        .collect();
    if !file_elements.is_empty() {
        out.push_str("\n## Relevant Files\n");
        for el in &file_elements {
            let filename = el
                .source
                .strip_prefix("context-file/")
                .unwrap_or(&el.source);
            out.push_str(&format!("### {filename}\n"));
            out.push_str(&el.content);
            out.push('\n');
        }
    }

    // Refinement context
    let refinement_elements: Vec<&ContextElement> = elements
        .iter()
        .filter(|e| e.source.starts_with("refinement/"))
        .collect();
    if !refinement_elements.is_empty() {
        out.push_str("\n## Refinement Context\n");
        for el in &refinement_elements {
            if el.source == "refinement/history" {
                out.push_str("### Iteration History\n```\n");
                out.push_str(&el.content);
                out.push_str("```\n");
            } else {
                out.push_str(&el.content);
                out.push('\n');
            }
        }
    }

    // Experiment context
    let experiment_elements: Vec<&ContextElement> = elements
        .iter()
        .filter(|e| e.source.starts_with("experiment/"))
        .collect();
    if !experiment_elements.is_empty() {
        out.push_str("\n## Experiment Context\n");
        for el in &experiment_elements {
            if el.source == "experiment/recent-results" {
                out.push_str("### Recent Results\n```\n");
                out.push_str(&el.content);
                out.push_str("```\n");
            } else {
                out.push_str(&el.content);
                out.push('\n');
            }
        }
    }

    // Workflow instructions
    out.push_str("\n## Workflow\n");
    out.push_str("When you are done, commit all your changes with a descriptive message.\n");

    out
}

/// Write the context manifest to `{worktree_path}/.hence/context-manifest.json`.
pub fn write_manifest(manifest: &ContextManifest, worktree_path: &Path) -> Result<(), CliError> {
    let hence_dir = worktree_path.join(".hence");
    std::fs::create_dir_all(&hence_dir)?;
    let path = hence_dir.join("context-manifest.json");
    let json = serde_json::to_string_pretty(manifest)?;
    std::fs::write(path, json)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_estimate_tokens() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcdefgh"), 2);
        // 20 chars => 5 tokens
        assert_eq!(estimate_tokens("12345678901234567890"), 5);
    }

    #[test]
    fn test_assemble_prompt_empty_meta() {
        let dir = tempfile::tempdir().unwrap();
        let config = ConstructorConfig {
            task_id: "task-1".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-abc".to_string(),
            token_budget: None,
            task_meta: TaskMeta::default(),
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();
        assert!(prompt.contains("# Task: task-1"));
        assert_eq!(manifest.task_id, "task-1");
        assert_eq!(manifest.token_budget, DEFAULT_TOKEN_BUDGET);
        assert_eq!(manifest.tokens_used, 0);
        assert!(manifest.elements_selected.is_empty());
    }

    #[test]
    fn test_assemble_prompt_full_meta() {
        let dir = tempfile::tempdir().unwrap();

        // Write a context file into the worktree.
        let ctx_file = dir.path().join("schema.sql");
        std::fs::write(&ctx_file, "CREATE TABLE t (id INT);").unwrap();

        // Write a CLAUDE.md
        std::fs::write(dir.path().join("CLAUDE.md"), "Use Rust 2024 edition.").unwrap();

        let config = ConstructorConfig {
            task_id: "task-2".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-xyz".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                description: Some("Implement the frobnicator.".to_string()),
                context_files: vec!["schema.sql".to_string()],
                token_budget: None,
                provider: None,
                depends_context: Some("task-1 completed migration.".to_string()),
                note: Some("Watch out for edge cases.".to_string()),
                evaluate_checks: vec![],
                evaluate_threshold: None,
                lease_ttl: None,
                idle_timeout: None,
                timeout: None,
                max_retries: None,
                repeatable: false,
                auto_merge: true,
                experiment_metric: None,
                metric_direction: None,
                time_budget: None,
                modifiable_file: None,
            },
            memory_entries: vec![
                MemoryContext {
                    key: "drizzle".to_string(),
                    content: "Project uses drizzle ORM.".to_string(),
                    memory_type: "fact".to_string(),
                    confidence: 0.9,
                },
                MemoryContext {
                    key: "last-run".to_string(),
                    content: "Last run failed on lint.".to_string(),
                    memory_type: "episodic".to_string(),
                    confidence: 0.6,
                },
            ],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();

        // Check prompt structure.
        assert!(prompt.contains("## Description"));
        assert!(prompt.contains("Implement the frobnicator."));
        assert!(prompt.contains("## Dependency Context"));
        assert!(prompt.contains("task-1 completed migration."));
        assert!(prompt.contains("## Note"));
        assert!(prompt.contains("Watch out for edge cases."));
        assert!(prompt.contains("## Agent Memory"));
        assert!(prompt.contains("drizzle"));
        assert!(prompt.contains("## Project Instructions"));
        assert!(prompt.contains("Use Rust 2024 edition."));
        assert!(prompt.contains("## Relevant Files"));
        assert!(prompt.contains("CREATE TABLE t"));

        // Memory entries should be sorted by confidence (drizzle 0.9 first).
        let drizzle_pos = prompt.find("drizzle").unwrap();
        let last_run_pos = prompt.find("last-run").unwrap();
        assert!(drizzle_pos < last_run_pos);

        // Check manifest.
        assert_eq!(manifest.token_budget, DEFAULT_TOKEN_BUDGET);
        assert!(manifest.tokens_used > 0);
        assert!(!manifest.elements_selected.is_empty());
    }

    #[test]
    fn test_assemble_prompt_budget_exceeded() {
        let dir = tempfile::tempdir().unwrap();

        // Set a very small budget (10 tokens = ~40 chars).
        let config = ConstructorConfig {
            task_id: "task-3".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-123".to_string(),
            token_budget: Some(10),
            task_meta: TaskMeta {
                description: Some("Short desc.".to_string()),
                context_files: vec![],
                token_budget: None,
                provider: None,
                depends_context: Some(
                    "A very long dependency context string that should exceed the budget by a lot and get excluded from the prompt entirely."
                        .to_string(),
                ),
                note: None,
                evaluate_checks: vec![],
                evaluate_threshold: None,
                lease_ttl: None,
                idle_timeout: None,
                timeout: None,
                max_retries: None,
                repeatable: false,
                auto_merge: true,
                experiment_metric: None,
                metric_direction: None,
                time_budget: None,
                modifiable_file: None,
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();

        // Description fits (11 chars / 4 = 2 tokens).
        assert!(prompt.contains("Short desc."));

        // Depends context should be excluded (too large).
        assert!(!prompt.contains("A very long dependency context"));
        assert!(!manifest.elements_excluded.is_empty());
        assert_eq!(
            manifest.elements_excluded[0].reason,
            "token budget exceeded"
        );
    }

    #[test]
    fn test_assemble_prompt_task_meta_budget_wins() {
        let dir = tempfile::tempdir().unwrap();

        let config = ConstructorConfig {
            task_id: "task-4".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-999".to_string(),
            token_budget: Some(5000),
            task_meta: TaskMeta {
                token_budget: Some(200),
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (_, manifest) = assemble_prompt(&config).unwrap();
        // Task meta budget (200) should win over CLI flag (5000).
        assert_eq!(manifest.token_budget, 200);
    }

    #[test]
    fn test_assemble_prompt_missing_context_file() {
        let dir = tempfile::tempdir().unwrap();

        let config = ConstructorConfig {
            task_id: "task-5".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-abc".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                context_files: vec!["nonexistent.rs".to_string()],
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (_, manifest) = assemble_prompt(&config).unwrap();
        assert_eq!(manifest.elements_excluded.len(), 1);
        assert_eq!(manifest.elements_excluded[0].reason, "file not found");
        assert!(
            manifest.elements_excluded[0]
                .source
                .contains("nonexistent.rs")
        );
    }

    #[test]
    fn test_write_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = ContextManifest {
            task_id: "task-m".to_string(),
            token_budget: 8000,
            tokens_used: 100,
            elements_selected: vec![],
            elements_excluded: vec![],
            constructed_at: "2026-01-01T00:00:00Z".to_string(),
        };

        write_manifest(&manifest, dir.path()).unwrap();

        let path = dir.path().join(".hence/context-manifest.json");
        assert!(path.exists());

        let content = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["task_id"], "task-m");
        assert_eq!(parsed["token_budget"], 8000);
    }

    #[test]
    fn test_format_prompt_empty() {
        let prompt = format_prompt("task-empty", &[]);
        assert!(prompt.starts_with("# Task: task-empty\n"));
        assert!(prompt.contains("## Workflow"));
        assert!(prompt.contains("commit all your changes"));
    }

    #[test]
    fn test_format_prompt_sections() {
        let elements = vec![
            ContextElement {
                source: "plan-meta/description".to_string(),
                content: "Do the thing.".to_string(),
                token_cost: 3,
                priority: ContextLayer::PlanMeta,
            },
            ContextElement {
                source: "memory/fact/lang".to_string(),
                content: "Rust project".to_string(),
                token_cost: 3,
                priority: ContextLayer::AgentMemory,
            },
            ContextElement {
                source: "repo-context/CLAUDE.md".to_string(),
                content: "Follow conventions.".to_string(),
                token_cost: 5,
                priority: ContextLayer::RepoContext,
            },
            ContextElement {
                source: "context-file/src/lib.rs".to_string(),
                content: "fn main() {}".to_string(),
                token_cost: 3,
                priority: ContextLayer::RepoContext,
            },
        ];

        let prompt = format_prompt("task-fmt", &elements);
        assert!(prompt.contains("# Task: task-fmt"));
        assert!(prompt.contains("## Description\nDo the thing."));
        assert!(prompt.contains("## Agent Memory"));
        assert!(prompt.contains("## Project Instructions"));
        assert!(prompt.contains("## Relevant Files"));
        assert!(prompt.contains("### src/lib.rs"));
    }

    #[test]
    fn test_experiment_context_included() {
        let dir = tempfile::tempdir().unwrap();

        // Write best-metric.txt and results.tsv
        std::fs::write(dir.path().join("best-metric.txt"), "0.9523\n").unwrap();
        std::fs::write(
            dir.path().join("results.tsv"),
            "commit\tmetric\tstatus\tdescription\n\
             abc1234\t0.9100\tkeep\tbaseline\n\
             def5678\t0.9523\tkeep\tadd dropout\n",
        )
        .unwrap();

        let config = ConstructorConfig {
            task_id: "experiment".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-exp".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                description: Some("Improve the model.".to_string()),
                experiment_metric: Some("val_bpb".to_string()),
                metric_direction: Some("minimize".to_string()),
                modifiable_file: Some("train.py".to_string()),
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();

        // Experiment context section should be present
        assert!(prompt.contains("## Experiment Context"));
        // Metric info
        assert!(prompt.contains("Metric: **val_bpb** (optimize: minimize)"));
        // Modifiable file
        assert!(prompt.contains("Modifiable file: `train.py`"));
        // Best metric
        assert!(prompt.contains("Current best val_bpb: **0.9523**"));
        // Recent results table
        assert!(prompt.contains("### Recent Results"));
        assert!(prompt.contains("abc1234"));
        assert!(prompt.contains("def5678"));
        // Guidance
        assert!(prompt.contains("Your goal is to modify `train.py` to reduce **val_bpb**"));
        assert!(prompt.contains("Only improvements are kept."));

        // Manifest should include experiment elements
        let experiment_sources: Vec<&str> = manifest
            .elements_selected
            .iter()
            .filter(|e| e.source.starts_with("experiment/"))
            .map(|e| e.source.as_str())
            .collect();
        assert!(experiment_sources.contains(&"experiment/metric-info"));
        assert!(experiment_sources.contains(&"experiment/modifiable-file"));
        assert!(experiment_sources.contains(&"experiment/best-metric"));
        assert!(experiment_sources.contains(&"experiment/recent-results"));
        assert!(experiment_sources.contains(&"experiment/guidance"));
    }

    #[test]
    fn test_experiment_context_no_baseline_yet() {
        let dir = tempfile::tempdir().unwrap();
        // No best-metric.txt or results.tsv

        let config = ConstructorConfig {
            task_id: "baseline".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-exp".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                experiment_metric: Some("accuracy".to_string()),
                metric_direction: Some("maximize".to_string()),
                modifiable_file: Some("model.py".to_string()),
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, _manifest) = assemble_prompt(&config).unwrap();

        assert!(prompt.contains("No baseline metric recorded yet."));
        assert!(!prompt.contains("### Recent Results"));
        // Direction "maximize" should produce "improve" verb
        assert!(prompt.contains("to improve **accuracy**"));
    }

    #[test]
    fn test_experiment_context_results_truncated_to_last_n() {
        let dir = tempfile::tempdir().unwrap();

        // Write 15 data rows (more than the default 10)
        let mut tsv = "commit\tmetric\tstatus\tdescription\n".to_string();
        for i in 0..15 {
            tsv.push_str(&format!("commit{i}\t0.{i:04}\tkeep\texperiment {i}\n"));
        }
        std::fs::write(dir.path().join("results.tsv"), &tsv).unwrap();
        std::fs::write(dir.path().join("best-metric.txt"), "0.0014").unwrap();

        let config = ConstructorConfig {
            task_id: "experiment".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-exp".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                experiment_metric: Some("loss".to_string()),
                metric_direction: Some("minimize".to_string()),
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, _manifest) = assemble_prompt(&config).unwrap();

        // First 5 rows (0-4) should be excluded, rows 5-14 should be included
        assert!(!prompt.contains("commit0\t"));
        assert!(!prompt.contains("commit4\t"));
        assert!(prompt.contains("commit5\t"));
        assert!(prompt.contains("commit14\t"));
        // Header should still be present
        assert!(prompt.contains("commit\tmetric\tstatus\tdescription"));
    }

    #[test]
    fn test_refinement_context_first_iteration() {
        let dir = tempfile::tempdir().unwrap();
        // No refinement-log.tsv or quality-feedback.txt yet

        let config = ConstructorConfig {
            task_id: "refine".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-ref".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                description: Some("Improve the code.".to_string()),
                repeatable: true,
                evaluate_checks: vec!["./check-quality.sh".to_string()],
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();

        assert!(prompt.contains("## Refinement Context"));
        assert!(prompt.contains("Refinement iteration: **1**"));
        assert!(prompt.contains("Quality criteria:"));
        assert!(prompt.contains("./check-quality.sh"));
        assert!(prompt.contains("first iteration"));
        // No history or feedback on first iteration
        assert!(!prompt.contains("### Iteration History"));
        assert!(!prompt.contains("Quality feedback from previous iteration"));

        let refinement_sources: Vec<&str> = manifest
            .elements_selected
            .iter()
            .filter(|e| e.source.starts_with("refinement/"))
            .map(|e| e.source.as_str())
            .collect();
        assert!(refinement_sources.contains(&"refinement/iteration"));
        assert!(refinement_sources.contains(&"refinement/quality-criteria"));
        assert!(refinement_sources.contains(&"refinement/guidance"));
    }

    #[test]
    fn test_refinement_context_with_feedback() {
        let dir = tempfile::tempdir().unwrap();

        // Write refinement-log.tsv with 2 previous iterations
        std::fs::write(
            dir.path().join("refinement-log.tsv"),
            "version\tstatus\tfeedback_summary\n\
             v1\tfailed\tISSUE: TODO markers found\n\
             v2\tfailed\tISSUE: Tests failed\n",
        )
        .unwrap();

        // Write quality-feedback.txt
        std::fs::write(
            dir.path().join("quality-feedback.txt"),
            "ISSUE: Tests failed\nISSUE: Linter failed\n",
        )
        .unwrap();

        let config = ConstructorConfig {
            task_id: "refine".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-ref".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                description: Some("Improve the code.".to_string()),
                repeatable: true,
                evaluate_checks: vec![
                    "./check-quality.sh".to_string(),
                    "./check-lint.sh".to_string(),
                ],
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, manifest) = assemble_prompt(&config).unwrap();

        assert!(prompt.contains("## Refinement Context"));
        // Iteration 3 (2 previous + 1)
        assert!(prompt.contains("Refinement iteration: **3**"));
        // History table
        assert!(prompt.contains("### Iteration History"));
        assert!(prompt.contains("v1\tfailed\tISSUE: TODO markers found"));
        assert!(prompt.contains("v2\tfailed\tISSUE: Tests failed"));
        // Quality feedback
        assert!(prompt.contains("Quality feedback from previous iteration"));
        assert!(prompt.contains("ISSUE: Tests failed"));
        assert!(prompt.contains("ISSUE: Linter failed"));
        // Quality criteria lists both checks
        assert!(prompt.contains("./check-quality.sh, ./check-lint.sh"));
        // Guidance for iteration > 1
        assert!(prompt.contains("Focus on addressing the quality feedback"));
        assert!(prompt.contains("avoid repeating past approaches"));

        let refinement_sources: Vec<&str> = manifest
            .elements_selected
            .iter()
            .filter(|e| e.source.starts_with("refinement/"))
            .map(|e| e.source.as_str())
            .collect();
        assert!(refinement_sources.contains(&"refinement/history"));
        assert!(refinement_sources.contains(&"refinement/iteration"));
        assert!(refinement_sources.contains(&"refinement/quality-criteria"));
        assert!(refinement_sources.contains(&"refinement/quality-feedback"));
        assert!(refinement_sources.contains(&"refinement/guidance"));
    }

    #[test]
    fn test_no_refinement_context_without_repeatable() {
        let dir = tempfile::tempdir().unwrap();

        let config = ConstructorConfig {
            task_id: "task-normal".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-abc".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                evaluate_checks: vec!["./check.sh".to_string()],
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, _) = assemble_prompt(&config).unwrap();
        assert!(!prompt.contains("## Refinement Context"));
    }

    #[test]
    fn test_no_refinement_context_without_evaluate_checks() {
        let dir = tempfile::tempdir().unwrap();

        let config = ConstructorConfig {
            task_id: "task-repeat".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-abc".to_string(),
            token_budget: None,
            task_meta: TaskMeta {
                repeatable: true,
                ..TaskMeta::default()
            },
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, _) = assemble_prompt(&config).unwrap();
        assert!(!prompt.contains("## Refinement Context"));
    }

    #[test]
    fn test_no_experiment_context_without_metric() {
        let dir = tempfile::tempdir().unwrap();

        let config = ConstructorConfig {
            task_id: "task-normal".to_string(),
            worktree_path: dir.path().to_path_buf(),
            agent_fingerprint: "fp-abc".to_string(),
            token_budget: None,
            task_meta: TaskMeta::default(),
            memory_entries: vec![],
            plan_ref: "plan.spl".to_string(),
        };

        let (prompt, _) = assemble_prompt(&config).unwrap();
        assert!(!prompt.contains("## Experiment Context"));
    }
}
