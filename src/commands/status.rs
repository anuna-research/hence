// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use crate::error::CliError;
use crate::plan;

pub fn run(
    file: &str,
    json: bool,
    _trust: bool,
    _at: Option<&str>,
    _policy: Option<&Path>,
    _agent: Option<&str>,
) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;

    if json {
        print_json(&result.conclusions)
    } else {
        print_human(&result.conclusions)
    }
}

/// Format a literal name including negation prefix.
fn format_literal(c: &spindle_core::conclusion::Conclusion) -> String {
    let name = c.literal.name();
    if c.literal.negation {
        format!("~{name}")
    } else {
        name.to_string()
    }
}

fn print_human(conclusions: &[spindle_core::conclusion::Conclusion]) -> Result<(), CliError> {
    use spindle_core::conclusion::ConclusionType;

    let mut definite = Vec::new();
    let mut defeasible = Vec::new();

    for c in conclusions {
        if !c.is_positive() {
            continue;
        }
        match c.conclusion_type {
            ConclusionType::DefinitelyProvable => definite.push(c),
            ConclusionType::DefeasiblyProvable => defeasible.push(c),
            _ => {}
        }
    }

    if !definite.is_empty() {
        println!("Definite conclusions:");
        for c in &definite {
            println!("  {} {}", c.conclusion_type.symbol(), format_literal(c));
        }
        println!();
    }
    if !defeasible.is_empty() {
        println!("Defeasible conclusions:");
        for c in &defeasible {
            println!("  {} {}", c.conclusion_type.symbol(), format_literal(c));
        }
    }

    Ok(())
}

fn print_json(conclusions: &[spindle_core::conclusion::Conclusion]) -> Result<(), CliError> {
    let definite: Vec<_> = conclusions
        .iter()
        .filter(|c| c.is_positive() && c.is_definite())
        .map(|c| {
            serde_json::json!({
                "literal": format_literal(c),
                "type": c.conclusion_type.symbol()
            })
        })
        .collect();

    let defeasible: Vec<_> = conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.is_definite())
        .map(|c| {
            serde_json::json!({
                "literal": format_literal(c),
                "type": c.conclusion_type.symbol()
            })
        })
        .collect();

    let output = serde_json::json!({
        "definite": definite,
        "defeasible": defeasible
    });

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
