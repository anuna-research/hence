// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plan loading: parse SPL files via spindle-parser, reason via spindle-core.

use std::path::Path;

use spindle_core::conclusion::Conclusion;
use spindle_core::pipeline::PrepareOptions;
use spindle_core::temporal::TimePoint;
use spindle_core::theory::Theory;
use spindle_parser::parse_spl;

use crate::error::CliError;

/// File format detected from extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Spl,
    Dfl,
}

/// Result of loading and reasoning over a plan.
pub struct PlanResult {
    pub theory: Theory,
    pub conclusions: Vec<Conclusion>,
    pub format: Format,
}

/// Detect file format from extension. Defaults to SPL for unknown extensions.
pub fn detect_format(path: &str) -> Format {
    if path.ends_with(".dfl") || path.ends_with(".DFL") {
        Format::Dfl
    } else {
        Format::Spl
    }
}

/// Check if a string is a hence.run URL (with or without scheme).
pub fn is_remote_url(s: &str) -> bool {
    s.starts_with("https://hence.run/")
        || s.starts_with("http://hence.run/")
        || s.starts_with("hence.run/")
}

/// Normalize a file-or-URL argument: prepend `https://` for schemeless hence.run URLs.
#[allow(dead_code)]
pub fn normalize_file_arg(s: &str) -> String {
    if s.starts_with("hence.run/") {
        format!("https://{s}")
    } else {
        s.to_string()
    }
}

/// Parse an SPL string into a Theory.
pub fn parse_spl_string(input: &str) -> Result<Theory, CliError> {
    parse_spl(input).map_err(|e| CliError::parse(format!("SPL parse error: {e}")))
}

/// Read a local file and parse it into a Theory.
pub fn parse_file(path: &str) -> Result<(Theory, Format), CliError> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(CliError::new(format!("File not found: {path}")));
    }

    let content = std::fs::read_to_string(p).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            CliError::permission(format!("Failed to read {path}: {e}"))
        } else {
            CliError::new(format!("Failed to read {path}: {e}"))
        }
    })?;

    let fmt = detect_format(path);
    match fmt {
        Format::Spl => {
            let theory = parse_spl_string(&content)?;
            Ok((theory, fmt))
        }
        Format::Dfl => {
            // DFL parsing not yet supported in spindle-rust; try SPL parser
            // since many .dfl files are actually compatible
            Err(CliError::parse(
                "DFL format not yet supported. Use .spl files with spindle-rust.",
            ))
        }
    }
}

/// Check if a string resolves to a P2P passphrase locator.
pub fn is_p2p_locator(s: &str) -> bool {
    matches!(
        crate::locator::PlanLocator::parse(s),
        Ok(crate::locator::PlanLocator::P2P { .. })
    )
}

/// Extract the passphrase from a P2P locator string.
/// Returns `None` if the string is not a P2P locator.
#[allow(dead_code)]
pub fn extract_passphrase(s: &str) -> Option<String> {
    match crate::locator::PlanLocator::parse(s) {
        Ok(crate::locator::PlanLocator::P2P { passphrase, .. }) => Some(passphrase),
        _ => None,
    }
}

/// Build `PrepareOptions` with `reference_time` set to the current wall-clock
/// time so that spindle's `TemporalFilter` removes expired facts/rules before
/// reasoning.
pub fn now_options() -> PrepareOptions {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock before epoch")
        .as_millis() as i64;
    PrepareOptions {
        reference_time: Some(TimePoint::from_millis(millis)),
        ..PrepareOptions::default()
    }
}

/// Load a plan from file, URL, or P2P passphrase and run reasoning.
/// Returns the theory, conclusions, and detected format.
pub fn load_and_reason(file_or_url: &str) -> Result<PlanResult, CliError> {
    load_and_reason_with_options(file_or_url, PrepareOptions::default())
}

/// Given a set of plan files and a task name, find which file declares `(given task-{name})`.
///
/// Scans each file's raw SPL text for a `(given task-{name})` fact. Returns
/// the first file that declares the task, or `None` if no file declares it.
pub fn find_declaring_file<'a>(files: &[&'a str], task_name: &str) -> Option<&'a str> {
    let patterns = [
        format!("(given task-{task_name})"),
        format!("(given task_{task_name})"),
    ];

    for &file in files {
        let p = Path::new(file);
        if let Ok(content) = std::fs::read_to_string(p) {
            for pattern in &patterns {
                if content.contains(pattern) {
                    return Some(file);
                }
            }
        }
    }
    None
}

/// Load multiple plan files, concatenate their SPL content, and reason over
/// the combined theory. All files must be local SPL files.
///
/// Returns the combined theory and conclusions. The format is always SPL
/// since multi-file mode only supports local SPL files.
pub fn load_and_reason_multi(
    files: &[&str],
    opts: PrepareOptions,
) -> Result<PlanResult, CliError> {
    if files.is_empty() {
        return Err(CliError::new("No plan files specified"));
    }
    if files.len() == 1 {
        return load_and_reason_with_options(files[0], opts);
    }

    let mut combined_spl = String::new();
    for file in files {
        let p = Path::new(file);
        if !p.exists() {
            return Err(CliError::new(format!("File not found: {file}")));
        }
        let content = std::fs::read_to_string(p).map_err(|e| {
            CliError::new(format!("Failed to read {file}: {e}"))
        })?;
        combined_spl.push_str(&content);
        combined_spl.push('\n');
    }

    let theory = parse_spl_string(&combined_spl)?;
    let conclusions = spindle_core::reason::reason_with_options(&theory, opts)
        .map_err(|e| CliError::new(format!("Reasoning error: {e}")))?;

    Ok(PlanResult {
        theory,
        conclusions,
        format: Format::Spl,
    })
}

/// Like [`load_and_reason`] but accepts custom [`PrepareOptions`] (e.g. with
/// `reference_time` set for temporal filtering of expired leases).
pub fn load_and_reason_with_options(
    file_or_url: &str,
    opts: PrepareOptions,
) -> Result<PlanResult, CliError> {
    use crate::locator::PlanLocator;

    let locator = PlanLocator::parse(file_or_url)?;

    let (theory, fmt) = match &locator {
        PlanLocator::P2P { passphrase, .. } => load_p2p(passphrase)?,
        PlanLocator::Remote { url } => load_remote(url)?,
        PlanLocator::File { path } => parse_file(path)?,
    };

    let conclusions = spindle_core::reason::reason_with_options(&theory, opts)
        .map_err(|e| CliError::new(format!("Reasoning error: {e}")))?;

    Ok(PlanResult {
        theory,
        conclusions,
        format: fmt,
    })
}

/// Load a P2P plan from its encrypted local replica.
///
/// Looks up the passphrase in the P2P plan registry. If found, loads and
/// decrypts the replica. If not found, returns an error directing the user
/// to create or import a plan (Phase 1: no networking / join flow).
fn load_p2p(passphrase: &str) -> Result<(Theory, Format), CliError> {
    use crate::storage;

    let entry = storage::lookup_plan(passphrase)?.ok_or_else(|| {
        CliError::validation(format!(
            "Unknown P2P plan: {passphrase}\n\
             Use 'hence cp <source> --p2p' to create a new P2P plan, or\n\
             'hence cp <source> {passphrase}' to import into an existing one."
        ))
    })?;

    let enc_key = storage::derive_encryption_key(passphrase);
    let replica_path = std::path::Path::new(&entry.replica_path);

    let spl_text = if replica_path.exists() {
        if storage::is_encrypted(replica_path)? {
            let (text, _) = storage::load_encrypted_text(&enc_key, replica_path)?;
            text
        } else {
            // Plain replica (legacy or unencrypted)
            std::fs::read_to_string(replica_path)
                .map_err(|e| CliError::new(format!("Failed to read replica: {e}")))?
        }
    } else {
        String::new()
    };

    if spl_text.trim().is_empty() {
        return Ok((Theory::new(), Format::Spl));
    }

    let theory = parse_spl_string(&spl_text)?;
    Ok((theory, Format::Spl))
}

/// Load a plan from a hence.run URL.
fn load_remote(url: &str) -> Result<(Theory, Format), CliError> {
    use crate::commands::remote::client;

    let token = client::extract_token(url)
        .ok_or_else(|| CliError::validation(format!("Invalid hence.run URL: {url}")))?;

    let forms = client::fetch_log(&token)?;
    let combined = forms.join("\n");

    let theory = parse_spl_string(&combined)?;
    Ok((theory, Format::Spl))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spindle_core::reason::reason;

    #[test]
    fn test_detect_format() {
        assert_eq!(detect_format("plan.spl"), Format::Spl);
        assert_eq!(detect_format("plan.dfl"), Format::Dfl);
        assert_eq!(detect_format("plan.txt"), Format::Spl);
    }

    #[test]
    fn test_is_remote_url() {
        assert!(is_remote_url("https://hence.run/p/abc123"));
        assert!(is_remote_url("http://hence.run/p/abc123"));
        assert!(is_remote_url("hence.run/p/abc123"));
        assert!(!is_remote_url("plan.spl"));
        assert!(!is_remote_url("/path/to/plan.spl"));
    }

    #[test]
    fn test_normalize_file_arg() {
        assert_eq!(
            normalize_file_arg("hence.run/p/abc123"),
            "https://hence.run/p/abc123"
        );
        assert_eq!(
            normalize_file_arg("https://hence.run/p/abc123"),
            "https://hence.run/p/abc123"
        );
        assert_eq!(normalize_file_arg("plan.spl"), "plan.spl");
    }

    #[test]
    fn test_parse_and_reason() {
        let spl = r#"
            (given bird)
            (normally r1 bird flies)
        "#;
        let theory = parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();
        assert!(!conclusions.is_empty());

        // Should conclude bird (+D) and flies (+d)
        let positive: Vec<_> = conclusions
            .iter()
            .filter(|c| c.is_positive())
            .map(|c| c.literal.name())
            .collect();
        assert!(positive.contains(&"bird"));
        assert!(positive.contains(&"flies"));
    }

    #[test]
    fn test_parse_plan_with_tasks() {
        let spl = r#"
            (given task-auth)
            (given task-tests)
            (given no-deps-auth)

            (normally r-ready-auth
              (and task-auth no-deps-auth)
              ready-auth)

            (normally r-ready-tests
              (and task-tests completed-auth)
              ready-tests)

            (given agent-coder-available)
            (normally r-assign
              (and ready-auth agent-coder-available)
              assign-to-auth-coder)
        "#;

        let theory = parse_spl_string(spl).unwrap();
        let conclusions = reason(&theory).unwrap();

        let positive: Vec<_> = conclusions
            .iter()
            .filter(|c| c.is_positive())
            .map(|c| c.literal.name())
            .collect();

        assert!(positive.contains(&"ready-auth"));
        assert!(positive.contains(&"assign-to-auth-coder"));
        // tests should NOT be ready (completed-auth not given)
        assert!(!positive.contains(&"ready-tests"));
    }

    #[test]
    fn test_is_p2p_locator() {
        assert!(is_p2p_locator("abandon-ability-able-about"));
        assert!(is_p2p_locator("hence://abandon-ability-able-about"));
        assert!(!is_p2p_locator("plan.spl"));
        assert!(!is_p2p_locator("https://hence.run/p/abc123"));
        assert!(!is_p2p_locator("/tmp/plan.spl"));
    }

    #[test]
    fn test_extract_passphrase() {
        assert_eq!(
            extract_passphrase("abandon-ability-able-about"),
            Some("abandon-ability-able-about".to_string())
        );
        assert_eq!(
            extract_passphrase("hence://anchor-apple-april-arch"),
            Some("anchor-apple-april-arch".to_string())
        );
        assert_eq!(extract_passphrase("plan.spl"), None);
        assert_eq!(extract_passphrase("https://hence.run/p/abc123"), None);
    }

    #[test]
    fn test_superiority_works() {
        let spl = r#"
            (given bird)
            (given penguin)
            (normally r1 bird flies)
            (normally r2 penguin (not flies))
            (prefer r2 r1)
        "#;
        let theory = parse_spl_string(spl).unwrap();

        // Check superiority was parsed
        assert_eq!(theory.superiorities().len(), 1, "should have 1 superiority");

        let conclusions = reason(&theory).unwrap();
        let positive_names: Vec<_> = conclusions
            .iter()
            .filter(|c| c.is_positive())
            .map(|c| {
                let neg = c.literal.negation;
                let name = c.literal.name();
                if neg {
                    format!("~{name}")
                } else {
                    name.to_string()
                }
            })
            .collect();

        // r2 should defeat r1, so ~flies should be concluded, not flies
        assert!(
            positive_names.contains(&"~flies".to_string()),
            "should conclude ~flies (r2 beats r1)"
        );
        assert!(
            !positive_names.contains(&"flies".to_string()),
            "should NOT conclude flies (r1 is defeated by r2)"
        );
    }
}
