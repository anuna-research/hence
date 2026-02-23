// SPDX-License-Identifier: AGPL-3.0-or-later

//! Clap-derived CLI argument parser and command enum.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// hence — multi-agent LLM plan coordination using defeasible logic
#[derive(Parser, Debug)]
#[command(
    name = "hence",
    version,
    about,
    long_about = "hence — multi-agent LLM plan coordination using defeasible logic\n\nDocumentation: https://hence.run/docs\n\nCommand namespaces:\n  Plan commands:   https://hence.run/docs/plan\n  Task lifecycle:  https://hence.run/docs/task\n  Agent commands:  https://hence.run/docs/agent\n  Remote plans:    https://hence.run/docs/remote\n  Query & explain: https://hence.run/docs/query\n  Process mining:  https://hence.run/docs/learn"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Agent name (overrides HENCE_AGENT env var)
    #[arg(long, global = true)]
    agent: Option<String>,

    /// Disable colored output (overrides NO_COLOR env var and TTY detection)
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Suppress non-essential stderr diagnostics (spinners, status messages)
    #[arg(short = 'q', long, global = true)]
    pub quiet: bool,
}

impl Cli {
    /// Resolve agent: explicit --agent flag > HENCE_AGENT env var > None.
    pub fn agent(&self) -> Option<String> {
        self.agent
            .clone()
            .or_else(|| std::env::var("HENCE_AGENT").ok())
    }
}

#[derive(Subcommand, Debug)]
#[command(allow_external_subcommands = true)]
pub enum Commands {
    // ── Display commands ─────────────────────────────────────
    /// Show all derived conclusions
    #[command(long_about = "Show all derived conclusions\n\nDocs: https://hence.run/docs/plan")]
    Status {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
        /// Show trust weights
        #[arg(long)]
        trust: bool,
        /// Reason as-of a specific time (ISO 8601)
        #[arg(long)]
        at: Option<String>,
        /// Trust policy file
        #[arg(long)]
        policy: Option<PathBuf>,
    },

    /// Show next available actions for the current agent
    #[command(long_about = "Show next available actions for the current agent\n\nDocs: https://hence.run/docs/plan")]
    Next {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show task board (kanban view)
    #[command(long_about = "Show task board (kanban view)\n\nDocs: https://hence.run/docs/plan")]
    Board {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
        /// Verbose output
        #[arg(short, long)]
        verbose: bool,
        /// Tree view of task dependencies
        #[arg(long)]
        tree: bool,
        /// DAG view of task dependencies
        #[arg(long)]
        dag: bool,
        /// Filter by agent
        #[arg(long)]
        agent: Option<String>,
        /// Output format (use external formatter plugin: hence-board-{format})
        #[arg(long)]
        format: Option<String>,
    },

    /// Show agent-to-task assignments
    #[command(long_about = "Show agent-to-task assignments\n\nDocs: https://hence.run/docs/agent")]
    Assign {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show plan summary with progress
    #[command(long_about = "Show plan summary with progress\n\nDocs: https://hence.run/docs/plan")]
    Summary {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    // ── Task lifecycle ───────────────────────────────────────
    /// Mark a task as completed
    #[command(long_about = "Mark a task as completed\n\nDocs: https://hence.run/docs/task")]
    Complete {
        /// Plan file or hence.run URL
        file: String,
        /// Task name (without task- prefix)
        task: String,
    },

    /// Claim a task (mark as in-progress)
    #[command(long_about = "Claim a task (mark as in-progress)\n\nDocs: https://hence.run/docs/task")]
    Claim {
        /// Plan file or hence.run URL
        file: String,
        /// Task name
        task: String,
        /// Force claim even if task is not ready
        #[arg(long)]
        force: bool,
    },

    /// Release a claimed task
    #[command(long_about = "Release a claimed task\n\nDocs: https://hence.run/docs/task")]
    Unclaim {
        /// Plan file or hence.run URL
        file: String,
        /// Task name
        task: String,
    },

    /// Block a task with a reason
    #[command(long_about = "Block a task with a reason\n\nDocs: https://hence.run/docs/task")]
    Block {
        /// Plan file or hence.run URL
        file: String,
        /// Task name
        task: String,
        /// Reason for blocking
        reason: String,
    },

    /// Unblock a previously blocked task
    #[command(long_about = "Unblock a previously blocked task\n\nDocs: https://hence.run/docs/task")]
    Unblock {
        /// Plan file or hence.run URL
        file: String,
        /// Task name
        task: String,
    },

    /// Assert new facts or rules into a plan
    #[command(long_about = "Assert new facts or rules into a plan\n\nDocs: https://hence.run/docs/task")]
    Assert {
        /// Plan file or hence.run URL
        file: String,
        /// SPL content to assert
        spl: String,
        /// Associate with a specific task
        #[arg(long)]
        task: Option<String>,
    },

    // ── Explanation commands ─────────────────────────────────
    /// Show proof/derivation for a conclusion
    #[command(long_about = "Show proof/derivation for a conclusion\n\nDocs: https://hence.run/docs/query")]
    Explain {
        /// Plan file or hence.run URL
        file: String,
        /// Literal to explain
        literal: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Debug why something isn't provable
    #[command(long_about = "Debug why something isn't provable\n\nDocs: https://hence.run/docs/query")]
    WhyNot {
        /// Plan file or hence.run URL
        file: String,
        /// Literal to check
        literal: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Abduction: what facts are needed to derive a literal
    #[command(long_about = "Abduction: what facts are needed to derive a literal\n\nDocs: https://hence.run/docs/query")]
    Require {
        /// Plan file or hence.run URL
        file: String,
        /// Goal literal
        literal: String,
        /// Verbose output
        #[arg(short, long)]
        verbose: bool,
        /// Assumed facts (comma-separated)
        #[arg(long)]
        assume: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Hypothetical reasoning: what changes if we add facts
    #[command(long_about = "Hypothetical reasoning: what changes if we add facts\n\nDocs: https://hence.run/docs/query")]
    WhatIf {
        /// Plan file or hence.run URL
        file: String,
        /// Facts to hypothetically add
        facts: Vec<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show rule/fact definitions and metadata
    #[command(long_about = "Show rule/fact definitions and metadata\n\nDocs: https://hence.run/docs/query")]
    Describe {
        /// Plan file or hence.run URL
        file: String,
        /// Rule or fact labels to describe
        labels: Vec<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    // ── Utility commands ─────────────────────────────────────
    /// Check plan for errors and warnings
    #[command(long_about = "Check plan for errors and warnings\n\nDocs: https://hence.run/docs/plan")]
    Validate {
        /// Plan file
        file: String,
        /// Strict mode (warnings become errors)
        #[arg(long)]
        strict: bool,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show full reasoning trace
    #[command(long_about = "Show full reasoning trace\n\nDocs: https://hence.run/docs/plan")]
    Trace {
        /// Plan file
        file: String,
    },

    /// Show plan metadata from (meta plan ...) block
    #[command(long_about = "Show plan metadata from (meta plan ...) block\n\nDocs: https://hence.run/docs/plan")]
    Info {
        /// Plan file or hence.run URL
        file: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Create a new plan from template
    #[command(long_about = "Create a new plan from template\n\nDocs: https://hence.run/docs/plan")]
    Init {
        /// Output file path
        file: PathBuf,
    },

    /// Output LLM reference for SPL/DFL format
    Llm {
        /// Format: "spl" or "dfl"
        format: Option<String>,
    },

    /// Show this agent's Ed25519 public key
    #[command(long_about = "Show this agent's Ed25519 public key\n\nDocs: https://hence.run/docs/agent")]
    Whoami {
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Generate shell completions
    Completions {
        /// Shell: bash, zsh, fish, powershell
        shell: clap_complete::Shell,
    },

    // ── Remote plan commands ─────────────────────────────────
    /// Create a new hosted plan on hence.run
    #[command(long_about = "Create a new hosted plan on hence.run\n\nDocs: https://hence.run/docs/remote")]
    New {
        /// Optional local file to upload
        file: Option<PathBuf>,
    },

    /// Copy between local, P2P, and remote plans
    #[command(long_about = "Copy between local, P2P, and remote plans\n\nDocs: https://hence.run/docs/remote")]
    Cp {
        /// Source (local path, passphrase, or hence.run URL)
        src: String,
        /// Destination (local path, passphrase, or hence.run URL)
        dst: Option<String>,
        /// Create a new P2P plan (generates a random passphrase)
        #[arg(long)]
        p2p: bool,
    },

    /// List known plans (local, P2P, and remote)
    #[command(long_about = "List known plans (local, P2P, and remote)\n\nDocs: https://hence.run/docs/remote")]
    Ls {
        /// Verbose output
        #[arg(short, long)]
        verbose: bool,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Archive a remote plan
    #[command(long_about = "Archive a remote plan\n\nDocs: https://hence.run/docs/remote")]
    Rm {
        /// hence.run URL
        url: String,
        /// Print what would happen without performing it
        #[arg(long)]
        dry_run: bool,
    },

    /// Start persistent P2P sync daemon for all registered plans
    #[command(long_about = "Start persistent P2P sync daemon for all registered plans\n\nDocs: https://hence.run/docs/remote")]
    Serve {
        /// Listen address (default: /ip4/0.0.0.0/tcp/4001)
        #[arg(long, default_value = "/ip4/0.0.0.0/tcp/4001")]
        listen: String,
    },

    /// Forget a P2P plan (remove local replica and cached credentials)
    #[command(long_about = "Forget a P2P plan (remove local replica and cached credentials)\n\nDocs: https://hence.run/docs/remote")]
    Forget {
        /// P2P passphrase (4 BIP-39 words, hyphen-separated). If omitted, read from stdin.
        passphrase: Option<String>,
        /// Print what would happen without performing it
        #[arg(long)]
        dry_run: bool,
    },

    // ── Process mining ───────────────────────────────────────
    /// Extract event log from plan files
    #[command(long_about = "Extract event log from plan files\n\nDocs: https://hence.run/docs/learn")]
    ExtractLog {
        /// Plan files
        files: Vec<PathBuf>,
        /// Output format: json or summary
        #[arg(long, default_value = "json")]
        format: Option<String>,
    },

    /// Mine rules from plan traces
    #[command(long_about = "Mine rules from plan traces\n\nDocs: https://hence.run/docs/learn")]
    Learn {
        /// Trace files
        files: Vec<PathBuf>,
        /// Output format: dfl, json, or summary
        #[arg(long, default_value = "dfl")]
        format: Option<String>,
        /// Minimum support threshold
        #[arg(long, default_value = "1")]
        min_support: usize,
        /// Minimum confidence threshold
        #[arg(long, default_value = "0.5")]
        min_confidence: f64,
    },

    /// Compare learned rules against existing
    #[command(long_about = "Compare learned rules against existing\n\nDocs: https://hence.run/docs/learn")]
    ValidateRules {
        /// Trace files
        traces: Vec<PathBuf>,
        /// Existing rules file to compare against
        #[arg(long)]
        against: PathBuf,
        /// Output format: summary or json
        #[arg(long, default_value = "summary")]
        format: Option<String>,
    },

    // ── Skill management ────────────────────────────────────
    /// Install Claude Code skill
    Skill {
        /// Subcommand: "init"
        action: String,
    },

    // ── Translation ───────────────────────────────────────────
    /// Translate a markdown specification into an SPL plan using a headless agent
    Translate {
        /// Markdown specification file
        spec: PathBuf,
        /// Agent provider for translation (e.g. "claude", "codex")
        #[arg(long)]
        agent: Option<String>,
        /// Output file (defaults to stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Additional context for the translation
        #[arg(long)]
        context: Option<String>,
    },

    // ── Plan review ───────────────────────────────────────────
    /// Review a plan for issues and ambiguities using a headless agent
    Review {
        /// Plan file or hence.run URL
        file: String,
        /// Agent provider for review (e.g. "claude", "codex")
        #[arg(long)]
        agent: Option<String>,
        /// Additional context for the review
        #[arg(long)]
        context: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    // ── Agent spawn ───────────────────────────────────────────
    /// Spawn an agent to execute a task
    #[command(long_about = "Spawn an agent to execute a task\n\nDocs: https://hence.run/docs/agent")]
    Spawn {
        /// Plan file or hence.run URL
        file: String,
        /// Agent provider (e.g. "claude", "codex")
        #[arg(long)]
        agent: Option<String>,
        /// Specific task to execute (auto-selects if omitted)
        #[arg(long)]
        task: Option<String>,
        /// Clean up worktree after completion
        #[arg(long)]
        cleanup: bool,
        /// Skip merge and result reporting (used by watch)
        #[arg(long)]
        no_merge: bool,
        /// Print assembled prompt to stderr (or stdout with --dry-run)
        #[arg(long)]
        show_prompt: bool,
        /// Dry run: assemble context but skip agent launch and evaluation
        #[arg(long)]
        dry_run: bool,
        /// Token budget for context assembly
        #[arg(long)]
        token_budget: Option<usize>,
        /// Trust evaluate-checks from plan meta (remote plans)
        #[arg(long)]
        trust_plan_checks: bool,
        /// Emit NDJSON events to file or "-" for stdout
        #[arg(long)]
        events: Option<String>,
        /// Session name to tag emitted events (requires --events)
        #[arg(long)]
        session: Option<String>,
        /// Output spawn result as JSON to stdout
        #[arg(long)]
        json: bool,
    },

    /// Watch a plan for state changes and optionally auto-spawn agents
    #[command(long_about = "Watch a plan for state changes and optionally auto-spawn agents\n\nDocs: https://hence.run/docs/agent")]
    Watch {
        /// Plan file or hence.run URL
        file: String,
        /// Auto-spawn agents for ready tasks
        #[arg(long)]
        spawn: bool,
        /// Clean up worktrees after task completion
        #[arg(long)]
        cleanup: bool,
        /// Maximum tasks to auto-spawn before exiting
        #[arg(long)]
        max_tasks: Option<usize>,
        /// Delay in seconds between task checks (default 5)
        #[arg(long, default_value = "5")]
        delay: u64,
        /// Enable worktree pool pre-allocation
        #[arg(long)]
        pool: bool,
        /// Dry run: pass --dry-run to spawned agents (requires --spawn)
        #[arg(long)]
        dry_run: bool,
        /// Emit NDJSON events to file or "-" for stdout
        #[arg(long)]
        events: Option<String>,
        /// Session name to tag emitted events (requires --events)
        #[arg(long)]
        session: Option<String>,
        /// Output state changes as JSON
        #[arg(long)]
        json: bool,
    },

    // ── Session management ────────────────────────────────────
    /// Show session details: load plan, reason over it, display task states
    #[command(name = "session")]
    Session {
        /// Session name
        name: String,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// List all sessions with status, timestamps, and plan path
    Sessions {
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    // ── Interactive ──────────────────────────────────────────
    /// Start interactive REPL
    Repl {
        /// Optional plan file to preload
        file: Option<PathBuf>,
    },

    // ── External subcommands (plugin discovery) ──────────────
    /// External plugin command (hence-{name} in PATH)
    #[command(external_subcommand)]
    External(Vec<String>),
}
