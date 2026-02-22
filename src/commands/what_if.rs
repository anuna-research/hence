// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::HashSet;

use spindle_core::literal::Literal;
use spindle_core::reason;
use spindle_core::rule::Rule;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, facts: &[String], json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;

    // Add hypothetical facts to a copy of the theory
    let mut hyp_theory = result.theory.clone();
    for (i, fact_str) in facts.iter().enumerate() {
        let label = format!("hyp_{}", i + 1);
        // Parse as a simple fact
        let clean = fact_str
            .trim()
            .strip_prefix("(given ")
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(fact_str.trim());
        hyp_theory.add_rule(Rule::fact(label, Literal::simple(clean)));
    }

    // Reason with combined theory
    let new_conclusions = reason(&hyp_theory)
        .map_err(|e| CliError::new(format!("Reasoning error with hypotheticals: {e}")))?;

    // Find original positive conclusions (keyed by type+name for unique identification)
    let original_positive: HashSet<String> = result
        .conclusions
        .iter()
        .filter(|c| c.is_positive())
        .map(format_conclusion_key)
        .collect();

    // Find new positive conclusions not in original
    let new_only: Vec<_> = new_conclusions
        .iter()
        .filter(|c| c.is_positive() && !original_positive.contains(&format_conclusion_key(c)))
        .collect();

    if json {
        let new_items: Vec<serde_json::Value> = new_only
            .iter()
            .map(|c| {
                serde_json::json!({
                    "literal": format_conclusion_name(c),
                    "type": if c.is_definite() { "definite" } else { "defeasible" }
                })
            })
            .collect();

        let output = serde_json::json!({
            "file": file,
            "hypothetical_facts": facts,
            "original_count": result.conclusions.len(),
            "new_count": new_conclusions.len(),
            "new_conclusions": new_items
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let tty = crate::tty::is_stdout_tty();
        let thick_sep = if tty { "\u{2550}" } else { "=" };
        let thin_sep = if tty { "\u{2500}" } else { "-" };
        let arrow = if tty { "\u{2192}" } else { "->" };

        println!("{}", thick_sep.repeat(63));
        println!("What-If Analysis");
        println!("{}", thick_sep.repeat(63));
        println!();

        println!("Hypothetical facts:");
        for f in facts {
            println!("  + {f}");
        }
        println!();

        println!("{}", thin_sep.repeat(63));
        println!("NEW conclusions (would become derivable):");
        if new_only.is_empty() {
            println!("  (no new conclusions)");
        } else {
            for c in &new_only {
                let type_str = c.conclusion_type.symbol();
                let name = format_conclusion_name(c);
                println!("  {type_str} {name}");
            }
        }
        println!();

        let orig_count = result.conclusions.len();
        let new_count = new_conclusions.len();
        println!("{}", thin_sep.repeat(63));
        println!(
            "Summary: {orig_count} original conclusions {arrow} {new_count} total conclusions ({} new)",
            new_only.len()
        );
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}

fn format_conclusion_name(c: &spindle_core::conclusion::Conclusion) -> String {
    let name = c.literal.name();
    if c.literal.negation {
        format!("~{name}")
    } else {
        name.to_string()
    }
}

/// Key that includes conclusion type for unique identification.
/// Racket counts +D and +d for the same literal as separate conclusions.
fn format_conclusion_key(c: &spindle_core::conclusion::Conclusion) -> String {
    format!(
        "{} {}",
        c.conclusion_type.symbol(),
        format_conclusion_name(c)
    )
}
