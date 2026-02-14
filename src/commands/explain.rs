// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::explanation;
use spindle_core::literal::Literal;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, literal_str: &str, json: bool) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let target = parse_literal(literal_str);

    // Check if literal is positively concluded
    let positive_conclusion = result.conclusions.iter().find(|c| {
        c.is_positive()
            && !c.literal.negation
            && c.literal.name() == literal_str
    });

    if let Some(pc) = positive_conclusion {
        // Use the explanation module
        let expl = explanation::explain(&result.theory, &target)
            .map_err(|e| CliError::new(format!("Explanation error: {e}")))?;

        if let Some(expl) = expl {
            if json {
                println!("{}", serde_json::to_string_pretty(&expl.to_json())?);
            } else {
                print!("{}", expl.to_natural_language());
            }
        } else {
            // Fallback: show basic info
            let type_str = pc.conclusion_type.symbol();
            if json {
                let output = serde_json::json!({
                    "literal": literal_str,
                    "status": "provable",
                    "type": type_str,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            } else {
                println!("Conclusion: \"{literal_str}\"");
                println!("Status: {type_str}");
            }
        }
    } else {
        // Not concluded
        if json {
            let output = serde_json::json!({
                "literal": literal_str,
                "status": "not_concluded",
                "message": "Use 'hence why-not' to see why."
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            println!("═══════════════════════════════════════════════════════════════");
            println!("Explanation: {literal_str}");
            println!("═══════════════════════════════════════════════════════════════");
            println!();
            println!("{literal_str} is NOT concluded. Use 'hence why-not' to see why.");
        }
    }

    Ok(())
}

/// Parse a literal string, handling `~` prefix for negation.
fn parse_literal(s: &str) -> Literal {
    if let Some(rest) = s.strip_prefix('~') {
        Literal::negated(rest)
    } else {
        Literal::simple(s)
    }
}
