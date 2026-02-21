// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! SPAKE2 authentication and key derivation for P2P plan coordination.
//!
//! Implements CON-007.3 (SPAKE2 handshake) and ADR-007.6 (split passphrase):
//! - Passphrase splitting: nameplate (first 2 words, public) + password (last 2, secret)
//! - Discovery ID derivation via Argon2id from nameplate half
//! - Full SPAKE2 handshake protocol with 33-byte message exchange
//! - Post-SPAKE2 HMAC confirmation (wrong passphrase → disconnect, no data)
//! - Plan credential derivation via HKDF-SHA256
//! - Rate limiting: max 10 SPAKE2 attempts/min per source PeerId

use std::collections::HashMap;
use std::time::Instant;

use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

type HmacSha256 = Hmac<Sha256>;

// ── Constants ────────────────────────────────────────────

/// Salt for Argon2id discovery ID derivation.
const DISCOVERY_SALT: &[u8] = b"hence-discover-v1";

/// Salt for HKDF plan credential derivation.
const PLAN_CREDENTIAL_SALT: &[u8] = b"hence-plan-v1";

/// SPAKE2 identity for the initiator (side A).
const SPAKE2_ID_A: &[u8] = b"hence-initiator";

/// SPAKE2 identity for the responder (side B).
const SPAKE2_ID_B: &[u8] = b"hence-responder";

/// Maximum SPAKE2 attempts per source peer per minute.
const MAX_ATTEMPTS_PER_MINUTE: usize = 10;

/// Rate limit window duration.
const RATE_LIMIT_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

/// Argon2id parameters: t=3, m=64MB (65536 KiB), p=1, output=32B.
const ARGON2_T_COST: u32 = 3;
const ARGON2_M_COST: u32 = 65536; // 64 MB in KiB
const ARGON2_P_COST: u32 = 1;
const ARGON2_OUTPUT_LEN: usize = 32;

// ── Passphrase splitting (ADR-007.6) ─────────────────────

/// Split a 4-word passphrase into nameplate and password halves.
///
/// Per ADR-007.6:
/// - Nameplate (first 2 words): public, used for peer discovery
/// - Password (last 2 words): secret, used as SPAKE2 input
///
/// # Panics
///
/// Panics if passphrase doesn't have at least 4 hyphen-separated words.
pub fn split_passphrase(passphrase: &str) -> (&str, &str) {
    let mut hyphens = 0;
    let split_pos = passphrase
        .char_indices()
        .find_map(|(i, c)| {
            if c == '-' {
                hyphens += 1;
                if hyphens == 2 {
                    return Some(i);
                }
            }
            None
        })
        .expect("passphrase must have at least 2 hyphens");

    debug_assert_eq!(
        passphrase.split('-').count(),
        4,
        "passphrase must have exactly 4 words"
    );

    (&passphrase[..split_pos], &passphrase[split_pos + 1..])
}

// ── Discovery ID (ADR-007.6) ─────────────────────────────

/// Derive a 32-byte discovery ID from a passphrase via Argon2id.
///
/// Uses only the nameplate half (first 2 words) as input.
/// Parameters: Argon2id, t=3, m=64MB, p=1, output=32B, salt=`hence-discover-v1`.
///
/// Performance: ≤ 500ms on modern laptop.
pub fn derive_discovery_id(passphrase: &str) -> [u8; 32] {
    let (nameplate, _) = split_passphrase(passphrase);
    derive_discovery_id_from_nameplate(nameplate)
}

/// Derive discovery ID directly from a nameplate string.
fn derive_discovery_id_from_nameplate(nameplate: &str) -> [u8; 32] {
    let params = Params::new(
        ARGON2_M_COST,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(ARGON2_OUTPUT_LEN),
    )
    .expect("valid Argon2 params");
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut output = [0u8; ARGON2_OUTPUT_LEN];
    argon2
        .hash_password_into(nameplate.as_bytes(), DISCOVERY_SALT, &mut output)
        .expect("Argon2id hash failed");
    output
}

// ── SPAKE2 handshake (CON-007.3) ─────────────────────────

/// SPAKE2 handshake error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpakeError {
    /// The peer's SPAKE2 message was invalid.
    InvalidMessage,
    /// Confirmation HMAC mismatch (wrong passphrase).
    ConfirmationFailed,
    /// Rate limit exceeded for this peer.
    RateLimited,
}

impl std::fmt::Display for SpakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpakeError::InvalidMessage => write!(f, "invalid SPAKE2 message"),
            SpakeError::ConfirmationFailed => {
                write!(f, "SPAKE2 confirmation failed: wrong passphrase")
            }
            SpakeError::RateLimited => write!(f, "SPAKE2 rate limit exceeded"),
        }
    }
}

impl std::error::Error for SpakeError {}

/// SPAKE2 initiator (side A).
///
/// 1. `start(passphrase)` → state + 33-byte outbound message
/// 2. Send outbound, receive peer's 33-byte message
/// 3. `finish(inbound_msg)` → shared secret
pub struct Spake2Initiator {
    state: spake2::Spake2<Ed25519Group>,
    outbound_msg: Vec<u8>,
}

impl Spake2Initiator {
    /// Start a SPAKE2 handshake as initiator using the full 4-word passphrase.
    pub fn start(passphrase: &str) -> Self {
        let (state, outbound_msg) = Spake2::<Ed25519Group>::start_a(
            &Password::new(passphrase.as_bytes()),
            &Identity::new(SPAKE2_ID_A),
            &Identity::new(SPAKE2_ID_B),
        );
        Self {
            state,
            outbound_msg,
        }
    }

    /// The 33-byte outbound message to send to the responder.
    pub fn outbound_msg(&self) -> &[u8] {
        &self.outbound_msg
    }

    /// Finish the handshake with the responder's 33-byte message.
    /// Returns the shared secret.
    pub fn finish(self, inbound_msg: &[u8]) -> Result<Vec<u8>, SpakeError> {
        self.state
            .finish(inbound_msg)
            .map_err(|_| SpakeError::InvalidMessage)
    }
}

/// SPAKE2 responder (side B).
pub struct Spake2Responder {
    state: spake2::Spake2<Ed25519Group>,
    outbound_msg: Vec<u8>,
}

impl Spake2Responder {
    /// Start a SPAKE2 handshake as responder using the full 4-word passphrase.
    pub fn start(passphrase: &str) -> Self {
        let (state, outbound_msg) = Spake2::<Ed25519Group>::start_b(
            &Password::new(passphrase.as_bytes()),
            &Identity::new(SPAKE2_ID_A),
            &Identity::new(SPAKE2_ID_B),
        );
        Self {
            state,
            outbound_msg,
        }
    }

    /// The 33-byte outbound message to send to the initiator.
    pub fn outbound_msg(&self) -> &[u8] {
        &self.outbound_msg
    }

    /// Finish the handshake with the initiator's 33-byte message.
    /// Returns the shared secret.
    pub fn finish(self, inbound_msg: &[u8]) -> Result<Vec<u8>, SpakeError> {
        self.state
            .finish(inbound_msg)
            .map_err(|_| SpakeError::InvalidMessage)
    }
}

// ── Plan credentials (HKDF) ─────────────────────────────

/// Plan credentials derived from SPAKE2 shared secret via HKDF-SHA256.
///
/// - salt: `hence-plan-v1`
/// - ikm: shared secret from SPAKE2
/// - info: discovery_id (32 bytes)
/// - output: enc_key (32B) + mac_key (32B) + auth_token (32B) = 96 bytes
#[derive(Debug, Clone)]
pub struct PlanCredentials {
    /// Encryption key for plan data (32 bytes).
    pub enc_key: [u8; 32],
    /// MAC key for plan data integrity (32 bytes).
    pub mac_key: [u8; 32],
    /// Authentication token for post-SPAKE2 confirmation (32 bytes).
    pub auth_token: [u8; 32],
}

/// Derive plan credentials from a SPAKE2 shared secret.
pub fn derive_plan_credentials(
    shared_secret: &[u8],
    discovery_id: &[u8; 32],
) -> PlanCredentials {
    let hkdf = Hkdf::<Sha256>::new(Some(PLAN_CREDENTIAL_SALT), shared_secret);
    let mut okm = [0u8; 96];
    hkdf.expand(discovery_id, &mut okm)
        .expect("96 bytes is within HKDF-SHA256 limit");

    let mut enc_key = [0u8; 32];
    let mut mac_key = [0u8; 32];
    let mut auth_token = [0u8; 32];
    enc_key.copy_from_slice(&okm[0..32]);
    mac_key.copy_from_slice(&okm[32..64]);
    auth_token.copy_from_slice(&okm[64..96]);

    PlanCredentials {
        enc_key,
        mac_key,
        auth_token,
    }
}

// ── Traffic credentials (deterministic, passphrase-derived) ──

/// Traffic credentials derived deterministically from a passphrase via HKDF-SHA256.
///
/// Unlike [`PlanCredentials`] (derived per-session from SPAKE2), traffic credentials
/// are the same for all peers sharing the passphrase, enabling:
/// - Encrypted sync traffic (XChaCha20-Poly1305 with `enc_key`)
/// - Authenticated gossipsub broadcasts (HMAC-SHA256 with `mac_key`)
///
/// Derivation: `HKDF-SHA256(salt="hence-traffic-v1", ikm=passphrase, info=discovery_id)`
#[derive(Debug, Clone)]
pub struct TrafficCredentials {
    /// Encryption key for sync traffic (32 bytes, XChaCha20-Poly1305).
    pub enc_key: [u8; 32],
    /// MAC key for gossipsub message authentication (32 bytes, HMAC-SHA256).
    pub mac_key: [u8; 32],
}

/// Derive deterministic traffic credentials from a passphrase.
///
/// All peers with the same passphrase derive identical keys, enabling
/// encryption/authentication without per-session SPAKE2 handshakes.
pub fn derive_traffic_credentials(passphrase: &str) -> TrafficCredentials {
    let discovery_id = derive_discovery_id(passphrase);
    derive_traffic_credentials_with_discovery_id(passphrase, &discovery_id)
}

/// Derive traffic credentials using a pre-computed discovery ID.
///
/// Use this variant when the discovery ID has already been computed
/// (avoids a redundant Argon2id call, saving ~500ms).
pub fn derive_traffic_credentials_with_discovery_id(
    passphrase: &str,
    discovery_id: &[u8; 32],
) -> TrafficCredentials {
    let hkdf = Hkdf::<Sha256>::new(Some(b"hence-traffic-v1"), passphrase.as_bytes());
    let mut okm = [0u8; 64];
    hkdf.expand(discovery_id, &mut okm)
        .expect("64 bytes is within HKDF-SHA256 limit");

    let mut enc_key = [0u8; 32];
    let mut mac_key = [0u8; 32];
    enc_key.copy_from_slice(&okm[0..32]);
    mac_key.copy_from_slice(&okm[32..64]);

    TrafficCredentials { enc_key, mac_key }
}

// ── Post-SPAKE2 confirmation ─────────────────────────────

/// Compute confirmation HMAC: `HMAC-SHA256(auth_token, msg_b || msg_a)`.
///
/// Both sides compute the same value. A mismatch means different
/// shared secrets (wrong passphrase).
pub fn compute_confirmation(
    auth_token: &[u8; 32],
    msg_b: &[u8],
    msg_a: &[u8],
) -> [u8; 32] {
    let mut mac =
        HmacSha256::new_from_slice(auth_token).expect("HMAC accepts any key size");
    mac.update(msg_b);
    mac.update(msg_a);
    let result = mac.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&result.into_bytes());
    output
}

/// Verify a confirmation HMAC (constant-time comparison).
pub fn verify_confirmation(
    auth_token: &[u8; 32],
    msg_b: &[u8],
    msg_a: &[u8],
    received_hmac: &[u8; 32],
) -> Result<(), SpakeError> {
    let mut mac =
        HmacSha256::new_from_slice(auth_token).expect("HMAC accepts any key size");
    mac.update(msg_b);
    mac.update(msg_a);
    mac.verify_slice(received_hmac)
        .map_err(|_| SpakeError::ConfirmationFailed)
}

// ── Rate limiter ─────────────────────────────────────────

/// Rate limiter: max 10 SPAKE2 attempts per minute per source PeerId.
pub struct Spake2RateLimiter {
    attempts: HashMap<String, Vec<Instant>>,
}

impl Spake2RateLimiter {
    pub fn new() -> Self {
        Self {
            attempts: HashMap::new(),
        }
    }

    /// Check if a SPAKE2 attempt is allowed. Records the attempt if allowed.
    /// Returns `true` if allowed, `false` if rate-limited.
    pub fn check_and_record(&mut self, peer_id: &str) -> bool {
        let now = Instant::now();
        let timestamps = self.attempts.entry(peer_id.to_string()).or_default();

        // Purge expired entries
        timestamps.retain(|t| now.duration_since(*t) < RATE_LIMIT_WINDOW);

        if timestamps.len() >= MAX_ATTEMPTS_PER_MINUTE {
            false
        } else {
            timestamps.push(now);
            true
        }
    }
}

// ── Tests ────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── split_passphrase ─────────────────────────────────

    #[test]
    fn split_passphrase_basic() {
        let (nameplate, password) = split_passphrase("abandon-ability-able-about");
        assert_eq!(nameplate, "abandon-ability");
        assert_eq!(password, "able-about");
    }

    #[test]
    fn split_passphrase_different_words() {
        let (nameplate, password) = split_passphrase("anchor-apple-april-arch");
        assert_eq!(nameplate, "anchor-apple");
        assert_eq!(password, "april-arch");
    }

    #[test]
    fn split_passphrase_reconstructs() {
        let passphrase = "zoo-zebra-zone-zero";
        let (nameplate, password) = split_passphrase(passphrase);
        assert_eq!(format!("{nameplate}-{password}"), passphrase);
    }

    // ── derive_discovery_id (Argon2id) ───────────────────

    #[test]
    fn discovery_id_deterministic() {
        let id1 = derive_discovery_id("abandon-ability-able-about");
        let id2 = derive_discovery_id("abandon-ability-able-about");
        assert_eq!(id1, id2);
    }

    #[test]
    fn discovery_id_depends_only_on_nameplate() {
        // Same nameplate, different password → same discovery_id
        let id1 = derive_discovery_id("abandon-ability-able-about");
        let id2 = derive_discovery_id("abandon-ability-zoo-zebra");
        assert_eq!(id1, id2, "discovery_id should depend only on nameplate");
    }

    #[test]
    fn discovery_id_different_nameplates_differ() {
        let id1 = derive_discovery_id("abandon-ability-able-about");
        let id2 = derive_discovery_id("anchor-apple-able-about");
        assert_ne!(id1, id2);
    }

    #[test]
    fn discovery_id_is_32_bytes() {
        let id = derive_discovery_id("abandon-ability-able-about");
        assert_eq!(id.len(), 32);
    }

    // ── SPAKE2 handshake ─────────────────────────────────

    #[test]
    fn spake2_matching_passphrase_same_secret() {
        let passphrase = "abandon-ability-able-about";
        let initiator = Spake2Initiator::start(passphrase);
        let responder = Spake2Responder::start(passphrase);

        let msg_a = initiator.outbound_msg().to_vec();
        let msg_b = responder.outbound_msg().to_vec();

        let secret_a = initiator.finish(&msg_b).unwrap();
        let secret_b = responder.finish(&msg_a).unwrap();

        assert_eq!(
            secret_a, secret_b,
            "matching passphrases must produce same shared secret"
        );
    }

    #[test]
    fn spake2_message_is_33_bytes() {
        let initiator = Spake2Initiator::start("abandon-ability-able-about");
        let responder = Spake2Responder::start("abandon-ability-able-about");

        assert_eq!(initiator.outbound_msg().len(), 33);
        assert_eq!(responder.outbound_msg().len(), 33);
    }

    #[test]
    fn spake2_different_passphrase_different_secret() {
        let initiator = Spake2Initiator::start("abandon-ability-able-about");
        let responder = Spake2Responder::start("anchor-apple-april-arch");

        let msg_a = initiator.outbound_msg().to_vec();
        let msg_b = responder.outbound_msg().to_vec();

        let secret_a = initiator.finish(&msg_b).unwrap();
        let secret_b = responder.finish(&msg_a).unwrap();

        assert_ne!(
            secret_a, secret_b,
            "different passphrases must produce different secrets"
        );
    }

    #[test]
    fn spake2_different_sessions_different_messages() {
        let s1 = Spake2Initiator::start("abandon-ability-able-about");
        let s2 = Spake2Initiator::start("abandon-ability-able-about");

        // Messages differ due to randomness
        assert_ne!(
            s1.outbound_msg(),
            s2.outbound_msg(),
            "different sessions should produce different messages"
        );
    }

    // ── Plan credentials (HKDF) ──────────────────────────

    #[test]
    fn plan_credentials_deterministic() {
        let secret = b"shared-secret-bytes-for-testing!";
        let disc_id = [0xab; 32];

        let creds1 = derive_plan_credentials(secret, &disc_id);
        let creds2 = derive_plan_credentials(secret, &disc_id);

        assert_eq!(creds1.enc_key, creds2.enc_key);
        assert_eq!(creds1.mac_key, creds2.mac_key);
        assert_eq!(creds1.auth_token, creds2.auth_token);
    }

    #[test]
    fn plan_credentials_all_different() {
        let secret = b"shared-secret-bytes-for-testing!";
        let disc_id = [0xab; 32];

        let creds = derive_plan_credentials(secret, &disc_id);

        // All three keys must be distinct
        assert_ne!(creds.enc_key, creds.mac_key);
        assert_ne!(creds.enc_key, creds.auth_token);
        assert_ne!(creds.mac_key, creds.auth_token);
    }

    #[test]
    fn plan_credentials_different_secrets_differ() {
        let disc_id = [0xab; 32];

        let creds1 = derive_plan_credentials(b"secret-one", &disc_id);
        let creds2 = derive_plan_credentials(b"secret-two", &disc_id);

        assert_ne!(creds1.enc_key, creds2.enc_key);
        assert_ne!(creds1.mac_key, creds2.mac_key);
        assert_ne!(creds1.auth_token, creds2.auth_token);
    }

    #[test]
    fn plan_credentials_different_discovery_ids_differ() {
        let secret = b"same-secret";

        let creds1 = derive_plan_credentials(secret, &[0xaa; 32]);
        let creds2 = derive_plan_credentials(secret, &[0xbb; 32]);

        assert_ne!(creds1.enc_key, creds2.enc_key);
    }

    // ── Confirmation HMAC ────────────────────────────────

    #[test]
    fn confirmation_matching_produces_same_hmac() {
        let auth_token = [0x42; 32];
        let msg_a = b"message-from-initiator";
        let msg_b = b"message-from-responder";

        let hmac1 = compute_confirmation(&auth_token, msg_b, msg_a);
        let hmac2 = compute_confirmation(&auth_token, msg_b, msg_a);

        assert_eq!(hmac1, hmac2);
    }

    #[test]
    fn confirmation_verify_correct() {
        let auth_token = [0x42; 32];
        let msg_a = b"message-from-initiator";
        let msg_b = b"message-from-responder";

        let confirmation = compute_confirmation(&auth_token, msg_b, msg_a);
        assert!(verify_confirmation(&auth_token, msg_b, msg_a, &confirmation).is_ok());
    }

    #[test]
    fn confirmation_verify_wrong_token_fails() {
        let auth_token = [0x42; 32];
        let wrong_token = [0x43; 32];
        let msg_a = b"msg-a";
        let msg_b = b"msg-b";

        let confirmation = compute_confirmation(&auth_token, msg_b, msg_a);
        assert_eq!(
            verify_confirmation(&wrong_token, msg_b, msg_a, &confirmation),
            Err(SpakeError::ConfirmationFailed)
        );
    }

    #[test]
    fn confirmation_wrong_passphrase_detected() {
        let pass_a = "abandon-ability-able-about";
        let pass_b = "anchor-apple-april-arch";

        let initiator = Spake2Initiator::start(pass_a);
        let responder = Spake2Responder::start(pass_b);

        let msg_a = initiator.outbound_msg().to_vec();
        let msg_b = responder.outbound_msg().to_vec();

        let secret_a = initiator.finish(&msg_b).unwrap();
        let secret_b = responder.finish(&msg_a).unwrap();

        let disc_id = [0xab; 32];
        let creds_a = derive_plan_credentials(&secret_a, &disc_id);
        let creds_b = derive_plan_credentials(&secret_b, &disc_id);

        let hmac_a = compute_confirmation(&creds_a.auth_token, &msg_b, &msg_a);
        let hmac_b = compute_confirmation(&creds_b.auth_token, &msg_b, &msg_a);

        // Cross-verify fails (wrong passphrase → different secrets → different tokens)
        assert_ne!(hmac_a, hmac_b);
        assert_eq!(
            verify_confirmation(&creds_a.auth_token, &msg_b, &msg_a, &hmac_b),
            Err(SpakeError::ConfirmationFailed)
        );
    }

    #[test]
    fn confirmation_correct_passphrase_succeeds() {
        let passphrase = "abandon-ability-able-about";

        let initiator = Spake2Initiator::start(passphrase);
        let responder = Spake2Responder::start(passphrase);

        let msg_a = initiator.outbound_msg().to_vec();
        let msg_b = responder.outbound_msg().to_vec();

        let secret_a = initiator.finish(&msg_b).unwrap();
        let secret_b = responder.finish(&msg_a).unwrap();

        // Same passphrase → same shared secret
        assert_eq!(secret_a, secret_b);

        let disc_id = [0xab; 32];
        let creds_a = derive_plan_credentials(&secret_a, &disc_id);
        let creds_b = derive_plan_credentials(&secret_b, &disc_id);

        assert_eq!(creds_a.auth_token, creds_b.auth_token);

        let hmac_a = compute_confirmation(&creds_a.auth_token, &msg_b, &msg_a);
        let hmac_b = compute_confirmation(&creds_b.auth_token, &msg_b, &msg_a);

        assert_eq!(hmac_a, hmac_b);
        assert!(verify_confirmation(&creds_a.auth_token, &msg_b, &msg_a, &hmac_b).is_ok());
        assert!(verify_confirmation(&creds_b.auth_token, &msg_b, &msg_a, &hmac_a).is_ok());
    }

    // ── Full handshake end-to-end ────────────────────────

    #[test]
    fn full_handshake_end_to_end() {
        let passphrase = "abandon-ability-able-about";

        // 1. Both sides start SPAKE2 with the full passphrase
        let initiator = Spake2Initiator::start(passphrase);
        let responder = Spake2Responder::start(passphrase);

        // 2. Exchange 33-byte messages
        let msg_a = initiator.outbound_msg().to_vec();
        let msg_b = responder.outbound_msg().to_vec();
        assert_eq!(msg_a.len(), 33);
        assert_eq!(msg_b.len(), 33);

        // 3. Derive shared secret
        let secret_a = initiator.finish(&msg_b).unwrap();
        let secret_b = responder.finish(&msg_a).unwrap();
        assert_eq!(secret_a, secret_b);

        // 4. Derive plan credentials
        let disc_id = [0x42; 32]; // would normally come from Argon2id
        let creds_a = derive_plan_credentials(&secret_a, &disc_id);
        let creds_b = derive_plan_credentials(&secret_b, &disc_id);
        assert_eq!(creds_a.enc_key, creds_b.enc_key);
        assert_eq!(creds_a.mac_key, creds_b.mac_key);
        assert_eq!(creds_a.auth_token, creds_b.auth_token);

        // 5. Post-SPAKE2 confirmation
        let hmac_a = compute_confirmation(&creds_a.auth_token, &msg_b, &msg_a);
        let hmac_b = compute_confirmation(&creds_b.auth_token, &msg_b, &msg_a);
        assert_eq!(hmac_a, hmac_b);
        assert!(verify_confirmation(&creds_a.auth_token, &msg_b, &msg_a, &hmac_b).is_ok());
    }

    // ── Rate limiter ─────────────────────────────────────

    #[test]
    fn rate_limiter_allows_under_limit() {
        let mut limiter = Spake2RateLimiter::new();
        for _ in 0..10 {
            assert!(limiter.check_and_record("peer-1"));
        }
    }

    #[test]
    fn rate_limiter_blocks_over_limit() {
        let mut limiter = Spake2RateLimiter::new();
        for _ in 0..10 {
            assert!(limiter.check_and_record("peer-1"));
        }
        // 11th attempt should be blocked
        assert!(!limiter.check_and_record("peer-1"));
    }

    #[test]
    fn rate_limiter_independent_peers() {
        let mut limiter = Spake2RateLimiter::new();
        for _ in 0..10 {
            assert!(limiter.check_and_record("peer-1"));
        }
        // peer-1 is rate-limited
        assert!(!limiter.check_and_record("peer-1"));
        // peer-2 is unaffected
        assert!(limiter.check_and_record("peer-2"));
    }

    // ── Traffic credentials ───────────────────────────────

    #[test]
    fn traffic_credentials_deterministic() {
        let creds1 = derive_traffic_credentials("abandon-ability-able-about");
        let creds2 = derive_traffic_credentials("abandon-ability-able-about");
        assert_eq!(creds1.enc_key, creds2.enc_key);
        assert_eq!(creds1.mac_key, creds2.mac_key);
    }

    #[test]
    fn traffic_credentials_keys_differ() {
        let creds = derive_traffic_credentials("abandon-ability-able-about");
        assert_ne!(creds.enc_key, creds.mac_key);
    }

    #[test]
    fn traffic_credentials_different_passphrases_differ() {
        let creds1 = derive_traffic_credentials("abandon-ability-able-about");
        let creds2 = derive_traffic_credentials("anchor-apple-april-arch");
        assert_ne!(creds1.enc_key, creds2.enc_key);
        assert_ne!(creds1.mac_key, creds2.mac_key);
    }

    #[test]
    fn traffic_credentials_differ_from_plan_credentials() {
        let passphrase = "abandon-ability-able-about";
        let traffic = derive_traffic_credentials(passphrase);

        // PlanCredentials are SPAKE2-derived, so they differ from traffic credentials
        let secret = b"some-shared-secret";
        let disc_id = derive_discovery_id(passphrase);
        let plan = derive_plan_credentials(secret, &disc_id);

        assert_ne!(traffic.enc_key, plan.enc_key);
        assert_ne!(traffic.mac_key, plan.mac_key);
    }

    #[test]
    fn traffic_credentials_differ_from_storage_key() {
        let passphrase = "abandon-ability-able-about";
        let traffic = derive_traffic_credentials(passphrase);
        let storage_key = crate::storage::derive_encryption_key(passphrase);
        assert_ne!(
            traffic.enc_key, storage_key,
            "traffic enc_key must differ from storage encryption key (domain separation)"
        );
    }

    // ── Error display ────────────────────────────────────

    #[test]
    fn spake_error_display() {
        assert_eq!(
            SpakeError::InvalidMessage.to_string(),
            "invalid SPAKE2 message"
        );
        assert_eq!(
            SpakeError::ConfirmationFailed.to_string(),
            "SPAKE2 confirmation failed: wrong passphrase"
        );
        assert_eq!(
            SpakeError::RateLimited.to_string(),
            "SPAKE2 rate limit exceeded"
        );
    }
}
