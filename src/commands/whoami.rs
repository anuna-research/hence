// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::identity;

pub fn run(json: bool) -> Result<(), CliError> {
    let signing_key = identity::load_or_create_identity()?;
    let pub_id = identity::public_key_id(&signing_key);
    // Truncate to 8 chars and add ed25519: prefix to match Racket format
    let short_id = &pub_id[..pub_id.len().min(8)];
    let display_id = format!("ed25519:{short_id}");

    // Role identities — distinct signing identities for auditability (not access control).
    let supervisor = identity::supervisor_id(&signing_key);
    let agent = identity::agent_id(&signing_key);
    let evaluator = identity::evaluator_id(&signing_key);

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "publicKey": display_id,
                "supervisor": supervisor,
                "agent": agent,
                "evaluator": evaluator,
            }))?
        );
    } else {
        println!("{display_id}");
        println!("  supervisor: {supervisor}");
        println!("  agent:      {agent}");
        println!("  evaluator:  {evaluator}");
    }
    Ok(())
}
