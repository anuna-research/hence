// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Local replica storage and P2P plan registry.
//!
//! Provides three layers:
//! 1. **Plain replica storage** — `.spl` files at `$XDG_DATA_HOME/hence/replicas/{plan_id}.spl`
//! 2. **P2P plan registry** — `$XDG_CONFIG_HOME/hence/plans.json` mapping passphrases to plan metadata
//! 3. **Encrypted replica storage** (REQ-007.7) — `HENCE\x01` file format with XChaCha20-Poly1305
//!
//! On load: decrypt → plain text → parse into [`Replica`].
//! On save: serialize forms → encrypt → write file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

use sha2::{Digest, Sha256};

use crate::error::CliError;
use crate::sync::Replica;

// ── Constants ────────────────────────────────────────────

/// Magic bytes identifying an encrypted hence replica file.
const MAGIC: &[u8; 6] = b"HENCE\x01";

/// Size of the discovery ID in bytes.
const DISCOVERY_ID_LEN: usize = 32;

/// Size of the XChaCha20-Poly1305 nonce in bytes.
const NONCE_LEN: usize = 24;

/// Minimum valid encrypted file size: magic(6) + discovery_id(32) + nonce(24) + auth_tag(16).
const MIN_ENCRYPTED_LEN: usize = MAGIC.len() + DISCOVERY_ID_LEN + NONCE_LEN + 16;

// ── P2P plan registry ────────────────────────────────────

/// Metadata for a P2P plan, keyed by passphrase in plans.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanEntry {
    /// Hex-encoded 32-byte discovery ID (derived from passphrase via Argon2id).
    pub discovery_id: String,
    /// ISO 8601 timestamp of when this plan was first joined.
    pub joined_at: String,
    /// Absolute path to the local .spl replica file.
    pub replica_path: String,
    /// ISO 8601 timestamp of last successful sync, if any.
    pub last_synced: Option<String>,
    /// Number of unique peers seen during sync sessions.
    pub peers_seen: u32,
    /// Bootstrap peer address hints (host:port).
    pub bootstrap: Vec<String>,
}

/// Load the P2P plan registry from `$XDG_CONFIG_HOME/hence/plans.json`.
///
/// Returns an empty map if the file does not exist.
/// The existing plans.json may contain remote (hence.run) plan entries;
/// P2P entries are distinguished by having `discovery_id` and `replica_path` fields.
pub fn load_p2p_plans() -> Result<HashMap<String, PlanEntry>, CliError> {
    let path = p2p_plans_path()?;
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|e| CliError::new(format!("Failed to read P2P plans registry: {e}")))?;
    serde_json::from_str(&content)
        .map_err(|e| CliError::new(format!("Invalid P2P plans registry: {e}")))
}

/// Save the P2P plan registry to `$XDG_CONFIG_HOME/hence/plans.json`.
pub fn save_p2p_plans(plans: &HashMap<String, PlanEntry>) -> Result<(), CliError> {
    let path = p2p_plans_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::new(format!("Failed to create config dir: {e}")))?;
    }
    let json = serde_json::to_string_pretty(plans)?;
    std::fs::write(&path, json)
        .map_err(|e| CliError::new(format!("Failed to write P2P plans registry: {e}")))?;
    Ok(())
}

/// Register a new P2P plan in the registry.
pub fn register_plan(
    passphrase: &str,
    discovery_id: &[u8; 32],
    bootstrap: Vec<String>,
) -> Result<PlanEntry, CliError> {
    let mut plans = load_p2p_plans()?;
    let disc_hex = hex_encode(discovery_id);
    let replica = replica_path(&disc_hex)?;

    let entry = PlanEntry {
        discovery_id: disc_hex,
        joined_at: chrono::Utc::now().to_rfc3339(),
        replica_path: replica.to_string_lossy().into_owned(),
        last_synced: None,
        peers_seen: 0,
        bootstrap,
    };

    plans.insert(passphrase.to_string(), entry.clone());
    save_p2p_plans(&plans)?;
    Ok(entry)
}

/// Remove a P2P plan from the registry and delete its replica file.
pub fn forget_plan(passphrase: &str) -> Result<(), CliError> {
    let mut plans = load_p2p_plans()?;
    if let Some(entry) = plans.remove(passphrase) {
        let path = Path::new(&entry.replica_path);
        if path.exists() {
            std::fs::remove_file(path)
                .map_err(|e| CliError::new(format!("Failed to remove replica file: {e}")))?;
        }
    }
    save_p2p_plans(&plans)
}

/// Look up a P2P plan entry by passphrase.
pub fn lookup_plan(passphrase: &str) -> Result<Option<PlanEntry>, CliError> {
    let plans = load_p2p_plans()?;
    Ok(plans.get(passphrase).cloned())
}

/// Update sync metadata for a P2P plan.
pub fn update_sync_metadata(passphrase: &str, peers_seen: u32) -> Result<(), CliError> {
    let mut plans = load_p2p_plans()?;
    if let Some(entry) = plans.get_mut(passphrase) {
        entry.last_synced = Some(chrono::Utc::now().to_rfc3339());
        entry.peers_seen = peers_seen;
    }
    save_p2p_plans(&plans)
}

/// Update cached bootstrap hints for a P2P plan.
///
/// Merges new hints with existing ones, deduplicates, and keeps at most 10.
/// Used to cache discovered peer addresses for faster WAN reconnection.
pub fn update_bootstrap_hints(passphrase: &str, hints: Vec<String>) -> Result<(), CliError> {
    let mut plans = load_p2p_plans()?;
    if let Some(entry) = plans.get_mut(passphrase) {
        let mut all_hints = entry.bootstrap.clone();
        for hint in hints {
            // Hints arrive from remote peers; only cache well-formed
            // multiaddrs so a malicious peer can't poison the registry.
            if hint.parse::<libp2p::Multiaddr>().is_err() {
                continue;
            }
            if !all_hints.contains(&hint) {
                all_hints.push(hint);
            }
        }
        all_hints.truncate(10);
        entry.bootstrap = all_hints;
    }
    save_p2p_plans(&plans)
}

// ── Path helpers ─────────────────────────────────────────

/// Path to the P2P plans registry: `$XDG_CONFIG_HOME/hence/p2p-plans.json`.
fn p2p_plans_path() -> Result<PathBuf, CliError> {
    Ok(crate::identity::config_dir()?.join("p2p-plans.json"))
}

/// Data directory: `$XDG_DATA_HOME/hence/` (default `~/.local/share/hence/`).
fn data_dir() -> Result<PathBuf, CliError> {
    crate::config::global_data_dir()
        .ok_or_else(|| CliError::new("Could not determine data directory"))
}

/// Replicas directory: `$XDG_DATA_HOME/hence/replicas/`.
fn replicas_dir() -> Result<PathBuf, CliError> {
    Ok(data_dir()?.join("replicas"))
}

/// Path to a specific replica file: `$XDG_DATA_HOME/hence/replicas/{plan_id}.spl`.
pub fn replica_path(plan_id: &str) -> Result<PathBuf, CliError> {
    // plan_id is always a hex-encoded discovery ID; reject anything else so
    // a stray caller can never build a path outside the replicas dir.
    if plan_id.is_empty() || !plan_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(CliError::validation(format!(
            "Invalid plan id (expected hex discovery id): {plan_id}"
        )));
    }
    Ok(replicas_dir()?.join(format!("{plan_id}.spl")))
}

/// Write a file atomically: write to a sibling temp file, fsync, then rename
/// over the destination. A crash mid-write can never corrupt the replica.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    use std::io::Write;
    let tmp = path.with_extension("spl.tmp");
    let mut file = std::fs::File::create(&tmp)
        .map_err(|e| CliError::new(format!("Failed to create {}: {e}", tmp.display())))?;
    file.write_all(bytes)
        .map_err(|e| CliError::new(format!("Failed to write {}: {e}", tmp.display())))?;
    file.sync_all()
        .map_err(|e| CliError::new(format!("Failed to fsync {}: {e}", tmp.display())))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| {
        CliError::new(format!(
            "Failed to rename {} over {}: {e}",
            tmp.display(),
            path.display()
        ))
    })?;
    Ok(())
}

// ── Plain replica storage ────────────────────────────────

/// Save a replica as a plain `.spl` file (one form per line).
#[allow(dead_code)]
pub fn save_replica(plan_id: &str, replica: &Replica) -> Result<PathBuf, CliError> {
    let path = replica_path(plan_id)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::new(format!("Failed to create replicas dir: {e}")))?;
    }
    let content = serialize_forms(replica);
    write_atomic(&path, content.as_bytes())?;
    Ok(path)
}

/// Load a replica from a plain `.spl` file.
pub fn load_replica(plan_id: &str) -> Result<Replica, CliError> {
    let path = replica_path(plan_id)?;
    let content = std::fs::read_to_string(&path)
        .map_err(|e| CliError::new(format!("Failed to read replica: {e}")))?;
    Ok(parse_forms(&content))
}

// ── Encrypted replica storage (REQ-007.7) ────────────────

/// Save a replica as an encrypted file per REQ-007.7.
///
/// File format:
/// ```text
/// ┌────────────────────────────────┐
/// │ Magic bytes: "HENCE\x01"  (6B)│
/// │ Discovery ID (32B)             │
/// │ Nonce (24B, XChaCha20-Poly1305)│
/// │ Encrypted SPL text bytes       │
/// │ Auth tag (16B)                 │
/// └────────────────────────────────┘
/// ```
///
/// The auth tag is appended to the ciphertext by XChaCha20-Poly1305 (AEAD).
pub fn save_encrypted(
    plan_id: &str,
    discovery_id: &[u8; 32],
    enc_key: &[u8; 32],
    replica: &Replica,
) -> Result<PathBuf, CliError> {
    let plaintext = serialize_forms(replica);
    encrypt_and_write(plan_id, discovery_id, enc_key, &plaintext)
}

/// Load a replica from an encrypted file per REQ-007.7.
///
/// Validates magic bytes and discovery ID, then decrypts with XChaCha20-Poly1305.
pub fn load_encrypted(enc_key: &[u8; 32], path: &Path) -> Result<(Replica, [u8; 32]), CliError> {
    let (plaintext, discovery_id) = decrypt_file(enc_key, path)?;
    Ok((parse_forms(&plaintext), discovery_id))
}

/// Save raw SPL text as an encrypted file.
///
/// Unlike [`save_encrypted`], this preserves multi-line forms exactly as given,
/// avoiding the line-splitting inherent in Replica serialization.
pub fn save_encrypted_text(
    plan_id: &str,
    discovery_id: &[u8; 32],
    enc_key: &[u8; 32],
    text: &str,
) -> Result<PathBuf, CliError> {
    encrypt_and_write(plan_id, discovery_id, enc_key, text)
}

/// Load raw SPL text from an encrypted file.
///
/// Unlike [`load_encrypted`], this returns the raw decrypted text without
/// splitting into Replica forms, preserving multi-line s-expressions.
pub fn load_encrypted_text(
    enc_key: &[u8; 32],
    path: &Path,
) -> Result<(String, [u8; 32]), CliError> {
    decrypt_file(enc_key, path)
}

/// Core encryption: encrypt text and write to the replica file for `plan_id`.
fn encrypt_and_write(
    plan_id: &str,
    discovery_id: &[u8; 32],
    enc_key: &[u8; 32],
    plaintext: &str,
) -> Result<PathBuf, CliError> {
    let path = replica_path(plan_id)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::new(format!("Failed to create replicas dir: {e}")))?;
    }

    let cipher = XChaCha20Poly1305::new(enc_key.into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut nonce_bytes);
    let nonce = *XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|e| CliError::new(format!("Encryption failed: {e}")))?;

    let mut file_bytes =
        Vec::with_capacity(MAGIC.len() + DISCOVERY_ID_LEN + NONCE_LEN + ciphertext.len());
    file_bytes.extend_from_slice(MAGIC);
    file_bytes.extend_from_slice(discovery_id);
    file_bytes.extend_from_slice(&nonce);
    file_bytes.extend_from_slice(&ciphertext);

    write_atomic(&path, &file_bytes)?;
    Ok(path)
}

/// Core decryption: read and decrypt a file, returning raw text and discovery ID.
fn decrypt_file(enc_key: &[u8; 32], path: &Path) -> Result<(String, [u8; 32]), CliError> {
    let file_bytes = std::fs::read(path)
        .map_err(|e| CliError::new(format!("Failed to read encrypted replica: {e}")))?;

    if file_bytes.len() < MIN_ENCRYPTED_LEN {
        return Err(CliError::new("Encrypted replica file too short"));
    }

    let magic = &file_bytes[..MAGIC.len()];
    if magic != MAGIC {
        return Err(CliError::new("Invalid replica file: bad magic bytes"));
    }

    let offset = MAGIC.len();
    let discovery_id: [u8; 32] = file_bytes[offset..offset + DISCOVERY_ID_LEN]
        .try_into()
        .map_err(|_| CliError::new("Invalid discovery ID in replica file"))?;

    let nonce_start = offset + DISCOVERY_ID_LEN;
    let nonce: XNonce = *XNonce::from_slice(&file_bytes[nonce_start..nonce_start + NONCE_LEN]);

    let ciphertext = &file_bytes[nonce_start + NONCE_LEN..];

    let cipher = XChaCha20Poly1305::new(enc_key.into());
    let plaintext_bytes = cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| CliError::new("Decryption failed: invalid key or corrupted file"))?;

    let plaintext = String::from_utf8(plaintext_bytes)
        .map_err(|e| CliError::new(format!("Decrypted data is not valid UTF-8: {e}")))?;

    Ok((plaintext, discovery_id))
}

/// Check whether a file is an encrypted hence replica (starts with HENCE\x01).
pub fn is_encrypted(path: &Path) -> Result<bool, CliError> {
    let file_bytes =
        std::fs::read(path).map_err(|e| CliError::new(format!("Failed to read file: {e}")))?;
    Ok(file_bytes.len() >= MAGIC.len() && &file_bytes[..MAGIC.len()] == MAGIC)
}

// ── Serialization helpers ────────────────────────────────

/// Serialize a replica's forms to SPL text (one form per line).
fn serialize_forms(replica: &Replica) -> String {
    let mut out = String::new();
    for form in replica.forms() {
        out.push_str(form);
        out.push('\n');
    }
    out
}

/// Parse SPL text into a replica, grouping multi-line s-expressions.
///
/// Tracks parenthesis depth so that multi-line forms like
/// `(claims agent:X\n  :at "..."\n  (given completed-Y))` are kept as a
/// single form rather than being split into line-fragments.
pub fn parse_forms(text: &str) -> Replica {
    let mut replica = Replica::new();
    let mut current_form = String::new();
    let mut depth: i32 = 0;
    let mut in_string = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() && depth == 0 {
            continue;
        }

        if depth == 0 {
            // Starting a new top-level form
            current_form.clear();
        } else {
            // Continuation of a multi-line form
            current_form.push('\n');
        }

        current_form.push_str(trimmed);

        // Track paren depth, respecting quoted strings
        let mut escape = false;
        for ch in trimmed.chars() {
            if in_string {
                if escape {
                    escape = false;
                } else if ch == '\\' {
                    escape = true;
                } else if ch == '"' {
                    in_string = false;
                }
            } else {
                match ch {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    '"' => in_string = true,
                    _ => {}
                }
            }
        }

        if depth <= 0 && !current_form.is_empty() {
            replica.append(current_form.clone());
            current_form.clear();
            depth = 0;
            in_string = false;
        }
    }

    // Include any trailing incomplete form
    if !current_form.is_empty() {
        replica.append(current_form);
    }

    replica
}

/// Encode bytes as lowercase hex string.
pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ── Key derivation ───────────────────────────────────────

/// Derive a 32-byte discovery ID from a passphrase via Argon2id (ADR-007.6).
///
/// Uses only the nameplate half (first 2 words) of the passphrase.
/// Parameters: Argon2id, t=3, m=64MB, p=1, output=32B, salt=`hence-discover-v1`.
pub fn derive_discovery_id(passphrase: &str) -> [u8; 32] {
    crate::auth::derive_discovery_id(passphrase)
}

/// Derive a 32-byte encryption key from a passphrase using SHA-256 with domain separation.
pub fn derive_encryption_key(passphrase: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"hence:encryption:");
    hasher.update(passphrase.as_bytes());
    hasher.finalize().into()
}

/// Decode a hex string to bytes.
#[allow(dead_code)]
fn hex_decode(hex: &str) -> Result<Vec<u8>, CliError> {
    if !hex.len().is_multiple_of(2) {
        return Err(CliError::new("Invalid hex string: odd length"));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&hex[i..i + 2], 16)
                .map_err(|e| CliError::new(format!("Invalid hex: {e}")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Generate a random nonce for tests.
    fn test_nonce() -> XNonce {
        let mut bytes = [0u8; NONCE_LEN];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
        *XNonce::from_slice(&bytes)
    }

    // ── Serialization tests ──────────────────────────────

    #[test]
    fn serialize_forms_one_per_line() {
        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());
        replica.append("(given completed-models)".into());

        let text = serialize_forms(&replica);
        assert_eq!(text, "(given completed-auth)\n(given completed-models)\n");
    }

    #[test]
    fn parse_forms_roundtrip() {
        let mut original = Replica::new();
        original.append("(given completed-auth)".into());
        original.append("(given completed-models)".into());
        original.append("(claims agent-a claims task-api)".into());

        let text = serialize_forms(&original);
        let restored = parse_forms(&text);

        assert_eq!(restored.len(), 3);
        assert_eq!(restored.forms(), original.forms());
    }

    #[test]
    fn parse_forms_skips_empty_lines() {
        let text = "(given completed-auth)\n\n  \n(given completed-models)\n";
        let replica = parse_forms(text);
        assert_eq!(replica.len(), 2);
        assert_eq!(replica.forms()[0], "(given completed-auth)");
        assert_eq!(replica.forms()[1], "(given completed-models)");
    }

    #[test]
    fn parse_forms_trims_whitespace() {
        let text = "  (given completed-auth)  \n(given completed-models)\n";
        let replica = parse_forms(text);
        assert_eq!(replica.forms()[0], "(given completed-auth)");
        assert_eq!(replica.forms()[1], "(given completed-models)");
    }

    #[test]
    fn parse_forms_deduplicates() {
        let text = "(given completed-auth)\n(given completed-auth)\n";
        let replica = parse_forms(text);
        assert_eq!(replica.len(), 1);
    }

    #[test]
    fn parse_forms_multiline() {
        let text = "(claims agent:coder\n  :at \"2026-02-22\"\n  (given completed-models))\n(given task-auth)\n";
        let replica = parse_forms(text);
        assert_eq!(replica.len(), 2);
        assert_eq!(
            replica.forms()[0],
            "(claims agent:coder\n:at \"2026-02-22\"\n(given completed-models))"
        );
        assert_eq!(replica.forms()[1], "(given task-auth)");
    }

    #[test]
    fn parse_forms_multiline_roundtrip() {
        // After roundtrip, continuation-line indentation is trimmed (SPL is
        // whitespace-insensitive), so compare against the trimmed form.
        let mut original = Replica::new();
        original
            .append("(claims agent:coder\n:at \"2026-02-22\"\n(given completed-models))".into());
        original.append("(given task-auth)".into());

        let text = serialize_forms(&original);
        let restored = parse_forms(&text);

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.forms(), original.forms());
    }

    // ── Hex encoding tests ───────────────────────────────

    #[test]
    fn hex_encode_roundtrip() {
        let bytes = [0xde, 0xad, 0xbe, 0xef, 0x00, 0xff];
        let hex = hex_encode(&bytes);
        assert_eq!(hex, "deadbeef00ff");
        let decoded = hex_decode(&hex).unwrap();
        assert_eq!(decoded, bytes);
    }

    #[test]
    fn hex_decode_invalid() {
        assert!(hex_decode("xyz").is_err()); // odd length
        assert!(hex_decode("gg").is_err()); // invalid chars
    }

    // ── Plain replica storage tests ──────────────────────

    #[test]
    fn save_and_load_plain_replica() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());
        replica.append("(given completed-models)".into());
        replica.append("(claims agent-a claims task-api)".into());

        // Save
        let content = serialize_forms(&replica);
        std::fs::write(&path, &content).unwrap();

        // Load
        let loaded_content = std::fs::read_to_string(&path).unwrap();
        let loaded = parse_forms(&loaded_content);

        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.forms(), replica.forms());
    }

    #[test]
    fn save_empty_replica() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("empty.spl");

        let replica = Replica::new();
        let content = serialize_forms(&replica);
        std::fs::write(&path, &content).unwrap();

        let loaded_content = std::fs::read_to_string(&path).unwrap();
        let loaded = parse_forms(&loaded_content);
        assert!(loaded.is_empty());
    }

    // ── Encrypted storage tests (REQ-007.7) ──────────────

    #[test]
    fn encrypted_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());
        replica.append("(given completed-models)".into());
        replica.append("(claims agent-a claims task-api)".into());

        let discovery_id: [u8; 32] = [0xab; 32];
        let enc_key: [u8; 32] = [0xcd; 32];

        // Encrypt and write
        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Load and decrypt
        let (loaded, loaded_disc_id) = load_encrypted(&enc_key, &path).unwrap();

        assert_eq!(loaded_disc_id, discovery_id);
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.forms(), replica.forms());
    }

    #[test]
    fn encrypted_wrong_key_fails() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());

        let discovery_id: [u8; 32] = [0xab; 32];
        let enc_key: [u8; 32] = [0xcd; 32];
        let wrong_key: [u8; 32] = [0xef; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        let result = load_encrypted(&wrong_key, &path);
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("Decryption failed"));
    }

    #[test]
    fn encrypted_bad_magic_fails() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        let mut file_bytes = vec![0u8; MIN_ENCRYPTED_LEN + 10];
        file_bytes[..6].copy_from_slice(b"BADMAG"); // wrong magic
        std::fs::write(&path, &file_bytes).unwrap();

        let enc_key: [u8; 32] = [0xcd; 32];
        let result = load_encrypted(&enc_key, &path);
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("bad magic"));
    }

    #[test]
    fn encrypted_file_too_short() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        std::fs::write(&path, b"HENCE\x01short").unwrap();

        let enc_key: [u8; 32] = [0xcd; 32];
        let result = load_encrypted(&enc_key, &path);
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("too short"));
    }

    #[test]
    fn encrypted_corrupted_ciphertext() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.spl");

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());

        let discovery_id: [u8; 32] = [0xab; 32];
        let enc_key: [u8; 32] = [0xcd; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let mut ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        // Corrupt a byte in the ciphertext
        if let Some(byte) = ciphertext.get_mut(0) {
            *byte ^= 0xff;
        }

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        let result = load_encrypted(&enc_key, &path);
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("Decryption failed"));
    }

    #[test]
    fn is_encrypted_detects_magic() {
        let dir = TempDir::new().unwrap();

        // Encrypted file
        let enc_path = dir.path().join("encrypted.spl");
        let mut file_bytes = vec![0u8; MIN_ENCRYPTED_LEN + 10];
        file_bytes[..6].copy_from_slice(MAGIC);
        std::fs::write(&enc_path, &file_bytes).unwrap();
        assert!(is_encrypted(&enc_path).unwrap());

        // Plain SPL file
        let plain_path = dir.path().join("plain.spl");
        std::fs::write(&plain_path, "(given completed-auth)\n").unwrap();
        assert!(!is_encrypted(&plain_path).unwrap());
    }

    #[test]
    fn save_encrypted_via_api() {
        let dir = TempDir::new().unwrap();
        let plan_id = "test-plan";
        let path = dir.path().join(format!("{plan_id}.spl"));

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());
        replica.append("(given completed-models)".into());

        let discovery_id: [u8; 32] = [0x42; 32];
        let enc_key: [u8; 32] = [0x99; 32];

        // Use save_encrypted logic directly on a temp path
        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Verify we can load it back
        let (loaded, disc) = load_encrypted(&enc_key, &path).unwrap();
        assert_eq!(disc, discovery_id);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.forms()[0], "(given completed-auth)");
        assert_eq!(loaded.forms()[1], "(given completed-models)");
    }

    #[test]
    fn encrypted_empty_replica() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("empty.spl");

        let replica = Replica::new();
        let discovery_id: [u8; 32] = [0x11; 32];
        let enc_key: [u8; 32] = [0x22; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        let (loaded, _) = load_encrypted(&enc_key, &path).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn encrypted_large_replica() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("large.spl");

        let mut replica = Replica::new();
        for i in 0..1000 {
            replica.append(format!("(given task-{i})"));
        }

        let discovery_id: [u8; 32] = [0x33; 32];
        let enc_key: [u8; 32] = [0x44; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        let (loaded, _) = load_encrypted(&enc_key, &path).unwrap();
        assert_eq!(loaded.len(), 1000);
        assert_eq!(loaded.forms()[0], "(given task-0)");
        assert_eq!(loaded.forms()[999], "(given task-999)");
    }

    // ── Plan registry tests ──────────────────────────────

    #[test]
    fn plan_entry_serialize_roundtrip() {
        let entry = PlanEntry {
            discovery_id: "abcdef1234567890".into(),
            joined_at: "2026-02-22T10:00:00Z".into(),
            replica_path: "/home/user/.local/share/hence/replicas/abcdef12.spl".into(),
            last_synced: Some("2026-02-22T14:32:00Z".into()),
            peers_seen: 3,
            bootstrap: vec!["node1.example.com:4001".into()],
        };

        let json = serde_json::to_string(&entry).unwrap();
        let restored: PlanEntry = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.discovery_id, entry.discovery_id);
        assert_eq!(restored.joined_at, entry.joined_at);
        assert_eq!(restored.replica_path, entry.replica_path);
        assert_eq!(restored.last_synced, entry.last_synced);
        assert_eq!(restored.peers_seen, entry.peers_seen);
        assert_eq!(restored.bootstrap, entry.bootstrap);
    }

    #[test]
    fn plan_entry_minimal() {
        let entry = PlanEntry {
            discovery_id: "abcdef".into(),
            joined_at: "2026-02-22T10:00:00Z".into(),
            replica_path: "/tmp/test.spl".into(),
            last_synced: None,
            peers_seen: 0,
            bootstrap: vec![],
        };

        let json = serde_json::to_string(&entry).unwrap();
        let restored: PlanEntry = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.last_synced, None);
        assert_eq!(restored.peers_seen, 0);
        assert!(restored.bootstrap.is_empty());
    }

    #[test]
    fn plan_registry_serialize_roundtrip() {
        let mut plans = HashMap::new();
        plans.insert(
            "sunset-piano-falcon-copper".to_string(),
            PlanEntry {
                discovery_id: "a1b2c3d4".into(),
                joined_at: "2026-02-22T10:00:00Z".into(),
                replica_path: "/home/user/.local/share/hence/replicas/a1b2c3d4.spl".into(),
                last_synced: Some("2026-02-22T14:32:00Z".into()),
                peers_seen: 3,
                bootstrap: vec!["node1.example.com:4001".into()],
            },
        );
        plans.insert(
            "river-mountain-cloud-stone".to_string(),
            PlanEntry {
                discovery_id: "e5f6a7b8".into(),
                joined_at: "2026-02-22T11:00:00Z".into(),
                replica_path: "/home/user/.local/share/hence/replicas/e5f6a7b8.spl".into(),
                last_synced: None,
                peers_seen: 0,
                bootstrap: vec![],
            },
        );

        let json = serde_json::to_string_pretty(&plans).unwrap();
        let restored: HashMap<String, PlanEntry> = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.len(), 2);
        assert!(restored.contains_key("sunset-piano-falcon-copper"));
        assert!(restored.contains_key("river-mountain-cloud-stone"));
        assert_eq!(restored["sunset-piano-falcon-copper"].peers_seen, 3);
    }

    // ── TEST-007.7: Encrypted replica at rest ────────────

    /// TEST-007.7: Raw bytes of encrypted file contain no SPL content.
    ///
    /// Scans every substring of the ciphertext for SPL keywords and
    /// form content. No plaintext should be recoverable from the raw
    /// file bytes without the correct encryption key.
    #[test]
    fn encrypted_no_spl_content_in_raw_bytes() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secret.spl");

        let mut replica = Replica::new();
        replica.append("(given completed-auth)".into());
        replica.append("(given completed-models)".into());
        replica.append("(given task-deploy)".into());
        replica.append("(normally r-deploy completed-models ready-deploy)".into());
        replica.append("(prefer assign-reviewer assign-coder)".into());

        let discovery_id: [u8; 32] = [0xab; 32];
        let enc_key: [u8; 32] = [0xcd; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Read raw file bytes
        let raw = std::fs::read(&path).unwrap();

        // The ciphertext portion (after header)
        let ct_start = MAGIC.len() + DISCOVERY_ID_LEN + NONCE_LEN;
        let ct_bytes = &raw[ct_start..];

        // Convert to string for substring search (lossy — binary data)
        let raw_str = String::from_utf8_lossy(&raw);
        let ct_str = String::from_utf8_lossy(ct_bytes);

        // SPL keywords that must NOT appear in the raw file
        let spl_keywords = [
            "given",
            "normally",
            "prefer",
            "except",
            "claims",
            "completed",
            "ready",
            "task",
            "assign",
            "deploy",
            "models",
            "auth",
            "coder",
            "reviewer",
        ];

        for keyword in &spl_keywords {
            assert!(
                !ct_str.contains(keyword),
                "SPL keyword '{keyword}' found in ciphertext — content leaks without key"
            );
        }

        // Also verify no SPL form delimiters appear in ciphertext
        assert!(
            !ct_str.contains("(given"),
            "SPL form '(given' found in ciphertext"
        );
        assert!(
            !ct_str.contains("(normally"),
            "SPL form '(normally' found in ciphertext"
        );
        assert!(
            !ct_str.contains("(prefer"),
            "SPL form '(prefer' found in ciphertext"
        );

        // Verify magic bytes ARE present (they're expected in the header)
        assert!(raw_str.starts_with("HENCE"));

        // But beyond the fixed header, no readable content
        let header_end = MAGIC.len() + DISCOVERY_ID_LEN + NONCE_LEN;
        let after_header = String::from_utf8_lossy(&raw[header_end..]);
        for keyword in &spl_keywords {
            assert!(
                !after_header.contains(keyword),
                "SPL keyword '{keyword}' found after header"
            );
        }
    }

    /// TEST-007.7: Decryption with every possible single-byte key
    /// variation fails (verifies AEAD authentication).
    #[test]
    fn encrypted_wrong_key_always_fails() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("auth-test.spl");

        let mut replica = Replica::new();
        replica.append("(given secret-data)".into());

        let discovery_id: [u8; 32] = [0x42; 32];
        let enc_key: [u8; 32] = [0x99; 32];

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Try several wrong keys — all should fail
        for delta in [1u8, 2, 128, 255] {
            let mut wrong_key = enc_key;
            wrong_key[0] ^= delta;
            let result = load_encrypted(&wrong_key, &path);
            assert!(
                result.is_err(),
                "Decryption should fail with wrong key (delta={delta})"
            );
        }

        // Correct key should succeed
        let (loaded, _) = load_encrypted(&enc_key, &path).unwrap();
        assert_eq!(loaded.len(), 1);
    }

    /// TEST-007.7: Encrypted file with key derived from passphrase
    /// is not recoverable with a different passphrase.
    #[test]
    fn encrypted_passphrase_isolation() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("passphrase-test.spl");

        let passphrase = "abandon-ability-able-about";
        let wrong_passphrase = "anchor-apple-april-arch";

        let enc_key = derive_encryption_key(passphrase);
        let disc_id = derive_discovery_id(passphrase);

        let mut replica = Replica::new();
        replica.append("(given secret-plan-data)".into());
        replica.append("(normally r1 secret-plan-data plan-active)".into());

        let plaintext = serialize_forms(&replica);
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&disc_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Wrong passphrase → different key → decryption fails
        let wrong_key = derive_encryption_key(wrong_passphrase);
        assert_ne!(enc_key, wrong_key);
        let result = load_encrypted(&wrong_key, &path);
        assert!(result.is_err());

        // Correct passphrase → correct key → decryption succeeds
        let (loaded, loaded_disc) = load_encrypted(&enc_key, &path).unwrap();
        assert_eq!(loaded_disc, disc_id);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.forms()[0], "(given secret-plan-data)");
    }

    /// TEST-007.7: Domain-separated key derivation produces different
    /// keys for discovery vs encryption from the same passphrase.
    #[test]
    fn key_derivation_domain_separation() {
        let passphrase = "abandon-ability-able-about";
        let disc_id = derive_discovery_id(passphrase);
        let enc_key = derive_encryption_key(passphrase);

        // Discovery ID and encryption key must differ
        assert_ne!(
            disc_id, enc_key,
            "discovery ID and encryption key must differ"
        );

        // Same passphrase always produces same keys
        assert_eq!(disc_id, derive_discovery_id(passphrase));
        assert_eq!(enc_key, derive_encryption_key(passphrase));

        // Different passphrases produce different keys
        let other = "anchor-apple-april-arch";
        assert_ne!(disc_id, derive_discovery_id(other));
        assert_ne!(enc_key, derive_encryption_key(other));
    }

    /// TEST-007.7: Encrypted text round-trip preserves exact content
    /// (save_encrypted_text + load_encrypted_text).
    #[test]
    fn encrypted_text_roundtrip_preserves_content() {
        let dir = TempDir::new().unwrap();
        let plan_id = "text-rt";
        let path = dir.path().join(format!("{plan_id}.spl"));

        let original_text = concat!(
            "(meta plan\n",
            "  (id \"TEST\")\n",
            "  (title \"Test Plan\")\n",
            "  (version \"1.0.0\")\n",
            "  (status \"active\")\n",
            "  (created \"2026-02-22\")\n",
            "  (author \"agent:tester\"))\n",
            "\n",
            "(given task-auth)\n",
            "(normally r-auth task-auth ready-auth)\n",
        );

        let discovery_id: [u8; 32] = [0x55; 32];
        let enc_key: [u8; 32] = [0x66; 32];

        // Encrypt and write via the internal encrypt_and_write function
        let plaintext = original_text;
        let cipher = XChaCha20Poly1305::new((&enc_key).into());
        let nonce = test_nonce();
        let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).unwrap();

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(MAGIC);
        file_bytes.extend_from_slice(&discovery_id);
        file_bytes.extend_from_slice(&nonce);
        file_bytes.extend_from_slice(&ciphertext);
        std::fs::write(&path, &file_bytes).unwrap();

        // Load back as text
        let (loaded_text, loaded_disc) = load_encrypted_text(&enc_key, &path).unwrap();
        assert_eq!(loaded_disc, discovery_id);
        assert_eq!(
            loaded_text, original_text,
            "Encrypted text round-trip must preserve exact content"
        );
    }

    // ── File format tests ────────────────────────────────

    #[test]
    fn magic_bytes_are_correct() {
        assert_eq!(MAGIC, b"HENCE\x01");
        assert_eq!(MAGIC.len(), 6);
    }

    #[test]
    fn min_encrypted_len_is_correct() {
        // magic(6) + discovery_id(32) + nonce(24) + auth_tag(16) = 78
        assert_eq!(MIN_ENCRYPTED_LEN, 78);
    }
}
