// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::identity;

/// Display identity information (REQ-006.1).
///
/// Shows supervisor, agent, and evaluator identity:
/// - Supervisor identity: `supervisor:{ed25519-pubkey-prefix}` — used for lifecycle claims
/// - Agent identity: `agent:{ed25519-pubkey-prefix}` or explicit `HENCE_AGENT` name —
///   used for worktree commits and manual plan mutations
/// - Evaluator identity: `evaluator:{ed25519-pubkey-prefix}` — used for assessment claims
/// - PeerId: libp2p peer identity for P2P networking
///
/// When running inside a spawn context (`HENCE_AGENT` is set), the agent identity
/// may differ from the supervisor identity (e.g., when the agent is a named provider).
pub fn run(json: bool) -> Result<(), CliError> {
    let signing_key = identity::load_or_create_identity()?;
    let pub_id = identity::public_key_id(&signing_key);
    let short_id = &pub_id[..pub_id.len().min(8)];
    let supervisor_id = format!("supervisor:ed25519:{short_id}");
    let peer_id = identity::peer_id(&signing_key)?;

    // Detect agent identity: if HENCE_AGENT is set (spawn context), use it;
    // otherwise derive from the same Ed25519 keypair.
    let agent_env = std::env::var("HENCE_AGENT").ok();
    let agent_id = match &agent_env {
        Some(name) => format!("agent:{name}"),
        None => format!("agent:ed25519:{short_id}"),
    };

    // Evaluator identity: separate Ed25519 keypair for result assessment claims.
    let evaluator_key = identity::load_or_create_evaluator_identity()?;
    let eval_pub_id = identity::public_key_id(&evaluator_key);
    let eval_short_id = &eval_pub_id[..eval_pub_id.len().min(8)];
    let evaluator_id = format!("evaluator:ed25519:{eval_short_id}");

    if json {
        let mut obj = serde_json::json!({
            "supervisorId": supervisor_id,
            "agentId": agent_id,
            "evaluatorId": evaluator_id,
            "peerId": peer_id.to_string(),
        });
        // Include the raw public key for backwards compatibility
        obj["publicKey"] = serde_json::Value::String(format!("ed25519:{short_id}"));
        println!("{}", serde_json::to_string_pretty(&obj)?);
    } else {
        println!("{supervisor_id}");
        println!("{agent_id}");
        println!("{evaluator_id}");
        println!("PeerId: {peer_id}");
    }
    Ok(())
}
