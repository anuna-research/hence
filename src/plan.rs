// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plan loading: parse SPL files via spindle-parser, reason via spindle-core.

use std::path::Path;

use spindle_core::conclusion::Conclusion;
use spindle_core::reason;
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
pub fn normalize_file_arg(s: &str) -> String {
    if s.starts_with("hence.run/") {
        format!("https://{s}")
    } else {
        s.to_string()
    }
}

/// Parse an SPL string into a Theory.
pub fn parse_spl_string(input: &str) -> Result<Theory, CliError> {
    parse_spl(input).map_err(|e| CliError::new(format!("SPL parse error: {e}")))
}

/// Read a local file and parse it into a Theory.
pub fn parse_file(path: &str) -> Result<(Theory, Format), CliError> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(CliError::new(format!("File not found: {path}")));
    }

    let content = std::fs::read_to_string(p)
        .map_err(|e| CliError::new(format!("Failed to read {path}: {e}")))?;

    let fmt = detect_format(path);
    match fmt {
        Format::Spl => {
            let theory = parse_spl_string(&content)?;
            Ok((theory, fmt))
        }
        Format::Dfl => {
            // DFL parsing not yet supported in spindle-rust; try SPL parser
            // since many .dfl files are actually compatible
            Err(CliError::new(
                "DFL format not yet supported. Use .spl files with spindle-rust.",
            ))
        }
    }
}

/// Load a plan from file or URL and run reasoning.
/// Returns the theory, conclusions, and detected format.
pub fn load_and_reason(file_or_url: &str) -> Result<PlanResult, CliError> {
    let normalized = normalize_file_arg(file_or_url);
    let file_or_url = normalized.as_str();
    let (theory, fmt) = if is_remote_url(file_or_url) {
        load_remote(file_or_url)?
    } else {
        parse_file(file_or_url)?
    };

    let conclusions =
        reason(&theory).map_err(|e| CliError::new(format!("Reasoning error: {e}")))?;

    Ok(PlanResult {
        theory,
        conclusions,
        format: fmt,
    })
}

/// Load a plan from a hence.run URL.
fn load_remote(url: &str) -> Result<(Theory, Format), CliError> {
    use crate::commands::remote::client;

    let token = client::extract_token(url)
        .ok_or_else(|| CliError::new(format!("Invalid hence.run URL: {url}")))?;

    let forms = client::fetch_log(&token)?;
    let combined = forms.join("\n");

    let theory = parse_spl_string(&combined)?;
    Ok((theory, Format::Spl))
}

#[cfg(test)]
mod tests {
    use super::*;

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
