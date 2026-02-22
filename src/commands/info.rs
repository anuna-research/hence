// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;

use spindle_core::theory::MetaValue;

pub fn run(file: &str, json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;

    let plan_meta = result.theory.get_meta("plan");

    match plan_meta {
        None => {
            if json {
                println!("{}", serde_json::json!({ "plan": false }));
            } else {
                eprintln!("No plan metadata found.");
                eprintln!("Add (meta plan (title \"...\") ...) to the plan file.");
            }
        }
        Some(meta) => {
            if json {
                let mut obj = serde_json::Map::new();
                for (k, v) in &meta.properties {
                    match v {
                        MetaValue::String(s) => {
                            obj.insert(k.clone(), serde_json::Value::String(s.clone()));
                        }
                        MetaValue::List(items) => {
                            obj.insert(
                                k.clone(),
                                serde_json::Value::Array(
                                    items
                                        .iter()
                                        .map(|s| serde_json::Value::String(s.clone()))
                                        .collect(),
                                ),
                            );
                        }
                    }
                }
                let output = serde_json::json!({ "plan": obj });
                println!("{}", serde_json::to_string_pretty(&output)?);
            } else {
                println!("Plan:");
                // Standard properties in display order
                let standard = [
                    ("title", "Title"),
                    ("id", "ID"),
                    ("version", "Version"),
                    ("status", "Status"),
                    ("created", "Created"),
                    ("updated", "Updated"),
                    ("author", "Author"),
                    ("spec", "Spec"),
                    ("description", "Description"),
                ];
                for (key, label) in &standard {
                    if let Some(v) = meta.properties.get(*key) {
                        match v {
                            MetaValue::String(s) => println!("  {label}: {s}"),
                            MetaValue::List(items) => println!("  {label}: {}", items.join(", ")),
                        }
                    }
                }
                // Extra keys not in standard set
                let standard_keys: std::collections::HashSet<&str> =
                    standard.iter().map(|(k, _)| *k).collect();
                for (k, v) in &meta.properties {
                    if !standard_keys.contains(k.as_str()) {
                        match v {
                            MetaValue::String(s) => println!("  {k}: {s}"),
                            MetaValue::List(items) => println!("  {k}: {}", items.join(", ")),
                        }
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
