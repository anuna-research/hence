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
/// The order follows the emdash reference registry.  Additional providers
/// that are not present in emdash (e.g. `aider`) are appended at the end.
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
        initial_prompt_flag: Some("-p"),
        resume_flag: Some("-c -r"),
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        auto_approve_flag: None,
        initial_prompt_flag: None,
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
        icon: Some("cline.png"),
    },
    // ── 14. continue-dev ──────────────────────────────────────────────
    ProviderDefinition {
        id: "continue-dev",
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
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
        use_keystroke_injection: true,
        keystroke_delay_ms: DEFAULT_KEYSTROKE_DELAY_MS,
        icon: Some("pi.png"),
    },
    // ── 22. aider ─────────────────────────────────────────────────────
    ProviderDefinition {
        id: "aider",
        name: "Aider",
        cli: "aider",
        install_command: Some("pip install aider-chat"),
        doc_url: Some("https://aider.chat"),
        version_args: &["--version"],
        auto_approve_flag: Some("--yes"),
        initial_prompt_flag: Some("--message"),
        resume_flag: None,
        default_args: &[],
        use_keystroke_injection: false,
        keystroke_delay_ms: 0,
        icon: None,
    },
];

/// Look up a provider by its unique `id`.
pub fn get_provider(id: &str) -> Option<&'static ProviderDefinition> {
    PROVIDERS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_count() {
        assert!(PROVIDERS.len() >= 22, "expected at least 22 providers");
    }

    #[test]
    fn get_known_provider() {
        let claude = get_provider("claude").expect("claude should exist");
        assert_eq!(claude.cli, "claude");
        assert_eq!(
            claude.auto_approve_flag,
            Some("--dangerously-skip-permissions")
        );
    }

    #[test]
    fn get_unknown_provider_returns_none() {
        assert!(get_provider("nonexistent").is_none());
    }

    #[test]
    fn all_ids_unique() {
        let mut ids: Vec<&str> = PROVIDERS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PROVIDERS.len(), "duplicate provider ids found");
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
}
