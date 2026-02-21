// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::HashSet;

use spindle_core::explanation;
use spindle_core::explanation::ProofNode;
use spindle_core::literal::Literal;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, literal_str: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;
    let target = parse_literal(literal_str);

    // Check if literal is positively concluded
    let positive_conclusion = result
        .conclusions
        .iter()
        .find(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal_str);

    if let Some(_pc) = positive_conclusion {
        // Use the explanation module
        let expl = explanation::explain(&result.theory, &target)
            .map_err(|e| CliError::new(format!("Explanation error: {e}")))?;

        if let Some(expl) = expl {
            if json {
                print_json(literal_str, &expl.proof_tree)?;
            } else {
                print_human(literal_str, &expl.proof_tree);
            }
        } else {
            // Fallback
            if json {
                let output = serde_json::json!({
                    "literal": literal_str,
                    "status": "provable",
                    "derivation": null,
                    "sources": ["unknown:anonymous"]
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            } else {
                println!("=== Explanation for: {literal_str} ===");
                println!();
                println!("Literal is provable but no derivation tree available.");
            }
        }
    } else {
        // Not concluded
        if json {
            let output = serde_json::json!({
                "literal": literal_str,
                "status": "not_provable",
                "derivation": null,
                "sources": []
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            println!("=== Explanation for: {literal_str} ===");
            println!();
            println!("{literal_str} is NOT concluded. Use 'hence why-not' to see why.");
        }
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}

/// Convert proof tree to Racket-compatible JSON.
fn proof_node_to_json(node: &ProofNode) -> serde_json::Value {
    let rule_label = node
        .proof_step
        .as_ref()
        .map_or("unknown".to_string(), |s| s.rule_label.clone());

    let premises: Vec<serde_json::Value> = node.proof_step.as_ref().map_or(vec![], |s| {
        s.body_proofs.iter().map(proof_node_to_json).collect()
    });

    serde_json::json!({
        "literal": node.literal.name(),
        "rule": rule_label,
        "source": "unknown:anonymous",
        "premises": premises
    })
}

/// Collect all unique sources from the proof tree.
fn collect_sources(node: &ProofNode, sources: &mut HashSet<String>) {
    sources.insert("unknown:anonymous".to_string());
    if let Some(step) = &node.proof_step {
        for child in &step.body_proofs {
            collect_sources(child, sources);
        }
    }
}

fn print_json(literal_str: &str, proof_tree: &Option<ProofNode>) -> Result<(), CliError> {
    let (derivation, sources) = match proof_tree {
        Some(node) => {
            let mut src = HashSet::new();
            collect_sources(node, &mut src);
            let sources: Vec<String> = src.into_iter().collect();
            (proof_node_to_json(node), sources)
        }
        None => (serde_json::Value::Null, vec![]),
    };

    let output = serde_json::json!({
        "literal": literal_str,
        "status": "provable",
        "derivation": derivation,
        "sources": sources
    });

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn print_human(literal_str: &str, proof_tree: &Option<ProofNode>) {
    println!("=== Explanation for: {literal_str} ===");
    println!();

    let mut sources = HashSet::new();
    if let Some(node) = proof_tree {
        collect_sources(node, &mut sources);
    }

    println!("Contributing Sources ({}):", sources.len());
    for s in &sources {
        println!("  - {s}");
    }
    println!();

    println!("Derivation Tree:");
    if let Some(node) = proof_tree {
        print_derivation_tree(node, 1);
    }
}

fn print_derivation_tree(node: &ProofNode, depth: usize) {
    let indent = "  ".repeat(depth);
    let rule_label = node
        .proof_step
        .as_ref()
        .map_or("unknown", |s| &s.rule_label);
    println!(
        "{indent}- {} [via {}, from unknown:anonymous]",
        node.literal.name(),
        rule_label
    );
    if let Some(step) = &node.proof_step {
        for child in &step.body_proofs {
            print_derivation_tree(child, depth + 1);
        }
    }
}

/// Parse a literal string, handling `~` prefix for negation.
fn parse_literal(s: &str) -> Literal {
    if let Some(rest) = s.strip_prefix('~') {
        Literal::negated(rest)
    } else {
        Literal::simple(s)
    }
}
