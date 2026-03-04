// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::HashSet;

use crate::error::CliError;
use crate::plan;
use crate::task;

use spindle_core::theory::MetaValue;

/// Extract a string value from plan metadata by key.
fn meta_string(meta: &spindle_core::theory::Meta, key: &str) -> Option<String> {
    match meta.properties.get(key)? {
        MetaValue::String(s) => Some(s.clone()),
        MetaValue::List(items) => Some(items.join(", ")),
    }
}

/// Resolve approach status: defeated > promising > active.
fn resolve_approach_status(
    name: &str,
    defeated: &HashSet<String>,
    promising: &HashSet<String>,
) -> &'static str {
    // The approach names in defeated/promising sets have suffixes already stripped
    // by extract_approaches, but we need to check the raw suffix sets.
    if defeated.contains(name) {
        "defeated"
    } else if promising.contains(name) {
        "promising"
    } else {
        "active"
    }
}

/// Parse exploration number from a finding name like "e1-slug" → Some(1).
fn parse_exploration(finding_name: &str) -> Option<u32> {
    let rest = finding_name.strip_prefix('e')?;
    let num_end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..num_end].parse().ok()
}

pub fn run(file: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;

    // Extract exploration-related conclusions
    let findings = task::extract_findings(&result.conclusions);
    let raw_approaches = task::extract_approaches(&result.conclusions);
    let insights = task::extract_insights(&result.conclusions);
    let partials = task::extract_partials(&result.conclusions);

    // Discover approaches and their statuses.
    // approach-NAME-defeated and approach-NAME-promising are extracted as full
    // suffixed names by extract_approaches. We need to scan them to build the
    // defeated/promising sets, then also gather approach names from finding metadata.
    let mut defeated: HashSet<String> = HashSet::new();
    let mut promising: HashSet<String> = HashSet::new();
    let mut approach_names: HashSet<String> = HashSet::new();

    for raw in &raw_approaches {
        if let Some(name) = raw.strip_suffix("-defeated") {
            defeated.insert(name.to_string());
            approach_names.insert(name.to_string());
        } else if let Some(name) = raw.strip_suffix("-promising") {
            promising.insert(name.to_string());
            approach_names.insert(name.to_string());
        } else {
            // Plain approach conclusion
            approach_names.insert(raw.clone());
        }
    }

    // Also gather approach names from finding metadata
    for f in &findings {
        let full_name = format!("finding-{f}");
        if let Some(meta) = result.theory.get_meta(&full_name) {
            if let Some(approach) = meta_string(meta, "approach") {
                approach_names.insert(approach);
            }
        }
    }

    // Sort approaches for deterministic output
    let mut approaches: Vec<(&String, &'static str)> = approach_names
        .iter()
        .map(|name| (name, resolve_approach_status(name, &defeated, &promising)))
        .collect();
    approaches.sort_by_key(|(name, _)| name.to_string());

    // Sort findings by exploration number, then by slug
    let mut sorted_findings: Vec<&String> = findings.iter().collect();
    sorted_findings.sort_by(|a, b| {
        let ea = parse_exploration(a);
        let eb = parse_exploration(b);
        ea.cmp(&eb).then_with(|| a.cmp(b))
    });

    // Sort insights and partials
    let mut sorted_insights: Vec<&String> = insights.iter().collect();
    sorted_insights.sort();
    let mut sorted_partials: Vec<&String> = partials.iter().collect();
    sorted_partials.sort();

    if json {
        let approaches_json: Vec<serde_json::Value> = approaches
            .iter()
            .map(|(name, status)| {
                serde_json::json!({ "name": name, "status": status })
            })
            .collect();

        let findings_json: Vec<serde_json::Value> = sorted_findings
            .iter()
            .map(|f| {
                let full_name = format!("finding-{f}");
                let meta = result.theory.get_meta(&full_name);
                serde_json::json!({
                    "name": full_name,
                    "exploration": parse_exploration(f),
                    "description": meta.and_then(|m| meta_string(m, "description")),
                    "confidence": meta.and_then(|m| meta_string(m, "confidence")),
                    "approach": meta.and_then(|m| meta_string(m, "approach")),
                    "builds_on": meta.and_then(|m| meta_string(m, "builds-on")),
                    "supersedes": meta.and_then(|m| meta_string(m, "supersedes")),
                })
            })
            .collect();

        let insights_json: Vec<serde_json::Value> = sorted_insights
            .iter()
            .map(|i| {
                let full_name = format!("insight-{i}");
                let meta = result.theory.get_meta(&full_name);
                serde_json::json!({
                    "name": full_name,
                    "description": meta.and_then(|m| meta_string(m, "description")),
                })
            })
            .collect();

        let partials_json: Vec<serde_json::Value> = sorted_partials
            .iter()
            .map(|p| {
                let full_name = format!("partial-{p}");
                let meta = result.theory.get_meta(&full_name);
                serde_json::json!({
                    "name": full_name,
                    "description": meta.and_then(|m| meta_string(m, "description")),
                })
            })
            .collect();

        let output = serde_json::json!({
            "approaches": approaches_json,
            "findings": findings_json,
            "insights": insights_json,
            "partials": partials_json,
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let has_anything = !approaches.is_empty()
            || !sorted_findings.is_empty()
            || !sorted_insights.is_empty()
            || !sorted_partials.is_empty();

        if !has_anything {
            println!("No exploration findings recorded");
        } else {
            println!("Exploration State");

            // Approaches
            println!();
            println!("Approaches:");
            if approaches.is_empty() {
                println!("  (none)");
            } else {
                for (name, status) in &approaches {
                    let icon = match *status {
                        "defeated" => "x",
                        "promising" => "~",
                        _ => "*",
                    };
                    let label = match *status {
                        "defeated" => "(DEFEATED)",
                        "promising" => "(PROMISING)",
                        _ => "(active)",
                    };
                    println!("  {icon} {name} {label}");
                }
            }

            // Findings
            println!();
            if sorted_findings.is_empty() {
                println!("Findings: (none)");
            } else {
                println!("Findings ({}):", sorted_findings.len());
                for f in &sorted_findings {
                    let full_name = format!("finding-{f}");
                    let meta = result.theory.get_meta(&full_name);
                    let exploration = parse_exploration(f);
                    let confidence = meta.and_then(|m| meta_string(m, "confidence"));
                    let approach = meta.and_then(|m| meta_string(m, "approach"));
                    let description = meta.and_then(|m| meta_string(m, "description"));
                    let builds_on = meta.and_then(|m| meta_string(m, "builds-on"));
                    let supersedes = meta.and_then(|m| meta_string(m, "supersedes"));

                    // First line: exploration number, full name, confidence, approach
                    let exp_label = exploration
                        .map(|n| format!("e{n}"))
                        .unwrap_or_else(|| "  ".to_string());
                    let conf_label = confidence
                        .map(|c| format!("[{c}]"))
                        .unwrap_or_default();
                    let appr_label = approach.unwrap_or_default();

                    print!("  {exp_label:<4}{full_name:<35}");
                    if !conf_label.is_empty() {
                        print!(" {conf_label:<9}");
                    }
                    if !appr_label.is_empty() {
                        print!(" {appr_label}");
                    }
                    println!();

                    // Second line: description + links
                    if let Some(desc) = description {
                        print!("      \"{desc}\"");
                        if let Some(ref bo) = builds_on {
                            print!(" <- builds-on: {bo}");
                        }
                        if let Some(ref ss) = supersedes {
                            print!(" <- supersedes: {ss}");
                        }
                        println!();
                    }
                }
            }

            // Insights
            println!();
            if sorted_insights.is_empty() {
                println!("Insights: (none)");
            } else {
                println!("Insights:");
                for i in &sorted_insights {
                    let full_name = format!("insight-{i}");
                    let meta = result.theory.get_meta(&full_name);
                    let description = meta.and_then(|m| meta_string(m, "description"));
                    println!("  * {full_name}");
                    if let Some(desc) = description {
                        println!("    \"{desc}\"");
                    }
                }
            }

            // Partials
            println!();
            if sorted_partials.is_empty() {
                println!("Partials: (none)");
            } else {
                println!("Partials:");
                for p in &sorted_partials {
                    let full_name = format!("partial-{p}");
                    let meta = result.theory.get_meta(&full_name);
                    let description = meta.and_then(|m| meta_string(m, "description"));
                    println!("  * {full_name}");
                    if let Some(desc) = description {
                        println!("    \"{desc}\"");
                    }
                }
            }
        }
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}
