// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;

pub fn run(file: &Path) -> Result<(), CliError> {
    if file.exists() {
        return Err(CliError::new(format!(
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
  (status "draft")
  (created "{today}"))

; --- AGENTS ---
(given agent-available)

; --- TASKS ---
; (given task-example)
; (given no-deps-example)

; --- READINESS ---
; (normally r-ready-example
;   (and task-example no-deps-example)
;   ready-example)

; --- ASSIGNMENTS ---
; (normally r-assign-example
;   (and ready-example agent-available)
;   assign-to-example-agent)
"#
    );

    std::fs::write(file, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", file.display())))?;

    println!("Created plan: {}", file.display());
    Ok(())
}
