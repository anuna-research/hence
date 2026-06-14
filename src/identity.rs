// SPDX-License-Identifier: AGPL-3.0-or-later

//! Ed25519 identity management.
//!
//! Keys are stored at `$XDG_CONFIG_HOME/hence/identity.json`
//! (default `~/.config/hence/identity.json`).
//! Compatible with both Racket and Rust hence formats:
//! - Racket: `{ "privateKey": "<base64url PKCS#8 DER>", "publicKey": "<base64url raw>" }`
//! - Rust:   `{ "private_key": "<base64 raw>", "public_key": "<base64 raw>" }`

use std::path::PathBuf;

use base64::Engine;
use ed25519_dalek::{SigningKey, VerifyingKey};
use libp2p::PeerId;
use libp2p::identity::Keypair;

use crate::error::CliError;
#[allow(unused_imports)]
use crate::status;

const IDENTITY_FILE: &str = "identity.json";
const EVALUATOR_IDENTITY_FILE: &str = "evaluator-identity.json";

/// PKCS#8 DER header for Ed25519 private keys (16 bytes).
const PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

/// Get the hence config directory: `$XDG_CONFIG_HOME/hence/`
/// (default `~/.config/hence/`).
pub fn config_dir() -> Result<PathBuf, CliError> {
    crate::config::global_config_dir()
        .ok_or_else(|| CliError::permission("Could not determine config directory"))
}

/// Get the identity file path: ~/.config/hence/identity.json
fn identity_path() -> Result<PathBuf, CliError> {
    Ok(config_dir()?.join(IDENTITY_FILE))
}

/// Get the evaluator identity file path: ~/.config/hence/evaluator-identity.json
fn evaluator_identity_path() -> Result<PathBuf, CliError> {
    Ok(config_dir()?.join(EVALUATOR_IDENTITY_FILE))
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

/// Load or create a separate Ed25519 signing key for the evaluator role.
///
/// The evaluator key is stored at `~/.config/hence/evaluator-identity.json`,
/// distinct from the supervisor/agent identity. This ensures the evaluator's
/// assessment claims (`(claims evaluator:{id} ...)`) cannot be forged by the
/// agent or confused with supervisor lifecycle claims.
pub fn load_or_create_evaluator_identity() -> Result<SigningKey, CliError> {
    let path = evaluator_identity_path()?;

    if path.exists() {
        load_identity(&path)
    } else {
        create_identity(&path)
    }
}

/// Load an existing identity from disk.
/// Supports both Racket format (privateKey/publicKey, base64url, PKCS#8 DER)
/// and Rust format (private_key/public_key, standard base64, raw bytes).
fn load_identity(path: &PathBuf) -> Result<SigningKey, CliError> {
    // Repair permissions on identities created before keys were written 0o600.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.permissions().mode() & 0o077 != 0 {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }

    let content = std::fs::read_to_string(path)
        .map_err(|e| CliError::new(format!("Failed to read identity: {e}")))?;

    let json: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| CliError::parse(format!("Invalid identity file: {e}")))?;

    let b64url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let b64std = base64::engine::general_purpose::STANDARD;

    // Try Racket format first (privateKey, base64url PKCS#8 DER)
    if let Some(priv_b64) = json["privateKey"].as_str() {
        let der_bytes = b64url
            .decode(priv_b64)
            .or_else(|_| b64std.decode(priv_b64))
            .map_err(|e| CliError::parse(format!("Invalid private key encoding: {e}")))?;

        // Extract raw 32 bytes from PKCS#8 DER (skip 16-byte header)
        if der_bytes.len() == 48 {
            let key_bytes: [u8; 32] = der_bytes[16..48]
                .try_into()
                .map_err(|_| CliError::parse("Failed to extract key from PKCS#8 DER"))?;
            return Ok(SigningKey::from_bytes(&key_bytes));
        } else if der_bytes.len() == 32 {
            let key_bytes: [u8; 32] = der_bytes
                .try_into()
                .map_err(|_| CliError::parse("Private key must be 32 bytes"))?;
            return Ok(SigningKey::from_bytes(&key_bytes));
        } else {
            return Err(CliError::parse(format!(
                "Unexpected private key length: {} bytes",
                der_bytes.len()
            )));
        }
    }

    // Fall back to Rust format (private_key, standard base64, raw bytes)
    let private_b64 = json["private_key"]
        .as_str()
        .ok_or_else(|| CliError::parse("Identity file missing privateKey or private_key"))?;

    let private_bytes = b64std
        .decode(private_b64)
        .or_else(|_| b64url.decode(private_b64))
        .map_err(|e| CliError::parse(format!("Invalid private key encoding: {e}")))?;

    let key_bytes: [u8; 32] = private_bytes
        .try_into()
        .map_err(|_| CliError::new("Private key must be 32 bytes"))?;

    Ok(SigningKey::from_bytes(&key_bytes))
}

/// Create a new identity and save to disk.
/// Uses Racket-compatible format for interoperability.
fn create_identity(path: &PathBuf) -> Result<SigningKey, CliError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::permission(format!("Failed to create config dir: {e}")))?;
    }

    let mut rng = rand::rngs::OsRng;
    let signing_key = SigningKey::generate(&mut rng);
    let verifying_key = signing_key.verifying_key();

    let b64url = base64::engine::general_purpose::URL_SAFE_NO_PAD;

    // Wrap raw key in PKCS#8 DER format for Racket compatibility
    let mut der = Vec::with_capacity(48);
    der.extend_from_slice(&PKCS8_PREFIX);
    der.extend_from_slice(&signing_key.to_bytes());

    let json = serde_json::json!({
        "privateKey": b64url.encode(&der),
        "publicKey": b64url.encode(verifying_key.to_bytes()),
    });

    write_private(path, &serde_json::to_string_pretty(&json)?)?;

    status!("Created new identity at {}", path.display());
    Ok(signing_key)
}

/// Write a file containing private key material with owner-only permissions.
/// The file is created with mode 0o600 so the private key is never
/// world-readable, even transiently.
fn write_private(path: &PathBuf, contents: &str) -> Result<(), CliError> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| CliError::permission(format!("Failed to write identity: {e}")))?;
        file.write_all(contents.as_bytes())
            .map_err(|e| CliError::permission(format!("Failed to write identity: {e}")))?;
    }
    #[cfg(not(unix))]
    std::fs::write(path, contents)
        .map_err(|e| CliError::permission(format!("Failed to write identity: {e}")))?;
    Ok(())
}

/// Get the public key identifier string (base64url-encoded public key).
pub fn public_key_id(key: &SigningKey) -> String {
    let verifying_key: VerifyingKey = key.verifying_key();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(verifying_key.to_bytes())
}

/// Convert an ed25519-dalek [`SigningKey`] to a [`libp2p::identity::Keypair`].
///
/// This enables a single Ed25519 keypair from `~/.config/hence/identity.json`
/// to serve as both the hence agent identity and the libp2p peer identity
/// (REQ-007.4).
pub fn to_libp2p_keypair(key: &SigningKey) -> Result<Keypair, CliError> {
    let mut bytes = key.to_bytes();
    Keypair::ed25519_from_bytes(&mut bytes)
        .map_err(|e| CliError::new(format!("Failed to create libp2p keypair: {e}")))
}

/// Derive the libp2p [`PeerId`] from an ed25519-dalek [`SigningKey`].
///
/// `PeerId = hash(public_key)` — the same identity used for libp2p networking.
pub fn peer_id(key: &SigningKey) -> Result<PeerId, CliError> {
    let keypair = to_libp2p_keypair(key)?;
    Ok(keypair.public().to_peer_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_identity_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("identity.json")
    }

    #[test]
    fn create_then_load_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        let created = create_identity(&path).expect("create");
        let loaded = load_identity(&path).expect("load");

        assert_eq!(created.to_bytes(), loaded.to_bytes());
        assert_eq!(
            created.verifying_key().to_bytes(),
            loaded.verifying_key().to_bytes()
        );
    }

    #[test]
    fn created_identity_is_racket_compatible_pkcs8() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        let key = create_identity(&path).expect("create");

        let content = std::fs::read_to_string(&path).expect("read");
        let json: serde_json::Value = serde_json::from_str(&content).expect("json");
        let b64url = base64::engine::general_purpose::URL_SAFE_NO_PAD;

        // privateKey is 48-byte PKCS#8 DER: 16-byte header + 32-byte key
        let der = b64url
            .decode(json["privateKey"].as_str().expect("privateKey"))
            .expect("decode");
        assert_eq!(der.len(), 48);
        assert_eq!(&der[..16], &PKCS8_PREFIX);
        assert_eq!(&der[16..], &key.to_bytes());

        // publicKey is the raw 32-byte verifying key
        let pubkey = b64url
            .decode(json["publicKey"].as_str().expect("publicKey"))
            .expect("decode");
        assert_eq!(pubkey, key.verifying_key().to_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn created_identity_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        create_identity(&path).expect("create");

        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "identity file must not be group/world readable"
        );
    }

    #[cfg(unix)]
    #[test]
    fn load_repairs_loose_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        create_identity(&path).expect("create");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");

        load_identity(&path).expect("load");

        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "load must repair group/world-readable identities"
        );
    }

    #[test]
    fn load_accepts_rust_format_raw_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        let mut rng = rand::rngs::OsRng;
        let key = SigningKey::generate(&mut rng);
        let b64std = base64::engine::general_purpose::STANDARD;
        let json = serde_json::json!({
            "private_key": b64std.encode(key.to_bytes()),
            "public_key": b64std.encode(key.verifying_key().to_bytes()),
        });
        std::fs::write(&path, serde_json::to_string(&json).unwrap()).expect("write");

        let loaded = load_identity(&path).expect("load");
        assert_eq!(loaded.to_bytes(), key.to_bytes());
    }

    #[test]
    fn load_rejects_wrong_length_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_identity_path(&dir);

        let b64url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let json = serde_json::json!({ "privateKey": b64url.encode([0u8; 31]) });
        std::fs::write(&path, serde_json::to_string(&json).unwrap()).expect("write");

        assert!(load_identity(&path).is_err());
    }

    #[test]
    fn public_key_id_is_base64url_of_verifying_key() {
        let mut rng = rand::rngs::OsRng;
        let key = SigningKey::generate(&mut rng);
        let id = public_key_id(&key);
        let b64url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        assert_eq!(
            b64url.decode(&id).expect("decode"),
            key.verifying_key().to_bytes()
        );
    }

    #[test]
    fn peer_id_is_stable_for_same_key() {
        let mut rng = rand::rngs::OsRng;
        let key = SigningKey::generate(&mut rng);
        let a = peer_id(&key).expect("peer id");
        let b = peer_id(&key).expect("peer id");
        assert_eq!(a, b);
    }
}
