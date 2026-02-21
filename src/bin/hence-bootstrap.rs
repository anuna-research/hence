// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Minimal stateless bootstrap node for hence Kademlia DHT.
//!
//! Runs a Kademlia DHT node + relay server that holds no plan data.
//! Peers connect to this node to discover each other via provider records.

use std::time::Duration;

use futures::StreamExt;
use libp2p::swarm::NetworkBehaviour;
use libp2p::{Multiaddr, StreamProtocol, SwarmBuilder, identify, kad, noise, relay, tcp, yamux};

#[derive(NetworkBehaviour)]
struct BootstrapBehaviour {
    kademlia: kad::Behaviour<kad::store::MemoryStore>,
    identify: identify::Behaviour,
    relay: relay::Behaviour,
}

#[tokio::main]
async fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(4001);

    let mut swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )
        .unwrap()
        .with_behaviour(|key| {
            let peer_id = key.public().to_peer_id();
            let store = kad::store::MemoryStore::new(peer_id);
            let mut kad_config = kad::Config::new(StreamProtocol::new("/hence/kad/1.0.0"));
            kad_config.set_query_timeout(Duration::from_secs(30));
            let mut kademlia = kad::Behaviour::with_config(peer_id, store, kad_config);
            kademlia.set_mode(Some(kad::Mode::Server));
            let identify = identify::Behaviour::new(
                identify::Config::new("/hence/1.0.0".to_string(), key.public())
                    .with_agent_version("hence-bootstrap/0.1.0".to_string()),
            );
            let relay = relay::Behaviour::new(peer_id, relay::Config::default());
            BootstrapBehaviour {
                kademlia,
                identify,
                relay,
            }
        })
        .unwrap()
        .build();

    let addr: Multiaddr = format!("/ip4/0.0.0.0/tcp/{port}").parse().unwrap();
    swarm.listen_on(addr).unwrap();
    eprintln!("hence-bootstrap PeerId: {}", swarm.local_peer_id());

    loop {
        if let libp2p::swarm::SwarmEvent::NewListenAddr { address, .. } =
            swarm.select_next_some().await
        {
            eprintln!("Listening on {address}/p2p/{}", swarm.local_peer_id());
        }
    }
}
