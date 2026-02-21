# SPEC-009: Thence Feature Adoption — Provisioning, Streaming, Simulation, and Plan Translation

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-009 |
| **Title** | Thence Feature Adoption |
| **Repository** | `hence` (CLI) |
| **Status** | Draft |
| **Depends on** | REQ-005 (spawn), REQ-006 (supervision), REQ-007 (watch hooks) |
| **Origin** | Feature analysis of [`thence`](https://codeberg.org/anuna/thence), a spec-driven supervisor for long-horizon coding runs derived from hence |

---

## Motivation

Thence is a focused exploration (~5.4K lines of Rust) that traded hence's breadth (21+ agents, remote coordination, process mining, REPL) for depth in a few areas: event-sourced state, markdown-first UX, structured run management, and worktree provisioning. Having validated these ideas in production use, six capabilities are ready to be adopted into hence proper. Each is independently valuable and independently shippable.

This specification covers six features in priority order:

| Priority | Feature | REQ | Effort | Impact |
|----------|---------|-----|--------|--------|
| 1 | Worktree file provisioning | REQ-008 | Low | Solves inability to use untracked files (.env, credentials) in agent worktrees |
| 2 | NDJSON event streaming | REQ-009 | Low | Structured observability for watch/spawn sessions |
| 3 | Simulation mode | REQ-010 | Low | Test spawn lifecycle without burning API tokens |
| 4 | Markdown-to-SPL plan translation | REQ-011 | Medium | Eliminates SPL as a barrier to entry for new users |
| 5 | Plan review phase | REQ-012 | Medium | Catches spec ambiguities before agent execution |
| 6 | Run sessions | REQ-013 | Medium | Groups spawned tasks into cohesive, resumable sessions |

---

## User Profiles

### User: Plan Author

**Role:** Developer writing plans for multi-agent execution
**Goals:** Get agents working on tasks with minimal ceremony; avoid learning SPL syntax upfront
**Constraints:** May not know defeasible logic; expects markdown-first workflows
**Daily workflow:** Write spec in markdown, run agents against it, observe progress, iterate

### User: DevOps Operator

**Role:** Engineer integrating hence into CI/CD or monitoring pipelines
**Goals:** Observe agent execution, trigger alerts on failure, replay sessions for debugging
**Constraints:** Needs structured, machine-parseable output; cannot rely on human-readable stderr
**Daily workflow:** Run `hence watch` in CI, pipe output to monitoring, alert on failures

### User: Agent Developer

**Role:** Developer testing hence integration with new agent providers
**Goals:** Validate spawn lifecycle without real agent execution; test worktree setup, context assembly, and evaluation in isolation
**Constraints:** Wants fast iteration cycles; cannot afford API token cost per test run
**Daily workflow:** Run `hence spawn --dry-run`, inspect worktree setup, verify context prompt, iterate

---

# REQ-008: Worktree File Provisioning

## Overview

Agent worktrees are created from the git index, which excludes untracked and gitignored files (.env, .env.local, credentials.json, certificates, local config). Agents that need these files — for running tests, connecting to services, or loading configuration — fail silently or with cryptic errors. Worktree file provisioning materializes specified files into each worktree before the agent starts.

**Depends on:** REQ-005 (worktree creation in `src/container/worktree.rs`)

---

## Motivation

The worktree isolation model (REQ-005) guarantees agents cannot interfere with each other or with the main working tree. This isolation comes at a cost: untracked files that the project depends on at runtime are absent. Today, users work around this by committing stub files, manually copying files post-worktree-creation, or disabling worktree isolation entirely. All three workarounds are fragile. Thence solved this with a TOML-based provisioning config that maps absolute source paths to relative worktree destinations, supporting both symlink and copy modes. This approach is proven and directly portable to hence.

---

## CLI Interface

No new CLI flags. Provisioning is configured entirely via `.hence/config.toml` (project-local) or `~/.hence/config.toml` (global). Project-local config takes precedence for provisioning rules, since the files to provision are project-specific.

---

## Data Contract

### CON-008.1: Provisioning Configuration Schema

Provisioning rules are declared in TOML config under the `worktree.provision.files` array:

```toml
# .hence/config.toml

[[worktree.provision.files]]
from = "/Users/dev/project/.env"
to = ".env"
required = true
mode = "symlink"

[[worktree.provision.files]]
from = "/Users/dev/project/.env.test"
to = ".env.test"
required = false
mode = "copy"

[[worktree.provision.files]]
from = "/Users/dev/certs/local-dev.pem"
to = "certs/local-dev.pem"
required = true
mode = "symlink"
```

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `from` | string | *required* | Absolute path to source file on the host filesystem |
| `to` | string | *required* | Relative path within the worktree where the file is materialized |
| `required` | bool | `true` | If `true`, provisioning fails when the source file does not exist. If `false`, a missing source is silently skipped. |
| `mode` | string | `"symlink"` | `"symlink"`: create a symbolic link (agent sees live updates if source changes). `"copy"`: copy the file content (agent sees a snapshot at worktree creation time). |

### CON-008.2: Validation Constraints

| Constraint | Rationale |
|-----------|-----------|
| `from` MUST be an absolute path | Relative paths are ambiguous — relative to CWD? Repo root? Config file location? Absolute removes ambiguity. |
| `to` MUST be a relative path | Destinations are relative to the worktree root. |
| `to` MUST NOT contain `..` components | Prevents directory traversal attacks where a provisioning rule could write outside the worktree boundary. |
| `from` MUST point to a regular file (not a directory, not a symlink to a directory) | Provisioning directories is out of scope; it introduces recursive copy/symlink semantics, permission handling, and conflict resolution that are unnecessary for the common case (.env, certificates, config files). |
| `mode` MUST be one of `"symlink"` or `"copy"` | Other modes (hardlink, bind mount) are unnecessary complexity. |

---

## Functional Requirements

### REQ-008.1: Configuration Loading

The system SHALL parse `[[worktree.provision.files]]` entries from the TOML config file and validate each entry against CON-008.2 constraints at config load time FOR all `hence spawn` and `hence watch --spawn` invocations WITH invalid entries producing a clear error message and aborting the spawn before worktree creation.

**Acceptance Criteria:**
- [ ] `[[worktree.provision.files]]` entries are parsed from `.hence/config.toml`
- [ ] `[[worktree.provision.files]]` entries are parsed from `~/.hence/config.toml`
- [ ] Project-local config entries take precedence over global entries (replace, not merge)
- [ ] Non-absolute `from` path produces error: `"provisioning 'from' must be an absolute path: {path}"`
- [ ] `to` path containing `..` produces error: `"provisioning 'to' must not contain '..': {path}"`
- [ ] `mode` value other than `"symlink"` or `"copy"` produces error
- [ ] Missing `from` or `to` field produces a TOML parse error
- [ ] Empty provisioning array (`[[worktree.provision.files]]` absent) is valid — no provisioning occurs

**Trace:**
- TEST-008.1
- CON-008.1, CON-008.2

---

### REQ-008.2: File Materialization

The system SHALL materialize each provisioning entry into the worktree after worktree creation and before agent launch FOR each `hence spawn` invocation WITH the following semantics:

1. **Source check**: Verify the source file exists and is a regular file (not a directory).
2. **Parent directory creation**: Create intermediate directories in the worktree for the destination path if they do not exist.
3. **Existing destination**: If a file already exists at the destination in the worktree (from the git index), remove it before provisioning.
4. **Symlink mode**: Create a symbolic link from `{worktree}/{to}` pointing to `{from}`.
5. **Copy mode**: Copy the file content from `{from}` to `{worktree}/{to}`, preserving file permissions.
6. **Required file missing**: If `required = true` and the source file does not exist, abort the spawn with error. The worktree is cleaned up.
7. **Optional file missing**: If `required = false` and the source file does not exist, skip silently and continue with the next entry.

**Acceptance Criteria:**
- [ ] Symlink mode creates a symbolic link from worktree destination to absolute source
- [ ] Copy mode copies file content and preserves permissions
- [ ] Missing required source aborts spawn with descriptive error
- [ ] Missing optional source is silently skipped
- [ ] Parent directories for `to` path are created automatically
- [ ] Existing files at destination are replaced
- [ ] Provisioning runs after worktree creation and before agent launch
- [ ] On provisioning failure, worktree is cleaned up (no orphan worktrees)

**Trace:**
- TEST-008.2
- CON-008.1

---

### REQ-008.3: Symlink vs Copy Trade-offs

The system SHALL support both `symlink` and `copy` modes to address two distinct use cases FOR provisioning untracked files WITH the following trade-off characteristics:

| Characteristic | `symlink` | `copy` |
|---------------|-----------|--------|
| **Agent sees updates** | Yes — reads resolve to source | No — snapshot at creation |
| **Source must persist** | Yes — dangling symlink if source deleted | No — copy is independent |
| **Disk usage** | Negligible (pointer) | Duplicates file per worktree |
| **Use case** | `.env`, config files (want live updates) | Certificates, credentials (want immutable snapshot) |

**Acceptance Criteria:**
- [ ] Symlink mode: modifying the source file is visible from the worktree
- [ ] Copy mode: modifying the source file is NOT visible from the worktree
- [ ] Default mode is `symlink` when `mode` is omitted from the TOML entry

**Trace:**
- TEST-008.3

---

## Files to Modify

### 1. `src/config.rs`

Add provisioning structs to the config model:

```rust
#[derive(Debug, Clone, Deserialize)]
pub struct WorktreeConfig {
    pub provision: Option<ProvisionConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProvisionConfig {
    pub files: Vec<ProvisionFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProvisionFile {
    pub from: String,
    pub to: String,
    #[serde(default = "default_required")]
    pub required: bool,
    #[serde(default = "default_mode")]
    pub mode: ProvisionMode,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProvisionMode {
    Symlink,
    Copy,
}
```

Add validation in the config loading path (CON-008.2 constraints).

### 2. `src/container/worktree.rs`

Add `provision_files(worktree_path: &Path, files: &[ProvisionFile]) -> Result<()>` function. Call it from `setup_worktree()` after worktree creation and before returning.

### 3. `src/commands/spawn.rs`

Pass provisioning config from loaded config to the worktree setup path. No new CLI arguments.

---

## Test Specifications

### TEST-008.1: Configuration Validation

Verify provisioning config parsing and constraint enforcement.

**Scenarios:**
1. Valid config with one symlink entry — parses successfully
2. Valid config with mix of symlink and copy entries — parses successfully
3. Relative `from` path — config load error with descriptive message
4. `to` containing `..` — config load error with descriptive message
5. Unknown `mode` value — config load error
6. Missing `from` field — TOML parse error
7. No provisioning section — valid config, empty provisioning list
8. Empty files array — valid config, no provisioning

---

### TEST-008.2: File Materialization

Verify files are correctly materialized in worktrees.

**Scenarios:**
1. Symlink mode creates symbolic link pointing to source
2. Copy mode copies file content to destination
3. Required source missing — spawn aborts with error, worktree cleaned up
4. Optional source missing — silently skipped, spawn proceeds
5. Destination parent directories created automatically
6. Existing file at destination replaced by provisioned file
7. Multiple provisioning entries all materialized

---

### TEST-008.3: Symlink vs Copy Behaviour

Verify mode-specific semantics.

**Scenarios:**
1. Symlink: source modification visible in worktree
2. Copy: source modification NOT visible in worktree
3. Default mode is symlink when omitted

---

## Architecture Decision Records

### ADR-008.1: Configuration-Driven vs CLI-Flag Provisioning

**Context:** Provisioning rules could be specified via CLI flags (`--provision-file /src/.env:.env:symlink`) or via TOML config. Thence uses TOML config.

**Decision:** TOML config only. No CLI flags for provisioning.

**Rationale:** Provisioning rules are project-specific and stable across runs. Embedding them in config avoids repetitive CLI invocations and enables version control of provisioning intent (`.hence/config.toml` can be committed). CLI flags are appropriate for per-invocation overrides (agent, timeout, task), not for structural project configuration.

**Consequences:**
- **Positive:** Zero CLI noise. Rules declared once, applied automatically.
- **Positive:** Config can be committed and shared across the team.
- **Negative:** Cannot override provisioning per-invocation without editing config. Acceptable because provisioning rules rarely change between runs.

---

### ADR-008.2: Replace vs Merge for Project-Local and Global Config

**Context:** When both `~/.hence/config.toml` and `.hence/config.toml` define provisioning rules, should they be merged (union of all entries) or should project-local replace global?

**Decision:** Project-local replaces global for provisioning. If `.hence/config.toml` defines `[[worktree.provision.files]]`, the global entries are ignored entirely.

**Rationale:** Merging introduces ambiguity: what happens when both configs provision the same `to` path? Which `mode` wins? Replacement is simple, predictable, and matches the mental model: "this project has its own provisioning rules." Users who want global defaults can omit the section from project-local config.

**Consequences:**
- **Positive:** No merge conflict resolution needed.
- **Positive:** Project config is self-contained — no need to inspect global config to understand what will be provisioned.
- **Negative:** Cannot inherit global defaults while adding project-specific entries. Acceptable because provisioning is inherently project-specific.

---

# REQ-009: NDJSON Event Streaming

## Overview

The `hence watch` loop and `hence spawn` lifecycle produce human-readable stderr output and optional `--json` structured output per cycle. NDJSON (Newline-Delimited JSON) event streaming adds a structured, append-only event log that captures every state transition, hook firing, spawn lifecycle event, and error as a discrete JSON object. This enables piping to `jq` for ad-hoc analysis, integration with monitoring dashboards, and post-hoc session replay.

**Depends on:** REQ-007 (watch hooks — complementary observability)

---

## Motivation

The existing `--json` flag on `hence watch` outputs the full plan state each cycle. This is useful for scripting but has limitations: (1) it emits the entire state, not incremental changes; (2) it is coupled to the watch loop — `hence spawn` has no equivalent; (3) downstream consumers must diff successive outputs to detect changes. NDJSON streaming emits discrete events as they occur, is available for both `watch` and `spawn`, and is trivially parseable by standard Unix tools.

Thence validates this approach with an NDJSON mirror (`--log path.ndjson`) that appends one JSON line per event to a file. The format is proven and directly portable.

---

## CLI Interface

```bash
# Stream events to a file
hence spawn plan.spl --agent claude --events spawn-events.ndjson

# Stream events to stdout (for piping)
hence spawn plan.spl --agent claude --events -

# Watch with event streaming
hence watch plan.spl --spawn --agent claude --events watch-events.ndjson

# Combine with existing flags
hence watch plan.spl --spawn --agent claude --json --events events.ndjson
```

The `--events` flag takes a file path or `-` for stdout. When using `-`, events go to stdout and all other human-readable output goes to stderr (which is already the default for status messages).

---

## Data Contract

### CON-009.1: NDJSON Event Schema

Each line is a self-contained JSON object with the following base fields:

```json
{
  "ts": "2026-02-22T10:30:00.000Z",
  "event": "task_claimed",
  "task": "auth",
  "plan": "plan.spl",
  "agent": "claude",
  "data": {}
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `ts` | string | yes | ISO 8601 UTC timestamp with millisecond precision |
| `event` | string | yes | Event type identifier (see event catalogue below) |
| `task` | string | no | Task identifier, when the event is task-scoped |
| `plan` | string | yes | Plan file path as provided to the command |
| `agent` | string | no | Agent name, when an agent is involved |
| `data` | object | yes | Event-specific payload (may be empty `{}`) |

### CON-009.2: Event Catalogue

**Spawn lifecycle events:**

| Event | Task-scoped | Data fields | Emitted by |
|-------|-------------|-------------|------------|
| `spawn_start` | yes | `{ worktree, provider, attempt }` | `spawn` |
| `spawn_claimed` | yes | `{ claim_id }` | `spawn` |
| `worktree_created` | yes | `{ path }` | `spawn` |
| `provision_file` | yes | `{ from, to, mode, skipped }` | `spawn` |
| `context_assembled` | yes | `{ token_count, layers }` | `spawn` |
| `agent_launched` | yes | `{ pid, command }` | `spawn` |
| `agent_exited` | yes | `{ exit_code, duration_secs }` | `spawn` |
| `evaluation_complete` | yes | `{ confidence, checks_passed, checks_failed }` | `spawn` |
| `merge_complete` | yes | `{ branch, commit }` | `spawn` |
| `spawn_complete` | yes | `{ outcome }` | `spawn` |
| `spawn_failed` | yes | `{ error }` | `spawn` |

**Watch lifecycle events:**

| Event | Task-scoped | Data fields | Emitted by |
|-------|-------------|-------------|------------|
| `watch_start` | no | `{ delay_secs, max_tasks, spawn_enabled }` | `watch` |
| `cycle_start` | no | `{ cycle }` | `watch` |
| `state_change` | yes | `{ previous, current }` | `watch` |
| `hook_fired` | yes | `{ pattern, command }` | `watch` |
| `watch_complete` | no | `{ cycles, tasks_spawned }` | `watch` |

**Error events:**

| Event | Task-scoped | Data fields | Emitted by |
|-------|-------------|-------------|------------|
| `error` | optional | `{ message, context }` | any |
| `warning` | optional | `{ message, context }` | any |

---

## Functional Requirements

### REQ-009.1: Event Sink

The system SHALL write one JSON object per line (NDJSON format) to the specified output target FOR every event emitted during a `hence spawn` or `hence watch` invocation WITH the following I/O semantics:

1. **File target**: Open the file in append mode. Create parent directories if they do not exist. If the file already exists, append to it (do not truncate). Flush after each line.
2. **Stdout target** (`-`): Write to stdout. Each line is flushed immediately. Human-readable output continues on stderr (unchanged behaviour).
3. **No target**: When `--events` is not specified, no event streaming occurs. Zero overhead.

**Acceptance Criteria:**
- [ ] `--events path.ndjson` writes events to the specified file in append mode
- [ ] `--events -` writes events to stdout
- [ ] Each event is a single JSON line terminated by `\n`
- [ ] Events are flushed after each write (no buffering across events)
- [ ] Parent directories are created if the events file path includes them
- [ ] Omitting `--events` produces no event output and no performance overhead
- [ ] Invalid file path (e.g., read-only directory) produces a clear error at startup

**Trace:**
- TEST-009.1

---

### REQ-009.2: Spawn Event Emission

The system SHALL emit spawn lifecycle events (CON-009.2) at each stage of the `hence spawn` lifecycle FOR every spawn invocation when `--events` is specified WITH events reflecting the actual state transitions observed.

**Acceptance Criteria:**
- [ ] `spawn_start` emitted before any work begins
- [ ] `spawn_claimed` emitted after task claim succeeds
- [ ] `worktree_created` emitted after worktree setup completes
- [ ] `provision_file` emitted for each provisioning entry (including skipped optional files)
- [ ] `context_assembled` emitted after context construction
- [ ] `agent_launched` emitted when the agent process starts
- [ ] `agent_exited` emitted when the agent process terminates (includes exit code and duration)
- [ ] `evaluation_complete` emitted after result evaluation
- [ ] `merge_complete` emitted after successful merge
- [ ] `spawn_complete` emitted on successful completion
- [ ] `spawn_failed` emitted on any failure (includes error message)
- [ ] Early failures (e.g., no ready task) emit `spawn_failed` without intermediate events

**Trace:**
- TEST-009.2

---

### REQ-009.3: Watch Event Emission

The system SHALL emit watch lifecycle events (CON-009.2) at each stage of the `hence watch` lifecycle FOR every watch invocation when `--events` is specified WITH events complementing (not replacing) existing `--json` output.

**Acceptance Criteria:**
- [ ] `watch_start` emitted at the beginning of the watch session
- [ ] `cycle_start` emitted at the beginning of each poll cycle
- [ ] `state_change` emitted for each task state transition detected
- [ ] `hook_fired` emitted for each conclusion hook triggered (REQ-007)
- [ ] `watch_complete` emitted when the watch loop exits
- [ ] `--events` and `--json` can be used simultaneously without interference
- [ ] `--events` without `--json` still emits events (they are independent)

**Trace:**
- TEST-009.3

---

## Files to Modify

### 1. `src/commands/app.rs`

Add `--events` argument to both `Spawn` and `Watch` variants:

```rust
/// Write NDJSON event stream to file (or "-" for stdout)
#[arg(long)]
events: Option<String>,
```

### 2. New file: `src/events.rs`

Event sink implementation:

- `EventSink` enum: `File(BufWriter<File>)`, `Stdout(Stdout)`, `Noop`
- `EventSink::open(target: Option<&str>) -> Result<EventSink>`
- `EventSink::emit(event: &Event) -> Result<()>`
- `Event` struct matching CON-009.1 schema
- Event builder helpers for each event type

### 3. `src/commands/spawn.rs`

Thread `EventSink` through the spawn lifecycle. Emit events at each stage.

### 4. `src/commands/watch.rs`

Thread `EventSink` through the watch loop. Emit events at each cycle and state change.

---

## Test Specifications

### TEST-009.1: Event Sink I/O

**Scenarios:**
1. `--events /tmp/test.ndjson` — file created, events appended, each line is valid JSON
2. `--events -` — events appear on stdout, status messages on stderr
3. No `--events` — no event output, no performance overhead
4. `--events /nonexistent/dir/events.ndjson` — parent directories created
5. `--events /readonly/events.ndjson` — startup error with clear message
6. Existing events file — new events appended, old content preserved

---

### TEST-009.2: Spawn Event Completeness

**Scenarios:**
1. Successful spawn — all lifecycle events emitted in order
2. Failed spawn (no ready task) — `spawn_start` + `spawn_failed`
3. Failed spawn (agent crash) — events up to `agent_exited` + `spawn_failed`
4. Each event has valid `ts`, `event`, `plan` fields
5. Task-scoped events have `task` field set

---

### TEST-009.3: Watch Event Completeness

**Scenarios:**
1. Watch with state changes — `watch_start` + `cycle_start` + `state_change` events
2. Watch with hooks — `hook_fired` events alongside hook execution
3. Watch exits — `watch_complete` emitted with summary
4. `--events` + `--json` — both outputs produced, no interference

---

## Architecture Decision Records

### ADR-009.1: NDJSON vs Structured Log Crate

**Context:** Event streaming could use a structured logging crate (tracing, slog) with JSON formatting, or a purpose-built NDJSON writer.

**Decision:** Purpose-built NDJSON writer. No logging crate dependency.

**Rationale:** Logging crates conflate diagnostic logs (debug, trace, warn) with domain events (task claimed, agent exited). The event stream is a domain-level concern with a stable schema (CON-009.1), not a diagnostic output. A purpose-built writer keeps the event schema explicit, avoids coupling to log-level filtering, and produces cleaner output (no log metadata, no span context). The implementation is ~50 lines of Rust.

**Consequences:**
- **Positive:** Clean, stable schema. No log framework coupling.
- **Positive:** Zero dependency addition.
- **Negative:** Diagnostic logs and domain events are separate streams. Users who want both must configure them independently. Acceptable because they serve different audiences (developers vs operators).

---

### ADR-009.2: Append Mode vs Rotation

**Context:** The events file could be truncated on each run (overwrite) or appended to (accumulate).

**Decision:** Append mode. No truncation. No rotation.

**Rationale:** Append mode enables multi-session analysis: a single events file can contain events from multiple `hence spawn` or `hence watch` invocations. Each event carries a `ts` and `plan` field, making it trivially filterable. Rotation and truncation are best handled by external tools (logrotate, pipe to `tee`, periodic `> file`), not by hence.

**Consequences:**
- **Positive:** Multi-session analysis without merging files.
- **Positive:** No file management complexity in hence.
- **Negative:** File grows unboundedly. Acceptable for CLI tool — users manage their own disk.

---

# REQ-010: Simulation Mode (Dry Run)

## Overview

Simulation mode (`--dry-run`) runs the full `hence spawn` lifecycle — task selection, claiming, worktree creation, context assembly, evaluation scaffolding — without launching an actual agent process. This enables testing the spawn pipeline, validating plan structure, verifying provisioning configuration, and inspecting assembled context prompts without consuming API tokens.

**Depends on:** REQ-005 (spawn lifecycle)

---

## Motivation

Testing the spawn lifecycle today requires a real agent execution, which is slow (~minutes), expensive (API tokens), and introduces nondeterminism (agent output varies). Developers building new plans, configuring provisioning, or debugging context assembly need a fast feedback loop. Thence validates this with `--simulate`, which stubs the agent subprocess to return successfully. Hence's version goes further: `--dry-run` also prints the assembled context prompt (via `--show-prompt`), enabling prompt engineering iteration without agent execution.

---

## CLI Interface

```bash
# Dry run: full lifecycle minus agent execution
hence spawn plan.spl --agent claude --dry-run

# Dry run with context prompt inspection
hence spawn plan.spl --agent claude --dry-run --show-prompt

# Dry run with event streaming
hence spawn plan.spl --agent claude --dry-run --events events.ndjson

# Watch with dry-run spawns
hence watch plan.spl --spawn --agent claude --dry-run
```

---

## Functional Requirements

### REQ-010.1: Dry Run Lifecycle

The system SHALL execute the full `hence spawn` lifecycle except agent process launch when `--dry-run` is specified FOR each spawn invocation WITH the following behaviour:

1. **Task selection**: Normal — query plan, find ready task
2. **Task claiming**: Normal — claim the task in the plan
3. **Worktree creation**: Normal — create isolated worktree
4. **File provisioning**: Normal — materialize provisioned files
5. **Context assembly**: Normal — construct the full context prompt
6. **Agent launch**: SKIPPED — no agent process is started
7. **Evaluation**: SKIPPED — no output to evaluate
8. **Completion**: Report `dry_run_complete` instead of running the agent. Do NOT assert `completed-{task}` in the plan.
9. **Cleanup**: Worktree is retained for inspection (not cleaned up automatically)

**Acceptance Criteria:**
- [ ] `--dry-run` completes without launching an agent process
- [ ] Task is claimed in the plan (claim is visible to `hence board`)
- [ ] Worktree is created and provisioned files are materialized
- [ ] Context prompt is assembled (visible with `--show-prompt`)
- [ ] No completion fact is asserted in the plan
- [ ] Worktree is retained after dry run for manual inspection
- [ ] Exit code is 0 on success
- [ ] `--dry-run` works with `--events` (emits events up to `context_assembled`, then `dry_run_complete`)
- [ ] `--dry-run` works with `hence watch --spawn` (each spawn is dry-run)

**Trace:**
- TEST-010.1

---

### REQ-010.2: Claim Cleanup After Dry Run

The system SHALL unclaim the task after a dry run completes, leaving the task in its pre-spawn state FOR each `--dry-run` invocation WITH the claim retracted by appending a release fact to the plan.

**Rationale:** Dry runs should not permanently consume tasks. If the claim persists, subsequent `hence next` or `hence spawn` invocations will skip the task, which is confusing when the user intended only to test the pipeline.

**Acceptance Criteria:**
- [ ] After `--dry-run`, the task is no longer claimed
- [ ] The task appears as `ready` in `hence board`
- [ ] Subsequent `hence spawn` can claim the same task

**Trace:**
- TEST-010.2

---

## Files to Modify

### 1. `src/commands/app.rs`

Add `--dry-run` flag to `Spawn` and `Watch` variants:

```rust
/// Run full lifecycle without launching agent (for testing)
#[arg(long)]
dry_run: bool,
```

### 2. `src/commands/spawn.rs`

After context assembly, check `dry_run` flag. If set, skip agent launch and evaluation. Print summary. Unclaim task. Optionally print context prompt if `--show-prompt` is also set.

### 3. `src/commands/watch.rs`

Pass `dry_run` flag through to each spawned task.

---

## Test Specifications

### TEST-010.1: Dry Run Lifecycle

**Scenarios:**
1. `--dry-run` completes successfully without agent process
2. Worktree is created and contains provisioned files
3. Context prompt is assembled (verify with `--show-prompt`)
4. No `completed-{task}` fact appears in the plan
5. `--dry-run` with `--events` emits lifecycle events up to `dry_run_complete`
6. `--dry-run` works with `hence watch --spawn` (spawns are dry-run, watch loop continues)

---

### TEST-010.2: Claim Cleanup

**Scenarios:**
1. After `--dry-run`, task is no longer claimed in the plan
2. `hence board` shows task as `ready` after dry run
3. Subsequent `hence spawn` can claim the same task
4. Worktree is retained for inspection (not auto-cleaned)

---

## Architecture Decision Records

### ADR-010.1: Claim and Unclaim vs Skip Claim

**Context:** Dry run could either (A) claim and then unclaim the task, or (B) skip claiming entirely.

**Decision:** Claim and unclaim (A).

**Rationale:** The point of dry run is to test the full pipeline. Claiming exercises the plan mutation path and validates that the task is actually claimable (dependencies satisfied, not already claimed, not blocked). Skipping the claim would miss validation errors that only surface during claim. Unclaiming after completion leaves the plan in a clean state.

**Consequences:**
- **Positive:** Exercises the full claim path, catching real errors.
- **Positive:** Plan is clean after dry run — no permanent side effects.
- **Negative:** Brief window where the task is claimed. In a multi-agent scenario, another agent could observe the claim and skip the task. Acceptable because dry-run is a development tool, not a production workflow.

---

# REQ-011: Markdown-to-SPL Plan Translation

## Overview

New users must learn Spindle Lisp (SPL) syntax to write plans. This is a significant barrier to entry: SPL is a niche language, its syntax is unfamiliar to most developers, and the mapping from "what I want to do" to "SPL facts and rules" requires understanding defeasible logic concepts (strict rules, defeasible rules, defeaters, superiority). Markdown-to-SPL translation uses an LLM agent to convert natural-language markdown specifications into valid SPL plans, making hence accessible to users who have never seen SPL.

**Depends on:** REQ-005 (provider registry for agent invocation)

---

## Motivation

Thence's most impactful UX feature is its plan translator: users write markdown specs and an LLM converts them to SPL. The translation is validated (parsed by spindle), sanity-checked (at least one task, at least one initially-ready task, no cyclic dependencies), and presented for human approval before execution. This eliminates SPL as a prerequisite for using the tool.

Hence already has the reasoning engine, the provider registry, and the task extraction logic. What's missing is the translation step: a command that takes markdown in and produces a valid `.spl` file.

---

## CLI Interface

```bash
# Translate a markdown spec to SPL
hence translate spec.md --agent claude -o plan.spl

# Translate and print to stdout (for piping)
hence translate spec.md --agent claude

# Translate with custom prompt context
hence translate spec.md --agent claude --context "This is a Rust project using Axum"
```

---

## Data Contract

### CON-011.1: Markdown Spec Format

The input markdown is free-form. The translator accepts any of these patterns:

**Structured task list:**
```markdown
# Project Spec

- auth: Implement JWT authentication | deps= | checks=cargo test
- api: Build REST endpoints | deps=auth | checks=cargo test
- ui: Frontend dashboard | deps=api | checks=npm test
```

**Prose specification:**
```markdown
# Authentication System

We need a JWT-based authentication system. Users should be able to
register with email and password, log in, and receive a token.
The token should expire after 24 hours.

After auth is working, build REST API endpoints for user management.
The API depends on auth being complete.

Finally, build a React dashboard that consumes the API.
```

**Mixed format:**
```markdown
# Sprint 14

## Goals
Improve performance and add caching layer.

## Tasks
- cache: Add Redis caching to API responses | deps=
- perf: Profile and optimize hot paths | deps=cache
- bench: Run benchmarks and document results | deps=perf
```

### CON-011.2: Translation Output Contract

The translator agent MUST produce valid SPL output. The output is parsed by spindle-parser and validated before being written. The translator generates:

1. **Task facts**: `(given (task {id}))` for each identified task
2. **Dependency rules**: Defeasible rules encoding `deps=` relationships
3. **Task metadata**: `(meta {id} (description "..."))` annotations
4. **Lifecycle rules**: Standard ready/blocked/completed derivation rules

If the translator cannot produce valid SPL (ambiguous spec, contradictory requirements), it MUST output a structured error explaining what is unclear, rather than producing invalid SPL.

### CON-011.3: Validation Pipeline

After translation, the output passes through:

1. **SPL parse check**: spindle-parser accepts the output as syntactically valid SPL
2. **Sanity checks**:
   - Plan has at least one task
   - At least one task has no dependencies (initially ready)
   - No cyclic dependencies
   - All dependency references resolve to declared tasks
3. **Human confirmation**: The translated plan is displayed for human approval before being written to the output file

---

## Functional Requirements

### REQ-011.1: Translation Command

The system SHALL provide a `hence translate` subcommand that reads a markdown file, invokes an LLM agent to produce SPL, validates the output, and writes the result FOR any markdown specification WITH the following pipeline:

1. Read the markdown file
2. Assemble a translation prompt containing: the markdown spec, SPL syntax reference, example translations, and optional user-provided context
3. Invoke the specified agent via the provider registry (REQ-005)
4. Extract SPL output from the agent's response
5. Validate the SPL via spindle-parser
6. Run sanity checks (CON-011.3)
7. Display the translated plan for human review
8. On confirmation, write to the output file (or stdout)

**Acceptance Criteria:**
- [ ] `hence translate spec.md --agent claude -o plan.spl` produces a valid SPL file
- [ ] `hence translate spec.md --agent claude` prints SPL to stdout
- [ ] Structured task lists are correctly mapped to SPL facts and rules
- [ ] Prose specifications are interpreted and decomposed into tasks
- [ ] Invalid SPL output from the agent triggers an error with the parse failure
- [ ] Sanity check failures produce descriptive error messages
- [ ] The translated plan is displayed for human review before writing
- [ ] `--context` flag provides additional context to the translator prompt

**Trace:**
- TEST-011.1
- CON-011.1, CON-011.2, CON-011.3

---

### REQ-011.2: SPL Syntax Reference Prompt

The system SHALL include a concise SPL syntax reference in the translation prompt FOR every translation invocation WITH the reference covering the constructs needed for plan authoring:

- Facts: `(given (task auth))`
- Strict rules: `(always rule-id condition conclusion)`
- Defeasible rules: `(normally rule-id condition conclusion)`
- Defeaters: `(defeater rule-id condition conclusion)`
- Superiority: `(prefer r2 r1)`
- Conjunctions: `(and a b c)`
- Negation: `(neg conclusion)`
- Metadata: `(meta task-id (key "value"))`

**Rationale:** The LLM agent needs sufficient SPL knowledge to produce valid output. Including a reference in the prompt is more reliable than assuming the model's training data includes SPL documentation.

**Acceptance Criteria:**
- [ ] Translation prompt includes SPL syntax reference
- [ ] Reference covers all constructs listed above
- [ ] Reference includes at least two worked examples (structured + prose input → SPL output)

**Trace:**
- TEST-011.2

---

### REQ-011.3: Translation Error Recovery

The system SHALL handle translation failures gracefully FOR any markdown input WITH the following recovery behaviour:

1. **Agent produces invalid SPL**: Display the parse error and the raw agent output. Offer to retry (up to 2 retries).
2. **Agent produces valid SPL that fails sanity checks**: Display the sanity check failure. Offer to retry with the failure context appended to the prompt.
3. **Agent cannot decompose the spec**: Display the agent's explanation of what is unclear. Exit with non-zero status.

**Acceptance Criteria:**
- [ ] Invalid SPL triggers retry with error context
- [ ] Sanity check failure triggers retry with failure details
- [ ] Maximum 2 retries before giving up
- [ ] All failures produce clear, actionable error messages
- [ ] Raw agent output is available for debugging (printed to stderr on failure)

**Trace:**
- TEST-011.3

---

## Files to Modify

### 1. `src/commands/app.rs`

Add `Translate` subcommand:

```rust
Translate {
    /// Markdown specification file
    spec: PathBuf,

    /// Agent to use for translation
    #[arg(long)]
    agent: String,

    /// Output file (defaults to stdout)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Additional context for the translator
    #[arg(long)]
    context: Option<String>,
}
```

### 2. New file: `src/commands/translate.rs`

Translation pipeline implementation:
- Prompt assembly with SPL reference
- Agent invocation via provider registry
- SPL extraction from agent response
- Validation via spindle-parser
- Sanity checks
- Human confirmation flow
- Output writing

### 3. New file: `src/translate/spl_reference.rs`

Embedded SPL syntax reference string for inclusion in translation prompts. Maintained as a `const &str` so it can be updated without changing the translation logic.

---

## Test Specifications

### TEST-011.1: Translation Pipeline

**Scenarios:**
1. Structured task list → valid SPL with task facts and dependency rules
2. Prose specification → valid SPL with extracted tasks
3. Mixed format → valid SPL
4. Output written to file with `-o` flag
5. Output printed to stdout when `-o` omitted
6. `--context` flag appended to translation prompt

---

### TEST-011.2: Validation

**Scenarios:**
1. Valid SPL passes spindle-parser validation
2. At least one task extracted
3. At least one initially-ready task (no deps)
4. All dependency references resolve
5. No cyclic dependencies detected

---

### TEST-011.3: Error Recovery

**Scenarios:**
1. Invalid SPL → retry with error context → success on retry
2. Sanity check failure → retry → success
3. Persistent failure after 2 retries → clear error message, non-zero exit
4. Agent explanation of unclear spec → displayed to user

---

## Architecture Decision Records

### ADR-011.1: Subcommand vs Automatic Translation

**Context:** Translation could be (A) a separate `hence translate` subcommand, or (B) automatic detection in `hence spawn` when the plan file has a `.md` extension.

**Decision:** Separate subcommand (A).

**Rationale:** Automatic translation conflates two concerns: plan creation (one-time, human-reviewed) and plan execution (repeatable, automated). The translated SPL is a durable artifact that should be version-controlled, reviewed, and iterated on. Automatic translation on every spawn would re-invoke the LLM, producing potentially different plans each time, and bypass human review of the plan structure. A separate command makes the translation step explicit and its output inspectable.

**Consequences:**
- **Positive:** Clear separation between plan creation and plan execution.
- **Positive:** Translated plan is a stable, versionable artifact.
- **Positive:** Human reviews the plan before any agent executes against it.
- **Negative:** Two-step workflow (`translate` then `spawn`) instead of one. Acceptable because plan creation is infrequent compared to plan execution.

---

# REQ-012: Plan Review Phase

## Overview

Plan review is a pre-execution validation step where an LLM reviewer examines the plan (SPL or translated from markdown) for completeness, feasibility, missing dependencies, and ambiguity before any agent is spawned against it. Catching plan-level issues early avoids wasted agent execution, failed tasks, and manual debugging of dependency cycles or underspecified objectives.

**Depends on:** REQ-005 (provider registry), REQ-011 (optional — review can apply to hand-written SPL plans too)

---

## Motivation

Thence enforces a mandatory spec review gate: a reviewer LLM reads the spec and plan, flags ambiguities, and the run pauses for human input before implementation begins. This catches issues that syntactic validation (spindle-parser) and sanity checks (REQ-011.3) cannot: objectives that are too vague to implement, missing acceptance criteria, tasks that depend on external services not mentioned in the spec, and contradictory requirements.

Hence can adopt this as an optional `hence review` command rather than a mandatory gate, preserving hence's philosophy of composable commands over enforced workflows.

---

## CLI Interface

```bash
# Review a plan
hence review plan.spl --agent claude

# Review with context about the project
hence review plan.spl --agent claude --context "Rust + Axum web API"

# Review a freshly translated plan
hence translate spec.md --agent claude -o plan.spl && hence review plan.spl --agent claude
```

---

## Functional Requirements

### REQ-012.1: Review Command

The system SHALL provide a `hence review` subcommand that reads a plan file, invokes an LLM reviewer to analyse it, and presents findings to the user FOR any valid SPL plan WITH the following output:

1. **Findings list**: Each finding has a severity (`error`, `warning`, `info`) and a description
2. **Task-level feedback**: Findings linked to specific tasks where applicable
3. **Summary**: Overall assessment (ready for execution / needs revision)

**Acceptance Criteria:**
- [ ] `hence review plan.spl --agent claude` produces a structured findings report
- [ ] Findings include severity level and descriptive text
- [ ] Findings reference specific tasks where applicable
- [ ] Summary indicates whether the plan is ready for execution
- [ ] Review does not modify the plan file
- [ ] `--context` flag provides project context to the reviewer
- [ ] Exit code 0 if no errors; exit code 1 if errors found

**Trace:**
- TEST-012.1

---

### REQ-012.2: Ambiguity Detection

The system SHALL instruct the reviewer to detect common plan ambiguities FOR every review invocation WITH the following checklist embedded in the review prompt:

1. Are all task objectives specific enough to implement without clarification?
2. Do all tasks have acceptance criteria (explicit or inferrable)?
3. Are dependency relationships complete (no missing edges)?
4. Are there tasks that should depend on each other but don't?
5. Are there external dependencies (APIs, services, databases) that are assumed but not declared?
6. Are there contradictory objectives between tasks?
7. Are check commands appropriate for the task objectives?

**Acceptance Criteria:**
- [ ] Review prompt includes the ambiguity checklist
- [ ] Reviewer flags vague objectives as warnings
- [ ] Reviewer flags missing dependencies as errors
- [ ] Reviewer flags contradictions as errors
- [ ] Reviewer flags missing external dependencies as warnings

**Trace:**
- TEST-012.2

---

## Files to Modify

### 1. `src/commands/app.rs`

Add `Review` subcommand:

```rust
Review {
    /// Plan file to review
    plan: PathBuf,

    /// Agent to use for review
    #[arg(long)]
    agent: String,

    /// Additional project context
    #[arg(long)]
    context: Option<String>,
}
```

### 2. New file: `src/commands/review.rs`

Review pipeline implementation:
- Load and parse plan
- Assemble review prompt with ambiguity checklist
- Invoke reviewer agent
- Parse structured findings from response
- Display findings with severity
- Print summary and set exit code

---

## Test Specifications

### TEST-012.1: Review Pipeline

**Scenarios:**
1. Well-formed plan produces findings report with summary
2. Findings include severity and description
3. Plan file is not modified by review
4. `--context` flag provides additional context
5. Exit code 0 for plan with no errors
6. Exit code 1 for plan with errors

---

### TEST-012.2: Ambiguity Detection

**Scenarios:**
1. Plan with vague objectives flagged as warnings
2. Plan with missing dependency edges flagged as errors
3. Plan with undeclared external dependencies flagged as warnings
4. Well-structured plan receives positive assessment

---

# REQ-013: Run Sessions

## Overview

A run session groups a set of spawned tasks into a cohesive unit with a shared identifier, frozen plan snapshot, and aggregate state tracking. Today, each `hence spawn` is independent — there is no concept of "this set of spawns was part of the same effort." Run sessions provide this grouping, enabling session-scoped event streams, aggregate progress reporting, and post-hoc analysis of multi-task execution campaigns.

**Depends on:** REQ-009 (event streaming), REQ-005 (spawn lifecycle)

---

## Motivation

Thence's run model groups all work under a run ID: the spec is frozen (SHA256 hash), all events are run-scoped, and the supervisor tracks aggregate state (all tasks closed → run complete). Hence's `watch` command approximates this (it runs continuously until all tasks are done), but there is no persistent session concept: if the watch loop is interrupted and restarted, the new invocation has no knowledge of the previous one.

Run sessions add a lightweight session layer: a session ID, a frozen plan snapshot, and session-scoped event aggregation. This is not the full event-sourced architecture of thence (hence's plan-as-coordination-log is fundamentally different from thence's SQLite event store), but it provides the key benefits: grouping, resumability awareness, and aggregate state.

---

## CLI Interface

```bash
# Start a named session
hence watch plan.spl --spawn --agent claude --session sprint-14

# Resume a session (plan changes since session start produce a warning)
hence watch plan.spl --spawn --agent claude --session sprint-14

# View session state
hence session sprint-14

# List sessions
hence sessions

# Session with event streaming
hence watch plan.spl --spawn --agent claude --session sprint-14 --events sprint-14.ndjson
```

---

## Functional Requirements

### REQ-013.1: Session Lifecycle

The system SHALL create and track run sessions when `--session` is specified on `hence watch` or `hence spawn` FOR each invocation WITH the following lifecycle:

1. **Session creation**: On first use of a session name, create a session record in `~/.hence/sessions.json` with: session ID (the name), plan path, plan SHA256 hash, creation timestamp, and status (`active`).
2. **Session resume**: On subsequent use of the same session name, load the existing session. If the plan file's SHA256 has changed since session creation, emit a warning (plan has been modified since session started) but continue.
3. **Session completion**: When `hence watch` exits with all tasks completed, update session status to `completed` with a completion timestamp.
4. **Session metadata**: Each session records cumulative stats: tasks spawned, tasks completed, tasks failed, total duration.

**Acceptance Criteria:**
- [ ] `--session name` creates a new session on first use
- [ ] `--session name` resumes an existing session on subsequent use
- [ ] Plan SHA256 change triggers a warning but does not block resumption
- [ ] Session status transitions: `active` → `completed`
- [ ] Session stats track tasks spawned, completed, and failed
- [ ] Sessions persist across process restarts (stored in `~/.hence/sessions.json`)
- [ ] `hence session name` displays session details
- [ ] `hence sessions` lists all sessions with status and timestamps

**Trace:**
- TEST-013.1

---

### REQ-013.2: Session-Scoped Events

The system SHALL tag all NDJSON events (REQ-009) with the session identifier when `--session` and `--events` are both specified FOR each event emitted WITH the following addition to the event schema:

```json
{
  "session": "sprint-14",
  "ts": "...",
  "event": "...",
  ...
}
```

The `session` field is omitted when `--session` is not specified (backward compatible).

**Acceptance Criteria:**
- [ ] Events include `session` field when `--session` is specified
- [ ] Events omit `session` field when `--session` is not specified
- [ ] Session field value matches the `--session` argument exactly

**Trace:**
- TEST-013.2

---

## Files to Modify

### 1. `src/commands/app.rs`

Add `--session` argument to `Watch` and `Spawn` variants. Add `Session` and `Sessions` subcommands.

### 2. New file: `src/session.rs`

Session management:
- `Session` struct with id, plan path, plan hash, timestamps, stats, status
- `SessionStore` for reading/writing `~/.hence/sessions.json`
- `SessionStore::get_or_create(name, plan_path) -> Session`
- `SessionStore::update(session) -> Result<()>`
- `SessionStore::list() -> Vec<Session>`

### 3. `src/commands/watch.rs`

Thread session through watch loop. Update session stats on each spawn completion.

### 4. `src/events.rs`

Add optional `session` field to Event struct.

### 5. New file: `src/commands/session.rs`

Session inspection and listing commands.

---

## Test Specifications

### TEST-013.1: Session Lifecycle

**Scenarios:**
1. First `--session sprint-14` creates a new session record
2. Second `--session sprint-14` resumes existing session
3. Plan SHA256 change emits warning on resume
4. All tasks completed → session status becomes `completed`
5. Session stats track cumulative task counts
6. `hence sessions` lists all sessions
7. `hence session sprint-14` shows session details

---

### TEST-013.2: Session-Scoped Events

**Scenarios:**
1. `--session` + `--events` → events contain `session` field
2. `--events` without `--session` → events omit `session` field
3. Session field value matches CLI argument

---

## Architecture Decision Records

### ADR-013.1: JSON File vs SQLite for Session Storage

**Context:** Session state could be stored in a JSON file or a SQLite database. Thence uses SQLite for its event store.

**Decision:** JSON file (`~/.hence/sessions.json`).

**Rationale:** Sessions are a lightweight metadata layer, not a high-throughput event store. The expected number of sessions is small (tens to low hundreds). JSON is human-readable, trivially inspectable, and requires no additional dependency (hence already depends on serde_json). SQLite would be appropriate if sessions accumulated thousands of entries or required complex queries, neither of which applies here. If hence later adopts a full event store (closer to thence's architecture), sessions can be migrated.

**Consequences:**
- **Positive:** Zero new dependencies. Human-readable storage.
- **Positive:** Users can inspect and manually edit sessions.
- **Negative:** No concurrent write safety (file-level locking needed if multiple processes update simultaneously). Acceptable because `--session` is typically used by a single watch process at a time.
- **Negative:** No query capability beyond full-file load. Acceptable given small expected size.

---

# Traceability Matrix

```
REQ-008 (Worktree File Provisioning)
  ├── CON-008.1 (Configuration Schema)
  ├── CON-008.2 (Validation Constraints)
  ├── REQ-008.1 → TEST-008.1
  ├── REQ-008.2 → TEST-008.2
  ├── REQ-008.3 → TEST-008.3
  ├── ADR-008.1 (Config vs CLI)
  └── ADR-008.2 (Replace vs Merge)

REQ-009 (NDJSON Event Streaming)
  ├── CON-009.1 (Event Schema)
  ├── CON-009.2 (Event Catalogue)
  ├── REQ-009.1 → TEST-009.1
  ├── REQ-009.2 → TEST-009.2
  ├── REQ-009.3 → TEST-009.3
  ├── ADR-009.1 (NDJSON vs Log Crate)
  └── ADR-009.2 (Append vs Rotation)

REQ-010 (Simulation Mode)
  ├── REQ-010.1 → TEST-010.1
  ├── REQ-010.2 → TEST-010.2
  └── ADR-010.1 (Claim and Unclaim vs Skip)

REQ-011 (Markdown-to-SPL Translation)
  ├── CON-011.1 (Markdown Spec Format)
  ├── CON-011.2 (Translation Output Contract)
  ├── CON-011.3 (Validation Pipeline)
  ├── REQ-011.1 → TEST-011.1
  ├── REQ-011.2 → TEST-011.2
  ├── REQ-011.3 → TEST-011.3
  └── ADR-011.1 (Subcommand vs Automatic)

REQ-012 (Plan Review Phase)
  ├── REQ-012.1 → TEST-012.1
  └── REQ-012.2 → TEST-012.2

REQ-013 (Run Sessions)
  ├── REQ-013.1 → TEST-013.1
  ├── REQ-013.2 → TEST-013.2
  └── ADR-013.1 (JSON vs SQLite)
```

---

## Dependency Graph

```
REQ-008 (Provisioning)  ──────────────────────────┐
                                                   │
REQ-009 (NDJSON Events) ──────────────────────────┤
                                                   │
REQ-010 (Dry Run)       ─── depends on REQ-008 ──┤
                                                   ├── all depend on REQ-005 (spawn)
REQ-011 (Translate)     ──────────────────────────┤
                                                   │
REQ-012 (Review)        ─── optionally after 011 ─┤
                                                   │
REQ-013 (Sessions)      ─── depends on REQ-009 ──┘
```

REQ-008, REQ-009, REQ-010, and REQ-011 are independently implementable. REQ-012 benefits from REQ-011 (review translated plans) but works on hand-written SPL plans too. REQ-013 depends on REQ-009 for session-scoped events.

---

## Implementation Order

Recommended implementation sequence, optimizing for independent shippability and incremental value:

1. **REQ-008** (Provisioning) — Zero new commands, low risk, immediate value for all `hence spawn` users
2. **REQ-009** (NDJSON Events) — Foundation for observability, unblocks REQ-013
3. **REQ-010** (Dry Run) — Benefits from REQ-008 (can test provisioning without agent)
4. **REQ-011** (Translate) — Highest UX impact, requires prompt engineering iteration
5. **REQ-012** (Review) — Natural companion to REQ-011
6. **REQ-013** (Sessions) — Requires REQ-009, capstone feature

---

**END OF SPECIFICATION**
