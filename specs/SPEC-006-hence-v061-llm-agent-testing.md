# SPEC-006: Hence v0.6.1 LLM Agent Testing Report

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-006 |
| **Title** | Hence CLI v0.6.1 LLM Agent Integration Testing |
| **Status** | Complete |
| **Date** | 2026-02-17 |
| **Version Tested** | v0.6.1 (Rust, Cargo edition 2024) |
| **Methodology** | Synthetic LLM agent walkthrough — build from source, execute full agent workflow against local and remote plans, systematic edge-case testing |
| **Prior Art** | SPEC-005 (v0.5.4 audit), `first-time-llm-agent-ux-review.md` (Racket era) |
| **Test Count** | 229 automated tests pass (173 unit + 31 integration + 25 spawn) |

---

## Executive Summary

Hence v0.6.1 is a capable multi-agent coordination CLI. The core reasoning engine, task lifecycle, and display commands work correctly for local plans. The LLM reference (`hence llm spl`) provides adequate onboarding material. However, the audit identified **3 bugs** (1 critical, 2 medium), **6 UX issues** (2 high, 3 medium, 1 low), and **4 missing features** (1 high, 2 medium, 1 low) that affect LLM agent usability — particularly around remote plan mutations and guard rails.

| Category | Count | Severity Distribution |
|----------|-------|-----------------------|
| Bugs | 3 | 1 critical, 1 medium, 1 low |
| UX Issues | 6 | 2 high, 3 medium, 1 low |
| Missing Features | 4 | 1 high, 2 medium, 1 low |
| Strengths | 10 | N/A |

---

## User Profile: LLM Coding Agent

**Role:** Autonomous LLM agent (e.g., Claude, Codex) using hence for task coordination
**Goals:**
- Discover available work via `hence next --json --agent NAME`
- Execute the claim → work → complete lifecycle
- Debug reasoning via `why-not`, `require`, `what-if`
- Coordinate with other agents on remote plans via hence.run URLs
- Assert discoveries and block tasks when issues arise

**Workflow:**
1. `hence llm spl` — learn plan format
2. `hence next plan.spl --agent coder --json` — find work
3. `hence claim plan.spl TASK --agent coder` — claim task
4. (execute task externally)
5. `hence assert plan.spl '(given discovered-X)' --agent coder` — record findings
6. `hence complete plan.spl TASK --agent coder` — mark done
7. Repeat from step 2

**Critical path:** Steps 3, 5, 6 all require plan mutation. When the plan is a hence.run URL, these mutations fail silently or with confusing filesystem errors.

---

## Bugs

### BUG-001: All mutation commands fail on hence.run remote URLs (Critical)

**REQ link:** REQ-004 (hence-run integration)

**Severity:** Critical — renders remote plans read-only for agents, defeating the core multi-agent coordination use case.

**Affected commands:** `complete`, `claim`, `unclaim`, `block`, `unblock`, `assert`

**Reproduction:**
```bash
hence new plan.spl                    # → returns https://hence.run/p/TOKEN
hence status https://hence.run/p/TOKEN  # ✓ works (read path)
hence board https://hence.run/p/TOKEN   # ✓ works (read path)
hence complete https://hence.run/p/TOKEN design --agent dev
# → Error: Failed to open https://hence.run/p/TOKEN: No such file or directory (os error 2)
```

**Root cause:** All six mutation commands call `lifecycle::append_to_file()` (`src/lifecycle.rs:153-162`), which unconditionally treats the path argument as a local filesystem path. The function never checks `plan::is_remote_url()`. The correct pattern exists in `src/commands/spawn.rs:82-89` and `src/commands/spawn.rs:713-721`, which conditionally routes to `client::append_forms()` for remote URLs.

**Note:** Commands that detect "already done" states (e.g., `hence claim URL task` when already claimed) appear to succeed because the early-return check happens before the write path. This creates an inconsistent experience where the same command works for some states and fails for others.

**Fix:** Create a unified `append_to_plan(file_or_url, content)` function that checks `plan::is_remote_url()` and routes to either `client::append_forms()` or `PlanFileLock::acquire() + lock.append()`. Replace all six `lifecycle::append_to_file()` call sites.

**TEST-001:** Verify `hence complete URL task --agent X` succeeds on remote plan.
**TEST-002:** Verify `hence claim URL task --agent X` succeeds on remote plan.
**TEST-003:** Verify `hence assert URL '(given fact)' --agent X` succeeds on remote plan.
**TEST-004:** Verify `hence block URL task reason --agent X` succeeds on remote plan.
**TEST-005:** Verify `hence unclaim URL task --agent X` succeeds on remote plan.
**TEST-006:** Verify `hence unblock URL task --agent X` succeeds on remote plan.

---

### BUG-002: `validate` returns exit code 0 for invalid files (Medium)

**Severity:** Medium — LLM agents using exit codes for control flow will not detect validation failures.

**Reproduction:**
```bash
echo '(given broken' > bad.spl
hence validate bad.spl; echo $?
# Output: Invalid: SPL parse error...
# Exit code: 0   ← should be non-zero

hence validate nonexistent.spl; echo $?
# Output: Invalid: File not found...
# Exit code: 0   ← should be non-zero
```

Meanwhile `hence status nonexistent.spl` correctly returns exit code 1.

**Impact:** An LLM agent that checks `$?` to determine plan validity will get false positives. The text output says "Invalid" but the machine-readable signal says "success."

**Fix:** Return exit code 1 when validation fails (parse errors, file not found). The `--json` output correctly sets `"valid": false`, so this is only a process exit code issue.

**TEST-007:** Verify `hence validate bad.spl` returns exit code 1.
**TEST-008:** Verify `hence validate nonexistent.spl` returns exit code 1.

---

### BUG-003: `--tree` / `--dag` flags silently ignored with `--json` (Low)

**Severity:** Low — cosmetic, but confusing for agents that request structured tree data.

**Reproduction:**
```bash
hence board plan.spl --tree --json
hence board plan.spl --dag --json
hence board plan.spl --json
# All three produce identical JSON output
```

**Expected:** Either return JSON with tree/DAG structure, or return an error indicating the flags are incompatible.

**TEST-009:** Verify `--tree --json` either returns tree-structured JSON or returns an error.

---

## UX Issues

### UX-001: No guard rails on task state transitions (High)

**Severity:** High — LLM agents can corrupt plan state without warning.

**Observed behaviors:**
1. `hence claim plan.spl test --agent dev` succeeds when `test` is not ready (still in backlog). The board then shows a backlog task as in-progress.
2. `hence unclaim plan.spl design --agent dev` succeeds when `design` is already completed, reverting it from done to an inconsistent state.
3. `hence complete plan.spl design --agent dev` correctly warns "already completed" (good), but returns exit code 0 (acceptable).

**Impact:** An LLM agent with an incorrect mental model of plan state can claim non-ready tasks or unclaim completed tasks, corrupting the plan. This is especially dangerous with multiple concurrent agents.

**Recommendation:** Add validation checks before mutations:
- `claim`: Reject if task is not ready (not in `ready-X` conclusions)
- `unclaim`: Reject if task is completed (in `completed-X` conclusions)
- `block`: Reject if task is completed
- Add `--force` flag to override these guards when intentional

**TEST-010:** Verify `hence claim plan.spl TASK` fails when task is not ready.
**TEST-011:** Verify `hence unclaim plan.spl TASK` fails when task is completed.

---

### UX-002: No agent identity defaults for mutation commands (High)

**Severity:** High — every mutation without `--agent` uses the Ed25519 key hash (e.g., `zhT3QZyz`), which is meaningless and unrecoverable.

**Reproduction:**
```bash
hence complete plan.spl design
# Added: (claims agent:zhT3QZyz ...)
# Next actions for zhT3QZyz: (no actions available)
```

The agent name `zhT3QZyz` doesn't match any `agent-X-available` fact in the plan, so `next` shows nothing. The plan now has a claim attributed to an unrecognizable agent.

**Recommendation:**
1. When `--agent` is not set and `HENCE_AGENT` is not set, require one of them explicitly — return an error like: `Error: --agent is required for mutations. Set HENCE_AGENT or pass --agent.`
2. Alternatively, attempt to auto-detect from plan context (e.g., if only one agent is defined).

**TEST-012:** Verify mutation commands without `--agent` or `HENCE_AGENT` produce a clear error.

---

### UX-003: Board column truncation hides task names (Medium)

**Severity:** Medium — reduces readability for long task names.

**Observation:** The kanban board uses fixed 14-character columns. Task names longer than 12 characters are truncated with `..`:

```
│integration-..│
│complete-a-t..│
```

These truncated names don't appear anywhere else in the output, so the agent must use `--json` to see full names.

**Recommendation:** Either:
1. Auto-size columns based on terminal width / longest task name
2. Show full names truncated at a wider threshold (e.g., 20+ characters)
3. Add a `--wide` flag for full-width rendering

---

### UX-004: Board shows `api @backend` despite superiority giving it to devops (Medium)

**Severity:** Medium — confusing reasoning output for multi-agent plans with conflict resolution.

**Observation:** In a plan with:
```lisp
(normally r-assign-api-backend (and ready-api agent-backend-available) assign-to-api-backend)
(normally r-assign-api-devops (and ready-api security-sensitive-api agent-devops-available) assign-to-api-devops)
(prefer r-assign-api-devops r-assign-api-backend)
```

Both `assign-to-api-backend` and `assign-to-api-devops` are derived as `+d` conclusions. The `(prefer ...)` doesn't defeat `assign-to-api-backend` because the two conclusions are different literals — they don't conflict in the defeasible logic sense.

The board picks the first assignment it finds and shows `api @backend`, while `hence assign` shows both.

**Impact:** This is technically correct behavior in defeasible logic (superiority only resolves conflicts between rules with contradictory conclusions). However, it's counterintuitive for plan authors who expect `prefer` to mean "assign to devops instead of backend."

**Recommendation:** Document this behavior clearly in `hence llm spl`. Add a warning in `hence validate` when multiple agents are assigned to the same task, e.g.: `Warning: task-api is assigned to multiple agents: backend, devops. Use defeaters to prevent unwanted assignments.`

---

### UX-005: `status` on empty plan produces no output (Medium)

**Severity:** Medium — confusing for agents checking plan state.

**Reproduction:**
```bash
echo '' > empty.spl
hence status empty.spl
# (no output, no error, exit code 0)
```

**Recommendation:** Output a message like `No conclusions derived.` or `Plan is empty.` to confirm the command ran successfully.

---

### UX-006: `explain` source always shows `unknown:anonymous` (Low)

**Severity:** Low — reduces traceability but doesn't break functionality.

**Observation:** Every derivation tree node shows `from unknown:anonymous` regardless of whether the rule was added via `claims agent:dev` or was in the original plan:

```
Derivation Tree:
  - ready-implement [via r-ready-implement, from unknown:anonymous]
    - completed-design [via f15, from unknown:anonymous]
```

For plans with `(claims agent:dev ...)` blocks, the source should attribute the claim to the agent.

**Recommendation:** Propagate claim attribution through the reasoning engine so `explain` shows `from agent:dev` for facts asserted by specific agents.

---

## Missing Features

### FEAT-001: DFL format not supported (High)

**Severity:** High — `hence llm dfl` and all `.dfl` file operations are non-functional.

**Observation:**
```bash
hence llm dfl
# DFL format reference not yet available in Rust port.

hence validate examples/api-project.dfl
# Invalid: DFL format not yet supported.

hence board examples/api-project.dfl
# Error: DFL format not yet supported.
```

The `examples/` directory contains `.dfl` files that cannot be used. The README documents DFL support. This is a known limitation of the Rust port but should be tracked for resolution.

**TEST-013:** Verify `.dfl` files can be loaded and reasoned over.

---

### FEAT-002: `init` has no customization options (Medium)

**Severity:** Medium — LLM agents generating plans must write from scratch.

**Observation:** `hence init plan.spl` creates a template with a generic title "Test Plan" and hardcoded task names (`design`, `implement`, `test`). There are no flags to customize:
- `--title` for plan title
- `--tasks` for task names
- `--agents` for agent names

**Recommendation:** Add `--title "My Plan"` at minimum. Consider `--tasks "api,ui,deploy"` and `--agents "frontend,backend"` for generating complete starter plans.

**TEST-014:** Verify `hence init plan.spl --title "My Plan"` creates plan with custom title.

---

### FEAT-003: No `--json` flag on `explain`, `describe`, `trace` text output (Medium)

**Severity:** Medium — partial JSON support across commands.

**Observation:** The `explain` command does support `--json` (works correctly). However, `describe` and `trace` do not:
```bash
hence describe plan.spl r-ready-design --json
# error: unexpected argument '--json'

hence trace plan.spl --json
# error: unexpected argument '--json'
```

LLM agents that need structured output must parse free-form text for these commands.

**TEST-015:** Verify `hence describe plan.spl label --json` returns structured JSON.
**TEST-016:** Verify `hence trace plan.spl --json` returns structured JSON.

---

### FEAT-004: `board --json` doesn't include `plan` title (Low)

**Severity:** Low — the `plan` field in JSON board output is always `null`:
```json
{
  "plan": null,
  "backlog": [...],
  "ready": [...]
}
```

Even when `(meta plan (title "My Plan"))` is defined. The text-mode board header doesn't show the title either.

---

## Strengths

The following work well and provide strong LLM agent UX:

1. **`hence next --agent NAME`** — correctly identifies ready tasks and provides copy-pasteable claim commands. This is the primary agent entry point and it works reliably.

2. **`hence board`** — kanban visualization with 5 correct states (BACKLOG, READY, IN PROGRESS, BLOCKED, DONE). The `--tree` and `--dag` views are excellent for understanding dependencies.

3. **`hence why-not`** — clear, actionable diagnostic output. The `SUGGESTIONS` section with specific assertion commands is exactly what an LLM agent needs to unblock itself.

4. **`hence require`** — abductive reasoning correctly identifies minimal fact sets needed to derive goals.

5. **`hence what-if`** — hypothetical reasoning helps agents plan ahead without modifying state.

6. **`--json` output** — comprehensive JSON support across `status`, `next`, `board`, `summary`, `assign`, `validate`, `explain`, `why-not`, `require`, `what-if`, `extract-log`. Well-structured and consistent.

7. **`hence llm spl`** — the LLM reference is thorough and includes a complete annotated plan example. An agent can go from zero to writing plans after reading this.

8. **Task lifecycle** — claim → complete → unlock dependents works correctly. Versioned claims with Lamport clocks handle concurrent agents correctly.

9. **Process mining** — `extract-log` and `learn` correctly extract event logs and mine sequential rules from plan execution history. This is a novel and useful feedback loop.

10. **Error messages for task operations** — "Task 'X' not found in plan. Available tasks: ..." provides actionable context. "Task 'X' is already completed" prevents double-completion.

---

## Traceability Matrix

| Requirement | Test | Status |
|------------|------|--------|
| REQ-004 remote mutations | TEST-001 through TEST-006 | FAIL (BUG-001) |
| Validate exit codes | TEST-007, TEST-008 | FAIL (BUG-002) |
| Board tree/dag JSON | TEST-009 | FAIL (BUG-003) |
| State transition guards | TEST-010, TEST-011 | NOT IMPLEMENTED (UX-001) |
| Agent identity | TEST-012 | NOT IMPLEMENTED (UX-002) |
| DFL support | TEST-013 | NOT IMPLEMENTED (FEAT-001) |
| Init customization | TEST-014 | NOT IMPLEMENTED (FEAT-002) |
| JSON for describe/trace | TEST-015, TEST-016 | NOT IMPLEMENTED (FEAT-003) |

---

## Recommendations (Priority Order)

1. **Fix BUG-001 immediately.** Remote plan mutations are the core multi-agent use case. Extract the remote-aware write pattern from `spawn.rs` into a shared function and use it in all six mutation commands.

2. **Fix BUG-002.** Exit codes are the primary machine-readable signal for LLM agents. `validate` should return non-zero on failure.

3. **Implement UX-001 (state guards).** Prevent agents from corrupting plan state by rejecting invalid transitions (claim non-ready, unclaim completed).

4. **Implement UX-002 (agent identity).** Require `--agent` or `HENCE_AGENT` for mutations. The Ed25519 hash fallback is confusing and unhelpful.

5. **Add UX-004 (multi-assignment warning).** The `prefer` behavior with non-conflicting literals is a frequent source of confusion. A validation warning would catch this.

6. **Track FEAT-001 (DFL support).** This is a known limitation but should have a clear timeline since `.dfl` examples ship with the tool.
