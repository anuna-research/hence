// SPDX-License-Identifier: AGPL-3.0-or-later

//! Configuration file loading for hence plugins.
//!
//! Loads TOML configuration from `~/.hence/config.toml` (global) and
//! `.hence/config.toml` (local). Local values override global values.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::CliError;

/// Top-level configuration structure.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    #[serde(rename = "providers", default)]
    pub providers: Vec<CustomProvider>,
    #[serde(default)]
    pub hooks: HooksConfig,
}

/// Global settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seconds before killing a hook (default: 30).
    pub hook_timeout: u64,
    /// Additional directories to search for plugins.
    pub plugin_path: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hook_timeout: 30,
            plugin_path: Vec::new(),
        }
    }
}

/// A custom agent provider definition from config.
#[derive(Debug, Clone, Deserialize)]
pub struct CustomProvider {
    pub id: String,
    pub name: String,
    pub cli: String,
    #[serde(default)]
    pub install_command: Option<String>,
    #[serde(default)]
    pub version_args: Vec<String>,
    #[serde(default)]
    pub auto_approve_flag: Option<String>,
    #[serde(default)]
    pub initial_prompt_flag: Option<String>,
    #[serde(default)]
    pub resume_flag: Option<String>,
    #[serde(default)]
    pub default_args: Vec<String>,
    #[serde(default)]
    pub use_keystroke_injection: bool,
    #[serde(default = "default_keystroke_delay")]
    pub keystroke_delay_ms: u64,
}

fn default_keystroke_delay() -> u64 {
    100
}

/// Hook configuration overrides.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HooksConfig {
    pub post_claim: Option<HookSetting>,
    pub post_complete: Option<HookSetting>,
    pub post_block: Option<HookSetting>,
    pub post_unblock: Option<HookSetting>,
    pub post_assert: Option<HookSetting>,
    pub post_plan_complete: Option<HookSetting>,
}

/// A hook can be a custom script path (String) or enabled/disabled (bool).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum HookSetting {
    Enabled(bool),
    Script(String),
}

/// Resolve the global config directory: `~/.hence/`.
pub fn global_config_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".hence"))
}

/// Resolve the global config file path: `~/.hence/config.toml`.
fn global_config_path() -> Option<PathBuf> {
    global_config_dir().map(|d| d.join("config.toml"))
}

/// Resolve the local config file path: `.hence/config.toml`.
fn local_config_path() -> PathBuf {
    PathBuf::from(".hence").join("config.toml")
}

/// Load a single TOML config file. Returns None if file doesn't exist.
fn load_file(path: &Path) -> Result<Option<Config>, CliError> {
    if !path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(path)
        .map_err(|e| CliError::new(format!("Failed to read {}: {e}", path.display())))?;
    let config: Config =
        toml::from_str(&content).map_err(|e| CliError::new(format!("{}: {e}", path.display())))?;
    Ok(Some(config))
}

/// Merge two configs. Local overrides global.
fn merge(global: Config, local: Config) -> Config {
    // Settings: local overrides global (use local if non-default)
    let settings = Settings {
        hook_timeout: if local.settings.hook_timeout != Settings::default().hook_timeout {
            local.settings.hook_timeout
        } else {
            global.settings.hook_timeout
        },
        plugin_path: if local.settings.plugin_path.is_empty() {
            global.settings.plugin_path
        } else {
            let mut paths = global.settings.plugin_path;
            paths.extend(local.settings.plugin_path);
            paths
        },
    };

    // Providers: merge lists, local id overrides global id
    let mut providers = global.providers;
    for lp in local.providers {
        if let Some(pos) = providers.iter().position(|gp| gp.id == lp.id) {
            providers[pos] = lp;
        } else {
            providers.push(lp);
        }
    }

    // Hooks: local overrides global
    let hooks = HooksConfig {
        post_claim: local.hooks.post_claim.or(global.hooks.post_claim),
        post_complete: local.hooks.post_complete.or(global.hooks.post_complete),
        post_block: local.hooks.post_block.or(global.hooks.post_block),
        post_unblock: local.hooks.post_unblock.or(global.hooks.post_unblock),
        post_assert: local.hooks.post_assert.or(global.hooks.post_assert),
        post_plan_complete: local
            .hooks
            .post_plan_complete
            .or(global.hooks.post_plan_complete),
    };

    Config {
        settings,
        providers,
        hooks,
    }
}

/// Load merged configuration from global and local config files.
/// Returns default config if no files exist.
pub fn load() -> Result<Config, CliError> {
    let global = match global_config_path() {
        Some(path) => load_file(&path)?,
        None => None,
    };
    let local = load_file(&local_config_path())?;

    match (global, local) {
        (Some(g), Some(l)) => Ok(merge(g, l)),
        (Some(g), None) => Ok(g),
        (None, Some(l)) => Ok(l),
        (None, None) => Ok(Config::default()),
    }
}

/// Validate a loaded config, printing warnings for potential issues.
#[allow(dead_code)]
pub fn validate(config: &Config) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for p in &config.providers {
        if p.id.is_empty() {
            warnings.push("Custom provider missing required field 'id'".to_string());
        }
        if p.name.is_empty() {
            warnings.push(format!(
                "Custom provider '{}' missing required field 'name'",
                p.id
            ));
        }
        if p.cli.is_empty() {
            warnings.push(format!(
                "Custom provider '{}' missing required field 'cli'",
                p.id
            ));
        }
        if !seen_ids.insert(&p.id) {
            warnings.push(format!("Duplicate custom provider id: '{}'", p.id));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_has_sane_defaults() {
        let config = Config::default();
        assert_eq!(config.settings.hook_timeout, 30);
        assert!(config.providers.is_empty());
        assert!(config.settings.plugin_path.is_empty());
    }

    #[test]
    fn parse_minimal_toml() {
        let toml_str = r#"
[settings]
hook_timeout = 10

[[providers]]
id = "myagent"
name = "My Agent"
cli = "myagent-cli"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.settings.hook_timeout, 10);
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.providers[0].id, "myagent");
        assert_eq!(config.providers[0].cli, "myagent-cli");
    }

    #[test]
    fn parse_full_provider() {
        let toml_str = r#"
[[providers]]
id = "custom"
name = "Custom Agent"
cli = "/usr/local/bin/custom"
install_command = "brew install custom"
version_args = ["--version"]
auto_approve_flag = "--yes"
initial_prompt_flag = "-p"
use_keystroke_injection = true
keystroke_delay_ms = 50
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        let p = &config.providers[0];
        assert_eq!(p.id, "custom");
        assert_eq!(p.auto_approve_flag.as_deref(), Some("--yes"));
        assert!(p.use_keystroke_injection);
        assert_eq!(p.keystroke_delay_ms, 50);
    }

    #[test]
    fn merge_providers_local_overrides() {
        let global = Config {
            providers: vec![CustomProvider {
                id: "a".into(),
                name: "A-Global".into(),
                cli: "a-old".into(),
                install_command: None,
                version_args: vec![],
                auto_approve_flag: None,
                initial_prompt_flag: None,
                resume_flag: None,
                default_args: vec![],
                use_keystroke_injection: false,
                keystroke_delay_ms: 100,
            }],
            ..Default::default()
        };
        let local = Config {
            providers: vec![CustomProvider {
                id: "a".into(),
                name: "A-Local".into(),
                cli: "a-new".into(),
                install_command: None,
                version_args: vec![],
                auto_approve_flag: None,
                initial_prompt_flag: None,
                resume_flag: None,
                default_args: vec![],
                use_keystroke_injection: false,
                keystroke_delay_ms: 100,
            }],
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.providers.len(), 1);
        assert_eq!(merged.providers[0].name, "A-Local");
        assert_eq!(merged.providers[0].cli, "a-new");
    }

    #[test]
    fn merge_providers_adds_new() {
        let global = Config {
            providers: vec![CustomProvider {
                id: "a".into(),
                name: "A".into(),
                cli: "a".into(),
                install_command: None,
                version_args: vec![],
                auto_approve_flag: None,
                initial_prompt_flag: None,
                resume_flag: None,
                default_args: vec![],
                use_keystroke_injection: false,
                keystroke_delay_ms: 100,
            }],
            ..Default::default()
        };
        let local = Config {
            providers: vec![CustomProvider {
                id: "b".into(),
                name: "B".into(),
                cli: "b".into(),
                install_command: None,
                version_args: vec![],
                auto_approve_flag: None,
                initial_prompt_flag: None,
                resume_flag: None,
                default_args: vec![],
                use_keystroke_injection: false,
                keystroke_delay_ms: 100,
            }],
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.providers.len(), 2);
    }

    #[test]
    fn validate_catches_empty_fields() {
        let config = Config {
            providers: vec![CustomProvider {
                id: "".into(),
                name: "".into(),
                cli: "".into(),
                install_command: None,
                version_args: vec![],
                auto_approve_flag: None,
                initial_prompt_flag: None,
                resume_flag: None,
                default_args: vec![],
                use_keystroke_injection: false,
                keystroke_delay_ms: 100,
            }],
            ..Default::default()
        };
        let warnings = validate(&config);
        assert!(warnings.len() >= 2); // missing id and cli at minimum
    }

    #[test]
    fn parse_hooks_config() {
        let toml_str = r#"
[hooks]
post_complete = "notify.sh"
post_claim = false
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert!(matches!(
            config.hooks.post_complete,
            Some(HookSetting::Script(ref s)) if s == "notify.sh"
        ));
        assert!(matches!(
            config.hooks.post_claim,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn empty_toml_parses_to_defaults() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(config.settings.hook_timeout, 30);
        assert!(config.providers.is_empty());
    }

    // ── Hook merge tests (CON-001) ───────────────────────────

    #[test]
    fn merge_hooks_local_overrides_global() {
        let global = Config {
            hooks: HooksConfig {
                post_claim: Some(HookSetting::Enabled(true)),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            hooks: HooksConfig {
                post_claim: Some(HookSetting::Enabled(false)),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert!(matches!(
            merged.hooks.post_claim,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn merge_hooks_global_used_when_local_none() {
        let global = Config {
            hooks: HooksConfig {
                post_complete: Some(HookSetting::Script("notify.sh".into())),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config::default();
        let merged = merge(global, local);
        assert!(matches!(
            merged.hooks.post_complete,
            Some(HookSetting::Script(ref s)) if s == "notify.sh"
        ));
    }

    #[test]
    fn merge_hooks_post_plan_complete_included() {
        let global = Config {
            hooks: HooksConfig {
                post_plan_complete: Some(HookSetting::Enabled(true)),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            hooks: HooksConfig {
                post_plan_complete: Some(HookSetting::Enabled(false)),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert!(matches!(
            merged.hooks.post_plan_complete,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn merge_hooks_all_six_fields() {
        let global = Config {
            hooks: HooksConfig {
                post_claim: Some(HookSetting::Script("g1.sh".into())),
                post_complete: Some(HookSetting::Script("g2.sh".into())),
                post_block: Some(HookSetting::Script("g3.sh".into())),
                post_unblock: Some(HookSetting::Script("g4.sh".into())),
                post_assert: Some(HookSetting::Script("g5.sh".into())),
                post_plan_complete: Some(HookSetting::Script("g6.sh".into())),
            },
            ..Default::default()
        };
        let local = Config {
            hooks: HooksConfig {
                post_claim: Some(HookSetting::Script("l1.sh".into())),
                post_complete: None, // fall through to global
                post_block: Some(HookSetting::Enabled(false)),
                post_unblock: None, // fall through to global
                post_assert: Some(HookSetting::Script("l5.sh".into())),
                post_plan_complete: None, // fall through to global
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert!(
            matches!(merged.hooks.post_claim, Some(HookSetting::Script(ref s)) if s == "l1.sh")
        );
        assert!(
            matches!(merged.hooks.post_complete, Some(HookSetting::Script(ref s)) if s == "g2.sh")
        );
        assert!(matches!(
            merged.hooks.post_block,
            Some(HookSetting::Enabled(false))
        ));
        assert!(
            matches!(merged.hooks.post_unblock, Some(HookSetting::Script(ref s)) if s == "g4.sh")
        );
        assert!(
            matches!(merged.hooks.post_assert, Some(HookSetting::Script(ref s)) if s == "l5.sh")
        );
        assert!(
            matches!(merged.hooks.post_plan_complete, Some(HookSetting::Script(ref s)) if s == "g6.sh")
        );
    }

    #[test]
    fn merge_hook_timeout_local_overrides() {
        let global = Config {
            settings: Settings {
                hook_timeout: 60,
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            settings: Settings {
                hook_timeout: 10,
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.settings.hook_timeout, 10);
    }

    #[test]
    fn merge_hook_timeout_global_when_local_default() {
        let global = Config {
            settings: Settings {
                hook_timeout: 60,
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config::default(); // hook_timeout = 30 (default)
        let merged = merge(global, local);
        assert_eq!(merged.settings.hook_timeout, 60);
    }

    #[test]
    fn merge_plugin_path_concatenates() {
        let global = Config {
            settings: Settings {
                plugin_path: vec!["/global/plugins".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            settings: Settings {
                plugin_path: vec!["/local/plugins".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.settings.plugin_path.len(), 2);
        assert_eq!(merged.settings.plugin_path[0], "/global/plugins");
        assert_eq!(merged.settings.plugin_path[1], "/local/plugins");
    }

    #[test]
    fn merge_plugin_path_global_when_local_empty() {
        let global = Config {
            settings: Settings {
                plugin_path: vec!["/global/plugins".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config::default();
        let merged = merge(global, local);
        assert_eq!(merged.settings.plugin_path, vec!["/global/plugins"]);
    }

    #[test]
    fn parse_hooks_post_plan_complete() {
        let toml_str = r#"
[hooks]
post_plan_complete = false
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert!(matches!(
            config.hooks.post_plan_complete,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn parse_hooks_all_disabled() {
        let toml_str = r#"
[hooks]
post_claim = false
post_complete = false
post_block = false
post_unblock = false
post_assert = false
post_plan_complete = false
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert!(matches!(
            config.hooks.post_claim,
            Some(HookSetting::Enabled(false))
        ));
        assert!(matches!(
            config.hooks.post_complete,
            Some(HookSetting::Enabled(false))
        ));
        assert!(matches!(
            config.hooks.post_block,
            Some(HookSetting::Enabled(false))
        ));
        assert!(matches!(
            config.hooks.post_unblock,
            Some(HookSetting::Enabled(false))
        ));
        assert!(matches!(
            config.hooks.post_assert,
            Some(HookSetting::Enabled(false))
        ));
        assert!(matches!(
            config.hooks.post_plan_complete,
            Some(HookSetting::Enabled(false))
        ));
    }
}
