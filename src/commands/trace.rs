// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::rule::RuleType;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;

    println!("═══════════════════════════════════════════════════════════════");
    println!("Full Reasoning Trace");
    println!("═══════════════════════════════════════════════════════════════");
    println!();

    // Show facts
    println!("Facts:");
    for r in result.theory.facts() {
        println!("  {}", r.to_spl());
    }
    println!();

    // Show rules (non-facts)
    println!("Rules:");
    for r in result.theory.rules() {
        if r.rule_type != RuleType::Fact {
            println!("  {}", r.to_spl());
        }
    }
    println!();

    // Show superiorities
    let sups = result.theory.superiorities();
    if !sups.is_empty() {
        println!("Superiorities:");
        for s in sups {
            println!("  {} > {}", s.superior, s.inferior);
        }
        println!();
    }

    // Show positive conclusions
    println!("Conclusions:");
    for c in &result.conclusions {
        if !c.is_positive() {
            continue;
        }
        let prefix = c.conclusion_type.symbol();
        let name = c.literal.name();
        if c.literal.negation {
            println!("  {prefix} ~{name}");
        } else {
            println!("  {prefix} {name}");
        }
    }
    println!();

    Ok(())
}
