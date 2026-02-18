// SPDX-License-Identifier: AGPL-3.0-or-later

//! Custom provider support — merges config-defined providers with the built-in registry.
//!
//! Custom providers from config.toml are converted to `ProviderDefinition` references
//! with leaked strings (safe for a CLI process that runs once and exits).

use std::sync::OnceLock;

use crate::config::{self, CustomProvider};

use super::registry::ProviderDefinition;

/// Leaked custom providers (process-lifetime allocation, safe for CLI).
static CUSTOM_PROVIDERS: OnceLock<Vec<ProviderDefinition>> = OnceLock::new();

/// Leak a String into a &'static str. Safe for CLI processes.
fn leak_str(s: &str) -> &'static str {
    if s.is_empty() {
        ""
    } else {
        Box::leak(s.to_string().into_boxed_str())
    }
}

/// Leak an Option<String> into Option<&'static str>.
fn leak_opt(s: &Option<String>) -> Option<&'static str> {
    s.as_deref().map(leak_str)
}

/// Convert a CustomProvider from config into a ProviderDefinition.
fn convert(cp: &CustomProvider) -> ProviderDefinition {
    let version_args: Vec<&'static str> = cp.version_args.iter().map(|s| leak_str(s)).collect();
    let default_args: Vec<&'static str> = cp.default_args.iter().map(|s| leak_str(s)).collect();

    ProviderDefinition {
        id: leak_str(&cp.id),
        name: leak_str(&cp.name),
        cli: leak_str(&cp.cli),
        install_command: leak_opt(&cp.install_command),
        doc_url: None,
        version_args: Box::leak(version_args.into_boxed_slice()),
        auto_approve_flag: leak_opt(&cp.auto_approve_flag),
        initial_prompt_flag: leak_opt(&cp.initial_prompt_flag),
        resume_flag: leak_opt(&cp.resume_flag),
        default_args: Box::leak(default_args.into_boxed_slice()),
        use_keystroke_injection: cp.use_keystroke_injection,
        keystroke_delay_ms: cp.keystroke_delay_ms,
        icon: None,
    }
}

/// Initialize custom providers from config. Call once at startup.
pub fn init_custom_providers() {
    CUSTOM_PROVIDERS.get_or_init(|| {
        match config::load() {
            Ok(cfg) => cfg.providers.iter().map(convert).collect(),
            Err(_) => Vec::new(), // Config errors are reported separately
        }
    });
}

/// Look up a provider by id, checking custom providers first, then built-in.
pub fn get_provider(id: &str) -> Option<&'static ProviderDefinition> {
    // Custom providers override built-in
    if let Some(custom) = CUSTOM_PROVIDERS.get() {
        if let Some(p) = custom.iter().find(|p| p.id == id) {
            return Some(p);
        }
    }
    super::registry::get_provider(id)
}

/// Get all providers (custom + built-in), with custom overriding built-in by id.
pub fn all_providers() -> Vec<&'static ProviderDefinition> {
    let custom = CUSTOM_PROVIDERS.get().map(|v| v.as_slice()).unwrap_or(&[]);
    let mut result: Vec<&'static ProviderDefinition> = Vec::new();

    // Add all custom providers
    for p in custom {
        result.push(p);
    }

    // Add built-in providers that aren't overridden
    let custom_ids: std::collections::HashSet<&str> = custom.iter().map(|p| p.id).collect();
    for p in super::registry::PROVIDERS {
        if !custom_ids.contains(p.id) {
            result.push(p);
        }
    }

    result
}
