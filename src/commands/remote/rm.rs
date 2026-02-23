// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

use super::client;

pub fn run(url: &str, dry_run: bool) -> Result<(), CliError> {
    let token = client::extract_token(url)
        .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;

    // Try to find admin token — the URL might be read/append, we need admin
    let admin_token = client::find_admin_token(&token)?.unwrap_or_else(|| token.clone());

    // Find matching plan ID in local storage
    let plans = client::load_plans()?;
    let plan_id = plans.as_object().and_then(|obj| {
        obj.iter()
            .find(|(_id, caps)| {
                caps["admin"].as_str() == Some(&token)
                    || caps["append"].as_str() == Some(&token)
                    || caps["read"].as_str() == Some(&token)
            })
            .map(|(id, _)| id.clone())
    });

    if dry_run {
        eprintln!("--- DRY RUN ---");
        eprintln!("Action:    archive remote plan");
        eprintln!("URL:       {url}");
        eprintln!("Token:     {admin_token}");
        if let Some(ref id) = plan_id {
            eprintln!("Plan ID:   {id}");
            eprintln!("Local:     remove stored capabilities");
        } else {
            eprintln!("Local:     no matching capabilities found");
        }
        eprintln!("--- END DRY RUN ---");
        return Ok(());
    }

    // Archive the plan
    client::archive_plan(&admin_token)?;

    // Remove from local storage
    if let Some(id) = plan_id {
        client::remove_capabilities(&id)?;
    }

    eprintln!("Archived");
    Ok(())
}
