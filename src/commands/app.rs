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
    pub command: Option<Commands>,

    /// Agent name (overrides HENCE_AGENT env var)
    #[arg(long, global = true)]
    agent: Option<String>,

    /// Plan file or hence.run URL (overrides HENCE_PLAN env var)
    #[arg(short = 'f', long = "file", global = true, id = "plan_file")]
    plan_file: Option<String>,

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

    /// Resolve plan file: explicit --file/-f flag > HENCE_PLAN env var > None.
    pub fn file(&self) -> Option<String> {
        self.plan_file
            .clone()
            .or_else(|| std::env::var("HENCE_PLAN").ok())
    }
}

// ── Namespace sub-enums ──────────────────────────────────────

/// Plan management commands
#[derive(Subcommand, Debug)]
pub enum PlanCommands {
    /// Create a new plan from template
    Init {
        /// Output file path
        file: PathBuf,
        /// Template to use: "default", "discovery", "refinement", "race", or "experiment-loop"
        #[arg(long, default_value = "default")]
        template: String,
    },

    /// Check plan for errors and warnings
    Validate {
        /// Plan file
        file: Option<String>,
        /// Strict mode (warnings become errors)
        #[arg(long)]
        strict: bool,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show plan metadata from (meta plan ...) block
    Info {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show all derived conclusions
    #[command(long_about = "Show all derived conclusions\n\nDocs: https://hence.run/docs/plan")]
    Status {
        /// Plan file or hence.run URL
        file: Option<String>,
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

    /// Show task board (kanban view)
    #[command(long_about = "Show task board (kanban view)\n\nDocs: https://hence.run/docs/plan")]
    Board {
        /// Plan file or hence.run URL
        file: Option<String>,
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

    /// Show plan summary with progress
    #[command(long_about = "Show plan summary with progress\n\nDocs: https://hence.run/docs/plan")]
    Summary {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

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

    /// Review a plan for issues and ambiguities using a headless agent
    Review {
        /// Plan file or hence.run URL
        file: Option<String>,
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

    /// Decompose a task into subtasks using abduction-guided LLM expansion
    Decompose {
        /// Task name (without task- prefix, e.g. "auth" not "task-auth")
        task: String,
        /// Plan file
        file: Option<String>,
        /// Agent provider for decomposition (e.g. "claude", "codex")
        #[arg(long)]
        agent: Option<String>,
        /// Output file (default: stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Merge subtasks directly into the parent plan file
        #[arg(long)]
        merge: bool,
        /// Additional context for the decomposition prompt
        #[arg(long)]
        context: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
        /// Upper bound on subtasks generated (default: 8)
        #[arg(long)]
        max_subtasks: Option<usize>,
        /// Emit the assembled decomposition prompt to stdout and exit (no agent invocation)
        #[arg(long)]
        prompt_only: bool,
        /// Read the LLM's SPL response from stdin instead of invoking an agent
        #[arg(long = "stdin")]
        stdin_mode: bool,
    },

    /// Record an exploration finding, insight, or partial result
    #[command(
        long_about = "Record an exploration finding, insight, or partial result\n\nWorks on any plan. Operates in one of three modes:\n  Finding mode: --exploration N --finding slug\n  Insight mode:  --insight slug\n  Partial mode:  --partial slug\n\nDocs: https://hence.run/docs/plan"
    )]
    Journal {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Exploration number (required for finding mode)
        #[arg(long)]
        exploration: Option<u32>,
        /// Finding slug in kebab-case (required for finding mode)
        #[arg(long)]
        finding: Option<String>,
        /// Human-readable description (required)
        #[arg(long)]
        description: String,
        /// Confidence level: "high", "medium", "low"
        #[arg(long)]
        confidence: Option<String>,
        /// Approach this entry relates to
        #[arg(long)]
        approach: Option<String>,
        /// Name of earlier finding this extends
        #[arg(long)]
        builds_on: Option<String>,
        /// Name of earlier finding this replaces
        #[arg(long)]
        supersedes: Option<String>,
        /// Approach to defeat (asserts approach-NAME-defeated)
        #[arg(long)]
        defeat: Option<String>,
        /// Mark the referenced approach as promising (requires --approach)
        #[arg(long)]
        promising: bool,
        /// Record a cross-cutting insight (mutually exclusive with --finding/--partial)
        #[arg(long)]
        insight: Option<String>,
        /// Record a partial result (mutually exclusive with --finding/--insight)
        #[arg(long)]
        partial: Option<String>,
    },

    /// Show exploration findings, approaches, insights, and partials
    #[command(
        long_about = "Show exploration findings, approaches, insights, and partials\n\nScans conclusions by prefix (finding-*, approach-*, insight-*, partial-*). Works on any plan.\n\nDocs: https://hence.run/docs/plan"
    )]
    Findings {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },
}

/// Task lifecycle commands
#[derive(Subcommand, Debug)]
pub enum TaskCommands {
    /// Show next available actions for the current agent
    Next {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show agent-to-task assignments
    Assign {
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Mark a task as completed
    #[command(long_about = "Mark a task as completed\n\nDocs: https://hence.run/docs/task")]
    Complete {
        /// Task name (without task- prefix)
        task: String,
        /// Plan file or hence.run URL
        file: Option<String>,
    },

    /// Claim a task (mark as in-progress)
    #[command(
        long_about = "Claim a task (mark as in-progress)\n\nDocs: https://hence.run/docs/task"
    )]
    Claim {
        /// Task name
        task: String,
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Force claim even if task is not ready
        #[arg(long)]
        force: bool,
    },

    /// Release a claimed task
    #[command(long_about = "Release a claimed task\n\nDocs: https://hence.run/docs/task")]
    Unclaim {
        /// Task name
        task: String,
        /// Plan file or hence.run URL
        file: Option<String>,
    },

    /// Block a task with a reason
    #[command(long_about = "Block a task with a reason\n\nDocs: https://hence.run/docs/task")]
    Block {
        /// Task name
        task: String,
        /// Reason for blocking
        reason: String,
        /// Plan file or hence.run URL
        file: Option<String>,
    },

    /// Unblock a previously blocked task
    #[command(
        long_about = "Unblock a previously blocked task\n\nDocs: https://hence.run/docs/task"
    )]
    Unblock {
        /// Task name
        task: String,
        /// Plan file or hence.run URL
        file: Option<String>,
    },

    /// Assert new facts or rules into a plan
    #[command(
        long_about = "Assert new facts or rules into a plan\n\nDocs: https://hence.run/docs/task"
    )]
    Assert {
        /// SPL content to assert
        spl: String,
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Associate with a specific task
        #[arg(long)]
        task: Option<String>,
    },
}

/// Agent management commands
#[derive(Subcommand, Debug)]
pub enum AgentCommands {
    /// Spawn an agent to execute a task
    Spawn {
        /// Plan file or hence.run URL
        file: Option<String>,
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
        /// Lease TTL as ISO 8601 duration (e.g. "PT30M", "PT1H"); overridden by plan metadata
        #[arg(long)]
        lease_ttl: Option<String>,
        /// Idle timeout as ISO 8601 duration (e.g. "PT5M", "PT10M"); overridden by plan metadata idle-timeout
        #[arg(long)]
        idle_timeout: Option<String>,
        /// Wall-clock timeout as ISO 8601 duration (e.g. "PT60M", "PT2H"); overridden by plan metadata timeout
        #[arg(long)]
        timeout: Option<String>,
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
    Watch {
        /// Plan file(s) or hence.run URL. Multiple files are loaded as a combined theory.
        file: Vec<String>,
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

    /// Show this agent's Ed25519 public key
    #[command(
        long_about = "Show this agent's Ed25519 public key\n\nDocs: https://hence.run/docs/agent"
    )]
    Whoami {
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },
}

/// Remote plan commands
#[derive(Subcommand, Debug)]
pub enum RemoteCommands {
    /// Create a new hosted plan on hence.run
    #[command(
        long_about = "Create a new hosted plan on hence.run\n\nDocs: https://hence.run/docs/remote"
    )]
    New {
        /// Optional local file to upload
        file: Option<PathBuf>,
    },

    /// Copy between local, P2P, and remote plans
    #[command(
        long_about = "Copy between local, P2P, and remote plans\n\nDocs: https://hence.run/docs/remote"
    )]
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
    #[command(
        long_about = "List known plans (local, P2P, and remote)\n\nDocs: https://hence.run/docs/remote"
    )]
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
    #[command(
        long_about = "Start persistent P2P sync daemon for all registered plans\n\nDocs: https://hence.run/docs/remote"
    )]
    Serve {
        /// Listen address (default: /ip4/0.0.0.0/tcp/4001)
        #[arg(long, default_value = "/ip4/0.0.0.0/tcp/4001")]
        listen: String,
    },

    /// Forget a P2P plan (remove local replica and cached credentials)
    #[command(
        long_about = "Forget a P2P plan (remove local replica and cached credentials)\n\nDocs: https://hence.run/docs/remote"
    )]
    Forget {
        /// P2P passphrase (4 BIP-39 words, hyphen-separated). Reads from stdin if omitted.
        passphrase: Option<String>,
        /// Print what would happen without performing it
        #[arg(long)]
        dry_run: bool,
    },
}

/// Query and explanation commands
#[derive(Subcommand, Debug)]
pub enum QueryCommands {
    /// Show proof/derivation for a conclusion
    Explain {
        /// Literal to explain
        literal: String,
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Debug why something isn't provable
    WhyNot {
        /// Literal to check
        literal: String,
        /// Plan file or hence.run URL
        file: Option<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Abduction: what facts are needed to derive a literal
    Require {
        /// Goal literal
        literal: String,
        /// Plan file or hence.run URL
        file: Option<String>,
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
    Describe {
        /// Plan file or hence.run URL
        file: String,
        /// Rule or fact labels to describe
        labels: Vec<String>,
        /// Output in JSON format
        #[arg(long)]
        json: bool,
    },

    /// Show full reasoning trace
    Trace {
        /// Plan file
        file: Option<String>,
    },
}

/// Process mining commands
#[derive(Subcommand, Debug)]
pub enum LearnCommands {
    /// Extract event log from plan files
    #[command(
        long_about = "Extract event log from plan files\n\nDocs: https://hence.run/docs/learn"
    )]
    ExtractLog {
        /// Plan files
        files: Vec<PathBuf>,
        /// Output format: json or summary
        #[arg(long, default_value = "json")]
        format: Option<String>,
    },

    /// Mine rules from plan traces
    Rules {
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
    #[command(
        long_about = "Compare learned rules against existing\n\nDocs: https://hence.run/docs/learn"
    )]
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
}

// ── Main Commands enum ──────────────────────────────────────

#[derive(Subcommand, Debug)]
#[command(allow_external_subcommands = true)]
pub enum Commands {
    // ── Namespace subcommands (preferred) ─────────────────────
    /// Plan management: init, validate, info, status, board, summary, translate, review, decompose, journal, findings
    #[command(subcommand)]
    Plan(PlanCommands),

    /// Task lifecycle: next, assign, complete, claim, unclaim, block, unblock, assert
    #[command(name = "task", subcommand)]
    Task(TaskCommands),

    /// Agent management: spawn, watch, whoami
    #[command(subcommand)]
    Agent(AgentCommands),

    /// Remote plans: new, cp, ls, rm, serve, forget
    #[command(subcommand)]
    Remote(RemoteCommands),

    /// Query and explanation: explain, why-not, require, what-if, describe, trace
    #[command(subcommand)]
    Query(QueryCommands),

    /// Process mining: extract-log, rules, validate-rules
    #[command(name = "learn", subcommand)]
    Learn(LearnCommands),

    // ── Top-level commands (no namespace) ─────────────────────
    /// Output LLM reference for SPL/DFL format
    Llm {
        /// Format: "spl" or "dfl"
        format: Option<String>,
    },

    /// Generate shell completions
    Completions {
        /// Shell: bash, zsh, fish, powershell
        shell: clap_complete::Shell,
    },

    /// Install Claude Code skill
    Skill {
        /// Subcommand: "init"
        action: String,
    },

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
