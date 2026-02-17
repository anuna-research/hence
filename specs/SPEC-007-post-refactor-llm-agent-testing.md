# SPEC-007: Post-Refactor LLM Agent Testing Report

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-007 |
| **Title** | Hence CLI Post-Refactor LLM Agent Integration Testing |
| **Status** | Complete |
| **Date** | 2026-02-17 |
| **Version Tested** | v0.6.1 (post compact-reference refactor, commit `0038008`) |
| **Methodology** | Synthetic LLM agent walkthrough — full agent workflow against local and remote plans, systematic edge-case testing |
| **Prior Art** | SPEC-006 (v0.6.1 initial audit), SkillsBench paper (arXiv 2602.12670v1) |

---

## Executive Summary

Following the compact-reference refactor (motivated by SkillsBench findings that detailed/compact skills outperform comprehensive ones by +18pp), this report validates the refactored `hence llm spl` (307→149 lines) and `hence skill init` (396→102 lines) outputs, and documents **2 new bugs**, **3 new UX issues**, and **2 improvements** not covered in SPEC-006.

The core CLI remains stable — all 41 automated tests pass. The refactored references are a clear improvement for LLM agent onboarding. However, the testing revealed issues at the boundary between documentation and runtime behavior.

| Category | Count | Severity Distribution |
|----------|-------|-----------------------|
| New Bugs | 2 | 1 medium, 1 low |
| New UX Issues | 3 | 1 high, 1 medium, 1 low |
| Improvements | 2 | N/A |
| SPEC-006 Confirmed | 5 | See confirmation notes |

---

## User Profile: LLM Coding Agent

Same as SPEC-006. The agent follows the workflow documented in `hence llm spl`:

1. Read reference → 2. `hence next` → 3. `hence claim` → 4. Work → 5. `hence assert` → 6. `hence complete` → 7. Repeat

---

## New Bugs

### BUG-004: Schemeless `hence.run/` URLs fail silently with "File not found" (Medium)

**Severity:** Medium — LLM agents will construct URLs in the format documented in `--help` and get misleading errors.

**Reproduction:**
```bash
hence board hence.run/p/oPCX19OQSEOolR9JW4z_Bw...   # FAILS
# Error: File not found: hence.run/p/oPCX19OQSEOolR9JW4z_Bw...

hence board https://hence.run/p/oPCX19OQSEOolR9JW4z_Bw...  # WORKS
```

**Root cause:** `plan::is_remote_url()` (`src/plan.rs:38-40`) only matches `https://hence.run/` and `http://hence.run/` prefixes. The bare `hence.run/` format is treated as a local filesystem path.

**Impact:** An LLM agent that sees `hence ls` output (which shows full `https://` URLs) will generally use the correct format. But an agent that constructs URLs from documentation or from the `hence.run/owner/plan` pattern shown in the old SKILL.md (now removed) would fail. The error message "File not found: hence.run/..." is misleading — it should say "Did you mean https://hence.run/...?"

**Recommendation:** Either:
1. Add `s.starts_with("hence.run/")` to `is_remote_url()` and prepend `https://` automatically, or
2. Detect the `hence.run/` prefix in the error path and suggest the correct URL format

**TEST-017:** Verify `hence board hence.run/p/TOKEN` either works or produces a helpful error message.

---

### BUG-005: `validate --strict` produces false positives on active plans (Low)

**Severity:** Low — `--strict` is unusable for plans with pending tasks, reducing its value as a CI/lint check.

**Reproduction:**
```bash
hence init /tmp/test.spl
hence claim /tmp/test.spl design --agent dev
hence complete /tmp/test.spl design --agent dev
hence validate /tmp/test.spl --strict
# ERROR: Literal 'completed-implement' used in rule body but never defined
# WARNING: Rule 'r-cl-state-v1-design' has no source annotation (defaults to anonymous)
# WARNING: Rule 'r-cl-chain-v1-design' has no source annotation (defaults to anonymous)
# ... 12 more warnings for system-generated rules
```

**Two distinct issues:**

1. **False ERROR for pending task dependencies.** The rule `(normally r-ready-test completed-implement ready-test)` references `completed-implement`, which will be asserted when someone runs `hence complete ... implement`. This is by design — tasks in the plan's future are not yet facts. But `--strict` flags it as an error, causing the plan to fail validation.

2. **False WARNINGS for system-generated rules.** When `hence claim` or `hence block` appends rules (e.g., `r-cl-state-v1-design`), these rules are wrapped inside `(claims agent:dev ...)` blocks. But `--strict` reports them as having "no source annotation." The rules DO have source annotation via the enclosing `claims` block, but the validator doesn't propagate that attribution.

**Impact:** An LLM agent that runs `hence validate plan.spl --strict` as a lint step will always get failures for any plan that (a) has pending tasks or (b) has had any lifecycle commands executed against it. This makes `--strict` unsuitable for CI pipelines.

**Recommendation:**
1. Don't flag body literals that match the pattern `completed-TASK` where `task-TASK` exists as a fact (these are anticipated future assertions)
2. Propagate `(claims ...)` source attribution to enclosed rules when checking source annotations

**TEST-018:** Verify `hence validate plan.spl --strict` does not flag `completed-X` as undefined when `task-X` is a fact.
**TEST-019:** Verify `hence validate plan.spl --strict` does not flag rules inside `(claims ...)` blocks as "no source annotation."

---

## New UX Issues

### UX-007: `init` template doesn't include metadata annotations (High)

**Severity:** High — the `init` template contradicts the guidance in the refactored `hence llm spl`, which says "annotate everything" and shows `(meta task-...)` and `(meta rule-...)` patterns prominently.

**Observation:** The template generated by `hence init plan.spl` (`src/commands/init.rs`) contains:
- Plan metadata (`(meta plan ...)`) — good
- Tasks, readiness rules, assignment rules — good
- No task metadata (`(meta task-design (description "...") (acceptance "..."))`) — missing
- No rule metadata (`(meta r-ready-design (description "..."))`) — missing

An LLM agent that uses `init` as a starting point will produce plans without the metadata annotations that `hence llm spl` emphasizes. The `describe` command also shows `Meta: (none)` for all template rules, providing no useful context.

**Recommendation:** Add metadata annotations to the `init` template:
```lisp
(meta task-design
  (description "Design phase")
  (acceptance "Design document reviewed and approved"))

(meta r-ready-design
  (description "Design can start immediately — no dependencies"))
```

This would make the template self-documenting and consistent with the `hence llm spl` reference.

**TEST-020:** Verify `hence init` template includes `(meta task-...)` blocks with `description` and `acceptance`.

---

### UX-008: `next` without agent context shows unhelpful output (Medium)

**Severity:** Medium — an LLM agent that forgets to set `HENCE_AGENT` gets confusing results.

**Reproduction:**
```bash
unset HENCE_AGENT
hence next plan.spl
# Next actions:
#   1. implement @dev — hence claim plan.spl implement --agent dev
```

The output shows tasks assigned to all agents with no filtering, which is actually useful. But the header says "Next actions:" without indicating which agent perspective this represents. Compare with:
```bash
HENCE_AGENT=dev hence next plan.spl
# Next actions for dev:
#   1. implement @dev — ...
```

**Impact:** Without the "for dev" qualifier, an LLM agent in a multi-agent plan can't tell whether it's seeing its own tasks or all tasks. This is benign for single-agent plans but misleading for multi-agent ones.

**Recommendation:** When no agent is specified, change the header to `Next actions (all agents):` to make the scope explicit.

---

### UX-009: `summary` agent stats only show completed work (Low)

**Severity:** Low — the summary omits in-progress and blocked tasks per agent.

**Observation:**
```
Agents:
  dev: 1 done
```

An agent working on 3 tasks with 1 done, 1 in-progress, and 1 blocked would only see "1 done." This underreports agent workload.

**Recommendation:** Show full breakdown: `dev: 1 done, 1 in-progress, 1 blocked`

---

## Improvements (Post-Refactor)

### IMP-001: Compact `hence llm spl` reference is significantly more usable

The refactored reference (149 lines, down from 307) follows the SkillsBench-recommended "detailed/compact" pattern:

1. **How to Write a Plan** — complete annotated example with task metadata and rule metadata, showing the full pattern an agent needs to replicate
2. **Annotating with Metadata** — dedicated section promoting `(meta ...)` on plans, tasks, and rules
3. **Syntax Quick Reference** — one-liner per construct, scannable without scrolling
4. **Naming Conventions** — same useful table, unchanged

The procedural-first structure (example before syntax) matches how LLM agents learn — by seeing a complete working pattern, then consulting syntax details as needed.

### IMP-002: Non-duplicated `hence skill init` SKILL.md

The refactored SKILL.md (102 lines, down from 396) eliminates the 284-line duplicated SPL reference. It now contains:
- Agent workflow (procedural steps — the highest-value content)
- Command reference tables (complete coverage)
- 5-point "Writing Plans" checklist that points to `hence llm spl` for the full reference
- Compact debugging section

This avoids the SkillsBench "comprehensive skill" anti-pattern (-2.9pp) where token budget is wasted on duplicated reference material.

---

## SPEC-006 Confirmations

The following SPEC-006 findings were independently confirmed during this test:

| SPEC-006 Finding | Confirmed | Notes |
|-----------------|-----------|-------|
| BUG-001: Remote mutation failure | Yes | `hence complete URL task` fails with filesystem error |
| BUG-002: `validate` exit code 0 on failure | Not retested | (validated in SPEC-006 and not in scope) |
| UX-001: No state transition guards | Yes | `hence claim` succeeds on backlog tasks |
| UX-006: `explain` shows `unknown:anonymous` | Yes | All derivation nodes show `from unknown:anonymous` |
| FEAT-004: `board --json` plan field is null | Yes | `"plan": null` despite `(meta plan ...)` being present |

---

## Traceability Matrix

| Finding | Test | Status |
|---------|------|--------|
| BUG-004 schemeless URLs | TEST-017 | FAIL |
| BUG-005 --strict false positives | TEST-018, TEST-019 | FAIL |
| UX-007 init template metadata | TEST-020 | NOT IMPLEMENTED |
| UX-008 next without agent | (informational) | N/A |
| UX-009 summary agent stats | (informational) | N/A |

---

## Recommendations (Priority Order)

1. **Fix UX-007 (init template metadata).** This is the easiest win — add `(meta task-...)` and `(meta r-...)` blocks to `src/commands/init.rs`. The template is the first plan most LLM agents see, so it should model best practices.

2. **Fix BUG-004 (schemeless URLs).** Add `hence.run/` detection to `is_remote_url()` with automatic `https://` prepending. This prevents a common LLM agent mistake.

3. **Fix BUG-005 (--strict false positives).** Make `--strict` plan-aware: suppress `completed-X` undefined warnings when `task-X` exists, and propagate `claims` source attribution. This makes `--strict` usable in CI.

4. **Address SPEC-006 BUG-001 first** if not already fixed. Remote plan mutations are the #1 blocker for multi-agent workflows.
