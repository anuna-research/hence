// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::literal::Literal;
use spindle_core::query;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, literal_str: &str, json: bool) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let target = parse_literal(literal_str);

    // Check if literal is actually positively concluded
    let positive_conclusion = result.conclusions.iter().find(|c| {
        c.is_positive()
            && !c.literal.negation
            && c.literal.name() == literal_str
    });

    if let Some(pc) = positive_conclusion {
        // It's actually concluded
        let type_str = pc.conclusion_type.symbol();
        if json {
            let output = serde_json::json!({
                "literal": literal_str,
                "is_concluded": true,
                "status": type_str,
                "message": "Use 'hence explain' to see the derivation."
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            println!("═══════════════════════════════════════════════════════════════");
            println!("Why not: {literal_str}");
            println!("═══════════════════════════════════════════════════════════════");
            println!();
            println!(
                "Actually, {literal_str} IS concluded ({type_str})."
            );
            println!();
            println!("Use 'hence explain' to see the derivation.");
        }
        return Ok(());
    }

    // Use the query module for why-not analysis
    let why_result = query::why_not(&result.theory, &target)
        .map_err(|e| CliError::new(format!("Why-not analysis error: {e}")))?;

    if json {
        let blockers: Vec<serde_json::Value> = why_result
            .blocked_by
            .iter()
            .map(|b| {
                serde_json::json!({
                    "type": format!("{:?}", b.blocking_type),
                    "rule": b.rule_label,
                    "missing": b.missing_literals.iter()
                        .map(|l| l.to_string())
                        .collect::<Vec<_>>(),
                    "blocking_rule": b.blocking_rule,
                    "explanation": b.explanation
                })
            })
            .collect();

        let output = serde_json::json!({
            "literal": literal_str,
            "is_concluded": false,
            "blocking_conditions": blockers.len(),
            "blockers": blockers,
            "missing_premises": why_result.get_missing_premises().iter()
                .map(|l| l.to_string())
                .collect::<Vec<_>>()
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        println!("═══════════════════════════════════════════════════════════════");
        println!("Why not: {literal_str}");
        println!("═══════════════════════════════════════════════════════════════");
        println!();

        if why_result.blocked_by.is_empty() {
            println!("No rules found that could conclude {literal_str}.");
            println!();
            println!("Suggestions:");
            println!("  1. Add a rule that concludes {literal_str}");
            println!("  2. Check spelling of the literal name");
        } else {
            println!("Blocking conditions:");
            println!();
            for (i, blocker) in why_result.blocked_by.iter().enumerate() {
                println!("  {}. {}", i + 1, blocker.explanation);
                if !blocker.missing_literals.is_empty() {
                    println!("     Missing:");
                    for lit in &blocker.missing_literals {
                        println!("       - {lit}");
                    }
                }
                if let Some(ref br) = blocker.blocking_rule {
                    println!("     Blocked by rule: {br}");
                }
                println!();
            }

            // Show missing premises summary
            let missing = why_result.get_missing_premises();
            if !missing.is_empty() {
                println!("═══ SUGGESTIONS ═══");
                println!("  Add these facts to make {literal_str} provable:");
                for lit in missing {
                    println!("    (given {lit})");
                }
            }
        }
    }

    Ok(())
}

fn parse_literal(s: &str) -> Literal {
    if let Some(rest) = s.strip_prefix('~') {
        Literal::negated(rest)
    } else {
        Literal::simple(s)
    }
}
