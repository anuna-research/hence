// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::storage;

use super::client;

/// Format a created timestamp to YYYY-MM-DD.
/// Handles both RFC 3339 strings (Rust) and epoch seconds as integer/float (Racket).
fn format_created(val: &serde_json::Value) -> String {
    // RFC 3339 string from Rust-created plans
    if let Some(s) = val.as_str() {
        // Parse "2026-02-16T10:30:00.123Z" → "2026-02-16"
        if let Some(date) = s.get(..10) {
            return date.to_string();
        }
        return s.to_string();
    }

    // Epoch seconds from Racket-created plans
    if let Some(epoch) = val.as_f64() {
        let secs = epoch as i64;
        let dt = chrono::DateTime::from_timestamp(secs, 0);
        if let Some(dt) = dt {
            return dt.format("%Y-%m-%d").to_string();
        }
    }

    "unknown".to_string()
}

/// Format an ISO 8601 timestamp to a short form.
fn format_timestamp(ts: &str) -> String {
    // "2026-02-22T14:32:00.123+00:00" → "2026-02-22 14:32"
    if ts.len() >= 16 {
        let date = &ts[..10];
        let time = &ts[11..16];
        return format!("{date} {time}");
    }
    ts.to_string()
}

/// A row in the unified plan listing.
struct PlanRow {
    plan_type: String,
    locator: String,
    forms: String,
    peers: String,
    last_synced: String,
}

pub fn run(verbose: bool, json: bool) -> Result<(), CliError> {
    let mut rows: Vec<PlanRow> = Vec::new();

    // ── Collect P2P plans ────────────────────────────────
    let p2p_plans = storage::load_p2p_plans()?;
    for (passphrase, entry) in &p2p_plans {
        let form_count = count_replica_forms(entry);
        let last_synced = entry
            .last_synced
            .as_ref()
            .map(|ts| format_timestamp(ts))
            .unwrap_or_else(|| "never".to_string());

        rows.push(PlanRow {
            plan_type: "p2p".to_string(),
            locator: passphrase.clone(),
            forms: form_count.to_string(),
            peers: entry.peers_seen.to_string(),
            last_synced,
        });
    }

    // ── Collect remote plans ─────────────────────────────
    let remote_plans = client::load_plans()?;
    if let Some(obj) = remote_plans.as_object() {
        for (id, caps) in obj {
            let append_token = caps["append"].as_str().unwrap_or("");
            let url = if append_token.is_empty() {
                id.clone()
            } else {
                format!("hence.run/p/{append_token}")
            };
            let created = caps
                .get("created")
                .map(format_created)
                .unwrap_or_else(|| "-".to_string());

            rows.push(PlanRow {
                plan_type: "remote".to_string(),
                locator: url,
                forms: "-".to_string(),
                peers: "-".to_string(),
                last_synced: created,
            });
        }
    }

    // ── Collect local plans (*.spl in current directory) ──
    if let Ok(entries) = std::fs::read_dir(".") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "spl")
                && let Some(name) = path.to_str()
            {
                let form_count = count_file_forms(name);
                rows.push(PlanRow {
                    plan_type: "local".to_string(),
                    locator: name.to_string(),
                    forms: form_count.to_string(),
                    peers: "-".to_string(),
                    last_synced: "-".to_string(),
                });
            }
        }
    }

    if json {
        let entries: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "type": row.plan_type,
                    "locator": row.locator,
                    "forms": row.forms,
                    "peers": row.peers,
                    "last_synced": row.last_synced,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!(entries))
                .map_err(|e| CliError::new(format!("JSON serialization error: {e}")))?
        );
        return Ok(());
    }

    if rows.is_empty() {
        eprintln!("No plans found.");
        return Ok(());
    }

    if verbose {
        for row in &rows {
            println!("[{}] {}", row.plan_type, row.locator);
            println!("  forms: {}", row.forms);
            println!("  peers: {}", row.peers);
            println!("  last synced: {}", row.last_synced);
            println!();
        }
    } else {
        // Table format
        println!(
            "{:<8}{:<42}{:>6}{:>7}  LAST SYNCED",
            "TYPE", "LOCATOR", "FORMS", "PEERS"
        );
        println!("{}", "-".repeat(88));
        for row in &rows {
            println!(
                "{:<8}{:<42}{:>6}{:>7}  {}",
                row.plan_type, row.locator, row.forms, row.peers, row.last_synced
            );
        }
    }

    Ok(())
}

/// Count forms in a P2P replica file.
fn count_replica_forms(entry: &storage::PlanEntry) -> usize {
    let path = std::path::Path::new(&entry.replica_path);
    if !path.exists() {
        return 0;
    }
    // Try reading as plain text first (faster, no decryption needed)
    if let Ok(content) = std::fs::read_to_string(path) {
        return content.lines().filter(|l| !l.trim().is_empty()).count();
    }
    0
}

/// Count non-empty lines in a local .spl file.
fn count_file_forms(path: &str) -> usize {
    if let Ok(content) = std::fs::read_to_string(path) {
        content.lines().filter(|l| !l.trim().is_empty()).count()
    } else {
        0
    }
}
