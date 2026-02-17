// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;

/// Check if a literal name is a lifecycle-related literal that will be asserted
/// by lifecycle commands (claim, complete, block, etc.) at runtime.
fn is_lifecycle_literal(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "completed-",
        "completed_",
        "claimed-",
        "claimed_",
        "blocked-",
        "blocked_",
        "unblocked-",
        "unblocked_",
        "claim-v",
        "claim_v",
        "unclaim-v",
        "unclaim_v",
        "block-v",
        "block_v",
        "unblock-v",
        "unblock_v",
        "state-claimed-",
        "state-claimed_",
        "state-blocked-",
        "state-blocked_",
        "state-unclaimed-",
        "state-unclaimed_",
        "state-unblocked-",
        "state-unblocked_",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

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
            return Err(CliError::silent(1));
        }
    };

    // Check consistency (from spindle-core)
    let consistency_warnings = result.theory.check_consistency();

    // Collect defined literals (heads of facts and rules)
    let mut defined_literals: std::collections::HashSet<String> = std::collections::HashSet::new();
    for r in result.theory.facts() {
        defined_literals.insert(r.head_literal().name().to_string());
    }
    for r in result.theory.rules() {
        for h in r.head.iter() {
            defined_literals.insert(h.name().to_string());
        }
    }

    // Collect concluded literals
    let concluded: std::collections::HashSet<String> = result
        .conclusions
        .iter()
        .filter(|c| c.is_positive())
        .map(|c| c.literal.name().to_string())
        .collect();

    // Find undefined literals (used in rule bodies but never defined as head/fact)
    let mut undefined_errors: Vec<(String, String)> = Vec::new();
    let mut unreachable_warnings: Vec<(String, String)> = Vec::new();
    let mut seen_undefined: std::collections::HashSet<String> = std::collections::HashSet::new();

    for r in result.theory.rules() {
        if r.is_fact() {
            continue;
        }
        for body_lit in r.body.iter() {
            let name = body_lit.name().to_string();
            if !defined_literals.contains(&name) && seen_undefined.insert(name.clone()) {
                // In default mode, suppress warnings for lifecycle literals
                // (they are asserted at runtime by claim/complete/block commands)
                if !strict && is_lifecycle_literal(&name) {
                    continue;
                }
                undefined_errors.push((name.clone(), r.label.clone()));
            }
            // Check if body literal can never be derived (not concluded)
            if !concluded.contains(&name) && defined_literals.contains(&name) {
                // Only warn if it's in a rule body and not concluded
            }
        }
        // Check for unreachable: body literal used but never derivable
        let body_unsatisfiable = r.body.iter().any(|lit| {
            let name = lit.name().to_string();
            !concluded.contains(&name) && !defined_literals.contains(&name)
        });
        if body_unsatisfiable {
            for body_lit in r.body.iter() {
                let name = body_lit.name().to_string();
                if !concluded.contains(&name) && !defined_literals.contains(&name) {
                    // In default mode, suppress warnings for lifecycle literals
                    if !strict && is_lifecycle_literal(&name) {
                        continue;
                    }
                    unreachable_warnings.push((name, r.label.clone()));
                }
            }
        }
    }

    // Build warnings list
    let mut all_warnings: Vec<(String, String)> = Vec::new(); // (message, type)

    // Unreachable literal warnings
    for (lit, rule) in &unreachable_warnings {
        all_warnings.push((
            format!("Literal '{lit}' in rule '{rule}' can never be derived (body unsatisfiable)"),
            "unreachable-literal".to_string(),
        ));
    }

    // Undefined literal warnings/errors (in strict mode these are errors)
    for (lit, _rule) in &undefined_errors {
        all_warnings.push((
            format!("Literal '{lit}' used in rule body but never defined"),
            "undefined-literal".to_string(),
        ));
    }

    // Strict-only: source annotation warnings
    if strict {
        for r in result.theory.rules() {
            if !r.is_fact() {
                // Source annotations are not tracked; warn for all rules
                all_warnings.push((
                    format!(
                        "Rule '{}' has no source annotation (defaults to anonymous)",
                        r.label
                    ),
                    "missing-source".to_string(),
                ));
            }
        }
    }

    // Strict-only: missing plan metadata
    let missing_plan_meta =
        strict && fmt == plan::Format::Spl && result.theory.get_meta("plan").is_none();
    if missing_plan_meta {
        all_warnings.push((
            "Missing (meta plan ...) block".to_string(),
            "missing-meta".to_string(),
        ));
    }

    // Add any warnings from spindle-core consistency check
    for w in &consistency_warnings {
        all_warnings.push((w.clone(), "consistency".to_string()));
    }

    // In strict mode: undefined-literal warnings become errors (missing-meta stays as warning)
    let errors: Vec<&(String, String)> = if strict {
        all_warnings
            .iter()
            .filter(|(_, t)| t == "undefined-literal")
            .collect()
    } else {
        vec![]
    };

    let warnings_only: Vec<&(String, String)> = if strict {
        all_warnings
            .iter()
            .filter(|(_, t)| t != "undefined-literal")
            .collect()
    } else {
        all_warnings.iter().collect()
    };

    let valid = errors.is_empty();

    if json {
        let error_items: Vec<serde_json::Value> = errors
            .iter()
            .map(|(msg, typ)| serde_json::json!({"message": msg, "type": typ}))
            .collect();

        let warning_items: Vec<serde_json::Value> = warnings_only
            .iter()
            .map(|(msg, typ)| serde_json::json!({"message": msg, "type": typ}))
            .collect();

        let output = serde_json::json!({
            "valid": valid,
            "file": file,
            "format": fmt_str.to_lowercase(),
            "strict": strict,
            "errors": error_items.len(),
            "warnings": warning_items.len(),
            "details": {
                "errors": error_items,
                "warnings": warning_items
            }
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        if valid {
            println!("Valid {fmt_str} plan.");
        } else {
            println!("Invalid {fmt_str} plan:");
        }

        // Show errors first (strict mode)
        for (msg, _) in &errors {
            println!("  ERROR: {msg}");
        }

        // Show warnings
        for (msg, _) in &warnings_only {
            println!("  WARNING: {msg}");
        }
    }

    if !valid {
        return Err(CliError::silent(1));
    }

    Ok(())
}
