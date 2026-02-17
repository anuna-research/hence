// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::{Path, PathBuf};

use spindle_core::mining;
use spindle_core::rule::RuleType;

use crate::error::CliError;
use crate::plan;

pub fn run(traces: &[PathBuf], against: &Path, format: Option<&str>) -> Result<(), CliError> {
    let fmt = format.unwrap_or("summary");

    // Mine rules from traces
    let log = super::extract_log::files_to_event_log_pub(traces)?;
    let result = mining::mine_rules(&log, 1, 0.0);

    // Parse existing rules
    let against_str = against.to_string_lossy();
    let plan_result = plan::load_and_reason(&against_str)?;
    let existing_rules: Vec<_> = plan_result
        .theory
        .rules()
        .filter(|r| r.rule_type != RuleType::Fact)
        .collect();

    let learned_count = result.rules.len();
    let existing_count = existing_rules.len();

    // Categorize by confidence
    let high_conf: Vec<_> = result
        .rules
        .iter()
        .filter(|lr| lr.confidence >= 0.7)
        .collect();
    let low_conf: Vec<_> = result
        .rules
        .iter()
        .filter(|lr| lr.confidence < 0.7)
        .collect();

    match fmt {
        "summary" => {
            println!("Validation Report");
            println!("=================");
            println!("Traces analyzed: {}", log.cases.len());
            println!("Rules learned: {learned_count}");
            println!("Existing rules: {existing_count}");
            println!();
            println!("Confidence:");
            println!("  High confidence (>=0.70): {} rules", high_conf.len());
            println!(
                "  Low confidence (<0.70): {} rules (review recommended)",
                low_conf.len()
            );
            println!();

            if !result.rules.is_empty() {
                println!("Learned Rules:");
                for lr in &result.rules {
                    println!(
                        "  {}  (support: {}, confidence: {:.2})",
                        lr.rule.to_spl(),
                        lr.support,
                        lr.confidence
                    );
                }
            }

            if !low_conf.is_empty() {
                println!();
                println!("Low Confidence Rules (review recommended):");
                for lr in &low_conf {
                    println!(
                        "  {}  (support: {}, confidence: {:.2})",
                        lr.rule.to_spl(),
                        lr.support,
                        lr.confidence
                    );
                }
            }
        }
        "json" => {
            let output = serde_json::json!({
                "traces": log.cases.len(),
                "learned_rules": learned_count,
                "existing_rules": existing_count,
                "confidence": {
                    "high": high_conf.len(),
                    "low": low_conf.len(),
                    "threshold": 0.7
                },
                "rules": result.rules.iter().map(|lr| {
                    serde_json::json!({
                        "rule": lr.rule.to_spl(),
                        "support": lr.support,
                        "confidence": lr.confidence,
                    })
                }).collect::<Vec<_>>(),
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        _ => {
            return Err(CliError::new(format!(
                "Unknown format: {fmt}. Use 'summary' or 'json'."
            )));
        }
    }

    Ok(())
}
