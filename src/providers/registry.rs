//! Static provider registry for the spawn subsystem.
//!
//! Provider definitions are sourced from the emdash reference registry and
//! encode everything needed to launch, detect, and communicate with each
//! coding-agent CLI.

use serde::Serialize;

/// A single provider definition describing how to invoke and interact with
/// a coding-agent CLI.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderDefinition {
    /// Short unique identifier, e.g. "claude", "codex".
    pub id: &'static str,
    /// Human-readable name.
    pub name: &'static str,
    /// Primary CLI binary name.
    pub cli: &'static str,
    /// Shell command to install the CLI (if known).
    pub install_command: Option<&'static str>,
    /// URL to the provider's documentation.
    pub doc_url: Option<&'static str>,
    /// Arguments passed to the CLI to retrieve its version.
    pub version_args: &'static [&'static str],
    /// Flag that enables auto-approve / yolo mode.
    pub auto_approve_flag: Option<&'static str>,
    /// Flag used to pass an initial prompt as a CLI argument.
    pub initial_prompt_flag: Option<&'static str>,
    /// Flag (or subcommand fragment) to resume a previous session.
    pub resume_flag: Option<&'static str>,
    /// Extra arguments always appended when launching this provider.
    pub default_args: &'static [&'static str],
    /// When `true`, the initial prompt is delivered via keystroke injection
    /// (typing into the TUI after startup) rather than as a CLI argument.
    pub use_keystroke_injection: bool,
    /// Delay in milliseconds between injected keystrokes.
    pub keystroke_delay_ms: u64,
    /// Optional icon filename (relative to an asset directory).
    pub icon: Option<&'static str>,
}

/// Default keystroke delay used for providers that require injection.
const DEFAULT_KEYSTROKE_DELAY_MS: u64 = 12;

/// Static array of all known provider definitions.
///
/// Fields are sourced from `emdash/src/shared/providers/registry.ts`.
/// Order follows the emdash reference registry.
pub static PROVIDERS: &[ProviderDefinition] = &[
    // ── 1. codex ──────────────────────────────────────────────────────
    ProviderDefinition {
        id: "codex",
        name: "Codex",
        cli: "codex",
        install_command: Some("npm install -g @openai/codex"),
        doc_url: Some("https://github.com/openai/codex"),
        version_args: &["--version"],
        auto_approve_flag: Some("--full-auto"),
        initial_prompt_flag: None,
        resume_flag: Some("resume --last"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("openai.svg"),
    },
    // ── 2. claude ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "claude",
        name: "Claude Code",
        cli: "claude",
        install_command: Some("curl -fsSL https://claude.ai/install.sh | bash"),
        doc_url: Some("https://docs.anthropic.com/claude/docs/claude-code"),
        version_args: &["--version"],
        auto_approve_flag: Some("--dangerously-skip-permissions"),
        initial_prompt_flag: None,
        resume_flag: Some("-c -r"),
        default_args: &[],
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
        icon: Some("claude.png"),
    },
    // ── 3. qwen ───────────────────────────────────────────────────────
    ProviderDefinition {
        id: "qwen",
        name: "Qwen Code",
        cli: "qwen",
        install_command: Some("npm install -g @qwen-code/qwen-code"),
        doc_url: Some("https://github.com/QwenLM/qwen-code"),
        version_args: &["--version"],
        auto_approve_flag: Some("--yolo"),
        initial_prompt_flag: Some("-i"),
        resume_flag: Some("--continue"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("qwen.png"),
    },
    // ── 4. gemini ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "gemini",
        name: "Gemini",
        cli: "gemini",
        install_command: Some("npm install -g @google/gemini-cli"),
        doc_url: Some("https://github.com/google-gemini/gemini-cli"),
        version_args: &["--version"],
        auto_approve_flag: Some("--yolo"),
        initial_prompt_flag: Some("-i"),
        resume_flag: Some("--resume"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("gemini.png"),
    },
    // ── 5. cursor ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "cursor",
        name: "Cursor",
        cli: "cursor-agent",
        install_command: Some("curl https://cursor.com/install -fsS | bash"),
        doc_url: Some("https://cursor.sh"),
        version_args: &["--version"],
        auto_approve_flag: Some("-p"),
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("cursor.svg"),
    },
    // ── 6. copilot ────────────────────────────────────────────────────
    ProviderDefinition {
        id: "copilot",
        name: "GitHub Copilot",
        cli: "copilot",
        install_command: Some("npm install -g @github/copilot"),
        doc_url: Some("https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("gh-copilot.svg"),
    },
    // ── 7. amp ────────────────────────────────────────────────────────
    ProviderDefinition {
        id: "amp",
        name: "Amp",
        cli: "amp",
        install_command: Some("npm install -g @sourcegraph/amp@latest"),
        doc_url: Some("https://ampcode.com/manual#install"),
        version_args: &["--version"],
        auto_approve_flag: Some("--dangerously-allow-all"),
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
        icon: Some("ampcode.png"),
    },
    // ── 8. opencode ───────────────────────────────────────────────────
    ProviderDefinition {
        id: "opencode",
        name: "OpenCode",
        cli: "opencode",
        install_command: Some("npm install -g opencode-ai"),
        doc_url: Some("https://opencode.ai/docs/cli/"),
        version_args: &["--version"],
        auto_approve_flag: Some("--dangerously-skip-permissions"),
        initial_prompt_flag: Some(""),
        resume_flag: None,
        default_args: &["run"],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("opencode.png"),
    },
    // ── 9. goose ──────────────────────────────────────────────────────
    ProviderDefinition {
        id: "goose",
        name: "Goose",
        cli: "goose",
        install_command: Some(
            "curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh | bash",
        ),
        doc_url: Some("https://block.github.io/goose/docs/quickstart/"),
        version_args: &[],
        auto_approve_flag: None,
        initial_prompt_flag: Some("-t"),
        resume_flag: None,
        default_args: &["run", "-s"],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("goose.png"),
    },
    // ── 10. kimi ──────────────────────────────────────────────────────
    ProviderDefinition {
        id: "kimi",
        name: "Kimi",
        cli: "kimi",
        install_command: Some("uv tool install kimi-cli"),
        doc_url: Some("https://www.kimi.com/coding/docs/en/kimi-cli.html"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: Some("-c"),
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("kimi.png"),
    },
    // ── 11. kilocode ──────────────────────────────────────────────────
    ProviderDefinition {
        id: "kilocode",
        name: "Kilocode",
        cli: "kilocode",
        install_command: Some("npm install -g @kilocode/cli"),
        doc_url: Some("https://kilo.ai/docs/cli"),
        version_args: &["--version"],
        auto_approve_flag: Some("--auto"),
        initial_prompt_flag: None,
        resume_flag: Some("--continue"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("kilocode.png"),
    },
    // ── 12. kiro ──────────────────────────────────────────────────────
    ProviderDefinition {
        id: "kiro",
        name: "Kiro (AWS)",
        cli: "kiro-cli",
        install_command: Some("curl -fsSL https://cli.kiro.dev/install | bash"),
        doc_url: Some("https://kiro.dev/docs/cli/"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &["chat"],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("kiro.png"),
    },
    // ── 13. cline ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "cline",
        name: "Cline",
        cli: "cline",
        install_command: Some("npm install -g cline"),
        doc_url: Some("https://docs.cline.bot/cline-cli/overview"),
        version_args: &["help"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("cline.png"),
    },
    // ── 14. continue ──────────────────────────────────────────────────
    ProviderDefinition {
        id: "continue",
        name: "Continue",
        cli: "cn",
        install_command: Some("npm i -g @continuedev/cli"),
        doc_url: Some("https://docs.continue.dev/guides/cli"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: Some("-p"),
        resume_flag: Some("--resume"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("continue.png"),
    },
    // ── 15. codebuff ──────────────────────────────────────────────────
    ProviderDefinition {
        id: "codebuff",
        name: "Codebuff",
        cli: "codebuff",
        install_command: Some("npm install -g codebuff"),
        doc_url: Some("https://www.codebuff.com/docs/help/getting-started"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("codebuff.png"),
    },
    // ── 16. mistral ───────────────────────────────────────────────────
    ProviderDefinition {
        id: "mistral",
        name: "Mistral Vibe",
        cli: "vibe",
        install_command: Some("curl -LsSf https://mistral.ai/vibe/install.sh | bash"),
        doc_url: Some("https://github.com/mistralai/mistral-vibe"),
        version_args: &["-h"],
        auto_approve_flag: Some("--auto-approve"),
        initial_prompt_flag: Some("--prompt"),
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("mistral.png"),
    },
    // ── 17. droid ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "droid",
        name: "Droid",
        cli: "droid",
        install_command: Some("curl -fsSL https://app.factory.ai/cli | sh"),
        doc_url: Some("https://docs.factory.ai/cli/getting-started/quickstart"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: Some("-r"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("droid.svg"),
    },
    // ── 18. charm ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "charm",
        name: "Charm",
        cli: "crush",
        install_command: Some("npm install -g @charmland/crush"),
        doc_url: Some("https://github.com/charmbracelet/crush"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("charm.png"),
    },
    // ── 19. auggie ────────────────────────────────────────────────────
    ProviderDefinition {
        id: "auggie",
        name: "Auggie",
        cli: "auggie",
        install_command: Some("npm install -g @augmentcode/auggie"),
        doc_url: Some("https://docs.augmentcode.com/cli/overview"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &["--allow-indexing"],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("Auggie.svg"),
    },
    // ── 20. rovo ──────────────────────────────────────────────────────
    ProviderDefinition {
        id: "rovo",
        name: "Rovo Dev (Atlassian)",
        cli: "rovodev",
        install_command: Some("acli rovodev auth login"),
        doc_url: Some(
            "https://support.atlassian.com/rovo/docs/install-and-run-rovo-dev-cli-on-your-device/",
        ),
        version_args: &["--version"],
        auto_approve_flag: Some("--yolo"),
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("atlassian.png"),
    },
    // ── 21. pi ────────────────────────────────────────────────────────
    ProviderDefinition {
        id: "pi",
        name: "Pi",
        cli: "pi",
        install_command: Some("npm install -g @mariozechner/pi-coding-agent"),
        doc_url: Some("https://github.com/badlogic/pi-mono/tree/main/packages/coding-agent"),
        version_args: &["--version"],
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: Some("-c"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: Some("pi.png"),
    },
];

/// Look up a provider by its unique `id`.
pub fn get_provider(id: &str) -> Option<&'static ProviderDefinition> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// Returns `true` if the provider supports headless (non-TUI) invocation.
#[allow(dead_code)]
pub fn supports_headless(provider: &ProviderDefinition) -> bool {
    !provider.use_keystroke_injection
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Structural tests ────────────────────────────────────────────

    #[test]
    fn provider_count_matches_emdash() {
        // emdash/src/shared/providers/registry.ts defines 21 providers.
        assert_eq!(PROVIDERS.len(), 21, "provider count must match emdash");
    }

    #[test]
    fn all_emdash_ids_present() {
        // PROVIDER_IDS from emdash registry.ts
        let emdash_ids = [
            "codex", "claude", "qwen", "droid", "gemini", "cursor", "copilot", "amp", "opencode",
            "charm", "auggie", "goose", "kimi", "kilocode", "kiro", "rovo", "cline", "continue",
            "codebuff", "mistral", "pi",
        ];
        for id in &emdash_ids {
            assert!(
                get_provider(id).is_some(),
                "emdash provider '{}' missing from hence registry",
                id
            );
        }
    }

    #[test]
    fn no_extra_providers_beyond_emdash() {
        let emdash_ids: std::collections::HashSet<&str> = [
            "codex", "claude", "qwen", "droid", "gemini", "cursor", "copilot", "amp", "opencode",
            "charm", "auggie", "goose", "kimi", "kilocode", "kiro", "rovo", "cline", "continue",
            "codebuff", "mistral", "pi",
        ]
        .into_iter()
        .collect();
        for p in PROVIDERS {
            assert!(
                emdash_ids.contains(p.id),
                "provider '{}' not in emdash registry — add to emdash first",
                p.id
            );
        }
    }

    #[test]
    fn all_ids_unique() {
        let mut ids: Vec<&str> = PROVIDERS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PROVIDERS.len(), "duplicate provider ids found");
    }

    #[test]
    fn get_unknown_provider_returns_none() {
        assert!(get_provider("nonexistent").is_none());
    }

    #[test]
    fn keystroke_providers_have_delay() {
        for p in PROVIDERS {
            if p.use_keystroke_injection {
                assert!(
                    p.keystroke_delay_ms > 0,
                    "provider {} uses keystroke injection but has zero delay",
                    p.id
                );
            }
        }
    }

    #[test]
    fn only_keystroke_providers() {
        // amp and claude use keystroke injection (PTY-based prompt delivery).
        // Claude uses keystroke injection so it runs interactively under the
        // user's subscription rather than in -p pipe mode (which requires API credits).
        let expected_keystroke: std::collections::HashSet<&str> =
            ["amp", "claude"].into_iter().collect();
        for p in PROVIDERS {
            assert_eq!(
                p.use_keystroke_injection,
                expected_keystroke.contains(p.id),
                "provider '{}' keystroke_injection={} but expected {}",
                p.id,
                p.use_keystroke_injection,
                expected_keystroke.contains(p.id),
            );
        }
    }

    // ── Per-provider field verification (emdash source of truth) ────

    /// Helper: assert provider fields match emdash values.
    fn check(
        id: &str,
        cli: &str,
        auto_approve: Option<&str>,
        initial_prompt: Option<&str>,
        resume: Option<&str>,
        default_args: &[&str],
    ) {
        let p = get_provider(id).unwrap_or_else(|| panic!("missing provider '{}'", id));
        assert_eq!(p.cli, cli, "{}: cli", id);
        assert_eq!(
            p.auto_approve_flag, auto_approve,
            "{}: auto_approve_flag",
            id
        );
        assert_eq!(
            p.initial_prompt_flag, initial_prompt,
            "{}: initial_prompt_flag",
            id
        );
        assert_eq!(p.resume_flag, resume, "{}: resume_flag", id);
        assert_eq!(p.default_args, default_args, "{}: default_args", id);
    }

    #[test]
    fn codex_matches_emdash() {
        check(
            "codex",
            "codex",
            Some("--full-auto"),
            None,
            Some("resume --last"),
            &[],
        );
    }

    #[test]
    fn claude_matches_emdash() {
        // Claude Code uses PTY keystroke injection (interactive mode) rather
        // than -p (pipe/print mode) so the agent runs under the user's
        // subscription instead of requiring separate API credits.
        check(
            "claude",
            "claude",
            Some("--dangerously-skip-permissions"),
            None,
            Some("-c -r"),
            &[],
        );
    }

    #[test]
    fn qwen_matches_emdash() {
        check(
            "qwen",
            "qwen",
            Some("--yolo"),
            Some("-i"),
            Some("--continue"),
            &[],
        );
    }

    #[test]
    fn gemini_matches_emdash() {
        check(
            "gemini",
            "gemini",
            Some("--yolo"),
            Some("-i"),
            Some("--resume"),
            &[],
        );
    }

    #[test]
    fn cursor_matches_emdash() {
        check("cursor", "cursor-agent", Some("-p"), None, None, &[]);
    }

    #[test]
    fn copilot_matches_emdash() {
        check("copilot", "copilot", None, None, None, &[]);
    }

    #[test]
    fn amp_matches_emdash() {
        check(
            "amp",
            "amp",
            Some("--dangerously-allow-all"),
            None,
            None,
            &[],
        );
    }

    #[test]
    fn opencode_matches_emdash() {
        check(
            "opencode",
            "opencode",
            Some("--dangerously-skip-permissions"),
            Some(""),
            None,
            &["run"],
        );
    }

    #[test]
    fn goose_matches_emdash() {
        check("goose", "goose", None, Some("-t"), None, &["run", "-s"]);
    }

    #[test]
    fn kimi_matches_emdash() {
        check("kimi", "kimi", None, Some("-c"), None, &[]);
    }

    #[test]
    fn kilocode_matches_emdash() {
        check(
            "kilocode",
            "kilocode",
            Some("--auto"),
            None,
            Some("--continue"),
            &[],
        );
    }

    #[test]
    fn kiro_matches_emdash() {
        check("kiro", "kiro-cli", None, None, None, &["chat"]);
    }

    #[test]
    fn cline_matches_emdash() {
        let p = get_provider("cline").unwrap();
        assert_eq!(p.cli, "cline");
        assert_eq!(p.version_args, &["help"]);
    }

    #[test]
    fn continue_matches_emdash() {
        check("continue", "cn", None, Some("-p"), Some("--resume"), &[]);
    }

    #[test]
    fn codebuff_matches_emdash() {
        check("codebuff", "codebuff", None, None, None, &[]);
    }

    #[test]
    fn mistral_matches_emdash() {
        check(
            "mistral",
            "vibe",
            Some("--auto-approve"),
            Some("--prompt"),
            None,
            &[],
        );
    }

    #[test]
    fn droid_matches_emdash() {
        check("droid", "droid", None, None, Some("-r"), &[]);
    }

    #[test]
    fn charm_matches_emdash() {
        check("charm", "crush", None, None, None, &[]);
    }

    #[test]
    fn auggie_matches_emdash() {
        check("auggie", "auggie", None, None, None, &["--allow-indexing"]);
    }

    #[test]
    fn rovo_matches_emdash() {
        check("rovo", "rovodev", Some("--yolo"), None, None, &[]);
    }

    #[test]
    fn pi_matches_emdash() {
        check("pi", "pi", None, None, Some("-c"), &[]);
    }

    #[test]
    fn supports_headless_false_for_keystroke_providers() {
        for p in PROVIDERS {
            if p.use_keystroke_injection {
                assert!(
                    !supports_headless(p),
                    "provider '{}' uses keystroke injection but supports_headless returned true",
                    p.id
                );
            }
        }
    }

    #[test]
    fn supports_headless_true_for_cli_providers() {
        for p in PROVIDERS {
            if !p.use_keystroke_injection {
                assert!(
                    supports_headless(p),
                    "provider '{}' does not use keystroke injection but supports_headless returned false",
                    p.id
                );
            }
        }
    }
}
