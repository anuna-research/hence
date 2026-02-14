// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::PathBuf;

use spindle_core::mining;

use crate::error::CliError;

pub fn run(
    files: &[PathBuf],
    format: Option<&str>,
    min_support: usize,
    min_confidence: f64,
) -> Result<(), CliError> {
    // Build event log from files
    let log = super::extract_log::files_to_event_log_pub(files)?;
    let fmt = format.unwrap_or("dfl");

    // Run mining
    let result = mining::mine_rules(&log, min_support, min_confidence);

    match fmt {
        "dfl" => {
            // Output as DFL rules
            for lr in &result.rules {
                println!(
                    "{}: {} >> {}  ; support={}, confidence={:.2}",
                    lr.rule.label,
                    lr.rule
                        .body
                        .iter()
                        .map(|l| l.to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    lr.rule.head_literal(),
                    lr.support,
                    lr.confidence
                );
            }
        }
        "json" => {
            let rules_json: Vec<serde_json::Value> = result
                .rules
                .iter()
                .map(|lr| {
                    serde_json::json!({
                        "label": lr.rule.label,
                        "rule": lr.rule.to_spl(),
                        "support": lr.support,
                        "confidence": lr.confidence,
                        "source": lr.source,
                    })
                })
                .collect();

            let conflicts_json: Vec<serde_json::Value> = result
                .conflicts
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "type": format!("{:?}", c.conflict_type),
                        "activities": c.activities,
                    })
                })
                .collect();

            let output = serde_json::json!({
                "rules": rules_json,
                "conflicts": conflicts_json,
                "rule_count": result.rules.len(),
                "conflict_count": result.conflicts.len(),
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        "summary" => {
            println!("Mining Results");
            println!("==============");
            println!("Traces: {}", log.cases.len());
            println!("Rules learned: {}", result.rules.len());
            println!("Conflicts detected: {}", result.conflicts.len());
            println!();

            if !result.rules.is_empty() {
                println!("Learned Rules:");
                for lr in &result.rules {
                    println!(
                        "  {} (support: {}, confidence: {:.2})",
                        lr.rule.to_spl(),
                        lr.support,
                        lr.confidence
                    );
                }
            }

            if !result.conflicts.is_empty() {
                println!();
                println!("Conflicts:");
                for c in &result.conflicts {
                    println!(
                        "  {:?}: {}",
                        c.conflict_type,
                        c.activities.join(", ")
                    );
                }
            }
        }
        _ => {
            return Err(CliError::new(format!(
                "Unknown format: {fmt}. Use 'dfl', 'json', or 'summary'."
            )));
        }
    }

    Ok(())
}
