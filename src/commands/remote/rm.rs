// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

use super::client;

pub fn run(url: &str) -> Result<(), CliError> {
    let token = client::extract_token(url)
        .ok_or_else(|| CliError::new(format!("Invalid hence.run URL: {url}")))?;

    // Try to find admin token — the URL might be read/append, we need admin
    let admin_token = client::find_admin_token(&token)?
        .unwrap_or_else(|| token.clone());

    // Archive the plan
    client::archive_plan(&admin_token)?;

    // Remove from local storage
    let plans = client::load_plans()?;
    if let Some(obj) = plans.as_object() {
        for (id, caps) in obj {
            if caps["admin"].as_str() == Some(&token)
                || caps["append"].as_str() == Some(&token)
                || caps["read"].as_str() == Some(&token)
            {
                client::remove_capabilities(id)?;
                break;
            }
        }
    }

    println!("Archived");
    Ok(())
}
