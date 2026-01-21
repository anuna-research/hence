# hence

A CLI tool for multi-agent LLM plan coordination using defeasible logic.

## Install

```bash
curl -f https://files.anuna.io/hence/latest/install.sh | bash
```

LLM agents generate plans in DFL format. This tool reasons about next steps, assignments, and completion. Multiple agents query the same plan and accumulate facts as work progresses.

## Architecture

```
┌─────────────┐  ┌─────────────┐  ┌─────────────┐
│ LLM Agent   │  │ LLM Agent   │  │ LLM Agent   │
│ (coder)     │  │ (security)  │  │ (architect) │
└──────┬──────┘  └──────┬──────┘  └──────┬──────┘
       │                │                │
       │    ┌───────────┴───────────┐    │
       │    │                       │    │
       ▼    ▼                       ▼    ▼
┌─────────────────┐           ┌─────────────────┐
│ hence next      │           │ hence complete  │
│ hence assign    │  queries  │ hence claim     │  appends
│ hence explain   │◄─────────►│ hence block     │─────────►
│ hence why-not   │           │ hence assert    │
└────────┬────────┘           └────────┬────────┘
         │                             │
         │    ┌────────────────────────┘
         │    │
         ▼    ▼
┌────────────────────────────────────────────────┐
│                   plan.dfl                     │
│              (append-only log)                 │
│                                                │
│  facts ── rules ── defeaters ── discoveries    │
└────────────────────┬───────────────────────────┘
                     │
                     ▼
            ┌─────────────────┐
            │ spindle-racket  │
            │ (DFL reasoner)  │
            └────────┬────────┘
                     │
                     ▼
            conclusions (+D, +d)
```

## Installation (from source)

Requires [Racket](https://racket-lang.org/) and the spindle package:

```bash
# Install spindle
raco pkg install spindle

# Install hence
cd ~/Code/hence
raco pkg install

# Build and install to PATH
make install
```

## Usage

```bash
# What should happen next?
hence next plan.dfl

# Filter by agent (show only their assignments)
hence next plan.dfl --agent coder

# JSON output for programmatic use
hence next plan.dfl --json

# Who should handle what?
hence assign plan.dfl

# Mark task complete (adds fact, re-reasons)
hence complete plan.dfl models

# Claim a task (mark in-progress, prevents other agents from taking it)
hence claim plan.dfl auth

# Block a task (adds defeater rule to prevent assignment)
hence block plan.dfl auth "waiting for API keys"

# Unblock a task (removes block fact and defeater rule)
hence unblock plan.dfl auth

# Assert a discovery (fact, rule, defeater, or superiority)
hence assert plan.dfl 'f1: >> discovered_issue' --agent coder
hence assert plan.dfl 'r1: found_bug => needs_fix' --agent coder

# Why was this concluded?
hence explain plan.dfl ready_crud

# Why was this NOT concluded?
hence why-not plan.dfl ready_tests

# What facts are needed? (abductive reasoning)
hence require plan.dfl ready_tests

# Show defeaters and rule annotations
hence require plan.dfl ready_tests -v

# Filter out known facts
hence require plan.dfl ready_tests --assume completed_auth

# JSON output for LLM consumption
hence require plan.dfl ready_tests --format json

# Show all conclusions
hence status plan.dfl

# Kanban board view
hence board plan.dfl

# Verbose board with dependencies and block reasons
hence board plan.dfl --verbose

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
| `hence board <file> [--agent NAME] [-v] [--json]` | Kanban board view of task states |
| `hence complete <file> <task>` | Add completion fact, re-reason (validates task exists) |
| `hence claim <file> <task>` | Mark task in-progress (prevents other agents from taking it) |
| `hence block <file> <task> <reason>` | Block task with annotated defeater rule |
| `hence unblock <file> <task>` | Remove block fact and defeater rule |
| `hence assert <file> <dfl> [--agent NAME] [--task NAME]` | Assert discovery with full DSL power |
| `hence validate <file>` | Check plan syntax |

### Explanation

| Command | Description |
|---------|-------------|
| `hence explain <file> <literal>` | Show derivation chain with semantic annotations |
| `hence why-not <file> <literal>` | Explain why not concluded (DL(∂) proof condition analysis) |
| `hence require <file> <literal> [-v] [--assume FACTS] [--format json]` | Abductive reasoning with defeater analysis |
| `hence trace <file>` | Full reasoning trace with all derivations |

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
| `--assume FACTS` | Filter out known facts (comma-separated or repeated) |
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

### Process Mining

| Command | Description |
|---------|-------------|
| `hence extract-log <files...> [--format json\|summary]` | Extract event log from completed plan traces |
| `hence learn <files...> [--format dfl\|json\|summary]` | Mine rules from plan execution history |
| `hence validate-rules <traces...> --against <file>` | Compare learned rules against existing plan |

### Reference

| Command | Description |
|---------|-------------|
| `hence llm` | Spindle Lisp format reference for LLMs (default) |
| `hence llm spl` | Spindle Lisp format reference |
| `hence llm dfl` | DFL format reference |

## Plan Format (DFL)

LLM agents generate plans in Defeasible Logic Format. Spindle uses propositional logic, so literals are simple atoms (not predicates with arguments).

```dfl
# Facts: current state
f1: >> task_models
f2: >> task_auth
f3: >> agent_coder_available
f4: >> agent_security_available
f5: >> security_related_auth
f6: >> no_deps_models

# Strict rules: invariants (cannot be defeated)
r1: goal, requires_security -> needs_review

# Defeasible rules: defaults (can be overridden)
r10: task_models, agent_coder_available => assignTo_models_coder
r11: task_auth, agent_coder_available => assignTo_auth_coder
r12: task_auth, security_related_auth, agent_security_available => assignTo_auth_security

# Task readiness (based on dependencies)
r20: task_models, no_deps_models => ready_models
r21: task_crud, completed_models => ready_crud

# Superiority: conflict resolution
r12 > r11   # security beats coder for auth task
```

## DFL Constructs

| Construct | Syntax | Meaning |
|-----------|--------|---------|
| Fact | `f1: >> literal` | Asserts something is true |
| Strict rule | `r1: A, B -> C` | If A and B, then C (cannot be defeated) |
| Defeasible rule | `r1: A, B => C` | If A and B, then typically C (can be overridden) |
| Defeater | `d1: A ~> ¬C` | If A, then block conclusion C |
| Superiority | `r2 > r1` | Rule r2 wins over r1 in conflicts |
| Negation | `¬literal` | Negated literal |

## Semantic Annotations

Annotate rules with metadata for explainability:

```dfl
---
description: "Security-sensitive tasks require security agent"
dc:source: "policy/security-guidelines.md"
confidence: 0.95
justification: "Per security policy section 3.2"
---
r20: ready_auth, security_sensitive, agent_security => assignTo_auth_security
```

Annotations appear in `hence explain` output.

## Modular Plans

Import conclusions from other files:

```dfl
@import "./agents.dfl" .
@import "./common.dfl" as common .
```

This allows splitting plans into reusable modules (e.g., agent definitions, common rules).

## Discoveries

Agents can assert discoveries during execution using `hence assert`. Discoveries support the full DFL power: facts, rules, defeaters, and superiority relations.

```bash
# Assert a fact
hence assert plan.dfl 'f1: >> discovered_api_deprecated' --agent coder

# Assert a rule that reacts to discoveries
hence assert plan.dfl 'r1: discovered_issue => needs_review' --agent coder

# Assert a defeater to block a task
hence assert plan.dfl 'd1: found_vulnerability ~> ¬ready_deploy' --agent security
```

### Naming Conventions

Use prefixes for discoverability and cross-agent coordination:

| Prefix | Purpose | Example |
|--------|---------|---------|
| `discovered_` | Findings during execution | `discovered_api_deprecated` |
| `decided_` | Design decisions made | `decided_use_redis` |
| `blocked_by_` | Blockers identified | `blocked_by_missing_creds` |
| `requires_` | Prerequisites found | `requires_api_key` |
| `verified_` | Validations passed | `verified_auth_works` |
| `failed_` | Failures observed | `failed_integration_test` |

### Blocker/Unblocker Pattern

Facts (`>>`) cannot be defeated. To create blockers that can be unblocked, use an intermediate derived literal:

```dfl
# Use intermediate literal that CAN be defeated
r_has_vuln: discovered_vulnerability => has_active_vulnerability
d_block: has_active_vulnerability ~> ¬ready_deploy
d_unblock: verified_fix ~> ¬has_active_vulnerability
```

This preserves the discovery as an audit trail while allowing its effect to be defeated.

### Timestamps

All mutation commands (`complete`, `claim`, `block`, `unblock`, `assert`) automatically add ISO8601 timestamps to appended facts. This enables:

- **Process mining**: Extract temporal patterns from execution history
- **Audit trails**: Track when each discovery was made
- **Ordering**: Ensure events sort correctly for analysis

```dfl
---
timestamp: "2026-01-17T14:30:00Z"
---
f_completed_auth: >> completed_auth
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
hence extract-log plans/*.dfl --format json > events.json

# View summary
hence extract-log plans/*.dfl --format summary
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
hence learn plans/*.dfl --format dfl
# ---
# description: "Learned from 3 traces (support: 3, confidence: 1.00)"
# ---
# r_learned_1: completed_models => ready_crud

# View mining summary
hence learn plans/*.dfl --format summary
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
hence validate-rules plans/*.dfl --against template.dfl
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
$ hence board examples/api-project.dfl -v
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

$ hence next examples/api-project.dfl
Next actions:
  1. assignTo_models_coder
  2. assignTo_auth_security

$ hence complete examples/api-project.dfl models
Added: f_completed_models: >> completed_models

Next actions:
  1. assignTo_crud_coder
  2. assignTo_auth_security

$ hence block examples/api-project.dfl crud "waiting for DB schema"
Added: f_blocked_crud: >> blocked_crud
Added: d_blocked_crud: blocked_crud ~> ¬ready_crud (reason: waiting for DB schema)

Next actions:
  1. assignTo_auth_security

$ hence why-not examples/api-project.dfl ready_crud
═══════════════════════════════════════════════════════════════
Why not: ready_crud
═══════════════════════════════════════════════════════════════

To prove +∂ ready_crud, these conditions must hold:

(1) Definitely provable (+Δ): ✗
    Not definitely provable

  → Checking defeasible proof path...

(2) Negation not definitely provable (-Δ ¬q): ✓
    No strict rule derives ¬ready_crud

(3) Applicable rule exists: ✓
    Rule r42 is applicable

(4) All competing rules defeated: ✗
    Undefeated competitor: d_blocked_crud

    Competing rules for ¬ready_crud:
      ✗ d_blocked_crud: blocked_crud ~> ¬ready_crud
        Status: APPLICABLE and NOT DEFEATED
        Description: Task crud is blocked
        Justification: waiting for DB schema


═══ FAILURE POINT ═══
A defeater is blocking this conclusion.

═══ SUGGESTIONS ═══
  1. Add superiority: r42 > d_blocked_crud
  2. Defeat the competing rule's prerequisites

$ hence unblock examples/api-project.dfl crud
Removed: f_blocked_crud: >> blocked_crud
Removed: d_blocked_crud: blocked_crud ~> ¬ready_crud

Next actions:
  1. assignTo_crud_coder
  2. assignTo_auth_security

$ hence require examples/api-project.dfl ready_tests
═══════════════════════════════════════════════════════════════
Requirements for: ready_tests
═══════════════════════════════════════════════════════════════

To make ready_tests provable:

  Path 1 (2 facts):
       >> completed_crud
       >> completed_auth
     Via rules: r43

$ hence require examples/api-project.dfl ready_tests --assume completed_auth
═══════════════════════════════════════════════════════════════
Requirements for: ready_tests
Assuming: completed_auth
═══════════════════════════════════════════════════════════════

To make ready_tests provable:

  Path 1 (1 fact):
       >> completed_crud
     Via rules: r43

$ hence extract-log plans/sprint-*.dfl --format summary
Event Log Summary
=================
Cases: 3
Total events: 24

Case: sprint-1.dfl (8 events)
  2026-01-15T09:00:00Z: completed {task: models}
  2026-01-15T10:30:00Z: completed {task: auth}
  2026-01-15T14:00:00Z: completed {task: crud}
  ...

$ hence learn plans/sprint-*.dfl --format summary
Mining Results
==============
Traces: 3
Rules learned: 5
Conflicts detected: 0
Choice points: 1

Learned Rules:
  completed_models => ready_crud (support: 3, confidence: 1.00)
  completed_crud, completed_auth => ready_tests (support: 3, confidence: 1.00)
```

## For LLM Agents

When generating a plan:

1. Start with facts describing the goal and context
2. Add facts for available agents
3. Decompose into task facts
4. Mark tasks with no dependencies using `no_deps_<task>` facts
5. Add strict rules for invariants
6. Add defeasible rules for assignments (only for ready tasks)
7. Add defeasible rules for readiness based on completed dependencies
8. Add superiority relations to resolve conflicts

When working on a plan:

1. Query `hence next <file> --agent <name> --json` to see available work for your agent
2. Claim work with `hence claim <file> <task>` (prevents other agents from taking it)
3. Assert discoveries as you work: `hence assert <file> '<dfl>' --agent <name>`
4. Complete work and run `hence complete <file> <task>`
5. If blocked, run `hence block <file> <task> <reason>`
6. To unblock, run `hence unblock <file> <task>`
7. Re-query to see what's next

Discoveries accumulate in the plan file and are visible to all agents. Use the naming conventions (`discovered_`, `verified_`, `blocked_by_`, etc.) for cross-agent coordination.

## License

AGPL-3.0
