// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

const SPL_REFERENCE: &str = r##"# SPL (Spindle Lisp) Reference

Spindle Lisp is a LISP-based DSL for defeasible logic. Use `.spl` extension.

## Grammar Overview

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

## Quickstart: Plan Coordination

The core pattern for multi-agent task plans:

```lisp
;; 1. Declare agents and tasks
(given agent-coder-available)
(given task-auth)
(given no-deps-auth)

;; 2. Readiness rules: when is a task ready?
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)

;; 3. Assignment rules: who should work on it?
(normally r-assign-auth
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)

;; 4. Dependencies: task-tests needs completed-auth
(normally r-ready-tests
  (and task-tests completed-auth)
  ready-tests)
```

**Tip:** Set `HENCE_AGENT` to avoid repeating `--agent` on every command:
```bash
export HENCE_AGENT=coder
hence claim plan.spl auth        # uses HENCE_AGENT
hence complete plan.spl auth     # uses HENCE_AGENT
```

## Facts

```lisp
;; Unary facts
(given bird)
(given penguin)

;; Relations (flat, no extra parens)
(given employed alice acme)
(given parent alice bob)
```

## Rules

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

## Negation

```lisp
(not flies)
(not (loves john mary))

;; In rules
(normally penguin (not flies))
```

## Conjunction

Use `and` for multiple conditions:
```lisp
(normally (and bird healthy) flies)
(normally (and (parent ?x ?y) (ancestor ?y ?z)) (ancestor ?x ?z))
```

## Variables

Variables start with `?`:
```lisp
(normally (parent ?x ?y) (ancestor ?x ?y))
(normally (employed ?x ?company) (pays ?company ?x))

;; Wildcard (matches anything)
_
```

## Superiority

First label beats subsequent:
```lisp
(prefer r2 r1)           ; r2 > r1
(prefer r3 r2 r1)        ; r3 > r2 > r1
```

## Modal Operators

```lisp
(must pay)               ; obligation
(may access)             ; permission
(forbidden enter)        ; prohibition

;; In rules
(normally (signed-contract ?x ?y) (must (pay ?x ?y)))
(normally member (may access))
```

## Temporal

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

## Metadata

```lisp
(meta r1 (confidence 0.9))
(meta r1
  (description "Birds normally fly")
  (source "ornithology-handbook")
  (confidence 0.85))
```

## Plan Metadata

Plans SHOULD include a `(meta plan ...)` block at the top with standardized properties.
This is queryable via `hence info <file>`.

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

## Import/Provide

```lisp
(import "path/to/file.spl")
(import "module.spl" as m)

(provide bird flies r1 r2)    ; specific items
(provide all)                  ; everything
(provide conclusions)          ; computed results only
```

## Claims (Source Attribution)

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

**Note:** The `hence claim` and `hence complete` commands generate `(claims ...)` blocks automatically. Set `HENCE_AGENT` or use `--agent` to specify the agent name.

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

Note: DFL format uses `assignTo_TASK_AGENT` (underscores). Both conventions work with `hence next`.
"##;

pub fn run(format: Option<&str>) -> Result<(), CliError> {
    match format {
        Some("dfl") => {
            println!("DFL format reference not yet available in Rust port.");
            println!("Use `hence llm spl` for the SPL format reference.");
        }
        _ => {
            print!("{SPL_REFERENCE}");
        }
    }
    Ok(())
}
