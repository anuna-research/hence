// SPDX-License-Identifier: AGPL-3.0-or-later

//! Ed25519 identity management.
//!
//! Keys are stored at `~/.config/hence/identity.json`.
//! Format: `{ "private_key": "<base64>", "public_key": "<base64>" }`

use std::path::PathBuf;

use base64::Engine;
use ed25519_dalek::{SigningKey, VerifyingKey};

use crate::error::CliError;

const IDENTITY_FILE: &str = "identity.json";
const CONFIG_DIR: &str = "hence";

/// Get the identity file path: ~/.config/hence/identity.json
fn identity_path() -> Result<PathBuf, CliError> {
    let config_dir = dirs::config_dir()
        .ok_or_else(|| CliError::new("Could not determine config directory"))?;
    Ok(config_dir.join(CONFIG_DIR).join(IDENTITY_FILE))
}

/// Load or create an Ed25519 signing key.
pub fn load_or_create_identity() -> Result<SigningKey, CliError> {
    let path = identity_path()?;

    if path.exists() {
        load_identity(&path)
    } else {
        create_identity(&path)
    }
}

/// Load an existing identity from disk.
fn load_identity(path: &PathBuf) -> Result<SigningKey, CliError> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| CliError::new(format!("Failed to read identity: {e}")))?;

    let json: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| CliError::new(format!("Invalid identity file: {e}")))?;

    let private_b64 = json["private_key"]
        .as_str()
        .ok_or_else(|| CliError::new("Identity file missing private_key"))?;

    let private_bytes = base64::engine::general_purpose::STANDARD
        .decode(private_b64)
        .map_err(|e| CliError::new(format!("Invalid private key encoding: {e}")))?;

    let key_bytes: [u8; 32] = private_bytes
        .try_into()
        .map_err(|_| CliError::new("Private key must be 32 bytes"))?;

    Ok(SigningKey::from_bytes(&key_bytes))
}

/// Create a new identity and save to disk.
fn create_identity(path: &PathBuf) -> Result<SigningKey, CliError> {
    // Ensure config directory exists
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::new(format!("Failed to create config dir: {e}")))?;
    }

    // Generate new keypair
    let mut rng = rand::rngs::OsRng;
    let signing_key = SigningKey::generate(&mut rng);
    let verifying_key = signing_key.verifying_key();

    // Save to disk
    let b64 = base64::engine::general_purpose::STANDARD;
    let json = serde_json::json!({
        "private_key": b64.encode(signing_key.to_bytes()),
        "public_key": b64.encode(verifying_key.to_bytes()),
    });

    std::fs::write(path, serde_json::to_string_pretty(&json)?)
        .map_err(|e| CliError::new(format!("Failed to write identity: {e}")))?;

    eprintln!("Created new identity at {}", path.display());
    Ok(signing_key)
}

/// Get the public key identifier string (base64-encoded public key).
pub fn public_key_id(key: &SigningKey) -> String {
    let verifying_key: VerifyingKey = key.verifying_key();
    base64::engine::general_purpose::STANDARD.encode(verifying_key.to_bytes())
}
