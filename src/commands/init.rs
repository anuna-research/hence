// SPDX-License-Identifier: AGPL-3.0-or-later

use std::fs;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::error::CliError;

pub fn run(file: &Path, template: &str) -> Result<(), CliError> {
    if !matches!(template, "default" | "discovery" | "refinement" | "race" | "experiment-loop") {
        return Err(CliError::validation(format!(
            "Unknown template: {template}. Valid values: \"default\", \"discovery\", \"refinement\", \"race\", \"experiment-loop\"."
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

    let template_str = match template {
        "discovery" => include_str!("templates/discovery.spl"),
        "refinement" => include_str!("templates/refinement.spl"),
        "race" => include_str!("templates/race.spl"),
        "experiment-loop" => include_str!("templates/experiment-loop.spl"),
        _ => include_str!("templates/default.spl"),
    };

    let content = template_str
        .replace("{title}", &title)
        .replace("{today}", &today);

    fs::write(file, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", file.display())))?;

    eprintln!("Created plan: {}", file.display());

    // Scaffold companion scripts for templates that need them
    if template == "refinement" {
        let parent = file.parent().unwrap_or(Path::new("."));
        scaffold_executable(
            &parent.join("check-quality.sh"),
            include_str!("templates/check-quality.sh"),
        )?;
        scaffold_executable(
            &parent.join("record-refinement.sh"),
            include_str!("templates/record-refinement.sh"),
        )?;
    }

    if template == "race" {
        let parent = file.parent().unwrap_or(Path::new("."));
        scaffold_executable(
            &parent.join("judge.sh"),
            include_str!("templates/judge.sh"),
        )?;
        scaffold_executable(
            &parent.join("merge-winner.sh"),
            include_str!("templates/merge-winner.sh"),
        )?;
    }

    if template == "experiment-loop" {
        let parent = file.parent().unwrap_or(Path::new("."));
        scaffold_executable(
            &parent.join("check-metric.sh"),
            include_str!("templates/check-metric.sh"),
        )?;
        scaffold_executable(
            &parent.join("record-result.sh"),
            include_str!("templates/record-result.sh"),
        )?;
    }

    Ok(())
}

fn scaffold_executable(path: &Path, content: &str) -> Result<(), CliError> {
    if path.exists() {
        return Err(CliError::validation(format!(
            "Error: {} already exists.",
            path.display()
        )));
    }
    fs::write(path, content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", path.display())))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| CliError::new(format!("Failed to set permissions on {}: {e}", path.display())))?;
    eprintln!("Created script: {}", path.display());
    Ok(())
}
