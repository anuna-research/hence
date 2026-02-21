// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Per-command sync lifecycle for P2P plans (REQ-007.9).
//!
//! Provides bounded pre-sync and post-sync operations that wrap P2P command
//! execution. Non-P2P plans (local files, remote URLs) are unaffected.
//!
//! Timeout policy:
//! - **Read commands** (next, board, status, explain, assign): pre-sync ≤ 2s
//! - **Write commands** (complete, claim, block, assert): post-sync ≤ 5s
//! - **Long-running** (watch, spawn): full sync, no timeout, continuous
//! - **Export** (cp passphrase → file): pre-sync ≤ 2s
//! - **Import** (cp file → passphrase): pre-sync ≤ 2s, post-sync ≤ 5s
//! - **First-use** (empty replica + no peers within 30s): fail with clear error

use std::collections::HashSet;
use std::time::Duration;

use futures::StreamExt;
use libp2p::request_response;
use libp2p::swarm::SwarmEvent;
use libp2p::{Multiaddr, PeerId};

use crate::error::CliError;
use crate::storage;
use crate::swarm::{self, HenceBehaviourEvent, SyncWireRequest, SyncWireResponse};
use crate::sync::{BloomFilter, Replica, SyncFollowUp, SyncRequest, SyncResponse};

// ── Timeout constants (REQ-007.9) ────────────────────────

/// Pre-sync timeout for read commands and exports.
pub const PRE_SYNC_TIMEOUT: Duration = Duration::from_secs(2);

/// Post-sync timeout for write commands and imports.
pub const POST_SYNC_TIMEOUT: Duration = Duration::from_secs(5);

/// First-use peer discovery timeout.
pub const FIRST_USE_TIMEOUT: Duration = Duration::from_secs(30);

// ── Public types ─────────────────────────────────────────

/// Sync status appended to every P2P command output.
#[derive(Debug, Clone)]
pub struct SyncStatus {
    /// Number of peers discovered during this session.
    pub peer_count: u32,
    /// ISO 8601 timestamp of last successful sync.
    pub last_synced: Option<String>,
    /// True if no peers were found.
    pub is_offline: bool,
    /// Seconds since last sync (None if never synced).
    pub cache_age_secs: Option<u64>,
    /// Forms received from peers in this session.
    pub forms_received: u32,
    /// Forms sent to peers in this session.
    pub forms_sent: u32,
    /// Whether the sync timed out before completing.
    pub timed_out: bool,
}

// ── Public API ───────────────────────────────────────────

/// Pre-sync for P2P plans: discover peers and pull state.
///
/// Returns `None` for non-P2P plans (no sync needed).
/// For P2P plans, starts an ephemeral swarm, discovers peers via mDNS,
/// and syncs forms within the timeout. On timeout, proceeds with cached state.
///
/// First-use detection: if the replica is empty and no peers are found
/// within 30s, returns an error instead of proceeding with empty state.
pub fn maybe_pre_sync(file: &str) -> Result<Option<SyncStatus>, CliError> {
    match crate::plan::extract_passphrase(file) {
        Some(passphrase) => {
            let first_use = is_first_use(&passphrase)?;
            let timeout = if first_use {
                FIRST_USE_TIMEOUT
            } else {
                PRE_SYNC_TIMEOUT
            };

            let status = run_sync_blocking(&passphrase, timeout)?;

            // First-use: fail if empty replica and no peers
            if first_use && status.is_offline && status.forms_received == 0 {
                return Err(CliError::new(format!(
                    "No peers found for P2P plan '{passphrase}' within {}s.\n\
                     This plan has no local data. Cannot proceed without syncing.\n\
                     Ensure at least one peer is online and on the same network,\n\
                     or import data with: hence cp <source> {passphrase}",
                    timeout.as_secs()
                )));
            }

            Ok(Some(status))
        }
        None => Ok(None),
    }
}

/// Post-sync for P2P plans: push local changes to peers.
///
/// Returns `None` for non-P2P plans.
/// For P2P plans, starts an ephemeral swarm, discovers peers, and pushes
/// forms within the timeout. Warns if no peers are found (changes are
/// local only and may be lost).
pub fn maybe_post_sync(file: &str) -> Result<Option<SyncStatus>, CliError> {
    match crate::plan::extract_passphrase(file) {
        Some(passphrase) => {
            let status = run_sync_blocking(&passphrase, POST_SYNC_TIMEOUT)?;

            if status.is_offline {
                eprintln!("Warning: no peers found — changes are local only");
            }

            Ok(Some(status))
        }
        None => Ok(None),
    }
}

/// Get current sync status from storage metadata (no networking).
///
/// Useful for appending status to command output without running a sync.
pub fn sync_status_from_metadata(passphrase: &str) -> Result<SyncStatus, CliError> {
    let entry = storage::lookup_plan(passphrase)?;
    match entry {
        Some(e) => {
            let cache_age = e.last_synced.as_ref().and_then(|ts| {
                chrono::DateTime::parse_from_rfc3339(ts)
                    .ok()
                    .map(|dt| {
                        (chrono::Utc::now() - dt.with_timezone(&chrono::Utc))
                            .num_seconds()
                            .max(0) as u64
                    })
            });
            Ok(SyncStatus {
                peer_count: e.peers_seen,
                last_synced: e.last_synced,
                is_offline: e.peers_seen == 0,
                cache_age_secs: cache_age,
                forms_received: 0,
                forms_sent: 0,
                timed_out: false,
            })
        }
        None => Ok(SyncStatus {
            peer_count: 0,
            last_synced: None,
            is_offline: true,
            cache_age_secs: None,
            forms_received: 0,
            forms_sent: 0,
            timed_out: false,
        }),
    }
}

/// Format sync status for appending to command output.
///
/// Returns a bracketed status string:
/// - `[P2P: 3 peers]` — online with peers
/// - `[P2P: offline, cached 5m ago]` — offline with cached data
/// - `[P2P: offline, no previous sync]` — offline, never synced
pub fn format_sync_status(status: &SyncStatus) -> String {
    if status.is_offline {
        if let Some(age) = status.cache_age_secs {
            let age_str = format_age(age);
            format!("[P2P: offline, cached {age_str} ago]")
        } else {
            "[P2P: offline, no previous sync]".to_string()
        }
    } else {
        let peer_word = if status.peer_count == 1 {
            "peer"
        } else {
            "peers"
        };
        format!("[P2P: {} {peer_word}]", status.peer_count)
    }
}

/// Print sync status to stderr (appended to every P2P command output).
pub fn print_sync_status(status: &SyncStatus) {
    eprintln!("{}", format_sync_status(status));
}

// ── Private helpers ──────────────────────────────────────

/// Format a duration in seconds to a human-readable string.
fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    }
}

/// Check if this is a first-use scenario (empty replica, never synced).
fn is_first_use(passphrase: &str) -> Result<bool, CliError> {
    let entry = match storage::lookup_plan(passphrase)? {
        Some(e) => e,
        None => return Ok(true),
    };

    // Already synced = not first use
    if entry.last_synced.is_some() || entry.peers_seen > 0 {
        return Ok(false);
    }

    let path = std::path::Path::new(&entry.replica_path);
    if !path.exists() {
        return Ok(true);
    }

    let enc_key = storage::derive_encryption_key(passphrase);
    if storage::is_encrypted(path)? {
        let (text, _) = storage::load_encrypted_text(&enc_key, path)?;
        Ok(text.trim().is_empty())
    } else {
        let content = std::fs::read_to_string(path).unwrap_or_default();
        Ok(content.trim().is_empty())
    }
}

/// Load the local replica for a passphrase.
fn load_local_replica(passphrase: &str) -> Result<Replica, CliError> {
    let entry = match storage::lookup_plan(passphrase)? {
        Some(e) => e,
        None => return Ok(Replica::new()),
    };

    let path = std::path::Path::new(&entry.replica_path);
    if !path.exists() {
        return Ok(Replica::new());
    }

    let enc_key = storage::derive_encryption_key(passphrase);
    if storage::is_encrypted(path)? {
        let (replica, _) = storage::load_encrypted(&enc_key, path)?;
        Ok(replica)
    } else {
        storage::load_replica(&entry.discovery_id)
    }
}

/// Save the replica back to encrypted storage.
fn save_local_replica(passphrase: &str, replica: &Replica) -> Result<(), CliError> {
    let discovery_id = storage::derive_discovery_id(passphrase);
    let enc_key = storage::derive_encryption_key(passphrase);
    let disc_hex = storage::hex_encode(&discovery_id);
    storage::save_encrypted(&disc_hex, &discovery_id, &enc_key, replica)?;
    Ok(())
}

/// Run a sync session in a new tokio runtime (blocking wrapper).
fn run_sync_blocking(passphrase: &str, timeout: Duration) -> Result<SyncStatus, CliError> {
    let rt = tokio::runtime::Runtime::new()
        .map_err(|e| CliError::new(format!("Failed to create async runtime: {e}")))?;

    rt.block_on(run_sync_session(passphrase, timeout))
}

/// Core async sync session: start swarm, discover peers, exchange forms.
///
/// Creates an ephemeral libp2p swarm with mDNS discovery, subscribes to the
/// plan's gossipsub topic, and runs the set-union sync protocol with any
/// discovered peers. The session runs until the timeout expires.
async fn run_sync_session(
    passphrase: &str,
    timeout: Duration,
) -> Result<SyncStatus, CliError> {
    let entry = match storage::lookup_plan(passphrase)? {
        Some(e) => e,
        None => return sync_status_from_metadata(passphrase),
    };

    let discovery_id = storage::derive_discovery_id(passphrase);

    // Load local replica
    let mut replica = load_local_replica(passphrase)?;
    let initial_len = replica.len();

    // Build swarm using the persistent hence identity (REQ-007.4)
    let signing_key = crate::identity::load_or_create_identity()?;
    let keypair = crate::identity::to_libp2p_keypair(&signing_key)?;
    let mut swarm = libp2p::SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_tcp(
            libp2p::tcp::Config::default(),
            libp2p::noise::Config::new,
            libp2p::yamux::Config::default,
        )
        .map_err(|e| CliError::new(format!("TCP transport error: {e}")))?
        .with_behaviour(|key| {
            swarm::build_behaviour(key).expect("failed to build swarm behaviour")
        })
        .expect("infallible")
        .build();

    // Listen on random port
    swarm
        .listen_on(
            "/ip4/0.0.0.0/tcp/0"
                .parse::<Multiaddr>()
                .expect("valid multiaddr"),
        )
        .map_err(|e| CliError::new(format!("Listen error: {e}")))?;

    // Subscribe to plan topic
    let topic = swarm::plan_topic(&discovery_id);
    swarm
        .behaviour_mut()
        .gossip
        .subscribe(&topic)
        .map_err(|e| CliError::new(format!("Gossipsub subscribe error: {e}")))?;

    // Dial bootstrap peers
    for addr_str in &entry.bootstrap {
        if let Ok(addr) = addr_str.parse::<Multiaddr>() {
            let _ = swarm.dial(addr);
        }
    }

    // Run event loop with timeout
    let deadline = tokio::time::Instant::now() + timeout;
    let mut peers: HashSet<PeerId> = HashSet::new();
    let mut forms_received = 0u32;
    let mut forms_sent = 0u32;
    let mut synced_peers: HashSet<PeerId> = HashSet::new();

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }

        tokio::select! {
            event = swarm.select_next_some() => {
                match event {
                    // ── mDNS peer discovery ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Mdns(
                        libp2p::mdns::Event::Discovered(list),
                    )) => {
                        for (peer_id, addr) in list {
                            if peers.insert(peer_id) {
                                // Add address to Kademlia for routing
                                swarm
                                    .behaviour_mut()
                                    .kademlia
                                    .add_address(&peer_id, addr);

                                // Initiate sync with new peer
                                let req = replica.prepare_request();
                                let wire_req =
                                    SyncWireRequest::from_sync_request(&req);
                                swarm
                                    .behaviour_mut()
                                    .sync
                                    .send_request(&peer_id, wire_req);
                            }
                        }
                    }

                    // ── Incoming sync messages ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Sync(
                        request_response::Event::Message { peer, message },
                    )) => {
                        match message {
                            // We are the responder: handle incoming request
                            request_response::Message::Request {
                                request,
                                channel,
                                ..
                            } => match request {
                                SyncWireRequest::Request {
                                    bloom_bytes,
                                    bloom_capacity,
                                    count,
                                } => {
                                    let sync_req = SyncRequest {
                                        have: BloomFilter::from_bytes(
                                            bloom_bytes,
                                            bloom_capacity as usize,
                                        ),
                                        count,
                                    };
                                    let response =
                                        replica.handle_request(&sync_req);
                                    forms_sent += response.forms.len() as u32;
                                    let wire_resp =
                                        SyncWireResponse::from_sync_response(
                                            &response,
                                        );
                                    let _ = swarm
                                        .behaviour_mut()
                                        .sync
                                        .send_response(channel, wire_resp);
                                    peers.insert(peer);
                                }
                                SyncWireRequest::FollowUp { forms } => {
                                    let count = forms.len() as u32;
                                    replica.handle_follow_up(SyncFollowUp {
                                        forms,
                                    });
                                    forms_received += count;
                                    let _ = swarm
                                        .behaviour_mut()
                                        .sync
                                        .send_response(
                                            channel,
                                            SyncWireResponse::Ack,
                                        );
                                    synced_peers.insert(peer);
                                }
                            },

                            // We are the initiator: handle response
                            request_response::Message::Response {
                                response,
                                ..
                            } => match response {
                                SyncWireResponse::Response {
                                    forms,
                                    bloom_bytes,
                                    bloom_capacity,
                                    count,
                                } => {
                                    let sync_resp = SyncResponse {
                                        forms,
                                        have: BloomFilter::from_bytes(
                                            bloom_bytes,
                                            bloom_capacity as usize,
                                        ),
                                        count,
                                    };
                                    forms_received +=
                                        sync_resp.forms.len() as u32;
                                    let follow_up =
                                        replica.handle_response(sync_resp);
                                    forms_sent +=
                                        follow_up.forms.len() as u32;

                                    // Send follow-up
                                    let wire_fu =
                                        SyncWireRequest::from_follow_up(
                                            &follow_up,
                                        );
                                    swarm
                                        .behaviour_mut()
                                        .sync
                                        .send_request(&peer, wire_fu);
                                }
                                SyncWireResponse::Ack => {
                                    // Sync complete with this peer
                                    synced_peers.insert(peer);
                                }
                            },
                        }
                    }

                    // Ignore other events (connection lifecycle, identify, etc.)
                    _ => {}
                }
            }
            _ = tokio::time::sleep(remaining) => {
                break; // timeout
            }
        }
    }

    // Save updated replica if forms changed
    let final_len = replica.len();
    if final_len > initial_len {
        save_local_replica(passphrase, &replica)?;
    }

    // Update sync metadata
    let peers_found = peers.len() as u32;
    if peers_found > 0 {
        storage::update_sync_metadata(passphrase, peers_found)?;
    }

    // Build status
    let cache_age = entry.last_synced.as_ref().and_then(|ts| {
        chrono::DateTime::parse_from_rfc3339(ts)
            .ok()
            .map(|dt| {
                (chrono::Utc::now() - dt.with_timezone(&chrono::Utc))
                    .num_seconds()
                    .max(0) as u64
            })
    });

    Ok(SyncStatus {
        peer_count: peers_found,
        last_synced: if peers_found > 0 {
            Some(chrono::Utc::now().to_rfc3339())
        } else {
            entry.last_synced
        },
        is_offline: peers_found == 0,
        cache_age_secs: if peers_found > 0 {
            Some(0)
        } else {
            cache_age
        },
        forms_received,
        forms_sent,
        timed_out: true,
    })
}

// ── Tests ────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_age_seconds() {
        assert_eq!(format_age(0), "0s");
        assert_eq!(format_age(30), "30s");
        assert_eq!(format_age(59), "59s");
    }

    #[test]
    fn format_age_minutes() {
        assert_eq!(format_age(60), "1m");
        assert_eq!(format_age(300), "5m");
        assert_eq!(format_age(3599), "59m");
    }

    #[test]
    fn format_age_hours() {
        assert_eq!(format_age(3600), "1h");
        assert_eq!(format_age(7200), "2h");
        assert_eq!(format_age(86399), "23h");
    }

    #[test]
    fn format_age_days() {
        assert_eq!(format_age(86400), "1d");
        assert_eq!(format_age(172800), "2d");
    }

    #[test]
    fn format_sync_status_online() {
        let status = SyncStatus {
            peer_count: 3,
            last_synced: Some("2026-02-22T10:00:00Z".into()),
            is_offline: false,
            cache_age_secs: Some(0),
            forms_received: 5,
            forms_sent: 2,
            timed_out: false,
        };
        assert_eq!(format_sync_status(&status), "[P2P: 3 peers]");
    }

    #[test]
    fn format_sync_status_single_peer() {
        let status = SyncStatus {
            peer_count: 1,
            last_synced: Some("2026-02-22T10:00:00Z".into()),
            is_offline: false,
            cache_age_secs: Some(0),
            forms_received: 0,
            forms_sent: 0,
            timed_out: false,
        };
        assert_eq!(format_sync_status(&status), "[P2P: 1 peer]");
    }

    #[test]
    fn format_sync_status_offline_with_cache() {
        let status = SyncStatus {
            peer_count: 0,
            last_synced: None,
            is_offline: true,
            cache_age_secs: Some(300),
            forms_received: 0,
            forms_sent: 0,
            timed_out: true,
        };
        assert_eq!(
            format_sync_status(&status),
            "[P2P: offline, cached 5m ago]"
        );
    }

    #[test]
    fn format_sync_status_offline_no_cache() {
        let status = SyncStatus {
            peer_count: 0,
            last_synced: None,
            is_offline: true,
            cache_age_secs: None,
            forms_received: 0,
            forms_sent: 0,
            timed_out: true,
        };
        assert_eq!(
            format_sync_status(&status),
            "[P2P: offline, no previous sync]"
        );
    }

    #[test]
    fn timeout_constants() {
        assert_eq!(PRE_SYNC_TIMEOUT, Duration::from_secs(2));
        assert_eq!(POST_SYNC_TIMEOUT, Duration::from_secs(5));
        assert_eq!(FIRST_USE_TIMEOUT, Duration::from_secs(30));
    }
}
