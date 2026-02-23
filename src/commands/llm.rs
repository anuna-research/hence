// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;

const SPL_REFERENCE: &str = r##"# SPL (Spindle Lisp) Reference

Spindle Lisp is a LISP-based DSL for defeasible logic. Use `.spl` extension.

## How to Write a Plan

A complete annotated plan. Every plan follows this structure:

```lisp
;; Plan metadata — always start here (queryable via `hence info`)
(meta plan
  (id "IMPL-014")
  (title "User Authentication")
  (version "1.0.0")
  (status "active")
  (created "2026-02-14")
  (author "agent:architect")
  (spec "SPEC-014")
  (description "Implement login, session management, and token refresh"))

;; Agents
(given agent-coder-available)
(given agent-security-available)

;; Tasks and their properties
(given task-auth)
(given task-tests)
(given no-deps-auth)
(given security-sensitive-auth)

;; Task metadata — annotate every task with description + acceptance
(meta task-auth
  (description "Implement JWT auth with refresh tokens")
  (acceptance "Login endpoint returns valid JWT; refresh works; tests pass"))
(meta task-tests
  (description "Integration tests for auth endpoints")
  (acceptance "Coverage > 80%; all auth flows tested"))

;; Readiness rules — when can a task start?
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)
(normally r-ready-tests
  (and task-tests completed-auth)
  ready-tests)

;; Assignment rules — who works on what? (format: assign-to-TASK-AGENT)
(normally r-assign-coder
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)
(normally r-assign-security
  (and ready-auth security-sensitive-auth agent-security-available)
  assign-to-auth-security)

;; Superiority — resolve conflicts (first label wins)
(prefer r-assign-security r-assign-coder)

;; Rule metadata — annotate rules with description + justification
(meta r-assign-security
  (description "Security-sensitive tasks go to security agent")
  (justification "Per security policy section 3.2"))
```

**Tip:** Set `HENCE_AGENT` to avoid repeating `--agent`:
```bash
export HENCE_AGENT=coder
hence task next plan.spl          # find my tasks
hence task claim auth plan.spl   # claim
hence task complete auth plan.spl # done
```

## Annotating with Metadata

Annotate everything — metadata makes plans queryable and self-documenting.

**Plan metadata** — required at the top of every plan:
```lisp
(meta plan (id "X") (title "Y") (status "active") (description "Z"))
```
Standard properties: `id`, `title`, `version`, `status`, `created`, `updated`, `author`, `spec`, `description`.

**Task metadata** — describe what and when it's done:
```lisp
(meta task-auth
  (description "Implement JWT auth with refresh tokens")
  (acceptance "Login returns valid JWT; refresh works; tests pass"))
```

**Rule metadata** — explain why a rule exists:
```lisp
(meta r-assign-security
  (description "Security tasks need security agent")
  (justification "Per security policy section 3.2"))
```

**Arbitrary metadata** on any labeled element:
```lisp
(meta r1 (confidence 0.9) (source "handbook"))
```

## Syntax Quick Reference

```
statement    ::= fact | rule | prefer | meta | import | provide | claims
fact         ::= (given atom arg*)
rule         ::= (always [label] body head)          ; strict
               | (normally [label] body head)        ; defeasible
               | (except [label] body head)          ; defeater
prefer       ::= (prefer label label+)
meta         ::= (meta label property+)
claims       ::= (claims source [:at T] [:note S] statement+)
literal      ::= atom | (atom arg*) | (not literal) | modal | temporal
modal        ::= (must literal) | (may literal) | (forbidden literal)
temporal     ::= (during literal start end)
body/head    ::= literal | (and literal+)
variable     ::= ?name | _
```

**Facts:** `(given atom)` or `(given predicate arg1 arg2)`
**Negation:** `(not literal)` — e.g. `(not flies)`, `(not (loves john mary))`
**Conjunction:** `(and literal literal+)` — e.g. `(and bird healthy)`
**Variables:** `?name` — e.g. `(normally (parent ?x ?y) (ancestor ?x ?y))`; wildcard: `_`
**Strict rule:** `(always body head)` or `(always label body head)` — cannot be defeated
**Defeasible rule:** `(normally body head)` or `(normally label body head)` — can be defeated
**Defeater:** `(except body head)` or `(except label body head)` — blocks but doesn't conclude
**Superiority:** `(prefer winner loser+)` — e.g. `(prefer r2 r1)`
**Metadata:** `(meta label (key "value")+)`
**Claims:** `(claims {agent|supervisor}:name :at "ISO-8601" :note "text" statements...)` — source attribution
**Import:** `(import "file.spl")` or `(import "file.spl" as alias)`
**Provide:** `(provide name+)` or `(provide all)` or `(provide conclusions)`
**Modal:** `(must lit)`, `(may lit)`, `(forbidden lit)`
**Temporal:** `(during lit start end)` with `(moment year [month day ...])`, `inf`, `-inf`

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
