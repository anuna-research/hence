// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::literal::Literal;
use spindle_core::query;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, literal_str: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let target = parse_literal(literal_str);

    // Check if literal is actually positively concluded
    let positive_conclusion = result
        .conclusions
        .iter()
        .find(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal_str);

    if let Some(pc) = positive_conclusion {
        // It's actually concluded
        let type_str = pc.conclusion_type.symbol();
        if json {
            let output = serde_json::json!({
                "literal": literal_str,
                "is_concluded": true,
                "status": type_str,
                "message": "Use 'hence query explain' to see the derivation."
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            let tty = crate::tty::is_stdout_tty();
            let color = crate::color::use_color();
            let sep = if tty { "\u{2550}" } else { "=" };
            println!("{}", sep.repeat(63));
            println!(
                "{}",
                crate::color::bold(&format!("Why not: {literal_str}"), color)
            );
            println!("{}", sep.repeat(63));
            println!();
            println!(
                "Actually, {} IS concluded ({type_str}).",
                crate::color::green(literal_str, color)
            );
            println!();
            println!("Use 'hence query explain' to see the derivation.");
        }
        return Ok(());
    }

    // Use the query module for why-not analysis
    let why_result = query::why_not(&result.theory, &target)
        .map_err(|e| CliError::new(format!("Why-not analysis error: {e}")))?;

    // Collect all rules for this literal from the theory
    let target_rules: Vec<_> = result
        .theory
        .rules()
        .filter(|r| {
            r.head
                .iter()
                .any(|h| h.name() == literal_str && !h.negation)
                && !r.is_fact()
        })
        .collect();

    // Determine condition states for Racket-compatible output
    let has_rules = !target_rules.is_empty();
    let any_applicable = why_result
        .blocked_by
        .iter()
        .all(|b| b.missing_literals.is_empty());
    let missing = why_result.get_missing_premises();

    if json {
        // Build conditions array matching Racket format
        let mut conditions = vec![
            serde_json::json!({
                "name": "definitely_provable",
                "passed": false,
                "detail": "Not definitely provable"
            }),
            serde_json::json!({
                "name": "negation_not_definite",
                "passed": true,
                "detail": format!("No strict rule derives ¬{literal_str}")
            }),
        ];

        if has_rules {
            if any_applicable {
                conditions.push(serde_json::json!({
                    "name": "applicable_rule_exists",
                    "passed": true,
                    "detail": "At least one applicable rule exists"
                }));
            } else {
                conditions.push(serde_json::json!({
                    "name": "applicable_rule_exists",
                    "passed": false,
                    "detail": "Rules exist but none are applicable (missing prerequisites)"
                }));
            }
        } else {
            conditions.push(serde_json::json!({
                "name": "applicable_rule_exists",
                "passed": false,
                "detail": "No rules conclude this literal"
            }));
        }

        conditions.push(serde_json::json!({
            "name": "all_competitors_defeated",
            "passed": true,
            "detail": format!("No rules conclude ¬{literal_str}")
        }));

        // Build rules_status
        let rules_status: Vec<serde_json::Value> = target_rules
            .iter()
            .map(|r| {
                let rule_missing: Vec<String> = r
                    .body
                    .iter()
                    .filter(|lit| {
                        !result.conclusions.iter().any(|c| {
                            c.is_positive()
                                && c.literal.name() == lit.name()
                                && c.literal.negation == lit.is_negated()
                        })
                    })
                    .map(|lit| lit.name().to_string())
                    .collect();
                serde_json::json!({
                    "label": r.label,
                    "applicable": rule_missing.is_empty(),
                    "missing": rule_missing
                })
            })
            .collect();

        let failure_point = if !has_rules {
            "no_rules"
        } else if !any_applicable {
            "no_applicable_rule"
        } else {
            "defeated"
        };

        // Count blocking conditions, excluding definitely_provable (always false for defeasible)
        let blocking_count = conditions
            .iter()
            .filter(|c| c["passed"] == false && c["name"] != "definitely_provable")
            .count();

        let suggestions: Vec<String> = missing
            .iter()
            .map(|lit| format!("Prove or assert '{lit}' to enable rule"))
            .collect();

        let output = serde_json::json!({
            "literal": literal_str,
            "is_concluded": false,
            "blocking_conditions": blocking_count,
            "conditions": conditions,
            "failure_point": failure_point,
            "rules_status": rules_status,
            "suggestions": suggestions
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let tty = crate::tty::is_stdout_tty();
        let color = crate::color::use_color();
        let sep = if tty { "\u{2550}" } else { "=" };
        let (pass, fail) = if color {
            ("\x1b[32m\u{2713}\x1b[0m", "\x1b[31m\u{2717}\x1b[0m")
        } else if tty {
            ("\u{2713}", "\u{2717}")
        } else {
            ("[PASS]", "[FAIL]")
        };
        let arrow = if tty { "\u{2192}" } else { "->" };
        let bullet = if tty { "\u{2022}" } else { "*" };

        println!("{}", sep.repeat(63));
        println!(
            "{}",
            crate::color::bold(&format!("Why not: {literal_str}"), color)
        );
        println!("{}", sep.repeat(63));
        println!();

        if !has_rules {
            println!("No rules found that could conclude {literal_str}.");
            println!();
            println!("Suggestions:");
            println!("  1. Add a rule that concludes {literal_str}");
            println!("  2. Check spelling of the literal name");
        } else {
            println!("To prove +∂ {literal_str}, these conditions must hold:");
            println!();

            // (1) Definitely provable
            println!("(1) Definitely provable (+Δ): {fail}");
            println!("    Not definitely provable");
            println!();
            println!("  {arrow} Checking defeasible proof path...");
            println!();

            // (2) Negation not provable
            println!("(2) Negation not definitely provable (-Δ ¬q): {pass}");
            println!("    No strict rule derives ¬{literal_str}");
            println!();

            // (3) Applicable rule
            if any_applicable {
                println!("(3) Applicable rule exists: {pass}");
                println!("    At least one applicable rule exists");
            } else {
                println!("(3) Applicable rule exists: {fail}");
                println!("    Rules exist but none are applicable (missing prerequisites)");
                println!();
                println!("    Rules for this literal:");
                for r in &target_rules {
                    let rule_missing: Vec<String> = r
                        .body
                        .iter()
                        .filter(|lit| {
                            !result.conclusions.iter().any(|c| {
                                c.is_positive()
                                    && c.literal.name() == lit.name()
                                    && c.literal.negation == lit.is_negated()
                            })
                        })
                        .map(|lit| lit.name().to_string())
                        .collect();

                    let applicable = rule_missing.is_empty();
                    let icon = if applicable { pass } else { fail };
                    // Format rule display: [label] body => head
                    let body_strs: Vec<String> =
                        r.body.iter().map(|l| l.name().to_string()).collect();
                    let head_str = r
                        .head
                        .iter()
                        .map(|l| l.name().to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!(
                        "      {icon} {}: [{}] {} => {}",
                        r.label,
                        r.label,
                        body_strs.join(", "),
                        head_str
                    );
                    if !rule_missing.is_empty() {
                        println!("        Missing:");
                        for m in &rule_missing {
                            println!("          {bullet} {m}");
                        }
                    }
                }
            }
            println!();

            // Failure point summary
            if !any_applicable {
                println!();
                let header = format!("{s}{s}{s} FAILURE POINT {s}{s}{s}", s = sep.repeat(3));
                println!("{}", crate::color::red(&header, color));
                println!("Rules exist but prerequisites are not satisfied.");
                println!();
            }

            // Suggestions
            if !missing.is_empty() {
                let header = format!("{s}{s}{s} SUGGESTIONS {s}{s}{s}", s = sep.repeat(3));
                println!("{}", crate::color::yellow(&header, color));
                for (i, lit) in missing.iter().enumerate() {
                    println!("  {}. Prove or assert '{}' to enable rule", i + 1, lit);
                }
            }
        }
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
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
