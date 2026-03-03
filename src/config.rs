// SPDX-License-Identifier: AGPL-3.0-or-later

//! Configuration file loading for hence plugins.
//!
//! Loads TOML configuration from `$XDG_CONFIG_HOME/hence/config.toml` (global,
//! default `~/.config/hence/config.toml`) and `.hence/config.toml` (local).
//! Local values override global values.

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
    #[serde(default)]
    pub worktree: WorktreeConfig,
    #[serde(default)]
    pub p2p: P2pConfig,
}

/// Global settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seconds before killing a hook (default: 30).
    pub hook_timeout: u64,
    /// Additional directories to search for plugins.
    pub plugin_path: Vec<String>,
    /// Preferred provider id for inbox NL->SPL transforms.
    pub transform_provider: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hook_timeout: 30,
            plugin_path: Vec::new(),
            transform_provider: None,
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
    pub post_question: Option<HookSetting>,
    pub post_question_closed: Option<HookSetting>,
}

/// A hook can be a custom script path (String) or enabled/disabled (bool).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum HookSetting {
    Enabled(bool),
    Script(String),
}

/// Provision file transfer mode.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProvisionMode {
    #[default]
    Symlink,
    Copy,
}

/// A single file provisioning entry.
#[derive(Debug, Clone, Deserialize)]
pub struct ProvisionFile {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub mode: ProvisionMode,
    /// If true (default), a missing source file aborts the spawn.
    #[serde(default = "default_required")]
    pub required: bool,
}

fn default_required() -> bool {
    true
}

/// Provision configuration for worktrees.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProvisionConfig {
    pub files: Vec<ProvisionFile>,
}

/// Worktree configuration section.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct WorktreeConfig {
    pub provision: ProvisionConfig,
}

/// P2P network configuration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct P2pConfig {
    /// Bootstrap node multiaddrs (e.g. "/ip4/1.2.3.4/tcp/4001/p2p/12D3Koo...").
    pub bootstrap_nodes: Vec<String>,
}

/// Resolve the global config directory following XDG Base Directory Specification.
///
/// Checks `$XDG_CONFIG_HOME` first, falls back to `~/.config/hence/`.
pub fn global_config_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("hence"));
    }
    dirs::home_dir().map(|h| h.join(".config").join("hence"))
}

/// Resolve the global data directory following XDG Base Directory Specification.
///
/// Checks `$XDG_DATA_HOME` first, falls back to `~/.local/share/hence/`.
pub fn global_data_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("hence"));
    }
    dirs::home_dir().map(|h| h.join(".local").join("share").join("hence"))
}

/// Resolve the global config file path: `$XDG_CONFIG_HOME/hence/config.toml`.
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
    let config: Config = toml::from_str(&content)
        .map_err(|e| CliError::parse(format!("{}: {e}", path.display())))?;
    validate_provision(&config, path)?;
    Ok(Some(config))
}

/// Validate CON-008.2 constraints on provisioning entries.
fn validate_provision(config: &Config, path: &Path) -> Result<(), CliError> {
    for (i, file) in config.worktree.provision.files.iter().enumerate() {
        let ctx = format!("{}:worktree.provision.files[{}]", path.display(), i);

        // from must be absolute path
        if !Path::new(&file.from).is_absolute() {
            return Err(CliError::validation(format!(
                "{}: 'from' must be an absolute path, got '{}'",
                ctx, file.from
            )));
        }

        // to must be relative without '..' components
        let to_path = Path::new(&file.to);
        if to_path.is_absolute() {
            return Err(CliError::validation(format!(
                "{}: 'to' must be a relative path, got '{}'",
                ctx, file.to
            )));
        }
        for component in to_path.components() {
            if matches!(component, std::path::Component::ParentDir) {
                return Err(CliError::validation(format!(
                    "{}: 'to' must not contain '..' components, got '{}'",
                    ctx, file.to
                )));
            }
        }
    }
    Ok(())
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
        transform_provider: local
            .settings
            .transform_provider
            .clone()
            .or(global.settings.transform_provider),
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
        post_question: local.hooks.post_question.or(global.hooks.post_question),
        post_question_closed: local
            .hooks
            .post_question_closed
            .or(global.hooks.post_question_closed),
    };

    // Worktree provision: merge files by 'to' path, local overrides global
    let mut provision_files = global.worktree.provision.files;
    for lf in local.worktree.provision.files {
        if let Some(pos) = provision_files.iter().position(|gf| gf.to == lf.to) {
            provision_files[pos] = lf;
        } else {
            provision_files.push(lf);
        }
    }

    // P2P: local overrides global, merge bootstrap_nodes lists
    let p2p = P2pConfig {
        bootstrap_nodes: if local.p2p.bootstrap_nodes.is_empty() {
            global.p2p.bootstrap_nodes
        } else {
            let mut nodes = global.p2p.bootstrap_nodes;
            for n in local.p2p.bootstrap_nodes {
                if !nodes.contains(&n) {
                    nodes.push(n);
                }
            }
            nodes
        },
    };

    Config {
        settings,
        providers,
        hooks,
        worktree: WorktreeConfig {
            provision: ProvisionConfig {
                files: provision_files,
            },
        },
        p2p,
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
    fn merge_hooks_all_fields() {
        let global = Config {
            hooks: HooksConfig {
                post_claim: Some(HookSetting::Script("g1.sh".into())),
                post_complete: Some(HookSetting::Script("g2.sh".into())),
                post_block: Some(HookSetting::Script("g3.sh".into())),
                post_unblock: Some(HookSetting::Script("g4.sh".into())),
                post_assert: Some(HookSetting::Script("g5.sh".into())),
                post_plan_complete: Some(HookSetting::Script("g6.sh".into())),
                post_question: Some(HookSetting::Script("g7.sh".into())),
                post_question_closed: Some(HookSetting::Script("g8.sh".into())),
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
                post_question: Some(HookSetting::Script("l7.sh".into())),
                post_question_closed: None, // fall through to global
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
        assert!(
            matches!(merged.hooks.post_question, Some(HookSetting::Script(ref s)) if s == "l7.sh")
        );
        assert!(
            matches!(merged.hooks.post_question_closed, Some(HookSetting::Script(ref s)) if s == "g8.sh")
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
    fn parse_transform_provider_setting() {
        let toml_str = r#"
[settings]
transform_provider = "claude"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(
            config.settings.transform_provider.as_deref(),
            Some("claude")
        );
    }

    #[test]
    fn merge_transform_provider_local_overrides_global() {
        let global = Config {
            settings: Settings {
                transform_provider: Some("claude".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            settings: Settings {
                transform_provider: Some("codex".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.settings.transform_provider.as_deref(), Some("codex"));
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

    // ── Question hook config tests (CON-007) ─────────────────

    #[test]
    fn parse_hooks_question_events() {
        let toml_str = r#"
[hooks]
post_question = "notify-question.sh"
post_question_closed = false
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert!(matches!(
            config.hooks.post_question,
            Some(HookSetting::Script(ref s)) if s == "notify-question.sh"
        ));
        assert!(matches!(
            config.hooks.post_question_closed,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn merge_hooks_question_local_overrides_global() {
        let global = Config {
            hooks: HooksConfig {
                post_question: Some(HookSetting::Enabled(true)),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config {
            hooks: HooksConfig {
                post_question: Some(HookSetting::Enabled(false)),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert!(matches!(
            merged.hooks.post_question,
            Some(HookSetting::Enabled(false))
        ));
    }

    #[test]
    fn merge_hooks_question_closed_global_when_local_none() {
        let global = Config {
            hooks: HooksConfig {
                post_question_closed: Some(HookSetting::Script("notify.sh".into())),
                ..Default::default()
            },
            ..Default::default()
        };
        let local = Config::default();
        let merged = merge(global, local);
        assert!(matches!(
            merged.hooks.post_question_closed,
            Some(HookSetting::Script(ref s)) if s == "notify.sh"
        ));
    }

    #[test]
    fn question_hooks_default_to_none() {
        let config = Config::default();
        assert!(config.hooks.post_question.is_none());
        assert!(config.hooks.post_question_closed.is_none());
    }

    // ── Provisioning tests (CON-008.2) ───────────────────────

    #[test]
    fn parse_provision_files() {
        let toml_str = r#"
[[worktree.provision.files]]
from = "/home/user/.gitconfig"
to = ".gitconfig"
mode = "symlink"

[[worktree.provision.files]]
from = "/home/user/.env"
to = "config/.env"
mode = "copy"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.worktree.provision.files.len(), 2);
        assert_eq!(
            config.worktree.provision.files[0].from,
            "/home/user/.gitconfig"
        );
        assert_eq!(config.worktree.provision.files[0].to, ".gitconfig");
        assert_eq!(
            config.worktree.provision.files[0].mode,
            ProvisionMode::Symlink
        );
        assert_eq!(config.worktree.provision.files[1].from, "/home/user/.env");
        assert_eq!(config.worktree.provision.files[1].to, "config/.env");
        assert_eq!(config.worktree.provision.files[1].mode, ProvisionMode::Copy);
    }

    #[test]
    fn parse_provision_mode_defaults_to_symlink() {
        let toml_str = r#"
[[worktree.provision.files]]
from = "/home/user/.gitconfig"
to = ".gitconfig"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(
            config.worktree.provision.files[0].mode,
            ProvisionMode::Symlink
        );
    }

    #[test]
    fn parse_provision_empty_array_is_valid() {
        let toml_str = r#"
[worktree.provision]
files = []
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert!(config.worktree.provision.files.is_empty());
    }

    #[test]
    fn parse_provision_missing_section_defaults_empty() {
        let config: Config = toml::from_str("").unwrap();
        assert!(config.worktree.provision.files.is_empty());
    }

    #[test]
    fn parse_provision_missing_from_is_toml_error() {
        let toml_str = r#"
[[worktree.provision.files]]
to = ".gitconfig"
mode = "symlink"
"#;
        let result = toml::from_str::<Config>(toml_str);
        assert!(result.is_err());
    }

    #[test]
    fn parse_provision_missing_to_is_toml_error() {
        let toml_str = r#"
[[worktree.provision.files]]
from = "/home/user/.gitconfig"
mode = "symlink"
"#;
        let result = toml::from_str::<Config>(toml_str);
        assert!(result.is_err());
    }

    #[test]
    fn parse_provision_invalid_mode_is_toml_error() {
        let toml_str = r#"
[[worktree.provision.files]]
from = "/home/user/.gitconfig"
to = ".gitconfig"
mode = "hardlink"
"#;
        let result = toml::from_str::<Config>(toml_str);
        assert!(result.is_err());
    }

    #[test]
    fn validate_provision_from_must_be_absolute() {
        let config = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "relative/path".into(),
                        to: ".gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let result = validate_provision(&config, Path::new("test.toml"));
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("absolute path"));
    }

    #[test]
    fn validate_provision_to_must_be_relative() {
        let config = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/user/.gitconfig".into(),
                        to: "/absolute/path".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let result = validate_provision(&config, Path::new("test.toml"));
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("relative path"));
    }

    #[test]
    fn validate_provision_to_no_parent_dir() {
        let config = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/user/.gitconfig".into(),
                        to: "../escape/.gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let result = validate_provision(&config, Path::new("test.toml"));
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("'..'"));
    }

    #[test]
    fn validate_provision_to_no_embedded_parent_dir() {
        let config = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/user/.gitconfig".into(),
                        to: "foo/../bar/.gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let result = validate_provision(&config, Path::new("test.toml"));
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("'..'"));
    }

    #[test]
    fn validate_provision_valid_entries_pass() {
        let config = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![
                        ProvisionFile {
                            from: "/home/user/.gitconfig".into(),
                            to: ".gitconfig".into(),
                            mode: ProvisionMode::Symlink,
                            required: true,
                        },
                        ProvisionFile {
                            from: "/etc/config".into(),
                            to: "config/app.conf".into(),
                            mode: ProvisionMode::Copy,
                            required: true,
                        },
                    ],
                },
            },
            ..Default::default()
        };
        let result = validate_provision(&config, Path::new("test.toml"));
        assert!(result.is_ok());
    }

    #[test]
    fn merge_provision_local_overrides_by_to_path() {
        let global = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/global/.gitconfig".into(),
                        to: ".gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let local = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/local/.gitconfig".into(),
                        to: ".gitconfig".into(),
                        mode: ProvisionMode::Copy,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.worktree.provision.files.len(), 1);
        assert_eq!(merged.worktree.provision.files[0].from, "/local/.gitconfig");
        assert_eq!(merged.worktree.provision.files[0].mode, ProvisionMode::Copy);
    }

    #[test]
    fn merge_provision_adds_new_entries() {
        let global = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/.gitconfig".into(),
                        to: ".gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let local = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/.env".into(),
                        to: ".env".into(),
                        mode: ProvisionMode::Copy,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.worktree.provision.files.len(), 2);
    }

    #[test]
    fn merge_provision_empty_local_keeps_global() {
        let global = Config {
            worktree: WorktreeConfig {
                provision: ProvisionConfig {
                    files: vec![ProvisionFile {
                        from: "/home/.gitconfig".into(),
                        to: ".gitconfig".into(),
                        mode: ProvisionMode::Symlink,
                        required: true,
                    }],
                },
            },
            ..Default::default()
        };
        let local = Config::default();
        let merged = merge(global, local);
        assert_eq!(merged.worktree.provision.files.len(), 1);
        assert_eq!(merged.worktree.provision.files[0].from, "/home/.gitconfig");
    }

    #[test]
    fn parse_provision_roundtrip_with_other_sections() {
        let toml_str = r#"
[settings]
hook_timeout = 10

[[providers]]
id = "myagent"
name = "My Agent"
cli = "myagent-cli"

[hooks]
post_complete = "notify.sh"

[[worktree.provision.files]]
from = "/home/user/.gitconfig"
to = ".gitconfig"
mode = "symlink"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.settings.hook_timeout, 10);
        assert_eq!(config.providers.len(), 1);
        assert!(config.hooks.post_complete.is_some());
        assert_eq!(config.worktree.provision.files.len(), 1);
        assert_eq!(
            config.worktree.provision.files[0].from,
            "/home/user/.gitconfig"
        );
    }

    // ── P2P config tests ──────────────────────────────────────

    #[test]
    fn parse_p2p_bootstrap_nodes() {
        let toml_str = r#"
[p2p]
bootstrap_nodes = ["/ip4/1.2.3.4/tcp/4001/p2p/12D3KooExample"]
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.p2p.bootstrap_nodes.len(), 1);
        assert_eq!(
            config.p2p.bootstrap_nodes[0],
            "/ip4/1.2.3.4/tcp/4001/p2p/12D3KooExample"
        );
    }

    #[test]
    fn parse_p2p_empty_defaults() {
        let config: Config = toml::from_str("").unwrap();
        assert!(config.p2p.bootstrap_nodes.is_empty());
    }

    #[test]
    fn merge_p2p_bootstrap_nodes_dedup() {
        let global = Config {
            p2p: P2pConfig {
                bootstrap_nodes: vec!["/ip4/1.2.3.4/tcp/4001/p2p/A".into()],
            },
            ..Default::default()
        };
        let local = Config {
            p2p: P2pConfig {
                bootstrap_nodes: vec![
                    "/ip4/1.2.3.4/tcp/4001/p2p/A".into(),
                    "/ip4/5.6.7.8/tcp/4001/p2p/B".into(),
                ],
            },
            ..Default::default()
        };
        let merged = merge(global, local);
        assert_eq!(merged.p2p.bootstrap_nodes.len(), 2);
    }

    #[test]
    fn merge_p2p_empty_local_keeps_global() {
        let global = Config {
            p2p: P2pConfig {
                bootstrap_nodes: vec!["/ip4/1.2.3.4/tcp/4001/p2p/A".into()],
            },
            ..Default::default()
        };
        let local = Config::default();
        let merged = merge(global, local);
        assert_eq!(merged.p2p.bootstrap_nodes.len(), 1);
    }
}
