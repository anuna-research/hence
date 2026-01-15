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
```

## Usage

```bash
# What should happen next?
hence next plan.dfl

# Who should handle what?
hence assign plan.dfl

# Mark task complete (adds fact, re-reasons)
hence complete plan.dfl models

# Why was this concluded?
hence explain plan.dfl ready_crud

# Why was this NOT concluded?
hence why-not plan.dfl ready_tests

# Show all conclusions
hence status plan.dfl
```

## Commands

### Core

| Command | Description |
|---------|-------------|
| `hence next <file>` | Show next actions based on current state |
| `hence status <file>` | Show all conclusions |
| `hence complete <file> <task>` | Add completion fact, re-reason |
| `hence block <file> <task> <reason>` | Add blocking fact |
| `hence assign <file>` | Show agent assignments |
| `hence validate <file>` | Check plan syntax |

### Explanation

| Command | Description |
|---------|-------------|
| `hence explain <file> <literal>` | Show derivation chain for a conclusion |
| `hence why-not <file> <literal>` | Explain why something was NOT concluded |
| `hence trace <file>` | Full reasoning trace with all derivations |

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

## Conclusions

- `+D literal` - Definitely provable (from strict rules/facts)
- `+d literal` - Defeasibly provable (from defeasible rules, not defeated)
- `-D literal` - Definitely not provable
- `-d literal` - Defeasibly not provable

## Example Session

```bash
$ hence next examples/api-project.dfl

Definite conclusions:
  +D task_models
  +D task_auth
  +D agent_coder_available
  ...

Defeasible conclusions:
  +d ready_models
  +d ready_auth
  +d assignTo_models_coder
  +d assignTo_auth_security
  ...

Next actions:
  1. assignTo_models_coder
  2. assignTo_auth_security

$ hence complete examples/api-project.dfl models
Added: f_completed_models: >> completed_models

Next actions:
  1. assignTo_crud_coder
  2. assignTo_auth_security

$ hence explain examples/api-project.dfl ready_crud
═══════════════════════════════════════════════════════════════
Explanation: ready_crud
═══════════════════════════════════════════════════════════════

Status: Defeasibly provable (+d)

Derivation:
  Via rule r42: [r42] task_crud, completed_models => ready_crud
  Prerequisites:
    ✓ task_crud
    ✓ completed_models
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

1. Query `hence next <file>` to see available work
2. Claim work matching your capabilities
3. Complete work and run `hence complete <file> <task>`
4. If blocked, run `hence block <file> <task> <reason>`
5. Re-query to see what's next

## License

AGPL-3.0
