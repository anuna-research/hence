//! Agent detection — probe the local system for installed coding-agent CLIs.

use std::process::Command;

use serde::{Deserialize, Serialize};

use super::registry::{PROVIDERS, ProviderDefinition};

/// Result of probing for a single provider CLI on the local system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectionResult {
    /// Provider id that was probed.
    pub provider: String,
    /// Whether the CLI binary was found on `$PATH`.
    pub installed: bool,
    /// Absolute path to the binary (from `which`), if found.
    pub path: Option<String>,
    /// Version string reported by the CLI, if obtainable.
    pub version: Option<String>,
    /// ISO-8601 timestamp of when the detection was performed.
    pub detected_at: String,
}

/// Detect whether a specific provider's CLI is installed and, if so, attempt
/// to retrieve its version.
pub fn detect_provider(provider: &ProviderDefinition) -> DetectionResult {
    // Use `which` (Unix) to locate the binary on $PATH.
    let path = Command::new("which")
        .arg(provider.cli)
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            }
        });

    let installed = path.is_some();

    // If the binary exists and we know how to ask for its version, try it.
    let version = if installed && !provider.version_args.is_empty() {
        Command::new(provider.cli)
            .args(provider.version_args)
            .output()
            .ok()
            .and_then(|o| {
                let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !stdout.is_empty() {
                    Some(stdout)
                } else {
                    let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    if stderr.is_empty() {
                        None
                    } else {
                        Some(stderr)
                    }
                }
            })
    } else {
        None
    };

    DetectionResult {
        provider: provider.id.to_string(),
        installed,
        path,
        version,
        detected_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    }
}

/// Probe every provider in the registry and return the results.
#[allow(dead_code)]
pub fn detect_all() -> Vec<DetectionResult> {
    PROVIDERS.iter().map(detect_provider).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::get_provider;

    #[test]
    fn detection_result_has_timestamp() {
        // Use a provider that almost certainly does not exist to keep the
        // test fast and side-effect-free.
        let fake = ProviderDefinition {
            id: "__test_nonexistent__",
            name: "Test",
            cli: "__nonexistent_binary_12345__",
            install_command: None,
            doc_url: None,
            version_args: &["--version"],
            auto_approve_flag: None,
            initial_prompt_flag: None,
            resume_flag: None,
            default_args: &[],
            use_keystroke_injection: false,
            keystroke_delay_ms: 0,
            icon: None,
        };
        let result = detect_provider(&fake);
        assert!(!result.installed);
        assert!(result.path.is_none());
        assert!(result.version.is_none());
        assert!(!result.detected_at.is_empty());
    }

    #[test]
    fn detect_all_covers_all_providers() {
        // Verify detect_all compiles and returns one result per provider.
        let results = detect_all();
        assert_eq!(
            results.len(),
            PROVIDERS.len(),
            "detect_all should return one result per provider"
        );
    }
}
