# hence

A CLI tool for multi-agent LLM plan coordination using defeasible logic.

LLM agents generate plans in DFL format. This tool reasons about next steps, assignments, and completion. Multiple agents query the same plan and accumulate facts as work progresses.

## Architecture

```
                    ┌─────────────────┐
                    │  LLM Agent      │
                    │  (architect)    │
                    └────────┬────────┘
                             │ generates initial plan
                             ▼
                    ┌─────────────────┐
                    │   plan.dfl      │◄───── facts accumulate
                    │   (DFL theory)  │       as work progresses
                    └────────┬────────┘
                             │
        ┌────────────────────┼────────────────────┐
        ▼                    ▼                    ▼
┌───────────────┐   ┌───────────────┐   ┌───────────────┐
│ hence next    │   │hence complete │   │ hence assign  │
│ (query)       │   │ (add fact)    │   │ (query)       │
└───────┬───────┘   └───────┬───────┘   └───────┬───────┘
        │                   │                   │
        └───────────────────┼───────────────────┘
                            ▼
                   ┌─────────────────┐
                   │ spindle-racket  │
                   │ (DFL reasoner)  │
                   └────────┬────────┘
                            │
                            ▼
                   conclusions (+D, +d)
```

## Installation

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

# Why was this concluded?
hence explain plan.dfl ready_crud

# Why was this NOT concluded?
hence why-not plan.dfl ready_tests

# What facts are needed? (abductive reasoning)
hence require plan.dfl ready_tests

# Show all conclusions
hence status plan.dfl

# Kanban board view
hence board plan.dfl

# Verbose board with dependencies and block reasons
hence board plan.dfl --verbose

# DFL format reference for LLMs
hence llm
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
| `hence validate <file>` | Check plan syntax |

### Explanation

| Command | Description |
|---------|-------------|
| `hence explain <file> <literal>` | Show derivation chain with semantic annotations |
| `hence why-not <file> <literal>` | Explain why not concluded (shows active defeaters) |
| `hence require <file> <literal>` | What facts are needed? (abductive reasoning) |
| `hence trace <file>` | Full reasoning trace with all derivations |

### Reference

| Command | Description |
|---------|-------------|
| `hence llm` | DFL format reference for LLM plan generation |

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
This literal is not concluded.

⚠ BLOCKED by active defeater(s):

  d_blocked_crud: [d_blocked_crud] blocked_crud ~> ¬ready_crud
    Description: Task crud is blocked
    Justification: waiting for DB schema

Checking rules that could derive it...

Rule r42 could derive it: [r42] task_crud, completed_models => ready_crud
  Body literals needed:
    ✓ task_crud (concluded)
    ✓ completed_models (concluded)

$ hence unblock examples/api-project.dfl crud
Removed: f_blocked_crud: >> blocked_crud
Removed: d_blocked_crud: blocked_crud ~> ¬ready_crud

Next actions:
  1. assignTo_crud_coder
  2. assignTo_auth_security

$ hence require examples/api-project.dfl ready_tests
To make ready_tests provable, add one of these fact sets:

  1. Add 2 facts:
       >> completed_crud
       >> completed_auth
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
3. Complete work and run `hence complete <file> <task>`
4. If blocked, run `hence block <file> <task> <reason>`
5. To unblock, run `hence unblock <file> <task>`
6. Re-query to see what's next

## License

AGPL-3.0
