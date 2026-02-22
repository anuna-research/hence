// SPDX-License-Identifier: AGPL-3.0-or-later

//! `hence forget {passphrase}` — remove local replica and cached credentials for a P2P plan.

use crate::error::CliError;
use crate::storage;

pub fn run(passphrase: &str) -> Result<(), CliError> {
    // Check if the plan exists before forgetting
    let entry = storage::lookup_plan(passphrase)?;
    if entry.is_none() {
        return Err(CliError::validation(format!(
            "No P2P plan found for passphrase: {passphrase}"
        )));
    }

    storage::forget_plan(passphrase)?;
    eprintln!("Forgot P2P plan: {passphrase}");
    Ok(())
}
