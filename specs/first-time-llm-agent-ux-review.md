# Hence CLI: First-Time LLM Agent UX Review

**Date:** 2026-02-06
**Perspective:** LLM coding agent encountering hence for the first time
**Method:** Ran `hence help`, read `hence llm spl`, attempted to create and manage a plan from scratch

---

## Critical Bugs

### 1. `hence next` broken for all documented SPL naming conventions

**Severity:** Critical — the primary workflow command silently returns nothing

The `hence next` command cross-references `assign-*` and `ready-*` conclusions by extracting task names. The task name extraction in `extract-task-from-assignment` (`main.rkt:638`) strips the `assign-` prefix (7 chars) then drops the last dash-separated part (the agent). But:

- **Naming conventions table** recommends `assign-to-TASK-AGENT` — extracts task as `to-TASK` (wrong)
- **Plan pattern example** uses `assignTo-TASK-AGENT` — this matches neither `assignTo_` nor `assign-` prefix correctly, falls to `else` branch, returns full literal name (wrong)
- **Project's own plans** (e.g., `plans/hence-cli-eval.spl`) use `assign-to-TASK-AGENT` — also broken

The **only** convention that actually works is the undocumented `assign-TASK-AGENT` (no "to"), because:
```
"assign-setup-backend" → strip "assign-" → "setup-backend" → drop last → "setup"
matches "ready-setup" → strip "ready-" → "setup" ✓
```

The DFL underscore format (`assignTo_TASK_AGENT`) works correctly, even inside `.spl` files (as seen in `tests/basic-tasks.spl`).

**Impact:** Any LLM agent following the documented conventions will get `(no actions available)` from `hence next` even when `hence board` shows ready tasks. This is the most confusing first-time experience possible.

### 2. Broken ISO 8601 timestamps

**Severity:** Critical — corrupts plan data

`format-iso-timestamp` (`main.rkt:2105`) uses Racket's `~a` with `#:min-width 2 #:pad-string "0"`, which **right-pads** by default. Result:

```
Expected: 2026-02-06T09:50:32Z
Actual:   2026-20-60T90:50:32Z
```

Month 2 → "20", day 6 → "60", hour 9 → "90". Every timestamp written by `complete`, `claim`, `block`, `assert` is garbage.

**Fix:** Add `#:align 'right` to each `~a` call in `format-iso-timestamp`.

### 3. `--agent` filter broken for SPL (kebab-case) plans

**Severity:** High

`filter-by-agent` (`main.rkt:3438`) searches for `_agentname` (underscore prefix):
```racket
(string-contains? ... (string-append "_" agent-name))
```

SPL plans use dashes (`assign-setup-backend`), so `"_backend"` is never found. The filter always returns empty.

**Impact:** `hence next plan.spl --agent backend` always returns nothing even when unfiltered `hence next` shows assignments for that agent.

---

## UX Issues

### 4. `complete` requires `--agent` but `claim` doesn't

`hence claim plan.spl setup` works (defaults to `agent:system`), but `hence complete plan.spl setup` errors with "Missing --agent flag." Inconsistent — both should either require it or default.

The help text compounds this: it shows `complete <file> <task>` without indicating `--agent` is required.

### 5. No per-command help

`hence next --help` tries to open a file called `--help`:
```
Error: File not found: --help
```

Standard CLI expectation: `hence <command> --help` should show command-specific usage.

### 6. Excessive source annotation warnings

Every rule without a `claims` wrapper generates a warning:
```
WARNING: Rule 'r-ready-setup' has no source annotation (defaults to anonymous)
```

For a first-time user writing a simple plan, this produces 10-20 warnings that obscure the important ones. The `claims` wrapper is an advanced multi-agent feature — basic plans shouldn't require it. These warnings should be suppressed unless `--strict` is used, or a separate `--pedantic` flag.

### 7. "Body unsatisfiable" warnings on initial plans are confusing

`completed-*` literals are expected to be asserted later (by `hence complete`), but the validator warns:
```
WARNING: Literal 'completed-auth' in rule 'r-ready-tests' can never be derived (body unsatisfiable)
```

This is technically correct but misleading for a task coordination plan where these are future assertions. Should either suppress for `completed-*`/`claimed-*`/`blocked-*` prefixes, or rephrase as "not yet derivable."

### 8. Auto-generated rule labels are opaque

Facts generate labels like `r894`, `r895`, etc. These appear in `require` and `trace` output:
```
Path 1 (2 facts):
     >> completed-database
     >> completed-auth
   Via rules: r899, r-ready-api
```

`r899` means nothing to the user. It would help to show what the rule actually does (e.g., the fact it represents).

---

## Documentation Issues

### 9. Naming convention table contradicts working code

| Documentation says | Code expects | Status |
|---|---|---|
| `assign-to-auth-coder` | `assign-auth-coder` | Broken |
| `assignTo-auth-coder` (example) | `assignTo_auth_coder` | Broken (SPL) |

The naming conventions table in `hence llm spl` recommends `assign-to-` but the only working SPL convention is `assign-TASK-AGENT`.

### 10. No quickstart / tutorial

The `hence llm spl` reference is comprehensive but has no "get started in 60 seconds" section. A first-time LLM agent gets:
1. Full grammar specification
2. Individual feature examples (facts, rules, negation, variables, temporal...)
3. A plan pattern example at the very bottom

A better flow: minimal working plan → run `next`/`board`/`complete` → then reference details.

### 11. Two file formats with no guidance on which to choose

`hence help` mentions `.dfl` and `.spl` but doesn't say which to prefer. The `hence llm` default now outputs SPL, but the examples in `hence help` mix both formats. An LLM agent doesn't know which to pick.

### 12. Plan pattern example doesn't work end-to-end

The plan pattern example in `hence llm spl` uses `assignTo-auth-coder` which, as shown above, doesn't work with `hence next`. An LLM agent who copies this pattern verbatim will be stuck.

---

## What Works Well

- **`hence board`** — excellent at-a-glance view, `--tree` and `-v` modes are great
- **`hence explain` / `hence why-not`** — clear, well-formatted derivation traces
- **`hence require`** — useful abduction: "what facts do I need to make X true?"
- **`hence what-if`** — clean hypothetical analysis
- **`hence validate`** — catches real issues (the JSON output is well-structured)
- **`hence block` / `hence unblock`** — chain cancellation pattern works correctly
- **Task existence check** — `hence complete plan.spl nonexistent` gives a clear error with available tasks listed
- **File mutation** — `claim`, `complete`, `block`, `assert` all append properly formatted `claims` blocks
- **`hence --version`** — present and informative

---

## Recommended Priority

1. **Fix naming convention alignment** (Bug #1) — either update docs to `assign-TASK-AGENT` or fix `extract-task-from-assignment` to handle `assign-to-` and `assignTo-`
2. **Fix timestamps** (Bug #2) — trivial one-line fix per field
3. **Fix `--agent` filter** (Bug #3) — add dash variant to `filter-by-agent`
4. **Update plan pattern example** to use a convention that actually works
5. **Make `--agent` optional** for `complete` (default to `system` like `claim` does)
6. **Suppress source annotation warnings** outside `--strict` mode
7. **Add quickstart section** to `hence llm spl` output
