// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;

pub fn run(file: &Path) -> Result<(), CliError> {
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

    let content = format!(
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
    );

    std::fs::write(file, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", file.display())))?;

    eprintln!("Created plan: {}", file.display());
    Ok(())
}
