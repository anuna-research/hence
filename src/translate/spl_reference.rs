// SPDX-License-Identifier: AGPL-3.0-or-later

//! Embedded SPL syntax reference for LLM prompt injection.
//!
//! This module provides a comprehensive SPL (Spindle Lisp) reference as a
//! `const &str` that can be included in LLM prompts to ensure the model
//! produces syntactically valid SPL output.

/// Complete SPL syntax reference intended for inclusion in LLM prompts.
///
/// Covers: facts, strict rules, defeasible rules, defeaters, superiority,
/// conjunctions, negation, metadata, claims, imports, and naming conventions.
/// Includes two worked examples demonstrating translation from natural
/// language to SPL.
pub const SPL_REFERENCE: &str = r##"# SPL (Spindle Lisp) — Syntax Reference

You are generating SPL (Spindle Lisp), a LISP-based DSL for defeasible logic
used by the `hence` multi-agent plan coordinator. Files use the `.spl` extension.

---

## 1. Core Constructs

### 1.1 Facts

Declare ground truths with `given`. A fact is always true and cannot be defeated.

```lisp
(given atom)                          ; simple propositional fact
(given task-auth)                     ; task identifier
(given agent-coder-available)         ; agent availability
(given (parent alice bob))            ; predicate with arguments
```

### 1.2 Strict Rules (`always`)

A strict rule **cannot be defeated**. If the body holds, the head must hold.

```lisp
(always label body head)
(always r-mortal human mortal)               ; all humans are mortal
(always r-dead (and mortal old) dead)        ; conjunction in body
```

The label is optional but **strongly recommended** — it enables `prefer`,
`meta`, and debugging via `hence query explain`.

### 1.3 Defeasible Rules (`normally`)

A defeasible rule **can be defeated** by a competing rule with higher priority.
This is the most common rule type in plans.

```lisp
(normally label body head)
(normally r-flies bird flies)                ; birds normally fly
(normally r-ready-auth
  (and task-auth no-deps-auth)
  ready-auth)                                ; task readiness rule
```

### 1.4 Defeaters (`except`)

A defeater **blocks a conclusion** without deriving anything itself. Use
defeaters for safety constraints and blocking conditions.

```lisp
(except label body head)
(except d-penguin penguin (not flies))       ; penguins block "flies"
(except block-deploy tests-failing
  (not ready-deploy))                        ; failing tests block deploy
```

### 1.5 Superiority (`prefer`)

Resolve conflicts between competing rules. The first label wins over all
subsequent labels.

```lisp
(prefer winner loser1 loser2 ...)
(prefer r-penguin r-flies)                   ; penguin rule beats bird rule
(prefer r-assign-security r-assign-coder)    ; security agent takes priority
```

### 1.6 Negation (`not`)

Classical negation. Can wrap any literal or compound term.

```lisp
(not flies)                                  ; negated atom
(not (loves john mary))                      ; negated predicate
(not ready-deploy)                           ; negated in defeater head
```

### 1.7 Conjunctions (`and`)

Combine multiple conditions in a rule body (or head).

```lisp
(and task-auth no-deps-auth)                 ; both must hold
(and builds-ok tests-ok coverage-ok)         ; three conditions
(and (parent ?x ?y) (ancestor ?y ?z))       ; with variables
```

### 1.8 Variables

First-order variables for Datalog-style grounding. Prefix with `?`.
Use `_` as an anonymous wildcard.

```lisp
(normally r1 (parent ?x ?y) (ancestor ?x ?y))
(normally r2
  (and (parent ?x ?y) (ancestor ?y ?z))
  (ancestor ?x ?z))
(normally assign
  (and (task ?t) (agent ?a) (skilled ?a ?t))
  (can-work ?a ?t))
```

---

## 2. Metadata

Annotate any labeled element with arbitrary key-value properties.
Metadata is queryable via `hence info` and `hence describe`.

### 2.1 Plan Metadata (required at top of every plan)

```lisp
(meta plan
  (id "IMPL-014")
  (title "User Authentication")
  (version "1.0.0")
  (status "active")
  (created "2026-02-14")
  (author "agent:architect")
  (spec "SPEC-014")
  (description "Implement login, session management, and token refresh"))
```

Standard plan properties: `id`, `title`, `version`, `status`, `created`,
`updated`, `author`, `spec`, `description`.

### 2.2 Task Metadata

```lisp
(meta task-auth
  (description "Implement JWT auth with refresh tokens")
  (acceptance "Login returns valid JWT; refresh works; tests pass")
  (context-files "src/auth.rs" "src/middleware.rs")
  (token-budget "8000")
  (evaluate-checks "test:cargo test" "lint:cargo clippy"))
```

### 2.3 Rule Metadata

```lisp
(meta r-assign-security
  (description "Security-sensitive tasks go to security agent")
  (justification "Per security policy section 3.2"))
```

### 2.4 Arbitrary Metadata

```lisp
(meta r1 (confidence 0.9) (source "handbook"))
```

---

## 3. Claims (Source Attribution)

Wrap statements in `claims` to attribute them to a specific agent. This
enables trust-weighted reasoning in multi-agent plans.

```lisp
(claims source [:at ISO-8601] [:note "text"]
  statement ...)

(claims agent:security
  :at "2026-01-21T09:00:00Z"
  :note "Security scan results"
  (given scan-complete)
  (given no-critical-vulns)
  (normally sec1 (and scan-complete no-critical-vulns) security-approved))

(claims agent:coder
  :at "2026-01-21T09:30:00Z"
  :note "CI/CD results"
  (given build-passed)
  (given tests-passed)
  (normally dev1 (and build-passed tests-passed) code-quality-ok))
```

---

## 4. Imports and Exports

```lisp
(import "shared-policy.spl")                  ; load external file
(import "lib.spl" as lib)                     ; aliased import

(provide task-auth ready-auth)                ; export specific symbols
(provide all)                                 ; export everything
(provide conclusions)                         ; export derived conclusions only
```

---

## 5. Advanced Constructs

### 5.1 Modal Operators

```lisp
(must literal)                                ; necessity / obligation
(may literal)                                 ; possibility / permission
(forbidden literal)                           ; prohibition
```

### 5.2 Temporal Operators

```lisp
(during literal start end)
(during active (moment 2026 1 1) (moment 2026 12 31))
(during valid (moment 2026 3) inf)            ; open-ended
```

---

## 6. Formal Grammar

```
statement    ::= fact | rule | prefer | meta | import | provide | claims
fact         ::= (given atom arg*)
rule         ::= (always [label] body head)          ; strict
               | (normally [label] body head)        ; defeasible
               | (except [label] body head)          ; defeater
prefer       ::= (prefer label label+)
meta         ::= (meta label property+)
property     ::= (key "value") | (key value1 value2 ...)
claims       ::= (claims source [:at T] [:note S] statement+)
import       ::= (import "path") | (import "path" as alias)
provide      ::= (provide name+) | (provide all) | (provide conclusions)
literal      ::= atom | (atom arg*) | (not literal)
body/head    ::= literal | (and literal+)
variable     ::= ?name | _
comment      ::= ;; text (to end of line)
```

---

## 7. Naming Conventions

All identifiers use **kebab-case**. Consistent prefixes enable `hence` CLI
commands to auto-detect tasks, readiness, assignments, and state.

| Prefix        | Purpose                | Example                      |
|---------------|------------------------|------------------------------|
| `task-`       | Task identifier        | `task-auth`                  |
| `ready-`      | Task is ready to start | `ready-auth`                 |
| `completed-`  | Task is done           | `completed-auth`             |
| `blocked-`    | Task is blocked        | `blocked-auth`               |
| `unblocked-`  | Task is unblocked      | `unblocked-auth`             |
| `claimed-`    | Task is claimed        | `claimed-auth`               |
| `unclaimed-`  | Claim was released     | `unclaimed-auth`             |
| `assign-to-`  | Assignment decision    | `assign-to-auth-coder`       |
| `agent-`      | Agent availability     | `agent-coder-available`      |
| `no-deps-`    | No blocking deps       | `no-deps-auth`               |
| `discovered-` | Runtime finding        | `discovered-api-deprecated`  |
| `decided-`    | Decision made          | `decided-use-redis`          |
| `verified-`   | Validation passed      | `verified-auth-works`        |
| `failed-`     | Task failed            | `failed-auth`                |

---

## 8. Plan Structure Pattern

Every plan follows this structure:

```lisp
;; 1. Plan metadata
(meta plan (id "...") (title "...") ...)

;; 2. Agent availability facts
(given agent-NAME-available)

;; 3. Task facts + dependency facts
(given task-NAME)
(given no-deps-NAME)            ;; for tasks with no blockers

;; 4. Task metadata
(meta task-NAME (description "...") (acceptance "..."))

;; 5. Readiness rules
(normally r-ready-NAME (and task-NAME DEPS...) ready-NAME)

;; 6. Assignment rules
(normally r-assign-NAME (and ready-NAME agent-AGENT-available) assign-to-NAME-AGENT)

;; 7. Superiority relations (if needed)
(prefer WINNER LOSER)

;; 8. Defeaters / safety constraints (if needed)
(except LABEL CONDITION (not BLOCKED-CONCLUSION))
```

---

## 9. Worked Example A: Structured Task List → SPL

**Input** (structured task list):

```
Plan: API Backend v2
Tasks:
  1. auth - Implement JWT authentication (no dependencies)
  2. models - Define database models (no dependencies)
  3. crud - CRUD endpoints (depends on: models)
  4. tests - Integration tests (depends on: crud, auth)
Agents: coder, reviewer
Constraints:
  - Security-sensitive tasks should go to reviewer
  - auth is security-sensitive
```

**Output** (SPL):

```lisp
;; Plan metadata
(meta plan
  (id "API-V2")
  (title "API Backend v2")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:architect")
  (description "Build API backend with auth, models, CRUD, and tests"))

;; Agents
(given agent-coder-available)
(given agent-reviewer-available)

;; Tasks
(given task-auth)
(given task-models)
(given task-crud)
(given task-tests)

;; Dependencies
(given no-deps-auth)
(given no-deps-models)

;; Properties
(given security-sensitive-auth)

;; Task metadata
(meta task-auth
  (description "Implement JWT authentication with refresh tokens")
  (acceptance "Login endpoint returns valid JWT; refresh works; tests pass"))
(meta task-models
  (description "Define database models for users, sessions, and tokens")
  (acceptance "Models compile; migrations run; seed data loads"))
(meta task-crud
  (description "CRUD endpoints for all models")
  (acceptance "All CRUD operations work; validation on inputs; error handling"))
(meta task-tests
  (description "Integration tests for all endpoints")
  (acceptance "Coverage > 80%; all auth and CRUD flows tested"))

;; Readiness rules
(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
(normally r-ready-models (and task-models no-deps-models) ready-models)
(normally r-ready-crud (and task-crud completed-models) ready-crud)
(normally r-ready-tests (and task-tests completed-crud completed-auth) ready-tests)

;; Assignment rules — default: assign to coder
(normally r-assign-auth-coder
  (and ready-auth agent-coder-available)
  assign-to-auth-coder)
(normally r-assign-auth-reviewer
  (and ready-auth security-sensitive-auth agent-reviewer-available)
  assign-to-auth-reviewer)
(normally r-assign-models
  (and ready-models agent-coder-available)
  assign-to-models-coder)
(normally r-assign-crud
  (and ready-crud agent-coder-available)
  assign-to-crud-coder)
(normally r-assign-tests
  (and ready-tests agent-coder-available)
  assign-to-tests-coder)

;; Superiority: security-sensitive tasks go to reviewer
(prefer r-assign-auth-reviewer r-assign-auth-coder)

;; Rule metadata
(meta r-assign-auth-reviewer
  (description "Security-sensitive tasks assigned to reviewer")
  (justification "Security policy requires reviewer for auth tasks"))
```

---

## 10. Worked Example B: Prose Specification → SPL

**Input** (prose):

> We need to deploy a new payment service. First, the backend team builds the
> payment API. Then QA tests it. Security must approve before we go live.
> If security finds critical vulnerabilities, deployment is blocked even if
> everything else passes. The backend team is available. QA is available.
> The security auditor is available.

**Output** (SPL):

```lisp
;; Plan metadata
(meta plan
  (id "PAY-001")
  (title "Payment Service Deployment")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:architect")
  (description "Deploy payment service: build API, test, security review, go live"))

;; Agents
(given agent-backend-available)
(given agent-qa-available)
(given agent-security-available)

;; Tasks
(given task-payment-api)
(given task-qa-testing)
(given task-security-review)
(given task-deploy)

;; Dependencies
(given no-deps-payment-api)

;; Task metadata
(meta task-payment-api
  (description "Build the payment processing API")
  (acceptance "Payment endpoints functional; handles stripe webhooks; error cases covered"))
(meta task-qa-testing
  (description "QA testing of payment API")
  (acceptance "All payment flows tested; edge cases covered; load test passes"))
(meta task-security-review
  (description "Security audit of payment service")
  (acceptance "No critical vulns; PCI compliance verified; pen test report clean"))
(meta task-deploy
  (description "Deploy payment service to production")
  (acceptance "Service live; health checks pass; monitoring configured"))

;; Readiness rules — encode the dependency chain
(normally r-ready-api
  (and task-payment-api no-deps-payment-api)
  ready-payment-api)
(normally r-ready-qa
  (and task-qa-testing completed-payment-api)
  ready-qa-testing)
(normally r-ready-security
  (and task-security-review completed-payment-api)
  ready-security-review)
(normally r-ready-deploy
  (and task-deploy completed-qa-testing completed-security-review)
  ready-deploy)

;; Assignment rules
(normally r-assign-api
  (and ready-payment-api agent-backend-available)
  assign-to-payment-api-backend)
(normally r-assign-qa
  (and ready-qa-testing agent-qa-available)
  assign-to-qa-testing-qa)
(normally r-assign-security
  (and ready-security-review agent-security-available)
  assign-to-security-review-security)

;; Safety constraint: critical vulns block deployment
(except d-block-deploy critical-vulns-found (not ready-deploy))

;; The defeater beats the normal readiness rule
(prefer d-block-deploy r-ready-deploy)

;; Rule metadata
(meta d-block-deploy
  (description "Critical vulnerabilities block production deployment")
  (justification "PCI-DSS compliance requires zero critical findings"))
```

---

## 11. Common Mistakes to Avoid

1. **Missing parentheses** — every form is `(keyword ...)`.
2. **Forgetting rule labels** — always label rules for `prefer` and `meta`.
3. **Using `->` or `=>` syntax** — use `always`, `normally`, `except` keywords.
4. **CamelCase or snake_case** — use kebab-case for all identifiers.
5. **Missing `task-` prefix** — tasks must be `task-NAME`, readiness `ready-NAME`.
6. **Circular dependencies** — ensure the dependency graph is a DAG.
7. **Unlabeled superiority** — `prefer` requires rule labels, not literal names.
8. **Negation without `not` wrapper** — write `(not foo)`, not `~foo` or `-foo`.
"##;
