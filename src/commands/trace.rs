// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::rule::RuleType;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;

    let color = crate::color::use_color();
    let sep = if crate::tty::is_stdout_tty() {
        "\u{2550}"
    } else {
        "="
    };
    println!("{}", sep.repeat(63));
    println!("{}", crate::color::bold("Full Reasoning Trace", color));
    println!("{}", sep.repeat(63));
    println!();

    // Show facts in DFL format: [label] >> literal
    println!("{}", crate::color::bold("Facts:", color));
    for r in result.theory.facts() {
        let head = r.head_literal().name();
        println!("  [{}] >> {}", r.label, head);
    }
    println!();

    // Show rules in DFL format: [label] body arrow head
    println!("{}", crate::color::bold("Rules:", color));
    for r in result.theory.rules() {
        if r.rule_type != RuleType::Fact {
            let body: Vec<String> = r
                .body
                .iter()
                .map(|l| {
                    if l.is_negated() {
                        format!("¬{}", l.name())
                    } else {
                        l.name().to_string()
                    }
                })
                .collect();
            let head: Vec<String> = r
                .head
                .iter()
                .map(|l| {
                    if l.negation {
                        format!("¬{}", l.name())
                    } else {
                        l.name().to_string()
                    }
                })
                .collect();
            let arrow = r.rule_type.arrow();
            println!(
                "  [{}] {} {} {}",
                r.label,
                body.join(", "),
                arrow,
                head.join(", ")
            );
        }
    }
    println!();

    // Show superiorities
    let sups = result.theory.superiorities();
    if !sups.is_empty() {
        println!("{}", crate::color::bold("Superiorities:", color));
        for s in sups {
            println!("  {} > {}", s.superior, s.inferior);
        }
        println!();
    }

    // Show positive conclusions
    println!("{}", crate::color::bold("Conclusions:", color));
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

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}
