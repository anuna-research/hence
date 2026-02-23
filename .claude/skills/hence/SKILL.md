---
name: hence
description: This skill should be used when the user asks to "coordinate tasks",
  "create a plan", "manage agents", "use hence", "track task progress",
  mentions "SPL", "defeasible logic", "hence.run", "multi-agent coordination",
  or needs to write, query, or manage task plans for LLM agent workflows.
version: 0.6.7
---

# Hence — Defeasible Logic Task Coordination

Hence is a CLI for multi-agent task coordination using defeasible logic. It lets you write plans as logical rules, then query the engine to determine what tasks are ready, who should work on them, and what to do next.

## Installation

```bash
curl -fsSL https://hence.run/install.sh | bash
```

## Agent Workflow

The core loop for an agent working with a hence plan:

```bash
export HENCE_AGENT=me             # Set once, used by all commands
hence agent whoami                # 0. Know your cryptographic identity
hence plan info plan.spl          # 1. Read plan metadata
hence plan board plan.spl         # 2. See full task board
hence task next plan.spl          # 3. Find tasks assigned to me (uses HENCE_AGENT)
hence task claim plan.spl mytask  # 4. Claim a task
# ... do the work ...
hence task assert plan.spl '(given discovered-something)'  # 5. Record findings
hence task complete plan.spl mytask  # 6. Mark done
hence task next plan.spl          # 7. Check what unlocked
```

**Tip:** Set `HENCE_AGENT` to avoid passing `--agent` on every command. Explicit `--agent` always overrides.

## Command Reference

### `hence plan` -- Plan Management

| Command | Description |
|---------|-------------|
| `hence plan init <file.spl>` | Create a new plan from template |
| `hence plan validate <file> [--strict] [--json]` | Check plan for errors/warnings |
| `hence plan info <file> [--json]` | Show plan metadata from `(meta plan ...)` |
| `hence plan status <file> [--trust] [--at TIME] [--json]` | Show all conclusions |
| `hence plan board <file> [--agent NAME] [-v] [--tree] [--dag] [--json]` | Task board view |
| `hence plan translate <spec> [--agent NAME] [-o FILE] [--context CTX]` | Translate markdown spec to SPL plan |
| `hence plan review <file> [--agent NAME] [--context CTX] [--json]` | Review plan for issues/ambiguities |

### `hence task` -- Task Lifecycle

| Command | Description |
|---------|-------------|
| `hence task next <file> [--agent NAME] [--json]` | Show next available actions |
| `hence task assign <file> [--agent NAME] [--json]` | Show task assignments |
| `hence task complete <file> <task> [--agent NAME]` | Mark task completed |
| `hence task claim <file> <task> --agent <name>` | Claim/start a task |
| `hence task unclaim <file> <task> --agent <name>` | Release a claimed task |
| `hence task block <file> <task> <reason> --agent <name>` | Block a task |
| `hence task unblock <file> <task> --agent <name>` | Unblock a task |
| `hence task assert <file> <spl> --agent <name> [--task TASK]` | Assert new facts/rules |

### `hence agent` -- Agent Identity

| Command | Description |
|---------|-------------|
| `hence agent spawn <plan> <task> [--agent NAME]` | Spawn a sub-agent for a task |
| `hence agent watch <plan> [--agent NAME]` | Watch plan for changes |
| `hence agent whoami [--json]` | Show this agent's Ed25519 public key |

### `hence remote` -- Remote Plans (hence.run)

| Command | Description |
|---------|-------------|
| `hence remote new <plan>` | Create a new remote plan |
| `hence remote cp <src> <dst>` | Copy a plan to/from remote |
| `hence remote ls [--json]` | List remote plans |
| `hence remote rm <plan>` | Remove a remote plan |

### `hence query` -- Explanation & Reasoning

| Command | Description |
|---------|-------------|
| `hence query explain <file> <literal> [--json]` | Show proof/derivation for a conclusion |
| `hence query why-not <file> <literal> [--json]` | Debug why something isn't provable |
| `hence query require <file> <literal> [-v] [--assume FACTS]` | Abduction: what facts are needed? |
| `hence query what-if <file> <facts...> [--json]` | Hypothetical: what changes if we add facts? |
| `hence query describe <file> <labels...> [--json]` | Show rule/fact definitions and metadata |
| `hence query trace <file>` | Full reasoning trace |

### `hence learn` -- Process Mining & Rules

| Command | Description |
|---------|-------------|
| `hence learn extract-log <source>` | Extract structured logs for process mining |
| `hence learn rules <files>` | Discover rules from structured logs |
| `hence learn validate-rules <file>` | Validate discovered rules |

### Top-Level Commands

| Command | Description |
|---------|-------------|
| `hence llm [spl\|dfl]` | Output format reference for LLMs |
| `hence sessions [--json]` | List sessions |
| `hence session <name> [--json]` | Show session details |
| `hence repl [file]` | Interactive REPL |

## hence.run -- Remote Plans

Plans can be hosted at hence.run for shared coordination:

```bash
hence plan board hence.run/owner/plan        # View remote board
hence task next hence.run/owner/plan         # Next actions from remote plan
hence task claim hence.run/owner/plan task --agent me   # Claim on remote
hence task complete hence.run/owner/plan task --agent me
hence task assert hence.run/owner/plan '(given fact)' --agent me
```

## Full SPL Reference

Spindle Lisp is a LISP-based DSL for defeasible logic. Use `.spl` extension.

### Grammar Overview

```
statement    ::= fact | rule | prefer | meta | import | provide | claims
fact         ::= (given atom arg*)
               | (given predicate)
rule         ::= (always body head)          ; strict rule
               | (always label body head)    ; labeled strict rule
               | (normally body head)        ; defeasible rule
               | (normally label body head)  ; labeled defeasible rule
               | (except body head)          ; defeater
               | (except label body head)    ; labeled defeater
prefer       ::= (prefer label label+)
meta         ::= (meta label property+)
claims       ::= (claims source meta* statement+)
source       ::= IDENTIFIER LOCALNAME        ; e.g., agent:coder (no space)
literal      ::= atom | (atom arg*) | (not literal) | modal | temporal
modal        ::= (must literal) | (may literal) | (forbidden literal)
temporal     ::= (during literal start end) | allen-relation
allen        ::= (before|after|meets|... ?t1 ?t2)
body/head    ::= literal | (and literal+)
variable     ::= ?name
```

### Facts

```lisp
;; Unary facts
(given bird)
(given penguin)

;; Relations (flat, no extra parens)
(given employed alice acme)
(given parent alice bob)
```

### Rules

```lisp
;; Strict rule: if body then head (cannot be defeated)
(always bird animal)
(always r1 bird animal)          ; labeled

;; Defeasible rule: if body then typically head
(normally bird flies)
(normally r1 bird flies)         ; labeled

;; Defeater: body blocks head (doesn't conclude, only blocks)
(except broken-wing flies)
(except d1 broken-wing flies)    ; labeled
```

### Negation

```lisp
(not flies)
(not (loves john mary))

;; In rules
(normally penguin (not flies))
```

### Conjunction

Use `and` for multiple conditions:
```lisp
(normally (and bird healthy) flies)
(normally (and (parent ?x ?y) (ancestor ?y ?z)) (ancestor ?x ?z))
```

### Variables

Variables start with `?`:
```lisp
(normally (parent ?x ?y) (ancestor ?x ?y))
(normally (employed ?x ?company) (pays ?company ?x))

;; Wildcard (matches anything)
_
```

### Superiority

First label beats subsequent:
```lisp
(prefer r2 r1)           ; r2 > r1
(prefer r3 r2 r1)        ; r3 > r2 > r1
```

### Modal Operators

```lisp
(must pay)               ; obligation
(may access)             ; permission
(forbidden enter)        ; prohibition

;; In rules
(normally (signed-contract ?x ?y) (must (pay ?x ?y)))
(normally member (may access))
```

### Temporal

```lisp
;; during literal start end
(given (during bird 1 10))
(given (during (employed alice acme) (moment 2020) (moment 2023)))

;; Time expressions
(moment 2024)                          ; year only
(moment 2024 6 15)                     ; year month day
(moment 2024 6 15 14 30 0 "UTC")       ; full timestamp
(moment "2024-06-15T14:30:00Z")        ; ISO 8601 string
inf                                    ; positive infinity
-inf                                   ; negative infinity

;; In rules
(normally (during bird ?t) (during flies ?t))
```

### Metadata

```lisp
(meta r1 (confidence 0.9))
(meta r1
  (description "Birds normally fly")
  (source "ornithology-handbook")
  (confidence 0.85))
```

### Plan Metadata

Plans SHOULD include a `(meta plan ...)` block at the top with standardized properties.
This is queryable via `hence plan info <file>`.

```lisp
(meta plan
  (id "IMPL-014")
  (title "User Authentication Implementation")
  (version "1.0.0")
  (status "active")
  (created "2026-02-14")
  (updated "2026-02-14")
  (author "agent:architect")
  (spec "SPEC-014")
  (description "Implementation plan for user auth"))
```

Standard properties:

| Property | Purpose | Example |
|----------|---------|---------|
| `id` | Document identifier | `"IMPL-014"` |
| `title` | Human-readable title | `"Auth Implementation"` |
| `version` | Plan version | `"1.0.0"` |
| `status` | Lifecycle state: draft, active, completed, archived | `"active"` |
| `created` | Creation date (ISO 8601) | `"2026-02-14"` |
| `updated` | Last modified date | `"2026-02-14"` |
| `author` | Creator identity | `"agent:architect"` |
| `spec` | Traces to upstream specification | `"SPEC-014"` |
| `description` | Summary of the plan's purpose | `"..."` |

Additional properties are allowed and will be shown by `hence plan info`.

### Import/Provide

```lisp
(import "path/to/file.spl")
(import "module.spl" as m)

(provide bird flies r1 r2)    ; specific items
(provide all)                  ; everything
(provide conclusions)          ; computed results only
```

### Claims (Source Attribution)

Wrap statements with source identity and timestamp for audit trails:

```lisp
(claims agent:coder
  :at "2026-01-21T14:30:00Z"
  :note "Completing auth task"

  (given completed-auth))

(claims agent:security
  :at "2026-01-21T15:00:00Z"
  :note "Security review findings"

  (given security-reviewed)
  (normally r-sec-ok security-reviewed security-approved)
  (except d-vuln found-vulnerability (not security-approved)))
```

Source format: `category:name` (e.g., `agent:coder`, `system:policy`)

Metadata attributes:
- `:at` - ISO 8601 timestamp
- `:note` - Human-readable description
- `:sig` - Optional signature

## Plan Pattern Example

```lisp
;; 0. Plan metadata
(meta plan
  (title "Auth Sprint")
  (status "active"))

;; 1. Agent availability
(given agent-coder-available)
(given agent-security-available)

;; 2. Tasks
(given task-auth)
(given task-tests)

;; 3. Task properties
(given no-deps-auth)
(given security-sensitive-auth)

;; 4. Readiness rules
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)

(normally r-ready-tests
  (and task-tests completed-auth)
  ready-tests)

;; 5. Assignment rules (format: assign-to-TASK-AGENT)
(normally r-assign-coder
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)

(normally r-assign-security
  (and ready-auth security-sensitive-auth agent-security-available)
  assign-to-auth-security)

;; 6. Superiority (security overrides default)
(prefer r-assign-security r-assign-coder)

;; 7. Metadata
(meta r-assign-security
  (description "Security-sensitive tasks require security agent")
  (justification "Per security policy section 3.2"))
```

## Naming Conventions (kebab-case)

| Prefix | Purpose | Example |
|--------|---------|---------|
| `task-` | Task identifiers | `task-auth` |
| `ready-` | Task readiness | `ready-auth` |
| `completed-` | Task completion | `completed-auth` |
| `blocked-` | Blocked tasks | `blocked-auth` |
| `unblocked-` | Unblocked tasks | `unblocked-auth` |
| `assign-to-` | Task assignment | `assign-to-auth-coder` |
| `agent-` | Agent identifiers | `agent-coder-available` |
| `discovered-` | Findings during execution | `discovered-api-deprecated` |
| `decided-` | Decisions made | `decided-use-redis` |
| `verified-` | Validations | `verified-auth-works` |

Note: DFL format uses `assignTo_TASK_AGENT` (underscores). Both conventions work with `hence task next`.

## Explanation Commands

- `hence query explain <file> <literal>` -- Shows the full proof tree for how a conclusion was derived, including which rules fired and what facts supported them.
- `hence query why-not <file> <literal>` -- Explains why a literal is NOT provable. Shows missing preconditions, defeated rules, or unsatisfied dependencies.
- `hence query require <file> <literal>` -- Abductive reasoning: determines what minimal set of facts would need to be true for the literal to become provable.
- `hence query what-if <file> <facts...>` -- Hypothetical reasoning: shows what conclusions would change if the given facts were added to the theory.

## Conclusions

Proof status notation:
- `+D lit` - definitely provable (strict rules)
- `+d lit` - defeasibly provable (can be defeated but wasn't)
- `-D lit` - definitely not provable
- `-d lit` - defeasibly not provable
