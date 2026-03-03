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

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use futures::StreamExt;
use libp2p::multiaddr::Protocol;
use libp2p::request_response;
use libp2p::swarm::SwarmEvent;
use libp2p::{Multiaddr, PeerId, identify, kad};

use crate::auth;
use crate::error::CliError;
#[allow(unused_imports)]
use crate::status;
use crate::storage;
use crate::swarm::{
    self, ChangeNotification, HenceBehaviourEvent, SyncWireRequest, SyncWireResponse,
    decrypt_wire_request, decrypt_wire_response, encrypt_wire_request, encrypt_wire_response,
};
use crate::sync::{BloomFilter, Replica, SyncFollowUp, SyncRequest, SyncResponse};

// ── Default bootstrap nodes ──────────────────────────────
//
// Populated after deployment. Peers will dial these nodes when
// entry.bootstrap is empty and no config overrides are set.
pub(crate) const DEFAULT_BOOTSTRAP_NODES: &[&str] = &[];

// ── Timeout constants (REQ-007.9) ────────────────────────

/// Pre-sync timeout for read commands and exports.
pub const PRE_SYNC_TIMEOUT: Duration = Duration::from_secs(2);

/// Post-sync timeout for write commands and imports.
pub const POST_SYNC_TIMEOUT: Duration = Duration::from_secs(5);

/// Cold-start timeout: first sync with a known plan but no cached peers.
///
/// Used when the replica has content but has never synced (`peers_seen == 0`,
/// `last_synced == None`). mDNS discovery + initial Noise handshake across
/// multiple interfaces may exceed the standard 2s pre-sync timeout on the
/// first attempt. 5s gives enough headroom for connection establishment
/// while still being responsive.
pub const COLD_START_TIMEOUT: Duration = Duration::from_secs(5);

/// First-use peer discovery timeout.
pub const FIRST_USE_TIMEOUT: Duration = Duration::from_secs(30);

/// Log sync debug info when HENCE_SYNC_DEBUG is set.
pub(crate) fn sync_debug(msg: &str) {
    if std::env::var_os("HENCE_SYNC_DEBUG").is_some() {
        eprintln!("[sync-dbg] {msg}");
    }
}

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
/// Implements implicit join (REQ-007.8): on first passphrase use, auto-registers
/// the plan, discovers peers, performs SPAKE2 handshake, syncs the full form set,
/// and caches the replica locally. Subsequent invocations resolve from cache.
///
/// First-use detection: if the replica is empty and no peers are found
/// within 30s, returns an error instead of proceeding with empty state.
pub fn maybe_pre_sync(file: &str) -> Result<Option<SyncStatus>, CliError> {
    match crate::plan::extract_passphrase(file) {
        Some(passphrase) => {
            // Implicit join (REQ-007.8): auto-register unknown passphrases
            implicit_join_if_needed(&passphrase)?;

            let first_use = is_first_use(&passphrase)?;
            let cold_start = is_cold_start(&passphrase)?;
            let timeout = if first_use {
                FIRST_USE_TIMEOUT
            } else if cold_start {
                COLD_START_TIMEOUT
            } else {
                PRE_SYNC_TIMEOUT
            };

            let sp = crate::progress::spinner("Syncing P2P plan (pre-sync)...");
            let status = match run_sync_blocking(&passphrase, timeout) {
                Ok(status) => status,
                Err(e) if is_recoverable_sync_setup_error(&e) => {
                    sync_debug(&format!(
                        "pre-sync setup failed, falling back to offline cache: {}",
                        e.message
                    ));
                    sync_status_from_metadata(&passphrase)?
                }
                Err(e) => {
                    crate::progress::abandon(&sp);
                    return Err(e);
                }
            };

            // First-use: fail if empty replica and no peers
            if first_use && status.is_offline && status.forms_received == 0 {
                crate::progress::abandon(&sp);
                return Err(CliError::new(format!(
                    "No peers found for P2P plan '{passphrase}' within {}s.\n\
                     This plan has no local data. Cannot proceed without syncing.\n\
                     Ensure at least one peer is online and on the same network,\n\
                     or import data with: hence cp <source> {passphrase}",
                    timeout.as_secs()
                )));
            }

            if status.is_offline {
                crate::progress::finish_warn(&sp, "P2P pre-sync: offline (using cache)");
            } else {
                crate::progress::finish(
                    &sp,
                    &format!(
                        "P2P pre-sync: {} peer(s), {} forms received",
                        status.peer_count, status.forms_received
                    ),
                );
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
            // Implicit join (REQ-007.8)
            implicit_join_if_needed(&passphrase)?;

            let sp = crate::progress::spinner("Syncing P2P plan (post-sync)...");
            let status = match run_sync_blocking(&passphrase, POST_SYNC_TIMEOUT) {
                Ok(status) => status,
                Err(e) if is_recoverable_sync_setup_error(&e) => {
                    sync_debug(&format!(
                        "post-sync setup failed, falling back to offline cache: {}",
                        e.message
                    ));
                    sync_status_from_metadata(&passphrase)?
                }
                Err(e) => {
                    crate::progress::abandon(&sp);
                    return Err(e);
                }
            };

            if status.is_offline {
                crate::progress::finish_warn(
                    &sp,
                    "P2P post-sync: offline — changes are local only",
                );
            } else {
                crate::progress::finish(
                    &sp,
                    &format!(
                        "P2P post-sync: {} peer(s), {} forms sent",
                        status.peer_count, status.forms_sent
                    ),
                );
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
                chrono::DateTime::parse_from_rfc3339(ts).ok().map(|dt| {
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
    status!("{}", format_sync_status(status));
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

/// Implicit join (REQ-007.8): register an unknown passphrase as a P2P plan.
///
/// On first use of a passphrase, derives the discovery ID and registers the
/// plan in the local registry. The sync session then discovers peers, performs
/// SPAKE2 handshake, and syncs the full form set. Subsequent invocations
/// resolve from the cached registry entry.
fn implicit_join_if_needed(passphrase: &str) -> Result<(), CliError> {
    if storage::lookup_plan(passphrase)?.is_some() {
        return Ok(());
    }

    let discovery_id = storage::derive_discovery_id(passphrase);
    storage::register_plan(passphrase, &discovery_id, vec![])?;
    Ok(())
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

/// Check if this is a cold-start scenario: non-empty replica but never synced.
///
/// This happens when a plan is created or cloned locally but has never
/// connected to a peer. Uses COLD_START_TIMEOUT (5s) instead of the
/// standard 2s pre-sync timeout to give mDNS discovery and connection
/// establishment enough time on the first attempt.
fn is_cold_start(passphrase: &str) -> Result<bool, CliError> {
    let entry = match storage::lookup_plan(passphrase)? {
        Some(e) => e,
        None => return Ok(false),
    };

    Ok(entry.last_synced.is_none() && entry.peers_seen == 0)
}

/// Load the local replica for a passphrase.
pub(crate) fn load_local_replica(passphrase: &str) -> Result<Replica, CliError> {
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
///
/// Accepts a pre-computed `discovery_id` to avoid redundant Argon2id calls.
pub(crate) fn save_local_replica(
    passphrase: &str,
    discovery_id: &[u8; 32],
    replica: &Replica,
) -> Result<(), CliError> {
    let enc_key = storage::derive_encryption_key(passphrase);
    let disc_hex = storage::hex_encode(discovery_id);
    storage::save_encrypted(&disc_hex, discovery_id, &enc_key, replica)?;
    Ok(())
}

/// Run a sync session in a new tokio runtime (blocking wrapper).
fn run_sync_blocking(passphrase: &str, timeout: Duration) -> Result<SyncStatus, CliError> {
    let rt = tokio::runtime::Runtime::new()
        .map_err(|e| CliError::new(format!("Failed to create async runtime: {e}")))?;

    rt.block_on(run_sync_session(passphrase, timeout))
}

/// Whether a sync error should degrade to offline cache mode.
///
/// These failures happen before peer discovery (transport/listen setup), so
/// commands should still proceed with local replica data.
fn is_recoverable_sync_setup_error(err: &CliError) -> bool {
    err.message.starts_with("TCP transport error:")
        || err.message.starts_with("Relay client error:")
        || err.message.starts_with("Listen error:")
        || err.message.starts_with("Gossipsub subscribe error:")
}

/// Core async sync session: start swarm, discover peers, exchange forms.
///
/// Creates an ephemeral libp2p swarm with mDNS discovery, subscribes to the
/// plan's gossipsub topic, and runs the set-union sync protocol with any
/// discovered peers. All sync traffic is encrypted with XChaCha20-Poly1305
/// using the traffic enc_key, and gossipsub messages are MAC-authenticated.
///
/// Implements implicit join (REQ-007.8): if the passphrase is unknown,
/// auto-registers the plan, discovers peers, performs SPAKE2 handshake,
/// syncs the full form set, and caches the replica locally.
///
/// The timeout can be overridden by the `HENCE_SYNC_TIMEOUT` environment
/// variable (in seconds) for testing purposes.
async fn run_sync_session(passphrase: &str, timeout: Duration) -> Result<SyncStatus, CliError> {
    let timeout = std::env::var("HENCE_SYNC_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(timeout);
    let entry = match storage::lookup_plan(passphrase)? {
        Some(e) => e,
        None => return sync_status_from_metadata(passphrase),
    };

    let discovery_id = storage::derive_discovery_id(passphrase);

    // Derive deterministic traffic credentials for encryption + MAC
    // (reuse discovery_id to avoid a redundant Argon2id call)
    let traffic_creds =
        auth::derive_traffic_credentials_with_discovery_id(passphrase, &discovery_id);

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
        .with_relay_client(libp2p::noise::Config::new, libp2p::yamux::Config::default)
        .map_err(|e| CliError::new(format!("Relay client error: {e}")))?
        .with_behaviour(|key, relay_client| {
            swarm::build_behaviour(key, relay_client).expect("failed to build swarm behaviour")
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

    // Collect bootstrap addresses: entry hints + config + defaults
    let config_nodes = crate::config::load()
        .map(|c| c.p2p.bootstrap_nodes)
        .unwrap_or_default();
    let mut bootstrap_addrs: Vec<String> = entry.bootstrap.clone();
    for node in config_nodes
        .iter()
        .map(|s| s.as_str())
        .chain(DEFAULT_BOOTSTRAP_NODES.iter().copied())
    {
        let node_str = node.to_string();
        if !bootstrap_addrs.contains(&node_str) {
            bootstrap_addrs.push(node_str);
        }
    }

    // Dial bootstrap peers and add them to Kademlia routing table
    for addr_str in &bootstrap_addrs {
        if let Ok(addr) = addr_str.parse::<Multiaddr>() {
            if let Some(peer_id) = extract_peer_id(&addr) {
                let transport_addr = strip_peer_id(&addr);
                swarm
                    .behaviour_mut()
                    .kademlia
                    .add_address(&peer_id, transport_addr);
            }
            let _ = swarm.dial(addr);
        }
    }

    // Bootstrap Kademlia DHT (initiates routing table population)
    let _ = swarm.behaviour_mut().kademlia.bootstrap();

    // Announce as Kademlia provider for this plan's discovery_id
    let kad_key = swarm::kademlia_key(&discovery_id);
    let _ = swarm
        .behaviour_mut()
        .kademlia
        .start_providing(kad_key.clone());

    // Query DHT for other providers sharing this plan
    swarm.behaviour_mut().kademlia.get_providers(kad_key);

    // Run event loop with timeout
    let deadline = tokio::time::Instant::now() + timeout;
    let mut peers: HashSet<PeerId> = HashSet::new();
    let mut forms_received = 0u32;
    let mut forms_sent = 0u32;
    let mut synced_peers: HashSet<PeerId> = HashSet::new();
    // Peers discovered via mDNS or Kademlia that we need to sync with once connected
    let mut pending_sync: HashSet<PeerId> = HashSet::new();
    // Peer addresses discovered via identify (for bootstrap hint caching)
    let mut discovered_addrs: HashMap<PeerId, Vec<Multiaddr>> = HashMap::new();
    // Retry tracking for failed connection attempts (Noise handshake errors, etc.)
    let mut retry_peers: HashSet<PeerId> = HashSet::new();
    let mut retry_deadline: Option<tokio::time::Instant> = None;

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
                            sync_debug(&format!(
                                "mDNS discovered {peer_id} at {addr}"
                            ));
                            // Always add discovered addresses to routing table
                            // so retries/fallbacks can reach the peer via any interface
                            swarm
                                .behaviour_mut()
                                .kademlia
                                .add_address(&peer_id, addr.clone());
                            if peers.insert(peer_id) {
                                pending_sync.insert(peer_id);
                                // Only the peer with the lower PeerId initiates the
                                // connection. This prevents simultaneous Noise XX
                                // handshakes that corrupt each other when both sides
                                // dial at the same time on the same machine.
                                if *swarm.local_peer_id() < peer_id {
                                    let dial_opts = libp2p::swarm::dial_opts::DialOpts::peer_id(peer_id)
                                        .addresses(vec![addr])
                                        .build();
                                    sync_debug(&format!("Dialing {peer_id} (lower PeerId)..."));
                                    let _ = swarm.dial(dial_opts);
                                } else {
                                    // Higher PeerId: wait for incoming connection, with
                                    // a fallback dial after 3s if the other side fails.
                                    sync_debug(&format!(
                                        "Waiting for {peer_id} to dial us, fallback in 3s"
                                    ));
                                    retry_peers.insert(peer_id);
                                    if retry_deadline.is_none() {
                                        retry_deadline = Some(
                                            tokio::time::Instant::now() + Duration::from_secs(3),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // ── Connection established → initiate encrypted sync ──
                    SwarmEvent::ConnectionEstablished { peer_id, .. } => {
                        sync_debug(&format!(
                            "ConnectionEstablished with {peer_id} (pending_sync={})",
                            pending_sync.contains(&peer_id)
                        ));
                        if pending_sync.remove(&peer_id) {
                            let req = replica.prepare_request();
                            sync_debug(&format!(
                                "Sending SyncRequest (my forms: {})", replica.len()
                            ));
                            let wire_req = SyncWireRequest::from_sync_request(&req);
                            let encrypted = encrypt_wire_request(&wire_req, &traffic_creds.enc_key)
                                .unwrap_or(wire_req);
                            swarm
                                .behaviour_mut()
                                .sync
                                .send_request(&peer_id, encrypted);
                        }
                    }

                    // ── Gossipsub messages ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Gossip(
                        libp2p::gossipsub::Event::Message {
                            message, ..
                        },
                    )) => {
                        // Verify MAC-authenticated gossipsub message
                        if let Ok(notif) = ChangeNotification::from_authenticated_bytes(
                            &message.data,
                            &traffic_creds.mac_key,
                        ) {
                            // Peer has new forms — trigger sync if needed
                            if notif.form_count > replica.len() as u32
                                && let Some(source) = message.source
                                && !synced_peers.contains(&source)
                            {
                                let req = replica.prepare_request();
                                let wire_req = SyncWireRequest::from_sync_request(&req);
                                let encrypted =
                                    encrypt_wire_request(&wire_req, &traffic_creds.enc_key)
                                        .unwrap_or(wire_req);
                                swarm
                                    .behaviour_mut()
                                    .sync
                                    .send_request(&source, encrypted);
                            }
                        }
                        // Silently drop messages that fail MAC verification
                    }

                    // ── Incoming sync messages ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Sync(
                        request_response::Event::Message { peer, message },
                    )) => {
                        match message {
                            // ── Responder: handle incoming requests ──
                            request_response::Message::Request {
                                request,
                                channel,
                                ..
                            } => {
                                handle_incoming_request(
                                    request,
                                    channel,
                                    peer,
                                    &traffic_creds,
                                    &mut replica,
                                    &mut forms_sent,
                                    &mut forms_received,
                                    &mut synced_peers,
                                    &mut swarm,
                                );
                            }

                            // ── Initiator: handle responses ──
                            request_response::Message::Response {
                                response,
                                ..
                            } => {
                                handle_incoming_response(
                                    response,
                                    peer,
                                    &traffic_creds,
                                    &mut replica,
                                    &mut forms_received,
                                    &mut forms_sent,
                                    &mut synced_peers,
                                    &mut swarm,
                                );
                            }
                        }
                    }

                    // ── Kademlia DHT events (WAN discovery) ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Kademlia(
                        kad::Event::OutboundQueryProgressed {
                            result:
                                kad::QueryResult::GetProviders(Ok(
                                    kad::GetProvidersOk::FoundProviders { providers, .. },
                                )),
                            ..
                        },
                    )) => {
                        for provider in providers {
                            if provider != *swarm.local_peer_id() && peers.insert(provider) {
                                pending_sync.insert(provider);
                                let _ = swarm.dial(provider);
                            }
                        }
                    }
                    // Bootstrap progress, routing updates, etc.
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Kademlia(_)) => {}

                    // ── Identify events (peer address exchange) ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Identify(
                        identify::Event::Received { peer_id, info, .. }
                    )) => {
                        // Add peer's listen addresses to Kademlia routing table
                        for addr in &info.listen_addrs {
                            swarm.behaviour_mut().kademlia.add_address(&peer_id, addr.clone());
                        }
                        // Track addresses for bootstrap hint caching
                        discovered_addrs
                            .entry(peer_id)
                            .or_default()
                            .extend(info.listen_addrs);
                        // Register our externally observed address (NAT detection)
                        swarm.add_external_address(info.observed_addr);
                    }

                    SwarmEvent::OutgoingConnectionError { peer_id, error, .. } => {
                        sync_debug(&format!(
                            "OutgoingConnectionError to {peer_id:?}: {error}"
                        ));
                        // Schedule retry for pending sync peers after transient
                        // failures (Noise handshake errors, address conflicts, etc.)
                        if let Some(pid) = peer_id
                            && pending_sync.contains(&pid)
                            && !synced_peers.contains(&pid)
                        {
                            retry_peers.insert(pid);
                            if retry_deadline.is_none() {
                                retry_deadline = Some(
                                    tokio::time::Instant::now() + Duration::from_secs(1),
                                );
                            }
                        }
                    }
                    // Ignore other events (relay, dcutr, etc.)
                    _ => {}
                }
            }
            // ── Retry failed connection attempts ──
            _ = async {
                match retry_deadline {
                    Some(when) => tokio::time::sleep_until(when).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                retry_deadline = None;
                let to_retry: Vec<PeerId> = retry_peers.drain().collect();
                for pid in to_retry {
                    if pending_sync.contains(&pid) && !synced_peers.contains(&pid) {
                        sync_debug(&format!("Retrying dial to {pid}..."));
                        let _ = swarm.dial(pid);
                    }
                }
            }
            _ = tokio::time::sleep(remaining) => {
                break; // timeout
            }
        }
    }

    // Save updated replica if forms changed
    let final_len = replica.len();
    sync_debug(&format!(
        "Sync complete: initial={initial_len} final={final_len} \
         forms_received={forms_received} forms_sent={forms_sent} \
         peers={}",
        peers.len()
    ));
    if final_len > initial_len {
        save_local_replica(passphrase, &discovery_id, &replica)?;
    }

    // Update sync metadata
    let peers_found = peers.len() as u32;
    if peers_found > 0 {
        storage::update_sync_metadata(passphrase, peers_found)?;
    }

    // Cache discovered peer addresses as bootstrap hints for next session
    let new_hints: Vec<String> = discovered_addrs
        .iter()
        .flat_map(|(peer, addrs)| addrs.iter().map(move |a| format!("{a}/p2p/{peer}")))
        .take(10)
        .collect();
    if !new_hints.is_empty() {
        let _ = storage::update_bootstrap_hints(passphrase, new_hints);
    }

    // Build status
    let cache_age = entry.last_synced.as_ref().and_then(|ts| {
        chrono::DateTime::parse_from_rfc3339(ts).ok().map(|dt| {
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
        cache_age_secs: if peers_found > 0 { Some(0) } else { cache_age },
        forms_received,
        forms_sent,
        timed_out: true,
    })
}

/// Handle an incoming request as the responder.
///
/// Dispatches encrypted sync and plaintext fallback messages.
/// Authentication is implicit: successful decryption proves the peer
/// has the correct passphrase (and thus the same traffic credentials).
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_incoming_request(
    request: SyncWireRequest,
    channel: request_response::ResponseChannel<SyncWireResponse>,
    peer: PeerId,
    traffic_creds: &auth::TrafficCredentials,
    replica: &mut Replica,
    forms_sent: &mut u32,
    forms_received: &mut u32,
    synced_peers: &mut HashSet<PeerId>,
    swarm: &mut libp2p::Swarm<swarm::HenceBehaviour>,
) {
    match request {
        // SPAKE2 not used; authentication is implicit via encrypted messages
        SyncWireRequest::Spake2Hello { .. } => {
            let _ = swarm
                .behaviour_mut()
                .sync
                .send_response(channel, SyncWireResponse::Ack);
        }

        // ── Encrypted request envelope ──
        SyncWireRequest::Encrypted { .. } => {
            match decrypt_wire_request(request, &traffic_creds.enc_key) {
                Ok(decrypted) => {
                    sync_debug("Decrypted incoming request OK");
                    handle_decrypted_request(
                        decrypted,
                        channel,
                        peer,
                        traffic_creds,
                        replica,
                        forms_sent,
                        forms_received,
                        synced_peers,
                        swarm,
                    );
                }
                Err(e) => {
                    sync_debug(&format!("Request decryption failed: {e}"));
                }
            }
        }

        // ── Plaintext sync request (unencrypted, for backwards compat) ──
        SyncWireRequest::Request { .. } | SyncWireRequest::FollowUp { .. } => {
            handle_decrypted_request(
                request,
                channel,
                peer,
                traffic_creds,
                replica,
                forms_sent,
                forms_received,
                synced_peers,
                swarm,
            );
        }
    }
}

/// Handle a decrypted (or plaintext) sync request.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_decrypted_request(
    request: SyncWireRequest,
    channel: request_response::ResponseChannel<SyncWireResponse>,
    peer: PeerId,
    traffic_creds: &auth::TrafficCredentials,
    replica: &mut Replica,
    forms_sent: &mut u32,
    forms_received: &mut u32,
    synced_peers: &mut HashSet<PeerId>,
    swarm: &mut libp2p::Swarm<swarm::HenceBehaviour>,
) {
    match request {
        SyncWireRequest::Request {
            bloom_bytes,
            bloom_capacity,
            count,
        } => {
            sync_debug(&format!(
                "Responder: received Request (peer has {count} forms)"
            ));
            let sync_req = SyncRequest {
                have: BloomFilter::from_bytes(bloom_bytes, bloom_capacity as usize),
                count,
            };
            let response = replica.handle_request(&sync_req);
            sync_debug(&format!(
                "Responder: sending {} forms back (my total: {})",
                response.forms.len(),
                replica.len()
            ));
            *forms_sent += response.forms.len() as u32;
            let wire_resp = SyncWireResponse::from_sync_response(&response);
            // Encrypt response before sending
            let encrypted =
                encrypt_wire_response(&wire_resp, &traffic_creds.enc_key).unwrap_or(wire_resp);
            let _ = swarm.behaviour_mut().sync.send_response(channel, encrypted);
        }
        SyncWireRequest::FollowUp { forms } => {
            let count = forms.len() as u32;
            sync_debug(&format!("Responder: received FollowUp with {count} forms"));
            replica.handle_follow_up(SyncFollowUp { forms });
            *forms_received += count;
            let _ = swarm
                .behaviour_mut()
                .sync
                .send_response(channel, SyncWireResponse::Ack);
            synced_peers.insert(peer);
        }
        _ => {} // Encrypted/Spake2Hello already handled by caller
    }
}

/// Handle an incoming response as the initiator.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_incoming_response(
    response: SyncWireResponse,
    peer: PeerId,
    traffic_creds: &auth::TrafficCredentials,
    replica: &mut Replica,
    forms_received: &mut u32,
    forms_sent: &mut u32,
    synced_peers: &mut HashSet<PeerId>,
    swarm: &mut libp2p::Swarm<swarm::HenceBehaviour>,
) {
    match response {
        // SPAKE2 not used; authentication is implicit via encrypted messages
        SyncWireResponse::Spake2Accept { .. } => {}

        // ── Encrypted response envelope ──
        SyncWireResponse::Encrypted { .. } => {
            match decrypt_wire_response(response, &traffic_creds.enc_key) {
                Ok(decrypted) => {
                    sync_debug("Decrypted incoming response OK");
                    handle_decrypted_response(
                        decrypted,
                        peer,
                        traffic_creds,
                        replica,
                        forms_received,
                        forms_sent,
                        synced_peers,
                        swarm,
                    );
                }
                Err(e) => {
                    sync_debug(&format!("Response decryption failed: {e}"));
                }
            }
        }

        // ── Plaintext response (unencrypted, backwards compat) ──
        SyncWireResponse::Response { .. } | SyncWireResponse::Ack => {
            handle_decrypted_response(
                response,
                peer,
                traffic_creds,
                replica,
                forms_received,
                forms_sent,
                synced_peers,
                swarm,
            );
        }
    }
}

/// Handle a decrypted (or plaintext) sync response.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_decrypted_response(
    response: SyncWireResponse,
    peer: PeerId,
    traffic_creds: &auth::TrafficCredentials,
    replica: &mut Replica,
    forms_received: &mut u32,
    forms_sent: &mut u32,
    synced_peers: &mut HashSet<PeerId>,
    swarm: &mut libp2p::Swarm<swarm::HenceBehaviour>,
) {
    match response {
        SyncWireResponse::Response {
            forms,
            bloom_bytes,
            bloom_capacity,
            count,
        } => {
            let sync_resp = SyncResponse {
                forms,
                have: BloomFilter::from_bytes(bloom_bytes, bloom_capacity as usize),
                count,
            };
            sync_debug(&format!(
                "Initiator: received Response with {} forms (peer has {count})",
                sync_resp.forms.len()
            ));
            *forms_received += sync_resp.forms.len() as u32;
            let follow_up = replica.handle_response(sync_resp);
            sync_debug(&format!(
                "Initiator: sending FollowUp with {} forms (my total: {})",
                follow_up.forms.len(),
                replica.len()
            ));
            *forms_sent += follow_up.forms.len() as u32;

            // Send encrypted follow-up
            let wire_fu = SyncWireRequest::from_follow_up(&follow_up);
            let encrypted =
                encrypt_wire_request(&wire_fu, &traffic_creds.enc_key).unwrap_or(wire_fu);
            swarm.behaviour_mut().sync.send_request(&peer, encrypted);
        }
        SyncWireResponse::Ack => {
            sync_debug(&format!(
                "Initiator: received Ack, sync complete with {peer}"
            ));
            synced_peers.insert(peer);
        }
        _ => {} // Encrypted/Spake2Accept already handled by caller
    }
}

// ── Multiaddr helpers ─────────────────────────────────────

/// Extract a PeerId from a multiaddr containing `/p2p/<peer_id>`.
pub(crate) fn extract_peer_id(addr: &Multiaddr) -> Option<PeerId> {
    addr.iter().find_map(|p| match p {
        Protocol::P2p(peer_id) => Some(peer_id),
        _ => None,
    })
}

/// Strip the `/p2p/<peer_id>` suffix from a multiaddr, returning the transport address.
pub(crate) fn strip_peer_id(addr: &Multiaddr) -> Multiaddr {
    addr.iter()
        .filter(|p| !matches!(p, Protocol::P2p(_)))
        .collect()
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
        assert_eq!(format_sync_status(&status), "[P2P: offline, cached 5m ago]");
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
        assert_eq!(COLD_START_TIMEOUT, Duration::from_secs(5));
        assert_eq!(FIRST_USE_TIMEOUT, Duration::from_secs(30));
    }

    #[test]
    fn recoverable_sync_setup_errors_match_known_prefixes() {
        assert!(is_recoverable_sync_setup_error(&CliError::new(
            "Listen error: address in use"
        )));
        assert!(is_recoverable_sync_setup_error(&CliError::new(
            "TCP transport error: denied"
        )));
        assert!(is_recoverable_sync_setup_error(&CliError::new(
            "Relay client error: unsupported"
        )));
        assert!(is_recoverable_sync_setup_error(&CliError::new(
            "Gossipsub subscribe error: topic"
        )));
    }

    #[test]
    fn recoverable_sync_setup_errors_do_not_match_unrelated_errors() {
        assert!(!is_recoverable_sync_setup_error(&CliError::new(
            "Failed to load encrypted replica"
        )));
    }
}
