// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::HashMap;
use std::path::PathBuf;

use spindle_core::mining::{Case, Event, EventLog};

use crate::error::CliError;

pub fn run(files: &[PathBuf], format: Option<&str>) -> Result<(), CliError> {
    let log = files_to_event_log(files)?;
    let fmt = format.unwrap_or("json");

    match fmt {
        "json" => {
            let cases_json: Vec<serde_json::Value> = log
                .cases
                .iter()
                .map(|c| {
                    let events: Vec<serde_json::Value> = c
                        .events
                        .iter()
                        .map(|e| {
                            serde_json::json!({
                                "timestamp": e.timestamp,
                                "activity": e.activity,
                                "actor": e.actor,
                                "bindings": e.bindings,
                                "annotations": e.annotations,
                            })
                        })
                        .collect();
                    serde_json::json!({
                        "id": c.id,
                        "events": events,
                    })
                })
                .collect();

            let output = serde_json::json!({
                "cases": cases_json,
                "metadata": log.metadata,
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        "summary" => {
            println!("Event Log Summary");
            println!("=================");
            println!("Cases: {}", log.cases.len());
            let total_events: usize = log.cases.iter().map(|c| c.events.len()).sum();
            println!("Total events: {total_events}");
            println!();
            for c in &log.cases {
                println!("Case: {} ({} events)", c.id, c.events.len());
                for e in &c.events {
                    let actor = e.actor.as_deref().unwrap_or("-");
                    println!("  {}: {} ({})", e.timestamp, e.activity, actor);
                }
            }
        }
        _ => {
            return Err(CliError::new(format!(
                "Unknown format: {fmt}. Use 'json' or 'summary'."
            )));
        }
    }

    Ok(())
}

/// Public wrapper for use by learn and validate_rules commands.
pub fn files_to_event_log_pub(files: &[PathBuf]) -> Result<EventLog, CliError> {
    files_to_event_log(files)
}

/// Extract event log from SPL plan files by analyzing claims blocks.
///
/// Each file becomes a case. Events are extracted from `(claims ...)` blocks
/// by looking at the `:at` timestamp and `(given ...)` facts within.
fn files_to_event_log(files: &[PathBuf]) -> Result<EventLog, CliError> {
    let mut cases = Vec::new();

    for (i, file) in files.iter().enumerate() {
        let path_str = file.to_string_lossy();
        let content = std::fs::read_to_string(file)
            .map_err(|e| CliError::new(format!("Failed to read {path_str}: {e}")))?;

        let case_id = file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("case-{i}"));

        let events = extract_events_from_spl(&content);
        cases.push(Case::new(&case_id, events));
    }

    Ok(EventLog::new(cases))
}

/// Extract events from SPL content by parsing claims blocks.
///
/// Looks for `(claims CATEGORY:NAME :at "TIMESTAMP" ...)` patterns and
/// extracts `(given FACT)` statements as activities. Supports both
/// `agent:` and `supervisor:` claim categories (REQ-006.1).
fn extract_events_from_spl(content: &str) -> Vec<Event> {
    let mut events = Vec::new();

    // Simple regex-based extraction of claims blocks
    // Pattern: (claims {agent|supervisor}:NAME :at "TIMESTAMP" ... (given FACT) ...)
    let claims_re = regex::Regex::new(r#"\(claims\s+([\w:]+)\s*(?::at\s+"([^"]*)")?"#).unwrap();

    let given_re = regex::Regex::new(r#"\(given\s+([\w-]+)\)"#).unwrap();

    // Split on "(claims " to find blocks
    let parts: Vec<&str> = content.split("(claims ").collect();

    for part in parts.iter().skip(1) {
        // Find the agent and timestamp
        let search_str = format!("(claims {part}");
        if let Some(caps) = claims_re.captures(&search_str) {
            let agent = caps.get(1).map(|m| m.as_str().to_string());
            let timestamp = caps
                .get(2)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();

            // Find all (given ...) facts in this claims block
            for given_caps in given_re.captures_iter(part) {
                let fact = given_caps[1].to_string();
                let mut event = Event::new(&timestamp, &fact, HashMap::new());
                if let Some(ref a) = agent {
                    event.actor = Some(a.clone());
                }
                events.push(event);
            }
        }
    }

    // Sort by timestamp
    events.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    events
}
