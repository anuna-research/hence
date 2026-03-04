// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;

pub fn run(file: &Path, template: &str) -> Result<(), CliError> {
    if !matches!(template, "default" | "discovery") {
        return Err(CliError::validation(format!(
            "Unknown template: {template}. Valid values: \"default\", \"discovery\"."
        )));
    }

    if file.exists() {
        return Err(CliError::validation(format!(
            "Error: {} already exists.",
            file.display()
        )));
    }

    // Derive title from filename
    let basename = file
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "plan".to_string());
    let name_no_ext = basename.strip_suffix(".spl").unwrap_or(&basename);
    let title: String = name_no_ext
        .split('-')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => {
                    let upper: String = c.to_uppercase().collect();
                    upper + chars.as_str()
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    // Format today's date
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();

    let content = match template {
        "discovery" => format!(
            r#"; =============================================================================
; {title} — Discovery Plan
; =============================================================================
;
; Exploration lifecycle:
;   1. Claim task-explore, investigate, record findings with `hence plan journal`
;   2. Unclaim, review with `hence plan findings`, repeat until understanding is sufficient
;   3. When ready, assert (given ready-to-synthesize) to unlock task-synthesize
;   4. Synthesize findings, then task-decompose-goal decomposes task-goal into subtasks
;
; Naming conventions:
;   finding-eN-slug   — exploration finding (N = exploration number)
;   approach-NAME     — an approach being investigated
;   insight-SLUG      — cross-cutting insight
;   partial-SLUG      — partial result / intermediate artifact

(meta plan
  (title "{title}")
  (status "active")
  (created "{today}"))

; --- AGENTS ---
(given agent-explorer-available)

; --- TASKS ---
(given task-goal)
(given task-explore)
(given task-synthesize)
(given task-decompose-goal)

; --- TASK METADATA ---
(meta task-goal
  (description "The overarching goal — will be decomposed once exploration is complete")
  (acceptance "Decomposed into concrete subtasks"))
(meta task-explore
  (description "Iterative exploration — claim, investigate, record findings, unclaim, repeat")
  (acceptance "Sufficient understanding to synthesize and decompose"))
(meta task-synthesize
  (description "Synthesize exploration findings into a coherent approach")
  (acceptance "Clear approach documented, ready for decomposition"))
(meta task-decompose-goal
  (description "Decompose task-goal into concrete subtasks based on synthesis")
  (acceptance "task-goal decomposed into actionable subtasks"))

; --- READINESS RULES ---
; explore is always ready (no dependencies)
(given no-deps-explore)
(normally r-ready-explore
  (and task-explore no-deps-explore)
  ready-explore)

; synthesize is gated on ready-to-synthesize (asserted by agent when ready)
(normally r-ready-synthesize
  (and task-synthesize ready-to-synthesize)
  ready-synthesize)

; decompose-goal is gated on synthesize completion
(normally r-ready-decompose-goal
  (and task-decompose-goal completed-synthesize)
  ready-decompose-goal)

; goal has no readiness rule — it stays in Backlog until decomposed

; --- ASSIGNMENT RULES ---
(normally r-assign-explore
  (and ready-explore agent-explorer-available)
  assign-to-explore-explorer)

(normally r-assign-synthesize
  (and ready-synthesize agent-explorer-available)
  assign-to-synthesize-explorer)

(normally r-assign-decompose-goal
  (and ready-decompose-goal agent-explorer-available)
  assign-to-decompose-goal-explorer)
"#
        ),
        _ => format!(
            r#"; =============================================================================
; {title}
; =============================================================================

(meta plan
  (title "{title}")
  (status "active")
  (created "{today}"))

; --- AGENTS ---
; Set HENCE_AGENT env var or use --agent flag with lifecycle commands
(given agent-dev-available)

; --- TASKS ---
(given task-design)
(given task-implement)
(given task-test)

; --- TASK METADATA ---
(meta task-design
  (description "Design phase — define architecture and approach")
  (acceptance "Design document reviewed and approved"))
(meta task-implement
  (description "Implement the design")
  (acceptance "Code complete, builds cleanly, unit tests pass"))
(meta task-test
  (description "Integration and end-to-end testing")
  (acceptance "All tests pass, no critical issues"))

; --- DEPENDENCIES ---
; design has no dependencies
(given no-deps-design)

; --- READINESS RULES ---
; design is ready immediately
(normally r-ready-design
  (and task-design no-deps-design)
  ready-design)

; implement is ready after design is completed
(normally r-ready-implement
  completed-design
  ready-implement)

; test is ready after implement is completed
(normally r-ready-test
  completed-implement
  ready-test)

; --- ASSIGNMENT RULES ---
(normally r-assign-design
  (and ready-design agent-dev-available)
  assign-to-design-dev)

(normally r-assign-implement
  (and ready-implement agent-dev-available)
  assign-to-implement-dev)

(normally r-assign-test
  (and ready-test agent-dev-available)
  assign-to-test-dev)
"#
        ),
    };

    std::fs::write(file, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", file.display())))?;

    eprintln!("Created plan: {}", file.display());
    Ok(())
}
