# hence

A CLI tool for multi-agent LLM plan coordination using defeasible logic.

## Install

### From Binary (recommended)

Download and install the standalone binary (no dependencies required):

```bash
curl -fsSL https://files.anuna.io/hence/latest/install.sh | bash
```

This installs to `~/.local/bin` by default. To install elsewhere:

```bash
INSTALL_DIR=/usr/local/bin LIB_DIR=/usr/local/lib curl -fsSL https://files.anuna.io/hence/latest/install.sh | bash
```

### Manual Binary Install

1. Download the archive for your platform from [releases](https://files.anuna.io/hence/latest/)
2. Extract: `tar -xzf hence-*.tar.gz`
3. The extracted directory contains both `bin/` and `lib/` - both are needed
4. Copy preserving structure:
   ```bash
   # Install to ~/.local (binary looks for ../lib relative to itself)
   cp -r hence-dist/bin/hence ~/.local/bin/hence
   cp -r hence-dist/lib/plt ~/.local/lib/
   ```

LLM agents generate plans in Spindle Lisp (SPL) format. This tool reasons about next steps, assignments, and completion. Multiple agents query the same plan and accumulate facts as work progresses.

Plans can be local files or hosted on [hence.run](https://hence.run) for multi-agent coordination across machines.

## Architecture

```
┌─────────────┐  ┌─────────────┐  ┌─────────────┐
│ LLM Agent   │  │ LLM Agent   │  │ LLM Agent   │
│ (claude)    │  │ (codex)     │  │ (gemini)    │
└──────┬──────┘  └──────┬──────┘  └──────┬──────┘
       │                │                │
       └────────────────┼────────────────┘
                        │
           ┌────────────┴────────────┐
           │                         │
           ▼                         ▼
  ┌─────────────────┐     ┌──────────────────┐
  │   hence CLI     │     │  hence spawn     │
  │ next | complete │     │ (PTY + worktree) │
  │ claim | assert  │     └────────┬─────────┘
  └────────┬────────┘              │
           │              ┌────────┴─────────┐
           │              │  hence watch     │
           │              │ (auto-spawn loop)│
           │              └────────┬─────────┘
           │                       │
           ├───────────────────────┘
           │
           ├── hooks/          (lifecycle scripts)
           ├── validators/     (custom validation)
           ├── hence-*         (external commands)
           ├── config.toml     (providers, settings)
           │
         ┌─┴───────────┬─────────────┐
         │             │             │
         ▼             ▼             ▼
  ┌─────────────┐ ┌──────────┐ ┌──────────────┐
  │  plan.spl   │ │hence.run │ │ spindle-core │
  │ (local file)│ │ (hosted) │ │(DFL reasoner)│
  └─────────────┘ └──────────┘ └──────┬───────┘
                                      │
                                      ▼
                             conclusions (+D, +d)
```

Local files work for single-machine use. [hence.run](https://hence.run) enables multi-agent coordination across machines with ~32k simultaneous agents per plan.

## Installation (from source)

Requires [Racket](https://racket-lang.org/) (8.x or later).

```bash
# Clone the repository
git clone https://codeberg.org/anuna/hence.git
cd hence

# Install Racket dependencies (spindle and crypto)
raco pkg install --auto

# Option 1: Build standalone distribution (no Racket needed at runtime)
make distribute
./hence-dist/bin/hence --help

# Option 2: Build for development (requires Racket at runtime)
make build
./hence --help
```

To install system-wide:

```bash
# Standalone install (no Racket required to run)
sudo make install-dist

# Or development install (requires Racket)
sudo make install
```

Install to a custom location:

```bash
make install-dist PREFIX=~/.local
```

## Usage

```bash
# What should happen next?
hence next plan.spl

# Filter by agent (show only their assignments)
hence next plan.spl --agent coder

# JSON output for programmatic use
hence next plan.spl --json

# Who should handle what?
hence assign plan.spl

# Mark task complete (adds fact, re-reasons)
hence complete plan.spl models

# Claim a task (mark in-progress, prevents other agents from taking it)
hence claim plan.spl auth

# Block a task (adds defeater rule to prevent assignment)
hence block plan.spl auth "waiting for API keys"

# Unblock a task (removes block fact and defeater rule)
hence unblock plan.spl auth

# Assert a discovery (fact, rule, defeater, or superiority)
hence assert plan.spl '(given discovered-issue)' --agent coder
hence assert plan.spl '(normally r1 found-bug needs-fix)' --agent coder

# Spawn an agent to work a task (auto-selects ready task)
hence spawn plan.spl --agent claude

# Spawn a specific task
hence spawn plan.spl --agent codex --task auth

# Watch plan and auto-spawn agents for ready tasks
hence watch plan.spl --spawn --agent claude

# Watch with a task limit
hence watch plan.spl --spawn --agent claude --max-tasks 5

# Why was this concluded?
hence explain plan.spl ready-crud

# Why was this NOT concluded?
hence why-not plan.spl ready-tests

# Inspect a rule, fact, or literal (show definition and meta)
hence describe plan.spl r-ready-auth
hence describe plan.spl r-ready-auth task-models --json

# What facts are needed? (abductive reasoning)
hence require plan.spl ready-tests

# Show defeaters and rule annotations
hence require plan.spl ready-tests -v

# Assume facts when reasoning backwards (abductive)
hence require plan.spl ready-tests --assume completed-auth

# JSON output for LLM consumption
hence require plan.spl ready-tests --format json

# Show all conclusions
hence status plan.spl

# Kanban board view
hence board plan.spl

# Verbose board with dependencies and block reasons
hence board plan.spl --verbose

# Dry-run spawn (assemble context without launching agent)
hence spawn plan.spl --agent claude --dry-run

# Stream NDJSON events to a file
hence spawn plan.spl --agent claude --events events.ndjson

# Watch with session tracking and events
hence watch plan.spl --spawn --agent claude --session my-run --events events.ndjson

# Translate a markdown spec into an SPL plan
hence translate spec.md --agent claude -o plan.spl

# Review a plan for issues and ambiguities
hence review plan.spl --agent claude

# List all sessions
hence sessions

# Show session details
hence session my-run

# Spindle Lisp format reference for LLMs (default)
hence llm

# DFL format reference for LLMs
hence llm dfl
```

## Commands

### Core

| Command | Description |
|---------|-------------|
| `hence next <file> [--agent NAME] [--json]` | Show next actions based on current state |
| `hence status <file> [--json]` | Show all conclusions |
| `hence assign <file> [--agent NAME] [--json]` | Show agent assignments |
| `hence board <file> [--agent NAME] [-v] [--json] [--format FMT]` | Kanban board view of task states |
| `hence complete <file> <task>` | Add completion fact, re-reason (validates task exists) |
| `hence claim <file> <task>` | Mark task in-progress (prevents other agents from taking it) |
| `hence block <file> <task> <reason>` | Block task with annotated defeater rule |
| `hence unblock <file> <task>` | Remove block fact and defeater rule |
| `hence assert <file> <dfl> [--agent NAME] [--task NAME]` | Assert discovery with full DSL power |
| `hence validate <file>` | Check plan syntax |

### Agent Spawn

| Command | Description |
|---------|-------------|
| `hence spawn <file> --agent <name>` | Spawn an agent to execute a ready task in an isolated worktree |
| `hence watch <file> [--spawn --agent <name>]` | Watch plan for state changes, optionally auto-spawning agents |
| `hence translate <spec> [--agent NAME] [-o FILE] [--context CTX]` | Translate a markdown specification into an SPL plan via headless agent |
| `hence review <file> [--agent NAME] [--context CTX] [--json]` | Review a plan for issues and ambiguities via headless agent |
| `hence sessions [--json]` | List all sessions with status and timestamps |
| `hence session <name> [--json]` | Show session details and task states |

`spawn` handles the full lifecycle: claim task, create git worktree, assemble context prompt, launch agent via PTY, evaluate results, merge back. Supports 21 built-in agent CLIs (claude, codex, qwen, gemini, cursor, copilot, amp, and more) plus custom providers via `config.toml`.

| Flag | Command | Description |
|------|---------|-------------|
| `--task <name>` | spawn | Execute a specific task instead of auto-selecting |
| `--cleanup` | spawn, watch | Remove worktree after completion |
| `--no-merge` | spawn | Skip merging task branch into integration branch |
| `--show-prompt` | spawn | Print assembled context prompt to stderr |
| `--token-budget <n>` | spawn | Token budget for context assembly |
| `--max-tasks <n>` | watch | Exit after spawning N tasks |
| `--delay <secs>` | watch | Polling interval (default 5s) |
| `--dry-run` | spawn, watch | Assemble context without launching agent |
| `--events <path>` | spawn, watch | Emit NDJSON events to file or `-` for stdout |
| `--session <name>` | spawn, watch | Tag events with a session name (requires `--events`) |
| `--pool` | watch | Enable worktree pool pre-allocation |
| `--trust-plan-checks` | spawn | Trust evaluate-checks from plan meta (remote plans) |
| `--json` | watch | Output state changes as JSON |

### Explanation

| Command | Description |
|---------|-------------|
| `hence explain <file> <literal>` | Show derivation chain with semantic annotations |
| `hence why-not <file> <literal>` | Explain why not concluded (DL(∂) proof condition analysis) |
| `hence describe <file> <labels...> [--json]` | Inspect rules/facts/literals - show definitions and meta |
| `hence require <file> <literal> [-v] [--assume FACTS] [--format json]` | Abductive reasoning with defeater analysis |
| `hence what-if <file> <facts...> [--json]` | Hypothetical reasoning - show new conclusions if facts were added |
| `hence trace <file>` | Full reasoning trace with all derivations |

#### Describe Command Details

The `describe` command inspects rules, facts, and literals in a plan:

- **Rules**: Shows the full rule definition and all meta annotations
- **Facts**: Shows the fact declaration
- **Derived literals**: Shows which rules derive the literal

```bash
# Inspect a single rule with its meta
hence describe plan.spl r-ready-auth

# Inspect multiple items at once
hence describe plan.spl r-ready-auth task-models ready-api

# JSON output for programmatic use
hence describe plan.spl r-ready-auth --json
```

**Example output:**
```
Label: r-ready-auth
Rule:
  (normally r-ready-auth
    (and task-auth no-deps-auth)
    ready-auth)
Meta:
  description: Auth task becomes ready when dependencies met
  acceptance: Auth should be assignable
```

**JSON output structure:**
```json
{
  "label": "r-ready-auth",
  "type": "rule",
  "rules": [
    {
      "label": "r-ready-auth",
      "body": "(and task-auth no-deps-auth)",
      "head": "ready-auth",
      "kind": "defeasible",
      "meta": {
        "description": "Auth task becomes ready when dependencies met",
        "acceptance": "Auth should be assignable"
      }
    }
  ]
}
```

#### Abductive Planning Details

The `require` command performs abductive reasoning to find what facts would make a goal provable:

- **Multiple paths**: When multiple rule chains can derive the goal, all paths are shown
- **Defeater analysis**: Shows what defeaters could block each path (e.g., `¬ready` blocks `r1`)
- **Rule provenance**: Shows which rules fire in each derivation chain (`Via rules: r1, r2`)
- **Common facts**: When multiple paths exist, highlights facts common to all paths

**Flags:**

| Flag | Description |
|------|-------------|
| `-v`, `--verbose` | Show rule annotations (description, source, etc.) |
| `--assume FACTS` | Assume facts when reasoning backwards (comma-separated or repeated) |
| `--format json` | Output as JSON for LLM consumption |

**JSON output structure:**
```json
{
  "goal": "deployed",
  "already_provable": false,
  "paths": [
    {
      "facts": ["tested", "approved"],
      "via_rules": ["r1", "r2"],
      "defeated_by": [{"defeater": "¬ready", "blocks": "r1"}]
    }
  ],
  "common_facts": ["tested"]
}
```

#### Hypothetical Reasoning (What-If)

The `what-if` command performs hypothetical reasoning - showing what new conclusions would become derivable if specified facts were added:

```bash
# What if we completed models?
hence what-if plan.spl completed-models

# What if we completed multiple tasks?
hence what-if plan.spl completed-models completed-auth

# JSON output for programmatic use
hence what-if plan.spl completed-models --json
```

**Example output:**
```
═══════════════════════════════════════════════════════════════
What-If Analysis
═══════════════════════════════════════════════════════════════

Hypothetical facts:
  + completed-models

───────────────────────────────────────────────────────────────
NEW conclusions (would become derivable):
  +d ready-crud
  +d assign-crud-coder

───────────────────────────────────────────────────────────────
Summary: 8 original conclusions → 10 total conclusions (2 new)
```

### Process Mining

| Command | Description |
|---------|-------------|
| `hence extract-log <files...> [--format json\|summary]` | Extract event log from completed plan traces |
| `hence learn <files...> [--format dfl\|json\|summary]` | Mine rules from plan execution history |
| `hence validate-rules <traces...> --against <file>` | Compare learned rules against existing plan |

### Hence.run (Remote Plans)

| Command | Description |
|---------|-------------|
| `hence new [file.spl]` | Create hosted plan on hence.run (optionally from local file) |
| `hence cp <src> [dst]` | Copy between local and remote |
| `hence ls` | List your hosted plans |
| `hence rm <url>` | Archive a hosted plan |

All commands work with URLs:

```bash
# Create hosted plan
hence new plan.spl
# → https://hence.run/p/abc123

# Use remote plan (same commands as local)
hence next https://hence.run/p/abc123
hence complete https://hence.run/p/abc123 design
hence board https://hence.run/p/abc123

# Download remote plan
hence cp https://hence.run/p/abc123 local.spl
```

### Reference

| Command | Description |
|---------|-------------|
| `hence llm` | Spindle Lisp format reference for LLMs (default) |
| `hence llm spl` | Spindle Lisp format reference |
| `hence llm dfl` | DFL format reference |

## Plan Format (Spindle Lisp)

LLM agents generate plans in Spindle Lisp (SPL) format. SPL supports both propositional atoms and first-order predicates with Datalog-style variable grounding.

```lisp
;; Facts: current state
(given task-models)
(given task-auth)
(given agent-coder-available)
(given agent-security-available)
(given security-related-auth)
(given no-deps-models)

;; Strict rules: invariants (cannot be defeated)
(always r1 (and goal requires-security) needs-review)

;; Defeasible rules: defaults (can be overridden)
(normally r10 (and task-models agent-coder-available) assign-models-coder)
(normally r11 (and task-auth agent-coder-available) assign-auth-coder)
(normally r12 (and task-auth security-related-auth agent-security-available) assign-auth-security)

;; Task readiness (based on dependencies)
(normally r20 (and task-models no-deps-models) ready-models)
(normally r21 (and task-crud completed-models) ready-crud)

;; Superiority: conflict resolution
(prefer r12 r11)  ; security beats coder for auth task
```

## SPL Constructs

| Construct | Syntax | Meaning |
|-----------|--------|---------|
| Fact | `(given literal)` | Asserts something is true |
| Relational fact | `(given (pred arg1 arg2))` | Asserts a relation |
| Strict rule | `(always r1 (and A B) C)` | If A and B, then C (cannot be defeated) |
| Defeasible rule | `(normally r1 (and A B) C)` | If A and B, then typically C (can be overridden) |
| Defeater | `(except d1 A (not C))` | If A, then block conclusion C |
| Superiority | `(prefer r2 r1)` | Rule r2 wins over r1 in conflicts |
| Negation | `(not literal)` | Negated literal |
| Variable | `?x`, `?y` | Datalog-style variables (automatically grounded) |

### First-Order Variables

SPL supports variables with automatic Datalog-style grounding:

```lisp
;; Relational facts
(given (parent alice bob))
(given (parent bob charlie))

;; Rule with variables - automatically grounded
(normally r1 (parent ?x ?y) (ancestor ?x ?y))
(normally r2 (and (parent ?x ?y) (ancestor ?y ?z)) (ancestor ?x ?z))
```

### Claims with Attribution

Track who asserted what and when:

```lisp
(claims agent:security
  :at "2026-01-21T09:00:00Z"
  :note "Security scan results"

  (given scan-complete)
  (given no-critical-vulns)
  (normally sec1 scan-complete scanned))
```

### Metadata

Annotate rules for explainability:

```lisp
(meta r20
  (description "Security-sensitive tasks require security agent")
  (source "policy/security-guidelines.md")
  (confidence 0.95))
(normally r20 (and ready-auth security-sensitive agent-security) assign-auth-security)
```

Metadata appears in `hence explain` output.

## Modular Plans

Import conclusions from other files:

```lisp
(import "./agents.spl")
(import "./common.spl")
```

This allows splitting plans into reusable modules (e.g., agent definitions, common rules).

## Discoveries

Agents can assert discoveries during execution using `hence assert`. Discoveries support full SPL power: facts, rules, defeaters, and superiority relations.

```bash
# Assert a fact
hence assert plan.spl '(given discovered-api-deprecated)' --agent coder

# Assert a rule that reacts to discoveries
hence assert plan.spl '(normally r1 discovered-issue needs-review)' --agent coder

# Assert a defeater to block a task
hence assert plan.spl '(except d1 found-vulnerability (not ready-deploy))' --agent security
```

### Naming Conventions

Use prefixes for discoverability and cross-agent coordination:

| Prefix | Purpose | Example |
|--------|---------|---------|
| `discovered-` | Findings during execution | `discovered-api-deprecated` |
| `decided-` | Design decisions made | `decided-use-redis` |
| `blocked-by-` | Blockers identified | `blocked-by-missing-credentials` |
| `requires-` | Prerequisites found | `requires-api-key` |
| `verified-` | Validations passed | `verified-authentication-works` |
| `failed-` | Failures observed | `failed-integration-test` |

### Blocker/Unblocker Pattern

Facts (`given`) cannot be defeated. To create blockers that can be unblocked, use an intermediate derived literal:

```lisp
;; Use intermediate literal that CAN be defeated
(normally r-has-vulnerability discovered-vulnerability has-active-vulnerability)
(except d-block has-active-vulnerability (not ready-deploy))
(except d-unblock verified-fix (not has-active-vulnerability))
```

This preserves the discovery as an audit trail while allowing its effect to be defeated.

### Timestamps

All mutation commands (`complete`, `claim`, `block`, `unblock`, `assert`) automatically add ISO8601 timestamps via claims blocks. This enables:

- **Process mining**: Extract temporal patterns from execution history
- **Audit trails**: Track when each discovery was made
- **Ordering**: Ensure events sort correctly for analysis

```lisp
(claims system
  :at "2026-01-17T14:30:00Z"
  (given completed-auth))
```

### Concurrency Safety

All mutations (`complete`, `claim`, `block`, `unblock`, `assert`) are append-only. This enables safe concurrent writes from multiple agents without locks or coordination.

POSIX guarantees atomic writes up to 4096 bytes when appending to a file. Hence discoveries are designed to stay well under this limit, so simultaneous writes from different agents will not interleave or corrupt each other.

```
Agent A: hence complete plan.dfl auth    ─┐
Agent B: hence assert plan.dfl '...'     ─┼─► All appends preserved
Agent C: hence claim plan.dfl deploy     ─┘
```

The plan file serves as a simple append-only log. Each command re-reads and re-reasons from the full file, so agents always see a consistent view of accumulated facts.

The ordering of facts and rules in the file does not matter—the defeasible logic engine reasons over the entire theory at once. Conclusions depend only on what is asserted, not when or where it appears in the file.

## Process Mining

Learn plan patterns from execution history. Process mining extracts event logs from completed plans and discovers rules that explain observed behavior.

**Note**: Process mining requires timestamped facts. All mutation commands (`complete`, `claim`, `block`, `unblock`, `assert`) automatically add timestamps. For initial plan facts without timestamps, the earliest timestamp in the file is used as fallback.

### Extract Event Log

Convert completed plans into a structured event log:

```bash
# Extract events from multiple plan files
hence extract-log plans/*.spl --format json > events.json

# View summary
hence extract-log plans/*.spl --format summary
# Event Log Summary
# =================
# Cases: 3
# Total events: 24
#
# Case: plans/sprint-1.dfl (8 events)
#   1: completed_auth {task: auth}
#   2: completed_models {task: models}
#   ...
```

### Learn Rules

Mine defeasible rules from execution traces:

```bash
# Output learned rules as DFL
hence learn plans/*.spl --format dfl
# ---
# description: "Learned from 3 traces (support: 3, confidence: 1.00)"
# ---
# r_learned_1: completed_models => ready_crud

# View mining summary
hence learn plans/*.spl --format summary
# Mining Results
# ==============
# Traces: 3
# Rules learned: 5
# Conflicts detected: 1
# Choice points: 2
```

### Validate Against Existing Rules

Compare learned patterns against your plan template:

```bash
hence validate-rules plans/*.spl --against template.spl
# Validation Report
# =================
# Traces analyzed: 3
# Rules learned: 5
# Existing rules: 12
#
# Coverage:
#   Already covered: 4 rules
#   New patterns: 1 rules
#
# Conflicts:
#   ✗ Learned rule conflicts with existing r12
#     Learned: completed_auth => ready_deploy
#     Existing: completed_auth, security_approved => ready_deploy
```

This helps identify:
- **New patterns**: Rules observed in practice but missing from the template
- **Conflicts**: Learned behavior that contradicts existing rules
- **Low confidence rules**: Patterns that vary across traces (may need defeaters)

## Conclusions

- `+D literal` - Definitely provable (from strict rules/facts)
- `+d literal` - Defeasibly provable (from defeasible rules, not defeated)
- `-D literal` - Definitely not provable
- `-d literal` - Defeasibly not provable

## Example Session

```bash
$ hence board examples/api-project.spl -v
┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐
│  BACKLOG     │   READY      │ IN PROGRESS  │  BLOCKED     │    DONE      │
├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤
│tests         │models @coder │              │              │              │
│crud          │auth @security│              │              │              │
│review        │              │              │              │              │
└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘

Tasks: 3 backlog, 2 ready, 0 in-progress, 0 blocked, 0 done

BACKLOG (waiting on):
  tests - needs: crud, auth
  crud - needs: models
  review - needs: tests

ASSIGNMENTS:
  models → coder
  auth → security

$ hence next examples/api-project.spl
Next actions:
  1. assign-models-coder
  2. assign-auth-security

$ hence complete examples/api-project.spl models
Added: (given completed-models)

Next actions:
  1. assign-crud-coder
  2. assign-auth-security

$ hence block examples/api-project.spl crud "waiting for DB schema"
Added: (given blocked-crud)
Added: (except d-blocked-crud blocked-crud (not ready-crud))  ; reason: waiting for DB schema

Next actions:
  1. assign-auth-security

$ hence describe examples/api-project.spl r42
Label: r42
Rule:
  (normally r42
    (and task-crud completed-models)
    ready-crud)
Meta:
  description: CRUD task ready after models complete

$ hence why-not examples/api-project.spl ready-crud
═══════════════════════════════════════════════════════════════
Why not: ready-crud
═══════════════════════════════════════════════════════════════

To prove +∂ ready-crud, these conditions must hold:

(1) Definitely provable (+Δ): ✗
    Not definitely provable

  → Checking defeasible proof path...

(2) Negation not definitely provable (-Δ ¬q): ✓
    No strict rule derives ¬ready-crud

(3) Applicable rule exists: ✓
    Rule r42 is applicable

(4) All competing rules defeated: ✗
    Undefeated competitor: d-blocked-crud

    Competing rules for ¬ready-crud:
      ✗ d-blocked-crud: blocked-crud ~> ¬ready-crud
        Status: APPLICABLE and NOT DEFEATED
        Description: Task crud is blocked
        Justification: waiting for DB schema


═══ FAILURE POINT ═══
A defeater is blocking this conclusion.

═══ SUGGESTIONS ═══
  1. Add superiority: r42 > d-blocked-crud
  2. Defeat the competing rule's prerequisites

$ hence unblock examples/api-project.spl crud
Removed: (given blocked-crud)
Removed: (except d-blocked-crud blocked-crud (not ready-crud))

Next actions:
  1. assign-crud-coder
  2. assign-auth-security

$ hence require examples/api-project.spl ready-tests
═══════════════════════════════════════════════════════════════
Requirements for: ready-tests
═══════════════════════════════════════════════════════════════

To make ready-tests provable:

  Path 1 (2 facts needed):
       (given completed-crud)
       (given completed-auth)
     Via rules: r43

$ hence require examples/api-project.spl ready-tests --assume completed-auth
═══════════════════════════════════════════════════════════════
Requirements for: ready-tests
Assuming (already true): completed-auth
═══════════════════════════════════════════════════════════════

To make ready-tests provable:

  Path 1 (1 fact needed):
       (given completed-crud)
     Via rules: r43

$ hence extract-log plans/sprint-*.spl --format summary
Event Log Summary
=================
Cases: 3
Total events: 24

Case: sprint-1.spl (8 events)
  2026-01-15T09:00:00Z: completed {task: models}
  2026-01-15T10:30:00Z: completed {task: auth}
  2026-01-15T14:00:00Z: completed {task: crud}
  ...

$ hence learn plans/sprint-*.spl --format summary
Mining Results
==============
Traces: 3
Rules learned: 5
Conflicts detected: 0
Choice points: 1

Learned Rules:
  (normally _ completed-models ready-crud) (support: 3, confidence: 1.00)
  (normally _ (and completed-crud completed-auth) ready-tests) (support: 3, confidence: 1.00)
```

## For LLM Agents

When generating a plan:

1. Start with facts describing the goal and context
2. Add facts for available agents
3. Decompose into task facts
4. Mark tasks with no dependencies using `no-deps-<task>` facts
5. Add strict rules for invariants
6. Add defeasible rules for assignments (only for ready tasks)
7. Add defeasible rules for readiness based on completed dependencies
8. Add superiority relations to resolve conflicts

When working on a plan manually:

```bash
# Get the format reference
hence llm | claude -p

# Create a hosted plan for multi-agent coordination
hence new plan.spl
# → https://hence.run/p/abc123
```

1. Query `hence next <plan> --agent <name> --json` to see available work
2. Claim work with `hence claim <plan> <task>` (prevents other agents from taking it)
3. Assert discoveries as you work: `hence assert <plan> '<spl>' --agent <name>`
4. Complete work and run `hence complete <plan> <task>`
5. If blocked, run `hence block <plan> <task> <reason>`
6. To unblock, run `hence unblock <plan> <task>`
7. Re-query to see what's next

Or use `hence spawn` to automate the full lifecycle:

```bash
# Spawn one agent to work the next ready task
hence spawn plan.spl --agent claude

# Watch and auto-spawn agents as tasks become ready
hence watch plan.spl --spawn --agent claude
```

Spawn handles claiming, worktree isolation, context assembly, agent launch, evaluation, and merging — no manual coordination needed.

Where `<plan>` is either a local file (`plan.spl`) or a hence.run URL (`https://hence.run/p/...`).

Discoveries accumulate in the plan and are visible to all agents. Use the naming conventions (`discovered-`, `verified-`, `blocked-by-`, etc.) for cross-agent coordination.

## Sessions & Events

Track plan execution across spawn/watch runs with sessions and structured event streaming.

### Sessions

Sessions record plan execution state in a local SQLite store (`~/.hence/sessions.db`):

    # Start a session when spawning
    hence watch plan.spl --spawn --agent claude --session sprint-1 --events events.ndjson

    # List all sessions
    hence sessions

    # Show session details with task progress
    hence session sprint-1

### NDJSON Event Streaming

Stream structured events during spawn/watch for observability and tooling integration:

    hence spawn plan.spl --agent claude --events events.ndjson
    hence spawn plan.spl --agent claude --events -  # stdout

Events include: `spawn_start`, `worktree_created`, `context_assembled`, `agent_started`, `agent_exited`, `evaluation_complete`, `spawn_complete`, `watch_start`, `cycle_start`, `state_change`, `watch_complete`, and more.

Each event is a JSON object with `event`, `timestamp`, `plan`, `task`, `agent`, and event-specific `data`.

## Plugins

Hence supports git-style plugin extensibility. No source modifications or recompilation required.

### External Commands

Any executable named `hence-{name}` in your PATH becomes a subcommand:

```bash
# Create a plugin
echo '#!/bin/sh
echo "Hello from hence-hello!"' > ~/.local/bin/hence-hello
chmod +x ~/.local/bin/hence-hello

# Use it
hence hello        # → "Hello from hence-hello!"
hence hello --flag # args are passed through
```

Built-in commands always take precedence over external commands.

### Configuration

TOML configuration at `~/.hence/config.toml` (global) and `.hence/config.toml` (project-local). Local values override global.

```toml
[settings]
hook_timeout = 30         # seconds before killing a hook (default: 30)
plugin_path = []          # additional directories to search for plugins

# Custom agent providers for spawn/watch
[[providers]]
id = "myagent"
name = "My Custom Agent"
cli = "myagent-cli"
initial_prompt_flag = "-p"
auto_approve_flag = "--yes"
```

Custom providers are available to `hence spawn` and `hence watch` via `(meta task-X (provider "myagent"))` in plan files.

```toml
# Worktree file provisioning (symlink or copy files into agent worktrees)
[worktree.provision]
files = [
  { from = ".env", to = ".env", mode = "copy" },
  { from = "config/shared.toml", to = "config/shared.toml" },  # default: symlink
]
```

### Lifecycle Hooks

Executable scripts in `~/.hence/hooks/` or `.hence/hooks/` run after lifecycle events:

| Hook | Triggered after |
|------|----------------|
| `post-claim` | `hence claim` |
| `post-complete` | `hence complete` |
| `post-block` | `hence block` |
| `post-unblock` | `hence unblock` |
| `post-assert` | `hence assert` |
| `post-plan-complete` | All tasks in plan completed |

Hooks receive `<plan-file> <task> <agent>` as arguments and environment variables `HENCE_HOOK`, `HENCE_PLAN`, `HENCE_TASK`, `HENCE_AGENT`, `HENCE_EVENT`. Hook failures produce warnings but never affect the primary operation.

```bash
# Example: Slack notification on task completion
cat > .hence/hooks/post-complete << 'EOF'
#!/bin/sh
curl -s -X POST "$SLACK_WEBHOOK" \
  -d "{\"text\": \"Task $2 completed by $3 in $1\"}"
EOF
chmod +x .hence/hooks/post-complete
```

### Custom Validators

Executable scripts in `~/.hence/validators/` or `.hence/validators/` run during `hence validate`. They receive the plan file path as `$1` and output JSON diagnostics to stdout:

```json
[
  {"level": "warning", "message": "Task auth has no description"},
  {"level": "error", "message": "Missing agent availability fact", "line": 42}
]
```

In `--strict` mode, custom validator warnings become errors.

### Board Formatter Plugins

Custom output formats for `hence board` via the `--format` flag:

```bash
# Built-in formats: json, kanban, tree, dag
hence board plan.spl --format json

# External formatter: hence-board-{format} receives board JSON on stdin
hence board plan.spl --format html  # invokes hence-board-html
```

## Environment Variables

### User-facing

| Variable | Description |
|----------|-------------|
| `HENCE_AGENT` | Default agent name. Used as fallback when `--agent` is not passed. Equivalent to adding `--agent <name>` to every command. |
| `NO_COLOR` | Disable colored output when set to any non-empty value. Follows the [no-color.org](https://no-color.org/) convention. Equivalent to `--no-color`. |
| `HENCE_DEBUG` | Enable verbose debug logging to stderr when set to `1`. |

```bash
# Set once, used by all commands
export HENCE_AGENT=coder
hence next plan.spl          # same as: hence next plan.spl --agent coder

# Disable color in CI or piped output
export NO_COLOR=1
hence board plan.spl

# Debug logging
HENCE_DEBUG=1 hence spawn plan.spl --agent claude
```

### Hook and validator environment

These variables are set by hence when executing [lifecycle hooks](#lifecycle-hooks) and [custom validators](#custom-validators):

| Variable | Description |
|----------|-------------|
| `HENCE_PLAN` | Absolute path to the plan file |
| `HENCE_TASK` | Task name (hooks only) |
| `HENCE_AGENT` | Agent name (hooks only) |
| `HENCE_HOOK` | Hook name, e.g. `post-complete` (hooks only) |
| `HENCE_EVENT` | Event type (hooks only) |
| `HENCE_STRICT` | `"true"` or `"false"` (validators only) |

### Directories

Hence follows [XDG Base Directory](https://specifications.freedesktop.org/basedir-spec/latest/) defaults:

| Variable | Default | Used for |
|----------|---------|----------|
| `XDG_CONFIG_HOME` | `~/.config` | Identity and remote plan metadata (`$XDG_CONFIG_HOME/hence/`) |
| `XDG_DATA_HOME` | `~/.local/share` | Plan replicas (`$XDG_DATA_HOME/hence/`) |

Hooks, validators, and `config.toml` use a separate directory at `~/.hence/` (global) and `.hence/` (project-local).

## License

AGPL-3.0
