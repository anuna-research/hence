// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::locator::{PlanLocator, generate_passphrase};
use crate::plan;
#[allow(unused_imports)]
use crate::status;
use crate::storage;
use crate::sync::Replica;

use super::client;

pub fn run(src: &str, dst: Option<&str>, p2p: bool) -> Result<(), CliError> {
    let src_loc = PlanLocator::parse(src)?;

    if p2p {
        return handle_p2p_creation(&src_loc);
    }

    let dst_loc = dst.map(PlanLocator::parse).transpose()?;

    match (&src_loc, &dst_loc) {
        // P2P → Local file: export replica to .spl
        (PlanLocator::P2P { passphrase, .. }, Some(PlanLocator::File { path })) => {
            export_p2p_to_file(passphrase, path)
        }

        // P2P → None: export replica to {passphrase}.spl
        (PlanLocator::P2P { passphrase, .. }, None) => {
            let output = format!("{passphrase}.spl");
            export_p2p_to_file(passphrase, &output)
        }

        // Local file → P2P: append forms to existing P2P plan
        (PlanLocator::File { path }, Some(PlanLocator::P2P { passphrase, .. })) => {
            append_file_to_p2p(path, passphrase)
        }

        // Remote → Local
        (PlanLocator::Remote { url }, Some(PlanLocator::File { path })) => {
            let token = client::extract_token(url)
                .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;
            let forms = client::fetch_log(&token)?;

            std::fs::write(path, forms.join("\n") + "\n")
                .map_err(|e| CliError::new(format!("Failed to write {path}: {e}")))?;

            eprintln!("Copied {} claims to {path}", forms.len());
            Ok(())
        }

        // Remote → None: export to {token}.spl
        (PlanLocator::Remote { url }, None) => {
            let token = client::extract_token(url)
                .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;
            let forms = client::fetch_log(&token)?;
            let output = format!("{token}.spl");

            std::fs::write(&output, forms.join("\n") + "\n")
                .map_err(|e| CliError::new(format!("Failed to write {output}: {e}")))?;

            eprintln!("Copied {} claims to {output}", forms.len());
            Ok(())
        }

        // Local → Remote
        (PlanLocator::File { path }, Some(PlanLocator::Remote { url })) => {
            let token = client::extract_token(url)
                .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;

            let (theory, _fmt) = plan::parse_file(path)?;
            let mut forms: Vec<String> = Vec::new();
            for rule in theory.rules() {
                forms.push(rule.to_spl());
            }
            for sup in theory.superiorities() {
                forms.push(format!("(prefer {} {})", sup.superior, sup.inferior));
            }

            client::append_forms(&token, &forms)?;
            eprintln!("Appended {} claims", forms.len());
            Ok(())
        }

        // Local → Local
        (PlanLocator::File { path: src_path }, Some(PlanLocator::File { path: dst_path })) => {
            std::fs::copy(src_path, dst_path)
                .map_err(|e| CliError::new(format!("Failed to copy: {e}")))?;
            eprintln!("Copied {src_path} to {dst_path}");
            Ok(())
        }

        // Local → None (no dst)
        (PlanLocator::File { .. }, None) => Err(CliError::new("Usage: hence cp <src> <dst>")),

        // Remote → Remote
        (PlanLocator::Remote { .. }, Some(PlanLocator::Remote { .. })) => Err(CliError::new(
            "Cannot copy directly between two remote plans. Copy to local first.",
        )),

        // P2P → P2P (without --p2p flag)
        (PlanLocator::P2P { .. }, Some(PlanLocator::P2P { .. })) => Err(CliError::new(
            "Cannot copy directly between P2P plans. Use --p2p to fork to a new plan.",
        )),

        // P2P → Remote or Remote → P2P
        _ => Err(CliError::new(
            "Unsupported copy direction. Copy to a local file first.",
        )),
    }
}

/// Handle `--p2p` flag: create a new P2P plan from the source.
///
/// - `hence cp plan.spl --p2p` → local file → new P2P plan
/// - `hence cp {passphrase} --p2p` → fork existing P2P → new P2P plan
fn handle_p2p_creation(src_loc: &PlanLocator) -> Result<(), CliError> {
    let replica = match src_loc {
        PlanLocator::File { path } => {
            // Read local SPL file, validate with spindle-parser, then split
            // into properly-grouped forms (respects multi-line claims blocks).
            let content = std::fs::read_to_string(path)
                .map_err(|e| CliError::new(format!("Failed to read {path}: {e}")))?;
            // Validate SPL before creating replica
            plan::parse_spl_string(&content)?;
            storage::parse_forms(&content)
        }
        PlanLocator::P2P { passphrase, .. } => {
            // Pre-sync source before forking
            crate::p2p::maybe_pre_sync(passphrase)?;
            // Fork existing P2P plan
            let entry = storage::lookup_plan(passphrase)?
                .ok_or_else(|| CliError::validation(format!("P2P plan not found: {passphrase}")))?;
            let enc_key = storage::derive_encryption_key(passphrase);
            let replica_path = std::path::Path::new(&entry.replica_path);
            if storage::is_encrypted(replica_path)? {
                let (replica, _) = storage::load_encrypted(&enc_key, replica_path)?;
                replica
            } else {
                storage::load_replica(&entry.discovery_id)?
            }
        }
        PlanLocator::Remote { url } => {
            // Fetch remote plan and create P2P copy
            let token = client::extract_token(url)
                .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;
            let forms = client::fetch_log(&token)?;
            let mut replica = Replica::new();
            for form in forms {
                replica.append(form);
            }
            replica
        }
    };

    // Generate new passphrase and register the plan
    let passphrase = generate_passphrase();
    let discovery_id = storage::derive_discovery_id(&passphrase);
    let enc_key = storage::derive_encryption_key(&passphrase);
    let disc_hex = hex_encode(&discovery_id);

    storage::register_plan(&passphrase, &discovery_id, vec![])?;
    storage::save_encrypted(&disc_hex, &discovery_id, &enc_key, &replica)?;

    println!("{passphrase}");
    status!("Created P2P plan with {} forms", replica.len());
    Ok(())
}

/// Export a P2P plan's replica to a local .spl file.
fn export_p2p_to_file(passphrase: &str, output: &str) -> Result<(), CliError> {
    // Export requires an existing plan (no implicit join for exports)
    if storage::lookup_plan(passphrase)?.is_none() {
        return Err(CliError::validation(format!(
            "P2P plan not found: {passphrase}"
        )));
    }

    // Pre-sync to get latest state before exporting
    let sync_status = crate::p2p::maybe_pre_sync(passphrase)?;

    let entry = storage::lookup_plan(passphrase)?
        .ok_or_else(|| CliError::validation(format!("P2P plan not found: {passphrase}")))?;

    let enc_key = storage::derive_encryption_key(passphrase);
    let replica_path = std::path::Path::new(&entry.replica_path);

    let replica = if replica_path.exists() && storage::is_encrypted(replica_path)? {
        let (r, _) = storage::load_encrypted(&enc_key, replica_path)?;
        r
    } else if replica_path.exists() {
        storage::load_replica(&entry.discovery_id)?
    } else {
        Replica::new()
    };

    let mut content = String::new();
    for form in replica.forms() {
        content.push_str(form);
        content.push('\n');
    }

    std::fs::write(output, &content)
        .map_err(|e| CliError::new(format!("Failed to write {output}: {e}")))?;

    eprintln!("Exported {} forms to {output}", replica.len());

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}

/// Append forms from a local .spl file to an existing P2P plan.
fn append_file_to_p2p(path: &str, passphrase: &str) -> Result<(), CliError> {
    // Pre-sync to get latest state before importing
    crate::p2p::maybe_pre_sync(passphrase)?;

    let entry = storage::lookup_plan(passphrase)?
        .ok_or_else(|| CliError::validation(format!("P2P plan not found: {passphrase}")))?;

    let enc_key = storage::derive_encryption_key(passphrase);
    let discovery_id = storage::derive_discovery_id(passphrase);
    let replica_path = std::path::Path::new(&entry.replica_path);

    // Load existing replica
    let mut replica = if replica_path.exists() && storage::is_encrypted(replica_path)? {
        let (r, _) = storage::load_encrypted(&enc_key, replica_path)?;
        r
    } else if replica_path.exists() {
        storage::load_replica(&entry.discovery_id)?
    } else {
        Replica::new()
    };

    // Read and append new forms (using parse_forms to respect multi-line blocks)
    let content = std::fs::read_to_string(path)
        .map_err(|e| CliError::new(format!("Failed to read {path}: {e}")))?;
    // Validate SPL before appending
    plan::parse_spl_string(&content)?;
    let new_forms = storage::parse_forms(&content);

    let mut added = 0;
    for form in new_forms.forms() {
        if replica.append(form.to_string()) {
            added += 1;
        }
    }

    // Save updated replica
    let disc_hex = hex_encode(&discovery_id);
    storage::save_encrypted(&disc_hex, &discovery_id, &enc_key, &replica)?;

    eprintln!("Appended {added} new forms ({} total)", replica.len());

    // Post-sync to propagate new forms
    let sync_status = crate::p2p::maybe_post_sync(passphrase)?;
    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}

/// Encode bytes as lowercase hex string.
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
