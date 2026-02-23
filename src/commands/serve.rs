// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Persistent P2P sync daemon for all registered plans.
//!
//! Unlike ephemeral per-command sync sessions (which live 2-30s), `hence serve`
//! keeps a single swarm alive permanently, serving all P2P plans. This enables
//! cross-machine sync: Machine 1 runs `hence serve`, Machine 2 runs
//! `hence board <passphrase>` and discovers the daemon via mDNS or Kademlia.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use futures::StreamExt;
use libp2p::gossipsub::TopicHash;
use libp2p::request_response::{self, OutboundRequestId};
use libp2p::swarm::SwarmEvent;
use libp2p::{Multiaddr, PeerId, identify, kad};

use crate::auth;
use crate::error::CliError;
#[allow(unused_imports)]
use crate::status;
use crate::p2p;
use crate::storage;
use crate::swarm::{
    self, ChangeNotification, HenceBehaviourEvent, SyncWireRequest, SyncWireResponse,
    decrypt_wire_request, encrypt_wire_request,
};
use crate::sync::Replica;

// ── Per-plan state ───────────────────────────────────────

struct PlanState {
    passphrase: String,
    discovery_id: [u8; 32],
    traffic_creds: auth::TrafficCredentials,
    replica: Replica,
    dirty: bool,
    last_saved_len: usize,
    forms_received: u32,
    forms_sent: u32,
    synced_peers: HashSet<PeerId>,
}

// ── Entry point ──────────────────────────────────────────

pub fn run(listen: &str) -> Result<(), CliError> {
    let rt = tokio::runtime::Runtime::new()
        .map_err(|e| CliError::new(format!("Failed to create async runtime: {e}")))?;
    rt.block_on(run_serve(listen))
}

async fn run_serve(listen: &str) -> Result<(), CliError> {
    // 1. Load all registered P2P plans
    let plans_map = storage::load_p2p_plans()?;
    if plans_map.is_empty() {
        return Err(CliError::new(
            "No P2P plans registered.\n\
             Create one with: hence cp <file> --p2p\n\
             Or join one with: hence board <passphrase>",
        ));
    }

    // 2. Initialize per-plan state
    let mut plan_states: HashMap<String, PlanState> = HashMap::new();
    // Topic hash → passphrase for gossipsub routing
    let mut topic_to_passphrase: HashMap<TopicHash, String> = HashMap::new();
    // OutboundRequestId → passphrase for response routing
    let mut request_to_passphrase: HashMap<OutboundRequestId, String> = HashMap::new();

    status!("hence serve: loading {} plan(s)...", plans_map.len());

    for passphrase in plans_map.keys() {
        let discovery_id = storage::derive_discovery_id(passphrase);
        let traffic_creds =
            auth::derive_traffic_credentials_with_discovery_id(passphrase, &discovery_id);
        let replica = p2p::load_local_replica(passphrase)?;
        let initial_len = replica.len();

        status!(
            "  {} ({} forms)",
            mask_passphrase(passphrase),
            initial_len,
        );

        let topic = swarm::plan_topic(&discovery_id);
        topic_to_passphrase.insert(topic.hash(), passphrase.clone());

        plan_states.insert(
            passphrase.clone(),
            PlanState {
                passphrase: passphrase.clone(),
                discovery_id,
                traffic_creds,
                replica,
                dirty: false,
                last_saved_len: initial_len,
                forms_received: 0,
                forms_sent: 0,
                synced_peers: HashSet::new(),
            },
        );
    }

    // 3. Build swarm
    let signing_key = crate::identity::load_or_create_identity()?;
    let keypair = crate::identity::to_libp2p_keypair(&signing_key)?;
    let local_peer_id = keypair.public().to_peer_id();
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

    // 4. Listen on fixed address
    let listen_addr: Multiaddr = listen
        .parse()
        .map_err(|e| CliError::new(format!("Invalid listen address '{listen}': {e}")))?;
    swarm
        .listen_on(listen_addr.clone())
        .map_err(|e| CliError::new(format!("Listen error: {e}")))?;

    // 5. Subscribe to gossipsub topics + start providing for each plan
    let mut all_bootstrap_addrs: Vec<String> = Vec::new();

    for (passphrase, state) in &plan_states {
        let topic = swarm::plan_topic(&state.discovery_id);
        swarm
            .behaviour_mut()
            .gossip
            .subscribe(&topic)
            .map_err(|e| CliError::new(format!("Gossipsub subscribe error: {e}")))?;

        let kad_key = swarm::kademlia_key(&state.discovery_id);
        let _ = swarm
            .behaviour_mut()
            .kademlia
            .start_providing(kad_key.clone());
        swarm.behaviour_mut().kademlia.get_providers(kad_key);

        // Collect bootstrap hints from each plan
        if let Some(entry) = plans_map.get(passphrase) {
            for hint in &entry.bootstrap {
                if !all_bootstrap_addrs.contains(hint) {
                    all_bootstrap_addrs.push(hint.clone());
                }
            }
        }
    }

    // Add config + default bootstrap nodes
    let config_nodes = crate::config::load()
        .map(|c| c.p2p.bootstrap_nodes)
        .unwrap_or_default();
    for node in config_nodes
        .iter()
        .map(|s| s.as_str())
        .chain(p2p::DEFAULT_BOOTSTRAP_NODES.iter().copied())
    {
        let node_str = node.to_string();
        if !all_bootstrap_addrs.contains(&node_str) {
            all_bootstrap_addrs.push(node_str);
        }
    }

    // 6. Dial bootstrap peers
    for addr_str in &all_bootstrap_addrs {
        if let Ok(addr) = addr_str.parse::<Multiaddr>() {
            if let Some(peer_id) = p2p::extract_peer_id(&addr) {
                let transport_addr = p2p::strip_peer_id(&addr);
                swarm
                    .behaviour_mut()
                    .kademlia
                    .add_address(&peer_id, transport_addr);
            }
            let _ = swarm.dial(addr);
        }
    }

    let _ = swarm.behaviour_mut().kademlia.bootstrap();

    status!("hence serve: listening on {listen}");
    status!("hence serve: peer ID {local_peer_id}");
    status!("hence serve: press Ctrl+C to stop");

    // ── Event loop ───────────────────────────────────────

    let mut peers: HashSet<PeerId> = HashSet::new();
    let mut pending_sync: HashSet<PeerId> = HashSet::new();
    let mut discovered_addrs: HashMap<PeerId, Vec<Multiaddr>> = HashMap::new();
    let mut save_interval = tokio::time::interval(Duration::from_secs(30));
    save_interval.tick().await; // consume first immediate tick

    loop {
        tokio::select! {
            event = swarm.select_next_some() => {
                match event {
                    // ── mDNS peer discovery ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Mdns(
                        libp2p::mdns::Event::Discovered(list),
                    )) => {
                        for (peer_id, addr) in list {
                            p2p::sync_debug(&format!(
                                "serve: mDNS discovered {peer_id} at {addr}"
                            ));
                            swarm
                                .behaviour_mut()
                                .kademlia
                                .add_address(&peer_id, addr.clone());
                            if peers.insert(peer_id) {
                                pending_sync.insert(peer_id);
                                if local_peer_id < peer_id {
                                    let dial_opts = libp2p::swarm::dial_opts::DialOpts::peer_id(peer_id)
                                        .addresses(vec![addr])
                                        .build();
                                    let _ = swarm.dial(dial_opts);
                                }
                            }
                        }
                    }

                    // ── Connection established → sync all plans ──
                    SwarmEvent::ConnectionEstablished { peer_id, .. } => {
                        if pending_sync.remove(&peer_id) {
                            p2p::sync_debug(&format!(
                                "serve: ConnectionEstablished with {peer_id}, syncing all plans"
                            ));
                            // Send sync requests for ALL plans
                            for state in plan_states.values() {
                                let req = state.replica.prepare_request();
                                let wire_req = SyncWireRequest::from_sync_request(&req);
                                let encrypted =
                                    encrypt_wire_request(&wire_req, &state.traffic_creds.enc_key)
                                        .unwrap_or(wire_req);
                                let req_id = swarm
                                    .behaviour_mut()
                                    .sync
                                    .send_request(&peer_id, encrypted);
                                request_to_passphrase
                                    .insert(req_id, state.passphrase.clone());
                            }
                        }
                    }

                    // ── Gossipsub messages ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Gossip(
                        libp2p::gossipsub::Event::Message {
                            message, ..
                        },
                    )) => {
                        // Route by topic hash
                        if let Some(passphrase) = topic_to_passphrase.get(&message.topic)
                            && let Some(state) = plan_states.get_mut(passphrase)
                            && let Ok(notif) = ChangeNotification::from_authenticated_bytes(
                                &message.data,
                                &state.traffic_creds.mac_key,
                            )
                            && notif.form_count > state.replica.len() as u32
                            && let Some(source) = message.source
                            && !state.synced_peers.contains(&source)
                        {
                            let req = state.replica.prepare_request();
                            let wire_req = SyncWireRequest::from_sync_request(&req);
                            let encrypted =
                                encrypt_wire_request(&wire_req, &state.traffic_creds.enc_key)
                                    .unwrap_or(wire_req);
                            let req_id = swarm
                                .behaviour_mut()
                                .sync
                                .send_request(&source, encrypted);
                            request_to_passphrase
                                .insert(req_id, state.passphrase.clone());
                        }
                    }

                    // ── Incoming sync messages ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Sync(
                        request_response::Event::Message { peer, message },
                    )) => {
                        match message {
                            // ── Responder: trial-decrypt with each plan ──
                            request_response::Message::Request {
                                request,
                                channel,
                                ..
                            } => {
                                handle_incoming_request_multi(
                                    request,
                                    channel,
                                    peer,
                                    &mut plan_states,
                                    &mut swarm,
                                );
                            }

                            // ── Initiator: route by OutboundRequestId ──
                            request_response::Message::Response {
                                request_id,
                                response,
                            } => {
                                if let Some(passphrase) =
                                    request_to_passphrase.remove(&request_id)
                                    && let Some(state) = plan_states.get_mut(&passphrase)
                                {
                                    let before = state.replica.len();
                                    p2p::handle_incoming_response(
                                        response,
                                        peer,
                                        &state.traffic_creds,
                                        &mut state.replica,
                                        &mut state.forms_received,
                                        &mut state.forms_sent,
                                        &mut state.synced_peers,
                                        &mut swarm,
                                    );
                                    if state.replica.len() > before {
                                        state.dirty = true;
                                        let form_diff = state.replica.len() - before;
                                        status!(
                                            "serve: +{form_diff} forms for {} (total: {})",
                                            mask_passphrase(&state.passphrase),
                                            state.replica.len(),
                                        );
                                        // Broadcast change notification
                                        let notif = ChangeNotification {
                                            form_count: state.replica.len() as u32,
                                        };
                                        let topic = swarm::plan_topic(&state.discovery_id);
                                        let _ = swarm.behaviour_mut().gossip.publish(
                                            topic,
                                            notif.to_authenticated_bytes(&state.traffic_creds.mac_key),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // ── Kademlia providers ──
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
                            if provider != local_peer_id && peers.insert(provider) {
                                pending_sync.insert(provider);
                                let _ = swarm.dial(provider);
                            }
                        }
                    }
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Kademlia(_)) => {}

                    // ── Identify ──
                    SwarmEvent::Behaviour(HenceBehaviourEvent::Identify(
                        identify::Event::Received { peer_id, info, .. }
                    )) => {
                        for addr in &info.listen_addrs {
                            swarm.behaviour_mut().kademlia.add_address(&peer_id, addr.clone());
                        }
                        discovered_addrs
                            .entry(peer_id)
                            .or_default()
                            .extend(info.listen_addrs);
                        swarm.add_external_address(info.observed_addr);
                    }

                    SwarmEvent::OutgoingConnectionError { peer_id, error, .. } => {
                        p2p::sync_debug(&format!(
                            "serve: OutgoingConnectionError to {peer_id:?}: {error}"
                        ));
                    }

                    _ => {}
                }
            }

            // ── Periodic save (every 30s) ──
            _ = save_interval.tick() => {
                save_dirty_replicas(&mut plan_states)?;
            }

            // ── Ctrl+C ──
            _ = tokio::signal::ctrl_c() => {
                status!("\nserve: shutting down...");
                break;
            }
        }
    }

    // ── Graceful shutdown ────────────────────────────────

    // Save all dirty replicas
    save_dirty_replicas(&mut plan_states)?;

    // Update sync metadata and cache bootstrap hints
    for state in plan_states.values() {
        let peers_found = state.synced_peers.len() as u32;
        if peers_found > 0 {
            let _ = storage::update_sync_metadata(&state.passphrase, peers_found);
        }
    }

    // Cache discovered peer addresses as bootstrap hints
    let new_hints: Vec<String> = discovered_addrs
        .iter()
        .flat_map(|(peer, addrs)| addrs.iter().map(move |a| format!("{a}/p2p/{peer}")))
        .take(10)
        .collect();
    if !new_hints.is_empty() {
        for state in plan_states.values() {
            let _ = storage::update_bootstrap_hints(&state.passphrase, new_hints.clone());
        }
    }

    // Print summary
    for state in plan_states.values() {
        if state.forms_received > 0 || state.forms_sent > 0 {
            status!(
                "  {}: received={}, sent={}, total={}",
                mask_passphrase(&state.passphrase),
                state.forms_received,
                state.forms_sent,
                state.replica.len(),
            );
        }
    }

    status!("serve: stopped.");
    // Exit with 130 (128 + SIGINT) to signal that we were interrupted.
    Err(crate::error::CliError::silent(
        crate::error::EXIT_SIGNAL_BASE + 2, // SIGINT = 2
    ))
}

// ── Multi-plan request handling ──────────────────────────

/// Handle an incoming request by trial-decrypting with each plan's key.
///
/// For encrypted requests, tries each plan's enc_key until decryption succeeds.
/// AEAD (XChaCha20-Poly1305) fails fast on wrong keys, so this is efficient
/// for a small number of plans (<20).
fn handle_incoming_request_multi(
    request: SyncWireRequest,
    channel: request_response::ResponseChannel<SyncWireResponse>,
    peer: PeerId,
    plan_states: &mut HashMap<String, PlanState>,
    swarm: &mut libp2p::Swarm<swarm::HenceBehaviour>,
) {
    match &request {
        SyncWireRequest::Encrypted { nonce, ciphertext } => {
            // Trial-decrypt with each plan's enc_key
            for state in plan_states.values_mut() {
                if let Ok(decrypted) = decrypt_wire_request(
                    SyncWireRequest::Encrypted {
                        nonce: nonce.clone(),
                        ciphertext: ciphertext.clone(),
                    },
                    &state.traffic_creds.enc_key,
                ) {
                    p2p::sync_debug(&format!(
                        "serve: matched request to plan {}",
                        mask_passphrase(&state.passphrase)
                    ));
                    let before = state.replica.len();
                    p2p::handle_decrypted_request(
                        decrypted,
                        channel,
                        peer,
                        &state.traffic_creds,
                        &mut state.replica,
                        &mut state.forms_sent,
                        &mut state.forms_received,
                        &mut state.synced_peers,
                        swarm,
                    );
                    if state.replica.len() > before {
                        state.dirty = true;
                        let form_diff = state.replica.len() - before;
                        status!(
                            "serve: +{form_diff} forms for {} (total: {})",
                            mask_passphrase(&state.passphrase),
                            state.replica.len(),
                        );
                        // Broadcast change notification
                        let notif = ChangeNotification {
                            form_count: state.replica.len() as u32,
                        };
                        let topic = swarm::plan_topic(&state.discovery_id);
                        let _ = swarm.behaviour_mut().gossip.publish(
                            topic,
                            notif.to_authenticated_bytes(&state.traffic_creds.mac_key),
                        );
                    }
                    return;
                }
            }
            p2p::sync_debug("serve: no plan matched encrypted request (wrong passphrase?)");
            // Drop the request — cannot respond without knowing the plan
        }

        // Plaintext requests (SPAKE2 or legacy unencrypted)
        SyncWireRequest::Spake2Hello { .. } => {
            let _ = swarm
                .behaviour_mut()
                .sync
                .send_response(channel, SyncWireResponse::Ack);
        }

        SyncWireRequest::Request { .. } | SyncWireRequest::FollowUp { .. } => {
            // Plaintext — try each plan's replica (legacy compat)
            // In practice this shouldn't happen with modern clients
            p2p::sync_debug("serve: received plaintext sync request (legacy)");
            if let Some(state) = plan_states.values_mut().next() {
                p2p::handle_decrypted_request(
                    request,
                    channel,
                    peer,
                    &state.traffic_creds,
                    &mut state.replica,
                    &mut state.forms_sent,
                    &mut state.forms_received,
                    &mut state.synced_peers,
                    swarm,
                );
            }
        }
    }
}

// ── Helpers ──────────────────────────────────────────────

/// Save all dirty replicas to encrypted storage.
fn save_dirty_replicas(plan_states: &mut HashMap<String, PlanState>) -> Result<(), CliError> {
    for state in plan_states.values_mut() {
        if state.dirty && state.replica.len() > state.last_saved_len {
            p2p::save_local_replica(&state.passphrase, &state.discovery_id, &state.replica)?;
            state.last_saved_len = state.replica.len();
            state.dirty = false;
            p2p::sync_debug(&format!(
                "serve: saved {} ({} forms)",
                mask_passphrase(&state.passphrase),
                state.replica.len(),
            ));
        }
    }
    Ok(())
}

/// Mask a passphrase for logging: show first word, hide rest.
fn mask_passphrase(passphrase: &str) -> String {
    match passphrase.split('-').next() {
        Some(first) => format!("{first}-***"),
        None => "***".to_string(),
    }
}
