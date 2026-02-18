# SPEC-008: Hence Plugin Extensibility

| Field | Value |
|-------|-------|
| **ID** | SPEC-008 |
| **Title** | Hence Plugin Extensibility |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-02-18 |
| **Author** | agent:architect |
| **Traces** | IMPL-008 |

---

## 1. Overview

Hence is a CLI for multi-agent task coordination using defeasible logic. Today, all commands, output formatters, agent providers, validators, and lifecycle hooks are compiled into the binary. Adding any new behavior requires modifying Rust source and recompiling.

This specification defines a plugin system that allows users and tool authors to extend Hence at runtime without modifying its source code. The design prioritizes the simplest mechanism that covers the highest-value extension points, following the constitutional principle of simplicity.

---

## 2. User Profiles

### 2.1 Plugin Author

```
# User: Plugin Author
Role: Developer building custom Hence extensions
Goals:
  - Add new commands to Hence without forking the repository
  - Customize output formats for team-specific dashboards
  - Integrate Hence with internal tooling (CI, Slack, custom agents)
Constraints:
  - May not have Rust expertise (prefers script-based plugins)
  - Expects a simple discovery and installation workflow
  - Needs clear documentation and examples
Daily workflow:
  1. Identify a missing capability in Hence
  2. Write a plugin (script or compiled)
  3. Install it locally or share with team
  4. Test it against real plans
```

### 2.2 Plan Author

```
# User: Plan Author
Role: Engineer writing SPL plans for multi-agent coordination
Goals:
  - Attach custom validation rules to plans
  - Configure agent providers per-plan without global changes
  - Define lifecycle hooks that run before/after task execution
Constraints:
  - Works within SPL/plan files, prefers declarative configuration
  - Expects plugins to compose with existing hence commands
  - Needs plan-level overrides of global plugin configuration
Daily workflow:
  1. Write or update an SPL plan
  2. Configure plan-specific plugins in .hence/config.toml
  3. Run hence board / hence next and see plugin effects
  4. Share plan + config with team
```

### 2.3 Agent Operator

```
# User: Agent Operator
Role: DevOps/platform engineer running hence spawn/watch in production
Goals:
  - Register custom agent providers (internal LLM endpoints)
  - Add observability hooks (metrics, structured logging)
  - Enforce organizational policies via validator plugins
Constraints:
  - Needs plugins that are stable and don't break the spawn loop
  - Requires clear error handling when plugins fail
  - Expects plugins to be configurable via environment variables
Daily workflow:
  1. Configure hence with organization-specific plugins
  2. Run hence watch with custom providers
  3. Monitor plugin behavior via logs
  4. Update plugins without redeploying hence binary
```

---

## 3. Happy Paths

### 3.1 Happy Path: Install and Use a Custom Command Plugin

```
Preconditions:
  - Hence v0.7+ installed
  - Plugin author has written a script-based command plugin

Steps:
  1. Author creates executable `hence-todo` in PATH
     → hence discovers it as subcommand `hence todo`
  2. User runs `hence todo plan.spl`
     → hence invokes `hence-todo plan.spl`, passing stdin/stdout
  3. User runs `hence todo --help`
     → hence invokes `hence-todo --help`, plugin shows its own help
  4. User runs `hence help`
     → hence lists `todo` under "External Commands" section

Postconditions:
  - Custom command is available without recompilation
  - Plugin receives the same arguments the user typed after the subcommand name

Failure modes:
  - Plugin not found in PATH → hence prints "unknown command: todo. Did you mean...?"
  - Plugin exits non-zero → hence propagates the exit code
  - Plugin is not executable → hence prints permission error with fix suggestion
```

### 3.2 Happy Path: Register a Custom Agent Provider

```
Preconditions:
  - Hence v0.7+ installed
  - User has a custom LLM CLI tool `myagent`

Steps:
  1. User creates ~/.hence/config.toml with provider definition
     → Provider is registered at next hence invocation
  2. User runs `hence spawn plan.spl --agent me` on a task with `(meta task-x (provider "myagent"))`
     → hence finds "myagent" in config, uses its CLI path and flags
  3. User runs `hence spawn plan.spl --agent me` with no provider meta
     → hence falls back to default provider detection (unchanged behavior)

Postconditions:
  - Custom provider is used for task execution
  - Provider definition persists across sessions

Failure modes:
  - Provider CLI not found → hence prints "provider 'myagent' CLI not found at /path"
  - Config syntax error → hence prints parse error with line number
  - Provider missing required fields → hence prints validation error listing missing fields
```

### 3.3 Happy Path: Add Lifecycle Hooks

```
Preconditions:
  - Hence v0.7+ installed
  - User wants to send Slack notification on task completion

Steps:
  1. User creates ~/.hence/hooks/post-complete.sh
     → Hook is executable, receives task name and plan file as arguments
  2. User runs `hence complete plan.spl auth --agent coder`
     → hence completes the task, then invokes post-complete.sh with args
  3. Hook sends Slack notification
     → User sees "Task completed. Hook post-complete ran successfully."
  4. Hook fails (exits non-zero)
     → Task is still completed. Hence prints warning: "Hook post-complete failed (exit 1)"

Postconditions:
  - Task state change is committed regardless of hook outcome
  - Hook runs after the state change, not before (non-blocking)

Failure modes:
  - Hook script not executable → hence prints warning, continues
  - Hook times out (>30s default) → hence kills process, prints warning
  - Hook path doesn't exist → silently skipped (no error)
```

### 3.4 Happy Path: Plan-Level Validation Rules

```
Preconditions:
  - Hence v0.7+ installed
  - Team has custom validation rules (e.g., "all tasks must have descriptions")

Steps:
  1. User creates .hence/validators/require-descriptions.sh
     → Script receives plan file path as $1, outputs JSON diagnostics to stdout
  2. User runs `hence validate plan.spl`
     → Built-in validation runs first, then custom validators execute
  3. Custom validator outputs warnings
     → hence displays them alongside built-in warnings, prefixed with validator name
  4. User runs `hence validate plan.spl --strict`
     → Custom validator warnings become errors (exit 1)

Postconditions:
  - Custom validation is composable with built-in validation
  - Validators are plan-scoped (local .hence/) or global (~/.hence/)

Failure modes:
  - Validator script fails → hence prints warning, continues with built-in results
  - Validator outputs malformed JSON → hence prints parse error, skips that validator
  - Validator hangs → killed after timeout, warning printed
```

---

## 4. Requirements

### 4.1 Functional Requirements

#### REQ-001: External Command Discovery

The system SHALL discover external commands by searching PATH for executables matching the pattern `hence-{name}` and SHALL make them available as `hence {name} [args...]` FOR all users WITH the command appearing in `hence help` output under an "External Commands" section.

Trace:
- TEST-001
- CON-001

#### REQ-002: External Command Execution

The system SHALL execute external commands by invoking the discovered executable with all remaining arguments passed through unmodified, inheriting the current environment (including `HENCE_AGENT`), and SHALL propagate the plugin's exit code as hence's exit code FOR all users WITH stdin, stdout, and stderr connected to the terminal.

Trace:
- TEST-002
- CON-001

#### REQ-003: Configuration File Loading

The system SHALL load configuration from `~/.hence/config.toml` (global) and `.hence/config.toml` (plan-local), with plan-local values overriding global values FOR all users WITH configuration available before command dispatch.

Trace:
- TEST-003
- CON-002

#### REQ-004: Custom Agent Provider Registration

The system SHALL allow users to register custom agent providers via configuration, specifying at minimum: `id`, `name`, `cli` (path or command), and `initial_prompt_flag`, and SHALL make these providers available to `hence spawn` and `hence watch` FOR agent operators WITH providers selectable via `(meta task-X (provider "custom-id"))` in plan files.

Trace:
- TEST-004
- CON-003

#### REQ-005: Lifecycle Hook Execution

The system SHALL execute hook scripts at defined lifecycle points (post-claim, post-complete, post-block, post-unblock, post-assert, post-plan-complete) by invoking executables found in `~/.hence/hooks/` and `.hence/hooks/` directories FOR all users WITH the plan file path, task name, and agent name passed as arguments. The post-plan-complete hook SHALL fire automatically when `hence complete` causes all tasks in the plan to reach the completed state.

Trace:
- TEST-005
- CON-004

#### REQ-006: Hook Failure Isolation

The system SHALL complete the primary operation (claim, complete, block, etc.) regardless of hook execution outcome and SHALL print a warning to stderr when a hook exits non-zero or times out, WITHOUT altering the command's exit code FOR all users WITH hook timeout configurable (default: 30 seconds).

Trace:
- TEST-006

#### REQ-007: Custom Validator Execution

The system SHALL discover and execute validator scripts from `~/.hence/validators/` and `.hence/validators/` during `hence validate` and SHALL merge their output with built-in validation results FOR plan authors WITH each validator's diagnostics prefixed by the validator name.

Trace:
- TEST-007
- CON-005

#### REQ-008: Output Formatter Plugins

The system SHALL support custom output formatters for `hence board` by allowing external commands matching the pattern `hence-board-{format}` to be invoked via `hence board plan.spl --format {format}` FOR plugin authors WITH the plan's JSON representation piped to the formatter's stdin.

Trace:
- TEST-008
- CON-006

#### REQ-009: Plugin Help Integration

The system SHALL include external commands in `hence help` output and SHALL invoke `hence-{name} --help` when the user runs `hence {name} --help` or `hence help {name}` FOR all users WITH external commands listed in a separate "External Commands" section.

Trace:
- TEST-009

#### REQ-010: Configuration Validation

The system SHALL validate configuration files on load, reporting syntax errors with file path and line number, missing required fields by name, and unknown fields as warnings FOR all users WITH validation errors preventing hence from executing commands that depend on the invalid configuration.

Trace:
- TEST-010
- CON-002

---

### 4.2 Non-Functional Requirements

#### NFR-001: Plugin Discovery Latency

Plugin discovery latency SHALL be ≤ 50ms UNDER typical PATH configurations (≤ 20 directories, ≤ 5000 executables total) WITH 95th percentile.

Trace:
- TEST-011

#### NFR-002: Hook Execution Overhead

Hook execution overhead (excluding the hook script's own runtime) SHALL be ≤ 10ms per hook invocation UNDER normal operating conditions WITH 95th percentile.

Trace:
- TEST-012

#### NFR-003: Configuration Parse Time

Configuration file parsing SHALL complete in ≤ 5ms for files up to 100KB UNDER normal operating conditions WITH 95th percentile.

Trace:
- TEST-013

#### NFR-004: Zero-Plugin Performance

When no plugins, hooks, or custom configuration are present, the system SHALL exhibit no measurable performance regression compared to the pre-plugin baseline (≤ 1ms overhead per command invocation) WITH 95th percentile.

Trace:
- TEST-014

#### NFR-005: Plugin Isolation

A misbehaving plugin (crash, hang, excessive output) SHALL NOT corrupt hence's internal state, plan files, or other plugins' execution FOR all users WITH each plugin running in its own process.

Trace:
- TEST-015

---

## 5. Architecture Decisions

### ADR-001: Git-Style External Command Discovery

**Context:** Hence needs a mechanism for users to add new commands without modifying the binary. Several approaches exist:

| Approach | Pros | Cons |
|----------|------|------|
| Git-style PATH lookup (`hence-{name}`) | Zero config, battle-tested (git, cargo, kubectl), works cross-platform | No metadata, help text is delegated to plugin |
| Plugin directory with manifest | Rich metadata, versioning, dependency management | Complex, requires package manager concepts |
| Shared library loading (`.so`/`.dylib`) | Full access to internal APIs, highest performance | Unsafe, ABI fragility, platform-specific, hard to write |
| WASM modules | Sandboxed, portable, safe | Requires WASM runtime dependency, limited I/O |

**Decision:** Use git-style external command discovery via PATH lookup.

**Rationale:**
- Hence is a CLI tool; the git/cargo pattern is idiomatic and well-understood
- Zero configuration required — place executable in PATH and it works
- Plugins are language-agnostic — write in Bash, Python, Rust, anything
- Process isolation provides natural safety boundaries (NFR-005)
- Already proven at scale by git (>100 subcommands), cargo, kubectl, gh
- WASM and shared libraries add significant complexity disproportionate to the value for a CLI tool

**Consequences:**
- Plugins cannot access Hence internals directly (must use `hence` CLI or JSON output)
- Plugin discovery adds a small latency cost (mitigated by lazy/cached discovery)
- No plugin dependency management (acceptable for v1; can add later)

### ADR-002: TOML Configuration File

**Context:** Hence currently has no configuration file. Plugin registration (especially custom providers) needs persistent configuration.

| Format | Pros | Cons |
|--------|------|------|
| TOML | Widely used in Rust ecosystem, human-readable, good error messages | Less flexible than JSON for deeply nested data |
| JSON | Universal, already used for `--json` output | No comments, verbose, poor human-writability |
| YAML | Flexible, human-readable | Footgun-prone (Norway problem), large parser |
| SPL | Native to Hence, consistent | Not designed for configuration, no tooling support |

**Decision:** Use TOML for configuration at `~/.hence/config.toml` (global) and `.hence/config.toml` (local).

**Rationale:**
- TOML is the standard configuration format in the Rust ecosystem (Cargo.toml)
- `toml` crate is mature, provides excellent error messages with line numbers
- Comments are supported, making config files self-documenting
- Flat structure suits the configuration needs (providers, hooks, settings)
- Local-overrides-global is a proven pattern (git config, npm config)

**Consequences:**
- New dependency: `toml` crate (well-maintained, widely used)
- New dependency: `dirs` crate for `~/.hence/` path resolution (likely already available)
- Configuration schema must be documented and versioned

### ADR-003: Process-Isolated Hooks over In-Process Events

**Context:** Lifecycle hooks need to execute user code at defined points in the command lifecycle.

| Approach | Pros | Cons |
|----------|------|------|
| Process-isolated scripts | Safe, language-agnostic, simple to implement | Latency cost, limited data passing |
| In-process event bus | Low latency, rich data access | Requires plugin loading, safety risks |
| SPL-embedded hooks | Declarative, plan-portable | Limited to logic, can't call external services |

**Decision:** Use process-isolated hook scripts executed after state changes.

**Rationale:**
- Hooks run after the primary operation completes, so latency is non-blocking to the user's perceived command time
- Process isolation guarantees that a hook failure cannot corrupt hence state (NFR-005)
- Script-based hooks are accessible to all users regardless of language expertise
- The git hooks model is well-understood and proven
- Hooks receive structured data via arguments and environment variables

**Consequences:**
- Hooks cannot modify command output or prevent state changes (by design — they are post-commit notifications)
- Complex data must be passed via environment variables or temporary files
- Hook timeout management requires process management (kill after N seconds)

### ADR-004: Formatter Plugins via Stdin Pipe

**Context:** `hence board` currently supports kanban, tree, dag, and json output modes. Users want custom formats (HTML dashboards, Slack messages, etc.).

**Decision:** Custom formatters receive the plan's JSON representation on stdin and write formatted output to stdout. They are discovered as `hence-board-{format}` executables.

**Rationale:**
- JSON representation is already implemented (`hence board --json`)
- Pipe-based formatters compose with Unix tooling
- Formatter authors don't need to understand hence internals
- Same git-style discovery pattern as custom commands (ADR-001)

**Consequences:**
- Formatters must parse JSON, which is trivial in any language
- Board JSON schema becomes a public contract (CON-006) that must be stable
- Built-in formatters remain built-in for performance; plugin formatters add latency

---

## 6. Contracts

### CON-001: External Command Interface

```
Interface: hence-{name} executable

Invocation:
  hence-{name} [args...]

Environment variables (inherited):
  HENCE_AGENT      — Current agent name (if set)
  HENCE_PLAN       — Path to plan file (if applicable, set by hence)
  PATH, HOME, etc. — Standard environment inherited

Arguments:
  All arguments after the subcommand name are passed through verbatim.
  Example: `hence todo plan.spl --verbose` invokes `hence-todo plan.spl --verbose`

Stdin/Stdout/Stderr:
  Connected to the terminal (inherited from hence process).

Exit code:
  Propagated as hence's exit code.

Discovery:
  hence searches PATH directories for executables matching `hence-{name}`.
  Built-in commands take precedence over external commands.

Implements:
- REQ-001
- REQ-002

Verified by:
- TEST-001
- TEST-002
```

### CON-002: Configuration File Schema

```
Interface: ~/.hence/config.toml and .hence/config.toml

Schema:

  # Global settings
  [settings]
  hook_timeout = 30           # Seconds before killing a hook (default: 30)
  plugin_path = []            # Additional directories to search for plugins

  # Custom agent providers (array of tables)
  [[providers]]
  id = "myagent"              # Required: unique identifier
  name = "My Custom Agent"    # Required: human-readable name
  cli = "myagent"             # Required: executable name or absolute path
  version_args = ["--version"] # Optional: args to check version
  auto_approve_flag = "-y"    # Optional: flag for non-interactive mode
  initial_prompt_flag = "-p"  # Optional: flag for passing initial prompt
  use_keystroke_injection = false  # Optional: default false
  keystroke_delay_ms = 100    # Optional: default 100

  # Hook configuration
  [hooks]
  post_claim = "notify.sh"    # Optional: override default hook name
  post_complete = true        # Optional: true = use default, false = disable
  # Default hook names: post-claim, post-complete, post-block, post-unblock, post-assert, post-plan-complete

Merge semantics:
  - Local config values override global config values
  - Provider lists are merged (local providers added to global)
  - If a local provider has the same `id` as a global one, local wins

Pre-conditions:
  - File must be valid TOML
  - Required fields must be present on provider definitions
  - Provider `id` must be unique within merged configuration

Post-conditions:
  - Configuration is available to all commands before dispatch
  - Parse errors are reported with file path and line number

Error model:
  - TOML syntax error → error message with line:column, hence exits 1
  - Missing required field → "provider 'X' missing required field 'Y'", hence exits 1
  - Unknown field → warning printed to stderr, execution continues

Implements:
- REQ-003
- REQ-010

Verified by:
- TEST-003
- TEST-010
```

### CON-003: Custom Provider Definition

```
Interface: Provider definition in config.toml

Required fields:
  id: String                    — Unique identifier, used in (meta task-X (provider "id"))
  name: String                  — Human-readable display name
  cli: String                   — Executable name (searched in PATH) or absolute path

Optional fields:
  install_command: String       — Command to install the provider CLI
  version_args: [String]        — Arguments to check provider version
  auto_approve_flag: String     — Flag for non-interactive/auto-approve mode
  initial_prompt_flag: String   — Flag for passing initial prompt text
  use_keystroke_injection: bool — Whether to use keystroke injection (default: false)
  keystroke_delay_ms: u64       — Delay between keystrokes in ms (default: 100)

Behavior:
  Custom providers are merged with built-in providers.
  If a custom provider has the same `id` as a built-in, the custom definition wins.
  Provider selection in spawn uses: task meta > agent config > auto-detection.

Pre-conditions:
  - Provider CLI must be installed and in PATH (or at absolute path)
  - id must not collide with another custom provider id

Post-conditions:
  - Provider is available for `hence spawn` and `hence watch`
  - Provider appears in provider detection output

Error model:
  - CLI not found → "provider '{id}' CLI '{cli}' not found", spawn exits 1
  - Version check fails → warning printed, spawn continues

Implements:
- REQ-004

Verified by:
- TEST-004
```

### CON-004: Lifecycle Hook Interface

```
Interface: Hook scripts in ~/.hence/hooks/ and .hence/hooks/

Hook points:
  post-claim          — After a task is claimed
  post-complete       — After a task is completed
  post-block          — After a task is blocked
  post-unblock        — After a task is unblocked
  post-assert         — After a fact/rule is asserted
  post-plan-complete  — After all tasks in a plan are completed

Invocation:
  .hence/hooks/{hook-name} <plan-file> <task> <agent>
  ~/.hence/hooks/{hook-name} <plan-file> <task> <agent>

  For post-assert:
  .hence/hooks/post-assert <plan-file> <spl-expression> <agent>

Environment variables:
  HENCE_HOOK       — Name of the hook being executed
  HENCE_PLAN       — Absolute path to the plan file
  HENCE_TASK       — Task name (empty for post-assert)
  HENCE_AGENT      — Agent name
  HENCE_EVENT      — Event type (claim, complete, block, unblock, assert, plan-complete)

Search order:
  1. .hence/hooks/{hook-name} (plan-local, checked first)
  2. ~/.hence/hooks/{hook-name} (global, used if local not found)
  Both are executed if both exist (local first, then global).

Timeout:
  Default 30 seconds, configurable via [settings] hook_timeout in config.toml.
  Process is killed (SIGTERM, then SIGKILL after 5s) on timeout.

Pre-conditions:
  - Primary operation (claim/complete/etc.) has already succeeded
  - Hook file must be executable (chmod +x)

Post-conditions:
  - Hook execution does not affect the primary operation's outcome
  - Hook stdout/stderr is printed to the user's terminal
  - Non-zero exit → warning printed to stderr

Error model:
  - Hook not found → silently skipped
  - Hook not executable → warning: "hook '{name}' is not executable, skipping"
  - Hook times out → warning: "hook '{name}' timed out after {N}s"
  - Hook exits non-zero → warning: "hook '{name}' failed (exit {code})"

Implements:
- REQ-005
- REQ-006

Verified by:
- TEST-005
- TEST-006
```

### CON-005: Validator Plugin Interface

```
Interface: Validator scripts in ~/.hence/validators/ and .hence/validators/

Invocation:
  .hence/validators/{name} <plan-file>

Stdin: Empty
Stdout: JSON array of diagnostics

Diagnostic JSON schema:
  [
    {
      "level": "warning" | "error",
      "message": "Human-readable description",
      "line": 42,              // Optional: line number in plan file
      "rule": "rule-name"      // Optional: rule or label reference
    }
  ]

Environment variables:
  HENCE_PLAN       — Absolute path to plan file
  HENCE_STRICT     — "true" if --strict flag was passed, "false" otherwise

Search order:
  All validators in both directories are executed (not just first found).
  Order: .hence/validators/* first, then ~/.hence/validators/*

Timeout:
  Same as hook timeout (default 30s, configurable).

Pre-conditions:
  - Validator file must be executable
  - Plan file exists and is readable

Post-conditions:
  - Diagnostics are merged with built-in validation output
  - Each diagnostic is prefixed with "[{validator-name}]"
  - In --strict mode, warnings from custom validators are treated as errors

Error model:
  - Validator not found → no custom validation runs (not an error)
  - Validator not executable → warning, skipped
  - Malformed JSON output → warning: "validator '{name}' output invalid JSON, skipping"
  - Validator times out → warning: "validator '{name}' timed out"
  - Validator exits non-zero with no stdout → warning: "validator '{name}' failed"

Implements:
- REQ-007

Verified by:
- TEST-007
```

### CON-006: Board Formatter Plugin Interface

```
Interface: hence-board-{format} executable

Invocation:
  hence board plan.spl --format {format}
  → pipes JSON to: hence-board-{format}

Stdin: Board JSON (same schema as `hence board --json`)

Board JSON schema:
  {
    "plan": "path/to/plan.spl",
    "tasks": [
      {
        "name": "auth",
        "state": "ready" | "in_progress" | "blocked" | "done" | "backlog",
        "assigned_to": ["coder"],
        "meta": { ... }
      }
    ],
    "conclusions": [ ... ],
    "meta": { "title": "...", "status": "...", ... }
  }

Stdout: Formatted output (displayed to user)
Stderr: Passed through to terminal

Exit code:
  Non-zero → hence prints error: "formatter '{format}' failed (exit {code})"

Discovery:
  Same as external commands: search PATH for `hence-board-{format}`.
  Built-in formats (kanban, tree, dag, json) take precedence.

Implements:
- REQ-008

Verified by:
- TEST-008
```

---

## 7. Test Specifications

### TEST-001: External Command Discovery

**Verifies:** REQ-001

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Discover command in PATH | `hence-todo` executable exists in a PATH directory | User runs `hence help` | "External Commands" section lists `todo` |
| 2 | Built-in takes precedence | `hence-board` exists in PATH alongside built-in `board` | User runs `hence board plan.spl` | Built-in board command executes, not the external one |
| 3 | No external commands | No `hence-*` executables in PATH | User runs `hence help` | No "External Commands" section shown |
| 4 | Non-executable file | `hence-broken` exists but is not executable | User runs `hence help` | `broken` is not listed |

### TEST-002: External Command Execution

**Verifies:** REQ-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Arguments passed through | `hence-echo` prints its args | User runs `hence echo foo bar --flag` | Output is `foo bar --flag` |
| 2 | Environment inherited | `hence-env` prints `$HENCE_AGENT` | `HENCE_AGENT=coder` is set | Output includes `coder` |
| 3 | Exit code propagated | `hence-fail` exits with code 42 | User runs `hence fail` | hence exits with code 42 |
| 4 | Unknown command | No `hence-xyz` in PATH | User runs `hence xyz` | Error message with suggestion |

### TEST-003: Configuration File Loading

**Verifies:** REQ-003

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Global config loads | `~/.hence/config.toml` exists with `[settings]` | hence starts | Settings are applied |
| 2 | Local overrides global | Both configs exist with different `hook_timeout` | hence starts | Local value is used |
| 3 | No config files | Neither config file exists | hence starts | Default values used, no error |
| 4 | Syntax error | Config has invalid TOML | hence starts | Error with file path and line number |

### TEST-004: Custom Provider Registration

**Verifies:** REQ-004

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Custom provider used | Config defines provider "myagent", task meta specifies it | `hence spawn` | Spawn uses myagent CLI |
| 2 | Override built-in | Config defines provider "claude" with custom path | `hence spawn` on claude task | Custom path is used |
| 3 | Missing CLI | Config defines provider with non-existent CLI | `hence spawn` | Error: "CLI not found" |
| 4 | Missing required field | Config provider lacks `cli` field | hence starts | Validation error listing missing field |

### TEST-005: Lifecycle Hook Execution

**Verifies:** REQ-005

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Hook runs on complete | `post-complete` hook exists | `hence complete plan.spl task --agent x` | Hook is invoked with plan, task, agent args |
| 2 | Both hooks run | Local and global `post-complete` exist | `hence complete` | Both execute (local first) |
| 3 | Hook receives env vars | `post-claim` hook prints env | `hence claim` | HENCE_HOOK, HENCE_PLAN, HENCE_TASK, HENCE_AGENT all set |
| 4 | No hooks | No hook files exist | `hence complete` | Command succeeds normally |
| 5 | Plan complete hook | `post-plan-complete` hook exists, all tasks completed | `hence complete` on last task | `post-plan-complete` hook fires after `post-complete` |

### TEST-006: Hook Failure Isolation

**Verifies:** REQ-006

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Hook failure doesn't affect command | `post-complete` exits with code 1 | `hence complete` | Task is completed, warning printed |
| 2 | Hook timeout | `post-complete` sleeps for 60s, timeout is 30s | `hence complete` | Task completed, hook killed, warning printed |
| 3 | Custom timeout | Config sets `hook_timeout = 5` | Hook sleeps 10s | Hook killed after 5s |

### TEST-007: Custom Validator Execution

**Verifies:** REQ-007

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Validator output merged | Validator outputs 2 warnings | `hence validate plan.spl` | Warnings shown with `[validator-name]` prefix |
| 2 | Strict mode | Validator outputs warnings | `hence validate --strict` | Warnings become errors, exit code 1 |
| 3 | Invalid JSON output | Validator outputs malformed JSON | `hence validate` | Warning about invalid output, built-in results still shown |
| 4 | Multiple validators | Two validator scripts exist | `hence validate` | Both execute, results merged |

### TEST-008: Output Formatter Plugins

**Verifies:** REQ-008

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Custom format used | `hence-board-html` in PATH | `hence board plan.spl --format html` | Board JSON piped to formatter, output shown |
| 2 | Built-in takes precedence | `hence-board-json` in PATH | `hence board --format json` | Built-in JSON output, not plugin |
| 3 | Unknown format | No `hence-board-csv` | `hence board --format csv` | Error: "unknown format 'csv'" |

### TEST-009: Plugin Help Integration

**Verifies:** REQ-009

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Help shows externals | `hence-todo` in PATH | `hence help` | Lists `todo` under "External Commands" |
| 2 | Plugin help forwarded | `hence-todo` supports `--help` | `hence todo --help` | Plugin's help output shown |

### TEST-010: Configuration Validation

**Verifies:** REQ-010

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Syntax error reported | Invalid TOML syntax | hence starts | Error with file:line:column |
| 2 | Missing required field | Provider without `id` | hence starts | Error: "missing required field 'id'" |
| 3 | Unknown field warned | Provider with `foo = "bar"` | hence starts | Warning: "unknown field 'foo'" |

### TEST-011: Plugin Discovery Latency

**Verifies:** NFR-001

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Discovery under threshold | PATH with 20 dirs, 5000 executables | Measure discovery time over 100 runs | p95 ≤ 50ms |

### TEST-012: Hook Execution Overhead

**Verifies:** NFR-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Hook overhead | Trivial hook (exit 0) | Measure overhead over 100 runs | p95 ≤ 10ms overhead |

### TEST-013: Config Parse Time

**Verifies:** NFR-003

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Parse performance | 100KB config file | Measure parse time over 100 runs | p95 ≤ 5ms |

### TEST-014: Zero-Plugin Baseline

**Verifies:** NFR-004

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | No regression | No plugins/hooks/config | Compare `hence board` latency pre/post plugin support | Overhead ≤ 1ms at p95 |

### TEST-015: Plugin Isolation

**Verifies:** NFR-005

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Crash isolation | External command segfaults | `hence crashplugin` | Hence prints error, exits with non-zero, no corruption |
| 2 | Hang isolation | External command hangs | `hence hangplugin` (with Ctrl+C) | Hence kills child process, exits cleanly |

---

## 8. Observability

### OBS-001: Plugin Execution Metrics

When `HENCE_DEBUG=1` or `--verbose` is set, the system SHALL log:
- Plugin discovery time (ms)
- Hook execution time per hook (ms)
- Validator execution time per validator (ms)
- Configuration load time (ms)

Format: structured key-value pairs to stderr.

### OBS-002: Hook Outcome Logging

Every hook execution SHALL produce a log entry (at debug level) containing:
- Hook name
- Hook path
- Exit code
- Duration (ms)
- Timeout (yes/no)

---

## 9. Experiment Decision

| Factor | Rating | Notes |
|--------|--------|-------|
| Problem clarity | High | Extension mechanisms are well-understood (git, cargo, kubectl precedents) |
| Interface stability | High | CLI subcommand pattern is stable; JSON contracts are well-defined |
| Technical novelty | Low | Process execution, TOML parsing, PATH scanning are routine |
| Data certainty | High | No data model changes; plugins operate on existing data |
| Performance risk | Low | Process isolation bounds risk; zero-plugin baseline ensures no regression |
| Safety/regulatory risk | Low | Plugins are user-installed; no new trust boundaries beyond user's own code |
| Reversibility | High | Plugin support is additive; can be removed without breaking existing functionality |

**Assessment:** 0 factors rated High for novelty/performance/data risk. **Start with SDD** (no experimentation phase needed).

---

## 10. Traceability Matrix

| REQ | CON | TEST | ADR |
|-----|-----|------|-----|
| REQ-001 | CON-001 | TEST-001 | ADR-001 |
| REQ-002 | CON-001 | TEST-002 | ADR-001 |
| REQ-003 | CON-002 | TEST-003 | ADR-002 |
| REQ-004 | CON-003 | TEST-004 | ADR-002 |
| REQ-005 | CON-004 | TEST-005 | ADR-003 |
| REQ-006 | CON-004 | TEST-006 | ADR-003 |
| REQ-007 | CON-005 | TEST-007 | ADR-003 |
| REQ-008 | CON-006 | TEST-008 | ADR-004 |
| REQ-009 | CON-001 | TEST-009 | ADR-001 |
| REQ-010 | CON-002 | TEST-010 | ADR-002 |
| NFR-001 | — | TEST-011 | ADR-001 |
| NFR-002 | — | TEST-012 | ADR-003 |
| NFR-003 | — | TEST-013 | ADR-002 |
| NFR-004 | — | TEST-014 | — |
| NFR-005 | — | TEST-015 | ADR-001, ADR-003 |
