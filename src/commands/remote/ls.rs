// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

use super::client;

/// Format a created timestamp to YYYY-MM-DD.
/// Handles both RFC 3339 strings (Rust) and epoch seconds as integer/float (Racket).
fn format_created(val: &serde_json::Value) -> String {
    // RFC 3339 string from Rust-created plans
    if let Some(s) = val.as_str() {
        // Parse "2026-02-16T10:30:00.123Z" → "2026-02-16"
        if let Some(date) = s.get(..10) {
            return date.to_string();
        }
        return s.to_string();
    }

    // Epoch seconds from Racket-created plans
    if let Some(epoch) = val.as_f64() {
        let secs = epoch as i64;
        let dt = chrono::DateTime::from_timestamp(secs, 0);
        if let Some(dt) = dt {
            return dt.format("%Y-%m-%d").to_string();
        }
    }

    "unknown".to_string()
}

pub fn run(verbose: bool) -> Result<(), CliError> {
    let plans = client::load_plans()?;
    let obj = plans.as_object().ok_or_else(|| CliError::new("Invalid plans.json format"))?;

    if obj.is_empty() {
        println!("No hosted plans stored.");
        return Ok(());
    }

    if verbose {
        for (id, caps) in obj {
            let created_str = caps.get("created")
                .map(|v| format_created(v))
                .unwrap_or_else(|| "unknown".to_string());
            println!("{id} (created {created_str})");
            if let Some(append) = caps["append"].as_str() {
                println!("  append: https://hence.run/p/{append}");
            }
            if let Some(read) = caps["read"].as_str() {
                println!("  read:   https://hence.run/p/{read}");
            }
            if let Some(admin) = caps["admin"].as_str() {
                println!("  admin:  https://hence.run/p/{admin}");
            }
            println!();
        }
    } else {
        // Table format: PLAN (40 chars), CREATED (24 chars), URL
        println!("{:<40}{:<24}URL", "PLAN", "CREATED");
        println!("{}", "-".repeat(80));
        for (id, caps) in obj {
            let created_str = caps.get("created")
                .map(|v| format_created(v))
                .unwrap_or_else(|| "unknown".to_string());
            let append_token = caps["append"].as_str().unwrap_or("");
            println!(
                "{:<40}{:<24}https://hence.run/p/{append_token}",
                id, created_str
            );
        }
    }

    Ok(())
}
