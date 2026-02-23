// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::literal::Literal;
use spindle_core::query;

use crate::error::CliError;
use crate::plan;

pub fn run(
    file: &str,
    literal_str: &str,
    _verbose: bool,
    _assume: Option<&str>,
    json: bool,
) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let target = parse_literal(literal_str);

    // Check if already provable
    let already_provable = result
        .conclusions
        .iter()
        .find(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal_str);

    if let Some(ap) = already_provable {
        let type_str = ap.conclusion_type.symbol();
        if json {
            let output = serde_json::json!({
                "goal": literal_str,
                "already_provable": true,
                "type": type_str,
                "paths": []
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            println!("{literal_str} is already provable ({type_str}). No additional facts needed.");
        }
        return Ok(());
    }

    // Collect rules that conclude this literal
    let target_rules: Vec<String> = result
        .theory
        .rules()
        .filter(|r| {
            r.head
                .iter()
                .any(|h| h.name() == literal_str && !h.negation)
                && !r.is_fact()
        })
        .map(|r| r.label.clone())
        .collect();

    // Run abductive reasoning
    let abduce_result = query::abduce(&result.theory, &target, 10)
        .map_err(|e| CliError::new(format!("Abduction error: {e}")))?;

    if json {
        let paths: Vec<serde_json::Value> = abduce_result
            .solutions
            .iter()
            .map(|s| {
                serde_json::json!({
                    "facts": s.facts.iter()
                        .map(|l| l.to_string())
                        .collect::<Vec<_>>(),
                    "size": s.size(),
                })
            })
            .collect();

        let output = serde_json::json!({
            "goal": literal_str,
            "already_provable": false,
            "paths": paths,
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let sep = if crate::tty::is_stdout_tty() {
            "\u{2550}"
        } else {
            "="
        };
        println!("{}", sep.repeat(63));
        println!("Requirements for: {literal_str}");
        println!("{}", sep.repeat(63));
        println!();

        if !abduce_result.has_solutions() {
            println!(
                "No valid hypotheses found. {literal_str} may not be derivable from any rule."
            );
        } else {
            println!("To make {literal_str} provable:");
            println!();

            for (i, solution) in abduce_result.solutions.iter().enumerate() {
                let facts: Vec<String> = solution.facts.iter().map(|l| l.to_string()).collect();
                if facts.is_empty() {
                    println!("  Path {} (no additional facts needed):", i + 1);
                } else {
                    println!(
                        "  Path {} ({} fact{}):",
                        i + 1,
                        facts.len(),
                        if facts.len() == 1 { "" } else { "s" }
                    );
                    for f in &facts {
                        println!("       >> {f}");
                    }
                }
                if !target_rules.is_empty() {
                    println!("     Via rules: {}", target_rules.join(", "));
                }
                println!();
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
