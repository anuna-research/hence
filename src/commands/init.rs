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

    let template_str = match template {
        "discovery" => include_str!("templates/discovery.spl"),
        _ => include_str!("templates/default.spl"),
    };

    let content = template_str
        .replace("{title}", &title)
        .replace("{today}", &today);

    std::fs::write(file, &content)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", file.display())))?;

    eprintln!("Created plan: {}", file.display());
    Ok(())
}
