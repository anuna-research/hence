// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

use super::client;

pub fn run(verbose: bool) -> Result<(), CliError> {
    let plans = client::load_plans()?;
    let obj = plans.as_object().ok_or_else(|| CliError::new("Invalid plans.json format"))?;

    if obj.is_empty() {
        println!("No stored plans.");
        println!("Use 'hence new' to create a hosted plan.");
        return Ok(());
    }

    for (id, caps) in obj {
        if verbose {
            println!("{id}:");
            if let Some(admin) = caps["admin"].as_str() {
                println!("  admin:  https://hence.run/p/{admin}");
            }
            if let Some(append) = caps["append"].as_str() {
                println!("  append: https://hence.run/p/{append}");
            }
            if let Some(read) = caps["read"].as_str() {
                println!("  read:   https://hence.run/p/{read}");
            }
            if let Some(created) = caps["created"].as_str() {
                println!("  created: {created}");
            }
            println!();
        } else {
            let read = caps["read"].as_str().unwrap_or("?");
            println!("{id}  https://hence.run/p/{read}");
        }
    }

    Ok(())
}
