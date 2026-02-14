// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;

use super::client;

pub fn run(file: Option<&Path>) -> Result<(), CliError> {
    // Load forms from file if provided
    let forms: Vec<String> = if let Some(f) = file {
        let content = std::fs::read_to_string(f)
            .map_err(|e| CliError::new(format!("Failed to read {}: {e}", f.display())))?;
        // Each non-empty, non-comment line is a form
        content
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && !l.starts_with(";;"))
            .map(|l| l.to_string())
            .collect()
    } else {
        vec![]
    };

    // Create plan on hence.run
    let resp = client::create_plan(&forms)?;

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
