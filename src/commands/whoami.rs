// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::identity;

pub fn run(json: bool) -> Result<(), CliError> {
    let signing_key = identity::load_or_create_identity()?;
    let pub_id = identity::public_key_id(&signing_key);
    let short_id = &pub_id[..pub_id.len().min(8)];
    let display_id = format!("ed25519:{short_id}");
    let peer_id = identity::peer_id(&signing_key)?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "publicKey": display_id,
                "peerId": peer_id.to_string(),
            }))?
        );
    } else {
        println!("{display_id}");
        println!("PeerId: {peer_id}");
    }
    Ok(())
}
