// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;

use super::client;

/// Split file content into top-level s-expression forms.
/// Handles multi-line expressions, comments, and string literals.
fn split_spl_forms(content: &str) -> Vec<String> {
    let mut forms = Vec::new();
    let mut current = String::new();
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut in_comment = false;
    let mut prev_char = '\0';

    for ch in content.chars() {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            continue;
        }

        if in_string {
            current.push(ch);
            if ch == '"' && prev_char != '\\' {
                in_string = false;
            }
            prev_char = ch;
            continue;
        }

        match ch {
            ';' if depth == 0 => {
                in_comment = true;
                continue;
            }
            ';' => {
                // Comment inside an expression — skip to end of line
                in_comment = true;
                continue;
            }
            '"' => {
                current.push(ch);
                in_string = true;
            }
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth -= 1;
                current.push(ch);
                if depth == 0 {
                    let form = current.trim().to_string();
                    if !form.is_empty() {
                        forms.push(form);
                    }
                    current.clear();
                }
            }
            _ => {
                if depth > 0 {
                    current.push(ch);
                }
                // Ignore chars outside parens (whitespace between forms)
            }
        }
        prev_char = ch;
    }

    forms
}

pub fn run(file: Option<&Path>) -> Result<(), CliError> {
    // Load forms from file if provided
    let forms: Vec<String> = if let Some(f) = file {
        let content = std::fs::read_to_string(f)
            .map_err(|e| CliError::new(format!("Failed to read {}: {e}", f.display())))?;
        split_spl_forms(&content)
    } else {
        vec![]
    };

    // Create empty plan on hence.run
    let resp = client::create_plan()?;

    let plan_id = resp["plan_id"].as_str().unwrap_or("unknown");
    let caps = &resp["capabilities"];
    let urls = &resp["urls"];

    // Store capabilities locally
    if let (Some(admin), Some(append), Some(read)) = (
        caps["admin"].as_str(),
        caps["append"].as_str(),
        caps["read"].as_str(),
    ) {
        client::store_capabilities(plan_id, admin, append, read)?;
    }

    // If we uploaded forms, append them with signature
    if !forms.is_empty() {
        if let Some(append_token) = caps["append"].as_str() {
            client::append_forms(append_token, &forms)?;
            println!("Uploaded {} claims", forms.len());
        }
    }

    // Output URLs
    if let Some(append_url) = urls["append"].as_str() {
        println!("append: {append_url}  (share with agents)");
    }
    if let Some(read_url) = urls["read"].as_str() {
        println!("read:   {read_url}  (share with viewers)");
    }
    if let Some(admin_url) = urls["admin"].as_str() {
        println!("admin:  {admin_url}  (keep private)");
    }

    Ok(())
}
