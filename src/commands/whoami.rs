// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::identity;

pub fn run(json: bool) -> Result<(), CliError> {
    let signing_key = identity::load_or_create_identity()?;
    let pub_id = identity::public_key_id(&signing_key);

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "publicKey": pub_id
            }))?
        );
    } else {
        println!("{pub_id}");
    }
    Ok(())
}
