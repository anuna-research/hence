# SPEC-010: CLI Guidelines Audit (clig.dev)

| Field | Value |
|---|---|
| ID | SPEC-010 |
| Title | CLI Guidelines Audit |
| Version | 1.0.0 |
| Date | 2026-02-22 |
| Status | Draft |
| Hence Version | 0.6.7 |
| Reference | [clig.dev](https://clig.dev/), USDD Agent Protocol v1.0.0 |

## Summary

Review of the `hence` CLI against the [Command Line Interface Guidelines](https://clig.dev/) and the USDD Agent Protocol. Identifies compliance gaps, prioritized action items, and specific code locations requiring changes.

---

## Verdicts at a Glance

| Category | Grade | Notes |
|---|---|---|
| Help & Discoverability | C | Clap defaults only, no examples, no guidance on empty invocation |
| Output & Formatting | B- | Good `--json` coverage, but no color, no TTY detection, no pager |
| Errors | C+ | Messages to stderr, some actionable hints, but many raw passthrough |
| Arguments & Flags | B | Consistent `--json` global pattern, good flag naming, a few gaps |
| Interactivity | B | REPL is solid, but no TTY-guarded prompts elsewhere |
| Subcommands | B- | Flat namespace works but is getting crowded at 37 commands |
| Robustness | C | No progress indication, no timeouts on some paths, no Ctrl-C handling |
| Configuration | B+ | Good layered config, XDG not followed, env vars well-defined |
| Future-proofing | B+ | Plugin system, `--json` everywhere, `allow_external_subcommands` |
| Naming & Distribution | A- | Single binary, memorable name, shell completions |

---

## 1. Help & Discoverability

**clig principle:** "Lead with examples. CLIs shouldn't require memorization."

### What's missing

- **No bare invocation behavior.** Running `hence` with no args shows clap's auto-generated usage text. clig recommends: show a brief description, 1-2 examples, and a pointer to `--help`. For a tool with 37 subcommands, the default wall of text is overwhelming.

- **No examples in help text.** None of the `/// doc comments` on subcommands in `src/commands/app.rs` include usage examples. clig is emphatic: "lead with examples." A user seeing `hence explain` for the first time needs `hence explain plan.spl ready-auth` not just "Show proof/derivation for a conclusion."

- **No `hence help <subcommand>` enrichment.** Clap provides this by default, but there's no enrichment — no "See also" links, no workflow suggestions (e.g., `hence claim` help should mention `hence next` and `hence complete`).

- **No web docs link.** The top-level `#[command(about)]` doesn't include a URL to hence.run docs or a GitHub issues link. clig: "include a support path in top-level help."

- **No `hence llm` mention in help.** This is a unique feature (LLM-friendly reference docs) that should be surfaced for new users.

### USDD cross-reference

The USDD protocol's emphasis on discoverability and "ambiguity resolution" maps directly to clig's discoverability guidance. The CLI is the primary interface for agents executing plans — if `hence next` output doesn't tell an agent what command to run next (it does, which is great), the workflow breaks.

### Recommendation

Bare invocation should show:

```
$ hence
hence — multi-agent plan coordination using defeasible logic

Quick start:
  hence init plan.spl          Create a new plan
  hence board plan.spl         View task board
  hence next plan.spl          See available tasks
  hence claim plan.spl auth    Claim a task

Run 'hence --help' for all commands, or 'hence llm' for the SPL reference.
```

---

## 2. Output & Formatting

**clig principle:** "Human-readable by default, machine-readable on demand."

### What's good

- Consistent `--json` flag across almost every read command
- NDJSON streaming via `--events` for spawn/watch — proper event protocol
- `hence next` prints copy-pasteable commands — exactly what clig recommends ("suggest next commands")
- `hence claim` shows next actions after mutation — good state-change feedback
- External board formatters via stdin pipe — very composable

### What's missing

- **No TTY detection.** Zero calls to `is_terminal()`, `isatty()`, or `atty` anywhere in the codebase. The tool produces identical output whether piped or interactive. clig: "Check if stdout is a TTY. If it is, show human-friendly output."

- **No color at all.** No ANSI color codes anywhere in the codebase. The kanban board, task states (Ready/Blocked/Done), validation errors vs warnings — all are prime candidates for color. clig: "Use color to highlight important information." The corollary: `NO_COLOR` / `--no-color` support is trivially satisfied by not having color, but the tool is missing a real opportunity.

- **No `--plain` flag.** Without color or formatting differences, there's no distinction between human and piped output modes. When color is eventually added, `--plain` will be needed.

- **No pager for large output.** `hence status` or `hence board` on a 200-task plan will scroll past the terminal. clig: "Page large output if stdout is a TTY."

- **`validate` prints errors to stdout, not stderr.** Lines 258-270 of `src/commands/validate.rs` print "Invalid SPL plan:" and "ERROR:" to stdout via `println!`. Only `CliError.exit()` writes to stderr. This means piping `hence validate plan.spl --json` will mix error prose and JSON on stdout.

- **`claim.rs` prints errors to stdout.** `src/commands/claim.rs:17-23`: `println!("Error: Task '{task}' not found...")` goes to stdout, then the function returns `Err(CliError)` which also writes to stderr. The user sees the error twice in different streams.

### Recommendations

1. Add `is-terminal` crate, gate human formatting on TTY detection
2. Add color for task states, error/warning labels, proof trees
3. Respect `NO_COLOR`, `TERM=dumb`, and add `--no-color` global flag
4. Route all diagnostic/error text through stderr, reserve stdout for data
5. Consider a pager for `board`, `status`, `trace` when output exceeds terminal height

---

## 3. Error Handling

**clig principle:** "Catch expected errors and rewrite for humans with actionable guidance."

### What's good

- `claim` on a non-existent task lists available tasks — actionable
- `claim` on a not-ready task suggests `hence why-not` — great cross-command guidance
- `board --format unknown` suggests built-in formats and explains `hence-board-{format}` lookup
- `--events -` and `--json` conflict is caught early with a clear message

### What's missing

- **Raw error passthrough.** The `From<SpindleError>`, `From<io::Error>`, `From<rusqlite::Error>`, `From<git2::Error>` impls in `src/error.rs` all do `.to_string()`, meaning the user sees raw library errors. An `io::Error` saying "No such file or directory (os error 2)" should be rewritten to "Plan file not found: {path}".

- **No structured error codes.** The only exit codes are 0 and 1. clig: "Map different failure modes to different non-zero codes." Validation failure, missing agent, parse error, network timeout, and permission denied are all exit code 1.

- **No bug-report path.** When an unexpected error occurs (e.g., a `rusqlite::Error`), there's no "This is a bug. Please report at..." guidance.

- **Duplicate error output.** Several commands print an error message via `println!` and then return `Err(CliError::new(...))` which prints again via `eprintln!`. The user sees a confusing double-print.

### USDD cross-reference

The USDD protocol's error response section says "DO NOT PROCEED — document the issue clearly — propose resolution." The `claim` command's not-ready error aligns well. Other commands could follow this pattern.

### Recommendations

1. Create a small set of semantic exit codes (2=parse error, 3=validation, 4=network, etc.)
2. Wrap `From` impls with context-aware error messages
3. Eliminate the `println!("Error: ...")` + `Err(CliError)` double-print pattern — use only `Err`
4. Add a GitHub issues URL to unexpected error output

---

## 4. Arguments & Flags

**clig principle:** "Prefer flags over positional args. Flags are more explicit and easier to extend."

### What's good

- Global `--agent` flag with env var fallback (`HENCE_AGENT`) — proper precedence
- Standard flag names: `--json`, `--verbose`/`-v`, `--force`, `--dry-run`, `--output`/`-o`
- `--force` on claim requires conscious opt-in for non-ready tasks
- Shell completions for bash/zsh/fish/powershell

### What's concerning

- **`file` is positional on every command.** `hence status plan.spl`, `hence claim plan.spl auth`, `hence board plan.spl` — the plan file is always the first positional arg. This is fine for muscle memory but means 37 commands all repeat the same required positional. A global `--file` / `-f` flag (or a `HENCE_PLAN` env var) would reduce repetition for users working on a single plan.

- **No `-h` short flag concern.** Clap provides `--help` and `-h` by default, so this is fine. But `--json` has no short form — `-j` would be useful given how frequently it's used.

- **`Skill { action: String }` is stringly typed.** It only accepts "init" and gives a poor error for anything else. Should be a clap `ValueEnum` or a nested subcommand.

- **Secrets in arguments.** `hence forget <passphrase>` takes the BIP-39 passphrase as a positional argument — visible in `ps` output and shell history. clig: "Never read secrets from flags." Should support reading from stdin or `--passphrase-file`.

- **No `--no-input` flag.** There's no way to globally suppress prompts for scripted usage. The REPL is the only interactive feature today, but `translate` and `review` spawn headless agents that could prompt.

### Recommendations

1. Add `HENCE_PLAN` env var and/or `--file`/`-f` global flag to avoid repeating the plan path
2. Read passphrase from stdin when not a TTY: `echo "word-word-word-word" | hence forget -`
3. Make `skill` use a proper subcommand enum

---

## 5. Subcommands

**clig principle:** "Be consistent. Use identical flag names, output formats, and naming patterns across all subcommands."

### What's concerning

- **Flat namespace at 37 commands.** The command list mixes verbs (`claim`, `complete`, `spawn`), nouns (`board`, `info`, `session`), questions (`why-not`, `what-if`), and meta-operations (`learn`, `translate`). clig recommends grouping into noun-verb pairs for complex tools (like `docker container create`).

- **Ambiguous naming.** `ls` lists plans, `sessions` lists sessions, `board` lists tasks. Three different patterns for "list things." `rm` archives (doesn't delete) — the name implies destruction per Unix convention.

- **`new` vs `init`.** `hence init` creates a local plan from a template. `hence new` creates a hosted plan on hence.run. The distinction is non-obvious — a user will try `hence new myplan.spl` and get confused.

- **`session` vs `sessions`.** Singular shows details, plural lists all. This follows Rails convention but not common CLI patterns. Consider `session show` / `session list` or `session` / `session --list`.

### Possible restructuring (non-prescriptive)

```
hence plan init|validate|info|translate|review|board|status|summary
hence task next|claim|unclaim|complete|block|unblock
hence remote new|cp|ls|rm|serve|forget
hence agent spawn|watch|whoami
hence session show|list
hence debug explain|why-not|require|what-if|trace|describe
hence mine extract-log|learn|validate-rules
```

---

## 6. Robustness

**clig principle:** "Responsiveness trumps speed. Output something within 100ms."

### What's missing

- **No progress indication.** `hence spawn` loads a plan, provisions a worktree, assembles a prompt, and launches an agent — all potentially slow. The only output is `eprintln!("Loading plan: {file}")` at `src/commands/spawn.rs:97`. No spinner, no progress bar, no elapsed-time indication. For a long `hence watch --spawn` loop, the user stares at a silent terminal.

- **No Ctrl-C handling.** There's no explicit signal handler in any command except `serve` (which uses tokio). If a user hits Ctrl-C during `hence spawn`, there's no "Gracefully stopping..." message, no cleanup of half-provisioned worktrees, and the PTY child process may be orphaned. clig: "Always handle SIGINT/SIGTERM. Announce exit before cleanup starts."

- **No network timeouts on remote operations.** P2P sync has configurable timeouts (2s/5s/30s), but `hence new`, `hence cp`, `hence rm` for hence.run URLs have no visible timeout configuration. clig: "Set network timeouts. Never hang indefinitely."

- **No idempotent recovery.** If `hence spawn` crashes after claiming a task but before completing, the task is stuck in "claimed" state. There's no `hence spawn --resume` or automatic stale-claim detection. clig: "Enable resuming failed operations."

### USDD cross-reference

The USDD protocol mandates observability (`OBS-###` signals). The CLI itself has no metrics, no structured logging, no trace IDs. For a tool orchestrating LLM agents (expensive, slow, flaky), this is a gap. Consider: `HENCE_DEBUG=1` for verbose structured logging to stderr, and OpenTelemetry spans for spawn/watch operations.

### Recommendations

1. Add `indicatif` crate for progress spinners on spawn, sync, and translate
2. Install a `ctrlc` handler that announces shutdown and cleans up worktrees
3. Add `--timeout` for remote/network operations
4. Detect and warn about stale claims (claimed but agent no longer running)

---

## 7. Configuration

**clig principle:** "Follow the XDG Base Directory Specification. Support layered configuration."

### What's good

- Two-tier config: `~/.hence/config.toml` (global) + `.hence/config.toml` (project) with local override
- Hook system with both global and local hooks directories
- Config covers providers, hooks, worktree provisioning, P2P bootstrap — well-factored

### What's missing

- **Not XDG-compliant.** Config lives at `~/.hence/` instead of `~/.config/hence/` (yet REPL history already uses `~/.config/hence/repl_history` — inconsistent). clig: "Follow the XDG Base Directory Specification."

- **No `HENCE_CONFIG` env var** to override config file location.

- **No `hence config` subcommand.** Users must hand-edit TOML. A `hence config show` / `hence config set` would improve discoverability.

- **`.env` file support absent.** clig recommends reading from `.env` for project-specific vars. `HENCE_AGENT` and `HENCE_PLAN` could benefit from this.

---

## 8. Future-proofing

**clig principle:** "Keep changes additive. Don't break backward compatibility."

### What's good

- `allow_external_subcommands` enables plugin discovery without code changes
- `--json` on every read command means machine interfaces are stable
- Board formatter plugins via `hence-board-{format}` — extensible without modifying core
- Validator plugins via `.hence/validators/` — same pattern

### What's concerning

- **No `--version` documented.** Clap provides it via `#[command(version)]`, but it's not mentioned in help text or docs. Important for bug reports.
- **No deprecation mechanism.** When commands inevitably change, there's no framework for warning users about deprecated flags or commands.

---

## 9. USDD Agent Protocol Alignment

The USDD protocol defines agents operating in a Vision -> Spec -> Plan -> Code -> Feedback loop. `hence` is the Plan execution engine. Key alignment points:

| USDD Principle | hence Status |
|---|---|
| Traceability (REQ->TEST->CODE->OBS) | `validate` checks plan consistency, but no REQ/TEST tracing |
| Observability Requirement | No structured logs, no metrics, no trace IDs — **gap** |
| Error Response: "DO NOT PROCEED" | `validate --strict` enforces this; `claim` blocks non-ready tasks |
| Modularity Mandate | Plugin system for formatters and validators — **good** |
| Test-First Principle | `--dry-run` on spawn/watch enables testing without execution |
| Security by Design | Passphrase in CLI args is a violation (visible in `ps`) |

---

## Priority Action Items

### P0 — Fix Now

| # | Issue | Location |
|---|---|---|
| 1 | Passphrase in args: `hence forget <passphrase>` visible in `ps`/history | `src/commands/app.rs:319` |
| 2 | Double error printing: `println!("Error: ...")` before `Err(CliError)` | `src/commands/claim.rs:17-23` |
| 3 | Errors to stdout: diagnostic output mixed with data on stdout | `src/commands/validate.rs:258-270`, `src/commands/claim.rs:17-23` |

### P1 — Next Release

| # | Issue | Location |
|---|---|---|
| 4 | Bare invocation: show brief help with examples, not clap's full usage dump | `src/commands/app.rs:12` |
| 5 | TTY detection: add `is-terminal`, gate formatting on it | Global |
| 6 | Ctrl-C handling: install signal handler, clean up worktrees on interrupt | `src/commands/spawn.rs`, `src/commands/watch.rs` |
| 7 | `HENCE_PLAN` env var: reduce plan file repetition across commands | `src/commands/app.rs` |
| 8 | Progress feedback: add spinners for spawn, sync, translate operations | `src/commands/spawn.rs`, `src/p2p.rs` |

### P2 — Roadmap

| # | Issue |
|---|---|
| 9 | Color: add task-state coloring, respect `NO_COLOR` |
| 10 | Subcommand grouping: consider `hence plan`, `hence task`, `hence agent` namespaces |
| 11 | XDG compliance: move config to `~/.config/hence/` |
| 12 | Structured exit codes: differentiate parse, validation, network, and permission errors |
| 13 | `HENCE_DEBUG`: structured debug logging for observability |
