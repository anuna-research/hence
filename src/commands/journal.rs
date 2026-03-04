// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::lifecycle;
use crate::plan;

/// Escape a string value for embedding inside an SPL `(meta ...)` string literal.
/// Per CON-014.5: escape `\` → `\\`, `"` → `\"`, newline → `\n`.
fn escape_spl_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out
}

/// Validate a slug: must be non-empty and match `[a-z0-9-]+`.
fn validate_slug(value: &str, label: &str) -> Result<(), CliError> {
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(CliError::validation(format!(
            "--{label} must contain only lowercase letters, digits, and hyphens (got \"{value}\")"
        )));
    }
    Ok(())
}

/// Determine journal mode and return the primary fact name.
fn resolve_fact_name(
    exploration: Option<u32>,
    finding: Option<&str>,
    insight: Option<&str>,
    partial: Option<&str>,
) -> Result<String, CliError> {
    let modes: u8 = finding.is_some() as u8 + insight.is_some() as u8 + partial.is_some() as u8;
    if modes == 0 {
        return Err(CliError::validation(
            "Specify one of: --finding SLUG, --insight SLUG, or --partial SLUG",
        ));
    }
    if modes > 1 {
        return Err(CliError::validation(
            "--finding, --insight, and --partial are mutually exclusive",
        ));
    }

    if let Some(slug) = finding {
        validate_slug(slug, "finding")?;
        let n = exploration
            .ok_or_else(|| CliError::validation("--exploration N is required in finding mode"))?;
        Ok(format!("finding-e{n}-{slug}"))
    } else if let Some(slug) = insight {
        validate_slug(slug, "insight")?;
        if exploration.is_some() {
            return Err(CliError::validation(
                "--exploration is only used with --finding, not --insight",
            ));
        }
        Ok(format!("insight-{slug}"))
    } else {
        let slug = partial.unwrap();
        validate_slug(slug, "partial")?;
        if exploration.is_some() {
            return Err(CliError::validation(
                "--exploration is only used with --finding, not --partial",
            ));
        }
        Ok(format!("partial-{slug}"))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    file: &str,
    exploration: Option<u32>,
    finding: Option<&str>,
    insight: Option<&str>,
    partial: Option<&str>,
    description: &str,
    confidence: Option<&str>,
    approach: Option<&str>,
    builds_on: Option<&str>,
    supersedes: Option<&str>,
    defeat: Option<&str>,
    promising: bool,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let agent = lifecycle::require_agent(agent)?;
    let timestamp = lifecycle::iso_timestamp();

    let fact = resolve_fact_name(exploration, finding, insight, partial)?;

    // Validate slug-valued flags
    if let Some(a) = approach {
        validate_slug(a, "approach")?;
    }
    if let Some(b) = builds_on {
        validate_slug(b, "builds-on")?;
    }
    if let Some(s) = supersedes {
        validate_slug(s, "supersedes")?;
    }
    if let Some(d) = defeat {
        validate_slug(d, "defeat")?;
    }
    if promising && approach.is_none() {
        return Err(CliError::validation("--promising requires --approach"));
    }

    // Build the SPL body lines
    let mut lines: Vec<String> = Vec::new();

    // Primary fact
    lines.push(format!("  (given {fact})"));

    // Approach defeat / promising facts
    if let Some(d) = defeat {
        lines.push(format!("  (given approach-{d}-defeated)"));
    }
    if promising {
        let a = approach.unwrap(); // validated above
        lines.push(format!("  (given approach-{a}-promising)"));
    }

    // Meta block
    let mut meta_entries: Vec<String> = Vec::new();
    if let Some(n) = exploration {
        meta_entries.push(format!("(exploration {n})"));
    }
    meta_entries.push(format!(
        "(description \"{}\")",
        escape_spl_string(description)
    ));
    if let Some(c) = confidence {
        meta_entries.push(format!("(confidence \"{c}\")"));
    }
    if let Some(a) = approach {
        meta_entries.push(format!("(approach \"{a}\")"));
    }
    if let Some(b) = builds_on {
        meta_entries.push(format!("(builds-on \"{b}\")"));
    }
    if let Some(s) = supersedes {
        meta_entries.push(format!("(supersedes \"{s}\")"));
    }
    lines.push(format!("  (meta {fact} {})", meta_entries.join(" ")));

    // Assemble claims block
    let body = lines.join("\n");
    let wrapped = format!("\n(claims agent:{agent}\n  :at \"{timestamp}\"\n{body})\n");

    // Validate SPL
    plan::parse_spl_string(&wrapped).map_err(|_| {
        eprintln!("Error: Invalid SPL syntax in journal entry.");
        eprintln!();
        eprintln!("Generated SPL:");
        for line in wrapped.lines() {
            eprintln!("  {line}");
        }
        CliError::parse("Invalid SPL syntax in journal entry")
    })?;

    // Append to plan
    lifecycle::append_to_plan(file, &wrapped)?;
    eprintln!("Recorded: {fact}");

    // PostAssert hooks
    crate::hooks::run_hooks(
        crate::hooks::HookEvent::PostAssert,
        &crate::hooks::HookContext {
            plan_file: file,
            task: "",
            agent: &agent,
        },
    );

    // P2P sync
    let sync_status = crate::p2p::maybe_post_sync(file)?;

    eprintln!();
    let res = lifecycle::show_next(file, Some(&agent));

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    res
}
