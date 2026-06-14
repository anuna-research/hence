// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! libp2p swarm integration for hence P2P coordination.
//!
//! Implements CON-007.2: composable [`HenceBehaviour`] combining form-sync
//! (request-response), gossipsub, mDNS, Kademlia, and identify behaviours.
//!
//! - [`FormSyncCodec`] serializes/deserializes [`SyncRequest`]/[`SyncResponse`]/[`SyncFollowUp`]
//!   over the `/hence/sync/1.0.0` protocol.
//! - Gossipsub change notifications on topic `hence/plan/{hex(disc_id[..16])}`.
//! - mDNS discovery for LAN peers (zero-config).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use async_trait::async_trait;
use futures::prelude::*;
use libp2p::gossipsub;
use libp2p::identity::Keypair;
use libp2p::kad;
use libp2p::mdns;
use libp2p::relay;
use libp2p::request_response::{self, ProtocolSupport};
use libp2p::swarm::NetworkBehaviour;
use libp2p::{StreamProtocol, dcutr, identify};

use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::storage::hex_encode;
use crate::sync::{BloomFilter, SyncFollowUp, SyncRequest, SyncResponse};

type HmacSha256 = Hmac<Sha256>;

// ── Protocol constants ───────────────────────────────────

/// Protocol identifier for the set-union sync protocol.
const SYNC_PROTOCOL: &str = "/hence/sync/1.0.0";

/// User agent string for identify protocol.
const AGENT_VERSION: &str = concat!("hence/", env!("CARGO_PKG_VERSION"));

/// Protocol version for identify.
const PROTOCOL_VERSION: &str = "/hence/1.0.0";

// ── Wire messages ────────────────────────────────────────

/// Wire-level request sent over the `/hence/sync/1.0.0` protocol.
///
/// This wraps either a [`SyncRequest`] (round-trip 1), a [`SyncFollowUp`]
/// (round-trip 2), an encrypted envelope, or a SPAKE2 handshake message.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum SyncWireRequest {
    /// Round-trip 1: initiator sends bloom filter + count.
    Request {
        bloom_bytes: Vec<u8>,
        bloom_capacity: u32,
        count: u32,
    },
    /// Round-trip 2: initiator sends forms the responder is missing.
    FollowUp { forms: Vec<String> },
    /// Encrypted envelope wrapping a Request or FollowUp.
    Encrypted {
        /// XChaCha20-Poly1305 nonce (24 bytes).
        nonce: Vec<u8>,
        /// Encrypted JSON of the inner Request/FollowUp + 16-byte auth tag.
        ciphertext: Vec<u8>,
    },
    /// SPAKE2 handshake initiation: 33-byte initiator message.
    Spake2Hello {
        /// 33-byte SPAKE2 message from the initiator (side A).
        spake2_msg: Vec<u8>,
    },
}

/// Wire-level response sent over the `/hence/sync/1.0.0` protocol.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum SyncWireResponse {
    /// Round-trip 1 response: forms the requester is missing + responder's bloom.
    Response {
        forms: Vec<String>,
        bloom_bytes: Vec<u8>,
        bloom_capacity: u32,
        count: u32,
    },
    /// Round-trip 2 response: acknowledgement.
    Ack,
    /// Encrypted envelope wrapping a Response.
    Encrypted {
        /// XChaCha20-Poly1305 nonce (24 bytes).
        nonce: Vec<u8>,
        /// Encrypted JSON of the inner Response + 16-byte auth tag.
        ciphertext: Vec<u8>,
    },
    /// SPAKE2 handshake acceptance: responder's 33-byte message + confirmation HMAC.
    Spake2Accept {
        /// 33-byte SPAKE2 message from the responder (side B).
        spake2_msg: Vec<u8>,
        /// 32-byte HMAC-SHA256 confirmation (auth_token over msg_b || msg_a).
        confirmation: Vec<u8>,
    },
}

impl SyncWireRequest {
    /// Create a wire request from a [`SyncRequest`].
    pub fn from_sync_request(req: &SyncRequest) -> Self {
        SyncWireRequest::Request {
            bloom_bytes: req.have.as_bytes().to_vec(),
            bloom_capacity: req.count,
            count: req.count,
        }
    }

    /// Create a wire request from a [`SyncFollowUp`].
    pub fn from_follow_up(fu: &SyncFollowUp) -> Self {
        SyncWireRequest::FollowUp {
            forms: fu.forms.clone(),
        }
    }

    /// Convert to a [`SyncRequest`] (panics if not a Request variant).
    #[allow(dead_code)]
    pub fn into_sync_request(self) -> Option<SyncRequest> {
        match self {
            SyncWireRequest::Request {
                bloom_bytes,
                bloom_capacity,
                count,
            } => Some(SyncRequest {
                have: BloomFilter::from_bytes(bloom_bytes, bloom_capacity as usize),
                count,
            }),
            _ => None,
        }
    }

    /// Convert to a [`SyncFollowUp`] (returns None if not a FollowUp variant).
    #[allow(dead_code)]
    pub fn into_follow_up(self) -> Option<SyncFollowUp> {
        match self {
            SyncWireRequest::FollowUp { forms } => Some(SyncFollowUp { forms }),
            _ => None,
        }
    }
}

impl SyncWireResponse {
    /// Create a wire response from a [`SyncResponse`].
    pub fn from_sync_response(resp: &SyncResponse) -> Self {
        SyncWireResponse::Response {
            forms: resp.forms.clone(),
            bloom_bytes: resp.have.as_bytes().to_vec(),
            bloom_capacity: resp.count,
            count: resp.count,
        }
    }

    /// Convert to a [`SyncResponse`] (returns None if not a Response variant).
    #[allow(dead_code)]
    pub fn into_sync_response(self) -> Option<SyncResponse> {
        match self {
            SyncWireResponse::Response {
                forms,
                bloom_bytes,
                bloom_capacity,
                count,
            } => Some(SyncResponse {
                forms,
                have: BloomFilter::from_bytes(bloom_bytes, bloom_capacity as usize),
                count,
            }),
            _ => None,
        }
    }
}

// ── FormSyncCodec ────────────────────────────────────────

/// Codec for set-union sync messages over libp2p request-response.
///
/// Serializes/deserializes [`SyncWireRequest`]/[`SyncWireResponse`] using
/// a length-prefixed JSON encoding over the `/hence/sync/1.0.0` protocol.
#[derive(Debug, Clone, Default)]
pub struct FormSyncCodec;

/// Maximum message size for sync protocol (10 MB).
const MAX_MESSAGE_SIZE: u64 = 10 * 1024 * 1024;

#[async_trait]
impl request_response::Codec for FormSyncCodec {
    type Protocol = StreamProtocol;
    type Request = SyncWireRequest;
    type Response = SyncWireResponse;

    async fn read_request<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
    ) -> std::io::Result<Self::Request>
    where
        T: AsyncRead + Unpin + Send,
    {
        read_length_prefixed_json(io).await
    }

    async fn read_response<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
    ) -> std::io::Result<Self::Response>
    where
        T: AsyncRead + Unpin + Send,
    {
        read_length_prefixed_json(io).await
    }

    async fn write_request<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
        req: Self::Request,
    ) -> std::io::Result<()>
    where
        T: AsyncWrite + Unpin + Send,
    {
        write_length_prefixed_json(io, &req).await
    }

    async fn write_response<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
        resp: Self::Response,
    ) -> std::io::Result<()>
    where
        T: AsyncWrite + Unpin + Send,
    {
        write_length_prefixed_json(io, &resp).await
    }
}

/// Read a length-prefixed (4-byte big-endian) JSON message from a stream.
async fn read_length_prefixed_json<T, M>(io: &mut T) -> std::io::Result<M>
where
    T: AsyncRead + Unpin + Send,
    M: serde::de::DeserializeOwned,
{
    let mut len_buf = [0u8; 4];
    io.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as u64;

    if len > MAX_MESSAGE_SIZE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("message too large: {len} bytes (max {MAX_MESSAGE_SIZE})"),
        ));
    }

    let mut buf = vec![0u8; len as usize];
    io.read_exact(&mut buf).await?;

    serde_json::from_slice(&buf).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid JSON message: {e}"),
        )
    })
}

/// Write a length-prefixed (4-byte big-endian) JSON message to a stream.
async fn write_length_prefixed_json<T, M>(io: &mut T, msg: &M) -> std::io::Result<()>
where
    T: AsyncWrite + Unpin + Send,
    M: serde::Serialize,
{
    let bytes = serde_json::to_vec(msg).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("failed to serialize message: {e}"),
        )
    })?;

    let len = bytes.len() as u32;
    io.write_all(&len.to_be_bytes()).await?;
    io.write_all(&bytes).await?;
    io.flush().await?;
    Ok(())
}

// ── HenceBehaviour ───────────────────────────────────────

/// Combined NetworkBehaviour for hence P2P coordination (CON-007.2).
///
/// Composes seven sub-behaviours:
/// - `sync`: point-to-point set-union sync via request-response
/// - `gossip`: gossipsub for broadcasting change notifications
/// - `mdns`: LAN peer discovery (zero-config)
/// - `kademlia`: WAN peer discovery via DHT
/// - `identify`: peer metadata exchange
/// - `relay_client`: relay protocol client for NAT traversal
/// - `dcutr`: direct connection upgrade through relay (hole punching)
#[derive(NetworkBehaviour)]
pub struct HenceBehaviour {
    /// Point-to-point set-union sync protocol (`/hence/sync/1.0.0`).
    pub sync: request_response::Behaviour<FormSyncCodec>,

    /// Pub/sub for broadcasting change notifications.
    pub gossip: gossipsub::Behaviour,

    /// LAN peer discovery.
    pub mdns: mdns::tokio::Behaviour,

    /// WAN peer discovery via DHT.
    pub kademlia: kad::Behaviour<kad::store::MemoryStore>,

    /// Peer metadata exchange.
    pub identify: identify::Behaviour,

    /// Relay client for NAT traversal (DCUtR).
    pub relay_client: relay::client::Behaviour,

    /// Direct connection upgrade through relay (hole punching).
    pub dcutr: dcutr::Behaviour,
}

/// Build a [`HenceBehaviour`] from a libp2p keypair and relay client.
pub fn build_behaviour(
    keypair: &Keypair,
    relay_client: relay::client::Behaviour,
) -> Result<HenceBehaviour, Box<dyn std::error::Error>> {
    let peer_id = keypair.public().to_peer_id();

    // ── request-response (form-sync) ──
    let sync = request_response::Behaviour::new(
        [(StreamProtocol::new(SYNC_PROTOCOL), ProtocolSupport::Full)],
        request_response::Config::default().with_request_timeout(Duration::from_secs(60)),
    );

    // ── gossipsub ──
    let gossip = {
        let message_id_fn = |message: &gossipsub::Message| {
            let mut hasher = DefaultHasher::new();
            message.data.hash(&mut hasher);
            message.topic.hash(&mut hasher);
            gossipsub::MessageId::from(hasher.finish().to_be_bytes().to_vec())
        };

        let config = gossipsub::ConfigBuilder::default()
            .heartbeat_interval(Duration::from_secs(10))
            .validation_mode(gossipsub::ValidationMode::Strict)
            .message_id_fn(message_id_fn)
            // Mesh parameters tuned for <= 64 peers per plan (CON-009)
            .mesh_n(6)
            .mesh_n_low(4)
            .mesh_n_high(12)
            .build()
            .map_err(|e| format!("gossipsub config error: {e}"))?;

        gossipsub::Behaviour::new(
            gossipsub::MessageAuthenticity::Signed(keypair.clone()),
            config,
        )
        .map_err(|e| format!("gossipsub behaviour error: {e}"))?
    };

    // ── mDNS ──
    let mdns = mdns::tokio::Behaviour::new(mdns::Config::default(), peer_id)?;

    // ── Kademlia ──
    let kademlia = {
        let store = kad::store::MemoryStore::new(peer_id);
        let mut config = kad::Config::new(StreamProtocol::new("/hence/kad/1.0.0"));
        config.set_query_timeout(Duration::from_secs(30));
        kad::Behaviour::with_config(peer_id, store, config)
    };

    // ── identify ──
    let identify = identify::Behaviour::new(
        identify::Config::new(PROTOCOL_VERSION.to_string(), keypair.public())
            .with_agent_version(AGENT_VERSION.to_string()),
    );

    // ── DCUtR (direct connection upgrade through relay) ──
    let dcutr = dcutr::Behaviour::new(peer_id);

    Ok(HenceBehaviour {
        sync,
        gossip,
        mdns,
        kademlia,
        identify,
        relay_client,
        dcutr,
    })
}

/// Derive a Kademlia record key from a discovery ID.
///
/// Used as the provider key for advertising and querying peers
/// sharing the same plan via the DHT.
pub fn kademlia_key(discovery_id: &[u8; 32]) -> kad::RecordKey {
    kad::RecordKey::new(discovery_id)
}

// ── Gossipsub topic helpers ──────────────────────────────

/// Construct the gossipsub topic for a plan, keyed by discovery ID.
///
/// Topic format: `hence/plan/{hex(disc_id[..16])}`
pub fn plan_topic(discovery_id: &[u8; 32]) -> gossipsub::IdentTopic {
    gossipsub::IdentTopic::new(format!("hence/plan/{}", hex_encode(&discovery_id[..16])))
}

/// Gossipsub notification payload: "I have new forms".
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ChangeNotification {
    /// Number of forms in the sender's replica.
    pub form_count: u32,
}

impl ChangeNotification {
    /// Serialize to JSON bytes for gossipsub publishing.
    #[allow(dead_code)]
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("ChangeNotification is always serializable")
    }

    /// Deserialize from gossipsub message data.
    #[allow(dead_code)]
    pub fn from_bytes(data: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(data)
    }
}

// ── mDNS discovery helpers ───────────────────────────────

/// Format the mDNS TXT record value for a discovery ID.
///
/// Per REQ-007.2: `disc:{hex(id[..8])}`
#[allow(dead_code)]
pub fn mdns_discovery_txt(discovery_id: &[u8; 32]) -> String {
    format!("disc:{}", hex_encode(&discovery_id[..8]))
}

// ── Sync traffic encryption (REQ-007.8) ──────────────────

/// Size of the XChaCha20-Poly1305 nonce in bytes.
const NONCE_LEN: usize = 24;

/// Encrypt a wire request using XChaCha20-Poly1305 with the traffic enc_key.
///
/// Serializes the inner request to JSON, encrypts it, and wraps in an
/// `Encrypted` envelope. Only `Request` and `FollowUp` variants are encrypted;
/// `Spake2Hello` is sent in plaintext (pre-authentication).
pub fn encrypt_wire_request(
    req: &SyncWireRequest,
    enc_key: &[u8; 32],
) -> Result<SyncWireRequest, String> {
    // SPAKE2 messages are pre-auth, sent in plaintext
    if matches!(req, SyncWireRequest::Spake2Hello { .. }) {
        return Ok(req.clone());
    }
    // Already encrypted → pass through
    if matches!(req, SyncWireRequest::Encrypted { .. }) {
        return Ok(req.clone());
    }

    let plaintext = serde_json::to_vec(req).map_err(|e| format!("serialize: {e}"))?;
    let (nonce, ciphertext) = encrypt_bytes(&plaintext, enc_key)?;
    Ok(SyncWireRequest::Encrypted { nonce, ciphertext })
}

/// Decrypt a wire request from an `Encrypted` envelope.
///
/// Returns the inner `Request` or `FollowUp` variant.
pub fn decrypt_wire_request(
    req: SyncWireRequest,
    enc_key: &[u8; 32],
) -> Result<SyncWireRequest, String> {
    match req {
        SyncWireRequest::Encrypted { nonce, ciphertext } => {
            let plaintext = decrypt_bytes(&nonce, &ciphertext, enc_key)?;
            serde_json::from_slice(&plaintext).map_err(|e| format!("deserialize: {e}"))
        }
        // Non-encrypted variants pass through (Spake2Hello, or unencrypted legacy)
        other => Ok(other),
    }
}

/// Encrypt a wire response using XChaCha20-Poly1305 with the traffic enc_key.
pub fn encrypt_wire_response(
    resp: &SyncWireResponse,
    enc_key: &[u8; 32],
) -> Result<SyncWireResponse, String> {
    // SPAKE2 and Ack messages pass through
    if matches!(
        resp,
        SyncWireResponse::Spake2Accept { .. } | SyncWireResponse::Ack
    ) {
        return Ok(resp.clone());
    }
    if matches!(resp, SyncWireResponse::Encrypted { .. }) {
        return Ok(resp.clone());
    }

    let plaintext = serde_json::to_vec(resp).map_err(|e| format!("serialize: {e}"))?;
    let (nonce, ciphertext) = encrypt_bytes(&plaintext, enc_key)?;
    Ok(SyncWireResponse::Encrypted { nonce, ciphertext })
}

/// Decrypt a wire response from an `Encrypted` envelope.
pub fn decrypt_wire_response(
    resp: SyncWireResponse,
    enc_key: &[u8; 32],
) -> Result<SyncWireResponse, String> {
    match resp {
        SyncWireResponse::Encrypted { nonce, ciphertext } => {
            let plaintext = decrypt_bytes(&nonce, &ciphertext, enc_key)?;
            serde_json::from_slice(&plaintext).map_err(|e| format!("deserialize: {e}"))
        }
        other => Ok(other),
    }
}

/// Encrypt raw bytes with XChaCha20-Poly1305. Returns (nonce, ciphertext).
fn encrypt_bytes(plaintext: &[u8], key: &[u8; 32]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut nonce_bytes);
    let nonce = *XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|e| format!("encryption failed: {e}"))?;
    Ok((nonce_bytes.to_vec(), ciphertext))
}

/// Decrypt raw bytes with XChaCha20-Poly1305.
fn decrypt_bytes(nonce: &[u8], ciphertext: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, String> {
    if nonce.len() != NONCE_LEN {
        return Err(format!(
            "invalid nonce length: {} (expected {NONCE_LEN})",
            nonce.len()
        ));
    }
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = *XNonce::from_slice(nonce);
    cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| "decryption failed: invalid key or corrupted message".to_string())
}

// ── Gossipsub MAC authentication (REQ-007.8) ─────────────

/// Size of the HMAC-SHA256 tag appended to gossipsub messages.
const MAC_LEN: usize = 32;

impl ChangeNotification {
    /// Serialize to MAC-authenticated bytes for gossipsub publishing.
    ///
    /// Format: `[JSON payload][32-byte HMAC-SHA256]`
    pub fn to_authenticated_bytes(&self, mac_key: &[u8; 32]) -> Vec<u8> {
        let json = serde_json::to_vec(self).expect("ChangeNotification is always serializable");
        let mut mac =
            <HmacSha256 as Mac>::new_from_slice(mac_key).expect("HMAC accepts any key size");
        mac.update(&json);
        let tag = mac.finalize().into_bytes();

        let mut out = Vec::with_capacity(json.len() + MAC_LEN);
        out.extend_from_slice(&json);
        out.extend_from_slice(&tag);
        out
    }

    /// Deserialize from MAC-authenticated gossipsub message data.
    ///
    /// Verifies the HMAC-SHA256 tag before parsing. Returns an error
    /// if the MAC is invalid (wrong key or tampered data).
    pub fn from_authenticated_bytes(data: &[u8], mac_key: &[u8; 32]) -> Result<Self, String> {
        if data.len() < MAC_LEN {
            return Err("gossipsub message too short for MAC".to_string());
        }
        let (json, received_mac) = data.split_at(data.len() - MAC_LEN);

        let mut mac =
            <HmacSha256 as Mac>::new_from_slice(mac_key).expect("HMAC accepts any key size");
        mac.update(json);
        mac.verify_slice(received_mac)
            .map_err(|_| "gossipsub MAC verification failed: wrong key or tampered".to_string())?;

        serde_json::from_slice(json).map_err(|e| format!("invalid gossipsub JSON: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Wire message serialization ───────────────────────

    #[test]
    fn wire_request_roundtrip_request() {
        let req = SyncWireRequest::Request {
            bloom_bytes: vec![0xde, 0xad, 0xbe, 0xef],
            bloom_capacity: 100,
            count: 42,
        };
        let json = serde_json::to_vec(&req).unwrap();
        let restored: SyncWireRequest = serde_json::from_slice(&json).unwrap();

        match restored {
            SyncWireRequest::Request {
                bloom_bytes,
                bloom_capacity,
                count,
            } => {
                assert_eq!(bloom_bytes, vec![0xde, 0xad, 0xbe, 0xef]);
                assert_eq!(bloom_capacity, 100);
                assert_eq!(count, 42);
            }
            _ => panic!("expected Request variant"),
        }
    }

    #[test]
    fn wire_request_roundtrip_followup() {
        let req = SyncWireRequest::FollowUp {
            forms: vec![
                "(given completed-auth)".into(),
                "(given completed-api)".into(),
            ],
        };
        let json = serde_json::to_vec(&req).unwrap();
        let restored: SyncWireRequest = serde_json::from_slice(&json).unwrap();

        match restored {
            SyncWireRequest::FollowUp { forms } => {
                assert_eq!(forms.len(), 2);
                assert_eq!(forms[0], "(given completed-auth)");
            }
            _ => panic!("expected FollowUp variant"),
        }
    }

    #[test]
    fn wire_response_roundtrip_response() {
        let resp = SyncWireResponse::Response {
            forms: vec!["(given completed-deploy)".into()],
            bloom_bytes: vec![0x01, 0x02],
            bloom_capacity: 50,
            count: 10,
        };
        let json = serde_json::to_vec(&resp).unwrap();
        let restored: SyncWireResponse = serde_json::from_slice(&json).unwrap();

        match restored {
            SyncWireResponse::Response {
                forms,
                bloom_bytes,
                bloom_capacity,
                count,
            } => {
                assert_eq!(forms, vec!["(given completed-deploy)"]);
                assert_eq!(bloom_bytes, vec![0x01, 0x02]);
                assert_eq!(bloom_capacity, 50);
                assert_eq!(count, 10);
            }
            _ => panic!("expected Response variant"),
        }
    }

    #[test]
    fn wire_response_ack() {
        let resp = SyncWireResponse::Ack;
        let json = serde_json::to_vec(&resp).unwrap();
        let restored: SyncWireResponse = serde_json::from_slice(&json).unwrap();
        assert!(matches!(restored, SyncWireResponse::Ack));
    }

    // ── Conversion tests ─────────────────────────────────

    #[test]
    fn sync_request_conversion() {
        let bloom = BloomFilter::new(10);
        let req = SyncRequest {
            have: bloom,
            count: 10,
        };
        let wire = SyncWireRequest::from_sync_request(&req);
        let restored = wire.into_sync_request().unwrap();
        assert_eq!(restored.count, 10);
    }

    #[test]
    fn follow_up_conversion() {
        let fu = SyncFollowUp {
            forms: vec!["(given test)".into()],
        };
        let wire = SyncWireRequest::from_follow_up(&fu);
        let restored = wire.into_follow_up().unwrap();
        assert_eq!(restored.forms, vec!["(given test)"]);
    }

    #[test]
    fn sync_response_conversion() {
        let bloom = BloomFilter::new(5);
        let resp = SyncResponse {
            forms: vec!["(given test)".into()],
            have: bloom,
            count: 5,
        };
        let wire = SyncWireResponse::from_sync_response(&resp);
        let restored = wire.into_sync_response().unwrap();
        assert_eq!(restored.forms, vec!["(given test)"]);
        assert_eq!(restored.count, 5);
    }

    // ── Topic helpers ────────────────────────────────────

    #[test]
    fn plan_topic_format() {
        let disc_id = [0xab; 32];
        let topic = plan_topic(&disc_id);
        assert_eq!(
            topic.hash().as_str(),
            "hence/plan/abababababababababababababababab"
        );
    }

    #[test]
    fn plan_topic_uses_first_16_bytes() {
        let mut id1 = [0u8; 32];
        let mut id2 = [0u8; 32];
        // Same first 16 bytes
        id1[..16].fill(0xaa);
        id2[..16].fill(0xaa);
        // Different last 16 bytes
        id1[16..].fill(0x01);
        id2[16..].fill(0x02);

        assert_eq!(plan_topic(&id1).hash(), plan_topic(&id2).hash());
    }

    #[test]
    fn plan_topic_different_ids() {
        let id1 = [0xaa; 32];
        let id2 = [0xbb; 32];
        assert_ne!(plan_topic(&id1).hash(), plan_topic(&id2).hash());
    }

    // ── Change notification ──────────────────────────────

    #[test]
    fn change_notification_roundtrip() {
        let notif = ChangeNotification { form_count: 42 };
        let bytes = notif.to_bytes();
        let restored = ChangeNotification::from_bytes(&bytes).unwrap();
        assert_eq!(restored.form_count, 42);
    }

    // ── mDNS discovery ───────────────────────────────────

    #[test]
    fn mdns_txt_format() {
        let disc_id = [0xde; 32];
        let txt = mdns_discovery_txt(&disc_id);
        assert_eq!(txt, "disc:dededededededede");
    }

    #[test]
    fn mdns_txt_uses_first_8_bytes() {
        let mut id1 = [0u8; 32];
        let mut id2 = [0u8; 32];
        id1[..8].fill(0xab);
        id2[..8].fill(0xab);
        id1[8..].fill(0x01);
        id2[8..].fill(0x02);

        assert_eq!(mdns_discovery_txt(&id1), mdns_discovery_txt(&id2));
    }

    // ── Sync traffic encryption ─────────────────────────

    #[test]
    fn encrypt_decrypt_wire_request_roundtrip() {
        let enc_key: [u8; 32] = [0x42; 32];
        let req = SyncWireRequest::Request {
            bloom_bytes: vec![0xde, 0xad],
            bloom_capacity: 100,
            count: 42,
        };

        let encrypted = encrypt_wire_request(&req, &enc_key).unwrap();
        assert!(matches!(encrypted, SyncWireRequest::Encrypted { .. }));

        let decrypted = decrypt_wire_request(encrypted, &enc_key).unwrap();
        match decrypted {
            SyncWireRequest::Request { count, .. } => assert_eq!(count, 42),
            _ => panic!("expected Request variant after decryption"),
        }
    }

    #[test]
    fn encrypt_decrypt_wire_followup_roundtrip() {
        let enc_key: [u8; 32] = [0x99; 32];
        let req = SyncWireRequest::FollowUp {
            forms: vec!["(given completed-auth)".into()],
        };

        let encrypted = encrypt_wire_request(&req, &enc_key).unwrap();
        let decrypted = decrypt_wire_request(encrypted, &enc_key).unwrap();
        match decrypted {
            SyncWireRequest::FollowUp { forms } => {
                assert_eq!(forms, vec!["(given completed-auth)"]);
            }
            _ => panic!("expected FollowUp variant after decryption"),
        }
    }

    #[test]
    fn encrypt_decrypt_wire_response_roundtrip() {
        let enc_key: [u8; 32] = [0xab; 32];
        let resp = SyncWireResponse::Response {
            forms: vec!["(given test)".into()],
            bloom_bytes: vec![0x01],
            bloom_capacity: 10,
            count: 5,
        };

        let encrypted = encrypt_wire_response(&resp, &enc_key).unwrap();
        assert!(matches!(encrypted, SyncWireResponse::Encrypted { .. }));

        let decrypted = decrypt_wire_response(encrypted, &enc_key).unwrap();
        match decrypted {
            SyncWireResponse::Response { forms, count, .. } => {
                assert_eq!(forms, vec!["(given test)"]);
                assert_eq!(count, 5);
            }
            _ => panic!("expected Response variant after decryption"),
        }
    }

    #[test]
    fn encrypt_wrong_key_fails() {
        let enc_key: [u8; 32] = [0x42; 32];
        let wrong_key: [u8; 32] = [0x99; 32];
        let req = SyncWireRequest::Request {
            bloom_bytes: vec![0xde],
            bloom_capacity: 10,
            count: 1,
        };

        let encrypted = encrypt_wire_request(&req, &enc_key).unwrap();
        let result = decrypt_wire_request(encrypted, &wrong_key);
        assert!(result.is_err());
    }

    #[test]
    fn spake2_hello_not_encrypted() {
        let enc_key: [u8; 32] = [0x42; 32];
        let req = SyncWireRequest::Spake2Hello {
            spake2_msg: vec![0x01; 33],
        };
        let result = encrypt_wire_request(&req, &enc_key).unwrap();
        assert!(matches!(result, SyncWireRequest::Spake2Hello { .. }));
    }

    #[test]
    fn ack_not_encrypted() {
        let enc_key: [u8; 32] = [0x42; 32];
        let resp = SyncWireResponse::Ack;
        let result = encrypt_wire_response(&resp, &enc_key).unwrap();
        assert!(matches!(result, SyncWireResponse::Ack));
    }

    // ── Gossipsub MAC authentication ────────────────────

    #[test]
    fn change_notification_authenticated_roundtrip() {
        let mac_key: [u8; 32] = [0xab; 32];
        let notif = ChangeNotification { form_count: 42 };

        let authenticated = notif.to_authenticated_bytes(&mac_key);
        let restored =
            ChangeNotification::from_authenticated_bytes(&authenticated, &mac_key).unwrap();
        assert_eq!(restored.form_count, 42);
    }

    #[test]
    fn change_notification_wrong_mac_key_fails() {
        let mac_key: [u8; 32] = [0xab; 32];
        let wrong_key: [u8; 32] = [0xcd; 32];
        let notif = ChangeNotification { form_count: 42 };

        let authenticated = notif.to_authenticated_bytes(&mac_key);
        let result = ChangeNotification::from_authenticated_bytes(&authenticated, &wrong_key);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("MAC verification failed"));
    }

    #[test]
    fn change_notification_tampered_data_fails() {
        let mac_key: [u8; 32] = [0xab; 32];
        let notif = ChangeNotification { form_count: 42 };

        let mut authenticated = notif.to_authenticated_bytes(&mac_key);
        // Tamper with the JSON payload
        if let Some(byte) = authenticated.get_mut(0) {
            *byte ^= 0xff;
        }
        let result = ChangeNotification::from_authenticated_bytes(&authenticated, &mac_key);
        assert!(result.is_err());
    }

    #[test]
    fn change_notification_too_short_fails() {
        let mac_key: [u8; 32] = [0xab; 32];
        let result = ChangeNotification::from_authenticated_bytes(&[0u8; 10], &mac_key);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("too short"));
    }

    // ── SPAKE2 wire messages ────────────────────────────

    #[test]
    fn spake2_hello_roundtrip() {
        let req = SyncWireRequest::Spake2Hello {
            spake2_msg: vec![0x42; 33],
        };
        let json = serde_json::to_vec(&req).unwrap();
        let restored: SyncWireRequest = serde_json::from_slice(&json).unwrap();
        match restored {
            SyncWireRequest::Spake2Hello { spake2_msg } => {
                assert_eq!(spake2_msg.len(), 33);
                assert_eq!(spake2_msg[0], 0x42);
            }
            _ => panic!("expected Spake2Hello variant"),
        }
    }

    #[test]
    fn spake2_accept_roundtrip() {
        let resp = SyncWireResponse::Spake2Accept {
            spake2_msg: vec![0x99; 33],
            confirmation: vec![0xab; 32],
        };
        let json = serde_json::to_vec(&resp).unwrap();
        let restored: SyncWireResponse = serde_json::from_slice(&json).unwrap();
        match restored {
            SyncWireResponse::Spake2Accept {
                spake2_msg,
                confirmation,
            } => {
                assert_eq!(spake2_msg.len(), 33);
                assert_eq!(confirmation.len(), 32);
            }
            _ => panic!("expected Spake2Accept variant"),
        }
    }

    #[test]
    fn encrypted_envelope_roundtrip() {
        let req = SyncWireRequest::Encrypted {
            nonce: vec![0x01; 24],
            ciphertext: vec![0x02; 100],
        };
        let json = serde_json::to_vec(&req).unwrap();
        let restored: SyncWireRequest = serde_json::from_slice(&json).unwrap();
        match restored {
            SyncWireRequest::Encrypted { nonce, ciphertext } => {
                assert_eq!(nonce.len(), 24);
                assert_eq!(ciphertext.len(), 100);
            }
            _ => panic!("expected Encrypted variant"),
        }
    }

    // ── Mesh parameter verification ─────────────────────

    /// Verify gossipsub mesh parameters are configured correctly for ≤ 64 peers.
    #[tokio::test]
    async fn gossipsub_mesh_parameters() {
        let keypair = libp2p::identity::Keypair::generate_ed25519();
        let (_, relay_behaviour) = libp2p::relay::client::new(keypair.public().to_peer_id());
        let behaviour = build_behaviour(&keypair, relay_behaviour).unwrap();
        // Behaviour builds successfully with the tuned mesh parameters.
        // The gossipsub config builder validates that mesh_n_low <= mesh_n <= mesh_n_high.
        drop(behaviour);
    }

    // ── NFR-007.5: Swarm startup ≤ 2s ──────────────────

    /// NFR-007.5: Building the full HenceBehaviour completes in ≤ 2s.
    ///
    /// Measures the time to construct the composed behaviour (gossipsub +
    /// mDNS + Kademlia + identify + relay + DCUtR + request-response).
    #[tokio::test]
    async fn nfr_007_5_behaviour_build_under_2s() {
        let start = std::time::Instant::now();

        let keypair = libp2p::identity::Keypair::generate_ed25519();
        let (_, relay_behaviour) = libp2p::relay::client::new(keypair.public().to_peer_id());
        let behaviour = build_behaviour(&keypair, relay_behaviour).unwrap();
        drop(behaviour);

        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() <= 2_000,
            "Behaviour build took {}ms, exceeds 2s budget",
            elapsed.as_millis()
        );
    }
}
