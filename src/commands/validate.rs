// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, strict: bool, json: bool) -> Result<(), CliError> {
    let fmt = plan::detect_format(file);
    let fmt_str = match fmt {
        plan::Format::Spl => "SPL",
        plan::Format::Dfl => "DFL",
    };

    // Attempt to load and reason
    let result = match plan::load_and_reason(file) {
        Ok(r) => r,
        Err(e) => {
            if json {
                let output = serde_json::json!({
                    "valid": false,
                    "file": file,
                    "format": fmt_str.to_lowercase(),
                    "error": e.to_string()
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            } else {
                println!("Invalid: {e}");
            }
            return Ok(());
        }
    };

    // Check consistency
    let warnings = result.theory.check_consistency();
    let rule_count = result.theory.rule_count();
    let fact_count = result.theory.facts().count();
    let conclusion_count = result
        .conclusions
        .iter()
        .filter(|c| c.is_positive())
        .count();

    // Check for missing plan metadata in strict mode
    let missing_plan_meta = strict
        && fmt == plan::Format::Spl
        && result.theory.get_meta("plan").is_none();

    let mut all_warnings = warnings;
    if missing_plan_meta {
        all_warnings.push("Missing (meta plan ...) block".to_string());
    }

    let valid = all_warnings.is_empty() || !strict;

    if json {
        let output = serde_json::json!({
            "valid": valid,
            "file": file,
            "format": fmt_str.to_lowercase(),
            "strict": strict,
            "facts": fact_count,
            "rules": rule_count,
            "conclusions": conclusion_count,
            "warnings": all_warnings.len(),
            "details": {
                "warnings": all_warnings
            }
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        if valid {
            println!("Valid {fmt_str} plan.");
            println!("  {fact_count} facts, {rule_count} rules, {conclusion_count} conclusions");
        } else {
            println!("Invalid {fmt_str} plan:");
            for w in &all_warnings {
                println!("  ERROR: {w}");
            }
        }
        if !strict {
            for w in &all_warnings {
                println!("  WARNING: {w}");
            }
        }
    }

    Ok(())
}
