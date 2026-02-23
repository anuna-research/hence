# REQ-006 Spec Refinements

Synthesized from seven review tasks: role-separation, lease-model, liveness-timeouts, stale-defeats-claim, failure-propagation, retry-policy, and spindle-compat.

---

## 1. Spec Text That Should Change

### 1.1 SPL Syntax: Bare ISO 8601 Timestamps → `(moment ...)` Wrappers

**Problem:** All `(during ...)` examples use bare ISO 8601 strings as time endpoints. Spindle-rust's `parse_timeexpr` requires `(moment "RFC3339")` wrappers. The spec's SPL is not valid spindle input.

**Affected locations:**

| Section | Lines | Current | Should Be |
|---------|-------|---------|-----------|
| REQ-006.3 SPL Form | 172–174 | `"2026-02-19T10:00:00Z"` | `(moment "2026-02-19T10:00:00Z")` |
| REQ-006.4 SPL Form | 209–211 | `"2026-02-19T10:08:00Z"` | `(moment "2026-02-19T10:08:00Z")` |
| CON-006.1 | 548 | `"{start}" "{end}"` | `(moment "{start}") (moment "{end}")` |
| CON-006.2 | 573–586 | Bare timestamps throughout | `(moment ...)` wrappers |

**Example fix (REQ-006.3, lines 172–174):**

```lisp
;; Before:
(given (during (leased-auth-v1)
  "2026-02-19T10:00:00Z"
  "2026-02-19T10:30:00Z"))

;; After:
(given (during (leased-auth-v1)
  (moment "2026-02-19T10:00:00Z")
  (moment "2026-02-19T10:30:00Z")))
```

**Source:** spindle-compat review, lease-model review Finding 5.

---

### 1.2 Implementation Phasing Checklist: Uncheck False Completions

**Problem:** Phases 1–3 are marked complete (`[x]`, `✓`) but the reviews found nearly all items are NOT IMPLEMENTED. The only working infrastructure is the version-counting mechanism for retries and the existing defeasible claim/unclaim chain pattern.

**Changes required (lines 858–881):**

| Line | Current | Should Be | Reason |
|------|---------|-----------|--------|
| 858 | `### Phase 1: Role Separation and Naming ✓` | `### Phase 1: Role Separation and Naming` | Phase incomplete |
| 860 | `2. [x] Introduce supervisor:{id} claim category` | `2. [ ] Introduce supervisor:{id} claim category` | Not implemented (zero matches for `supervisor:` in src/) |
| 861 | `3. [x] Write delegation records in spawn` | `3. [ ] Write delegation records in spawn` | Not implemented (zero matches for `delegat` in src/) |
| 863 | `### Phase 2: Lease and Liveness ✓` | `### Phase 2: Lease and Liveness` | Phase incomplete |
| 864 | `4. [x] Add temporal bounds to task claims` | `4. [ ] Add temporal bounds to task claims` | Not implemented (claims have no `(during ...)`) |
| 865 | `5. [x] Implement supervisor event loop` | `5. [ ] Implement supervisor event loop` | Not implemented (spawn blocks synchronously) |
| 866 | `6. [x] Passive activity monitoring` | `6. [ ] Passive activity monitoring` | Not implemented |
| 867 | `7. [x] Lease renewal from supervisor loop` | `7. [ ] Lease renewal from supervisor loop` | Not implemented |
| 869 | `### Phase 3: Timeout and Staleness ✓` | `### Phase 3: Timeout and Staleness` | Phase incomplete |
| 870 | `8. [x] Idle timeout detection and stale assertion` | `8. [ ] Idle timeout detection and stale assertion` | Not implemented |
| 871 | `9. [x] Wall-clock timeout` | `9. [ ] Wall-clock timeout` | Not implemented |
| 872 | `10. [x] Stale defeats claim via defeasible logic` | `10. [ ] Stale defeats claim via defeasible logic` | Not implemented (SPL pattern verified, code not) |

**Phase 4 errata (lines 876, 878):**

| Line | Current | Should Be | Reason |
|------|---------|-----------|--------|
| 876 | `generate_propagation_rules()` exists but is dead code | `generate_propagation_rules()` does not exist and must be implemented | Function was never written |
| 878 | `TaskMeta.max_retries` is parsed but never checked | `TaskMeta.max_retries` is not parsed; field must be added to `TaskMeta` and `extract_task_meta()` | Field does not exist |

**Source:** All seven reviews confirm these items are unimplemented.

---

### 1.3 Remove "Confirmed Working in Spindle-Rust" from Variable-Based Rules

**Problem:** Line 446 states universal variable-based failure propagation rules are "confirmed working in spindle-rust." They are not. The flat-atom convention used by hence plans (`failed-auth`, arity 0) is incompatible with multi-arity predicates (`(failed ?task)`, arity 1). Spindle's variable grounding works correctly in unit tests, but plan-generated facts can never match the pattern.

**Change (line 446):**

```
;; Before:
;; Universal failure propagation rule (confirmed working in spindle-rust)

;; After:
;; Universal failure propagation rule (ASPIRATIONAL — see note below)
```

Add a note after the SPL block (after line 450):

```markdown
**Compatibility note:** This pattern requires multi-arity predicates (`(failed ?task)`)
but the current plan convention uses flat kebab-case atoms (`failed-auth`). These are
fundamentally incompatible — `failed-auth` (arity 0) can never unify with `(failed ?task)`
(arity 1). Until the plan convention is changed to use structured predicates or spindle
adds atom-pattern matching, use per-dependency ground rules instead (see pattern above).
```

**Source:** failure-propagation review Finding 3, spindle-compat review.

---

### 1.4 Rule Naming Convention: Standardize Version-First

**Problem:** The spec uses task-first naming for stale rules (`r-stale-auth-v1`) while the codebase uses version-first naming for claim rules (`r-cl-chain-v1-auth`). Mixing conventions within the same plan is confusing and error-prone.

**Decision:** Adopt version-first consistently, matching the existing codebase convention.

**Changes throughout spec:**

| Current (task-first) | Should Be (version-first) |
|---------------------|--------------------------|
| `r-stale-auth-v1` | `r-stale-v1-auth` |
| `r-stale-{task}-v{N}` | `r-stale-v{N}-{task}` |
| `r-timeout-auth-v1` | `r-timeout-v1-auth` |
| `r-timeout-{task}-v{N}` | `r-timeout-v{N}-{task}` |
| `r-propagate-stale-impl-from-auth-v1` | `r-propagate-stale-v1-impl-from-auth` |

**Affected locations:** REQ-006.6 (line 260–261), REQ-006.7 (lines 293–295), REQ-006.9 (lines 381–391, 398, 401–404), REQ-006.10 (line 429), ADR-006.4 (line 691), TEST-006.6, TEST-006.9.

**Source:** stale-defeats-claim review Finding 3.

---

## 2. Over-Specified Sections

### 2.1 Variable-Based Universal Failure Propagation (REQ-006.10, lines 443–450)

**Status:** Over-specified as a working alternative.

The spec presents variable-based universal rules as a viable, confirmed-working alternative to per-dependency ground rules. In reality:

- The flat-atom plan convention makes variable matching impossible.
- Switching to structured predicates would be a fundamental plan format change affecting all of REQ-005.
- Per-dependency ground rules are O(D) where D = number of dependency edges, which is manageable for expected plan sizes (≤1K entries per NFR-006.3).

**Recommendation:** Reclassify this section as a "Future Consideration" rather than an active alternative. The per-dependency ground rule pattern is the only viable approach under the current plan convention.

---

### 2.2 Worktree mtime Scanning at Scale (NFR-006.2, lines 519–523)

**Status:** Over-specified relative to implementation needs.

The spec's implementation note about 100k+ file worktrees and FSEvents fallback describes significant infrastructure that is unlikely to be needed in the near term. LLM agent worktrees are typically small. The spec should note that:

- Initial implementation may use depth-limited scanning (e.g., top 3 levels).
- FSEvents/inotify is an optimization, not a requirement for correctness.
- A `--no-mtime-scan` flag could be offered for NFS/FUSE environments where mtime is unreliable.

**Source:** liveness-timeouts review.

---

## 3. Missing Spec Coverage

### 3.1 `permanently-failed-{task}` SPL Pattern and Semantics

**Gap:** REQ-006.11 specifies the concept of permanently-failed tasks but provides no SPL pattern, no enforcement mechanism, and no interaction with the defeasible preference chain.

**Proposed addition (after REQ-006.11 acceptance criteria, ~line 479):**

```markdown
**SPL Form:**

There are two viable enforcement mechanisms:

**Approach A (Recommended): Runtime guard.** The spawn command checks
`current_version > max_retries + 1` before writing a claim. If exceeded, it appends
a `permanently-failed` fact instead:

​```lisp
(claims supervisor:a1b2c3d4
  :at "2026-02-19T12:00:00Z"
  (given permanently-failed-auth))
​```

**Approach B: Defeasible rule.** A counting rule concludes permanent failure when
the version exceeds the limit. This is more elegant but requires spindle to support
counting/arithmetic over versioned facts, which it does not currently.

**Preference chain:** `permanently-failed-{task}` does not interact with the
claim/stale preference chain — it is a terminal state. Once concluded, no further
claims should be written. Failure propagation rules (REQ-006.10) must trigger on
`permanently-failed-{dep}` in addition to `failed-`, `stale-`, and `timeout-` triggers.
```

**Source:** retry-policy review Findings 4–5.

---

### 3.2 Dependency Graph Availability for Propagation Rule Generation

**Gap:** REQ-006.10 specifies that `generate_propagation_rules()` should emit per-dependency propagation rules, but does not specify how the dependency graph is made available at rule generation time.

**Problem:** The current plan format encodes dependencies implicitly — readiness rules contain `completed-{dep}` conditions in their bodies. There are no explicit dependency edge facts.

**Proposed addition (after REQ-006.10 acceptance criteria, ~line 459):**

```markdown
**Dependency graph extraction:** The propagation rule generator must obtain the
dependency graph. Two approaches:

1. **Parse readiness rules:** Scan existing `(normally r-ready-{task} ...)` rules
   for `completed-{dep}` conditions. Extract `dep → task` edges from the rule bodies.

2. **Explicit dependency facts:** Require plan metadata or task definitions to
   include explicit `(depends-on {task} {dep})` facts.

Approach 1 is preferred because it requires no plan format changes and works with
existing plans. The generator scans all `normally` rules matching the pattern
`r-ready-{task}` and extracts antecedent atoms of the form `completed-{dep}`.
```

**Source:** failure-propagation review Finding 4.

---

### 3.3 TemporalFilter Integration in Hence Reasoning Pipeline

**Gap:** Even if `(during ...)` temporal bounds were added to claims, hence's reasoning pipeline does not pass `reference_time` to spindle's `PrepareOptions`. The `TemporalFilter` pipeline stage is never invoked. Expired leases would remain active indefinitely.

**Proposed addition (new item in Implementation Phasing, Phase 2):**

```markdown
- [ ] Configure `PrepareOptions` with `reference_time: now` when invoking
      `plan::load_and_reason()`, so that spindle's `TemporalFilter` filters
      expired `(during ...)` facts before reasoning
```

**Source:** spindle-compat review, lease-model review.

---

### 3.4 Propagation Triggers for All Failure Types

**Gap:** REQ-006.10's propagation rules trigger on `failed-{dep}` and `stale-{dep}-v{N}`, but the spec does not explicitly require propagation rules for `timeout-{dep}-v{N}` or `permanently-failed-{dep}`. The acceptance criteria mention timeout on line 453 but no SPL pattern is shown.

**Proposed addition (extend SPL pattern in REQ-006.10, after line 438):**

```lisp
;; Timeout propagation (versioned — one rule per timeout assertion):
(normally r-propagate-timeout-v1-impl-from-auth
  timeout-auth-v1
  upstream-blocked-impl)

;; Permanently-failed propagation:
(normally r-propagate-permfail-impl-from-auth
  permanently-failed-auth
  upstream-blocked-impl)
```

**Source:** retry-policy review Finding 5 (interaction with propagation), failure-propagation review.

---

### 3.5 PTY Architecture Prerequisite

**Gap:** The spec does not acknowledge that the current `pty::spawn_agent()` architecture is a blocking prerequisite for REQ-006.5 through REQ-006.8. The PTY master handle, child PID, and reader thread are all local to `spawn_agent()` and inaccessible to the caller. The supervisor loop cannot be implemented without refactoring `pty.rs` to return handles.

**Proposed addition (new item at the start of Implementation Phasing):**

```markdown
### Phase 0: PTY Architecture (prerequisite)
0. [ ] Refactor `pty::spawn_agent()` to return PTY handle and child PID to caller,
       enabling non-blocking monitoring from the supervisor loop (CON-006.3)
```

**Source:** liveness-timeouts review Finding 5.

---

### 3.6 Configuration Hierarchy for Timeouts and Lease TTL

**Gap:** Multiple requirements reference a configuration hierarchy (CLI flag → plan metadata → default) but no unified specification exists for how these interact. The pattern is repeated across REQ-006.3 (`--lease-ttl`), REQ-006.6 (`--idle-timeout`), REQ-006.7 (`--timeout`), and REQ-006.11 (`max-retries`), but the precedence order is inconsistently described ("plan metadata takes precedence" in some, "flag overrides" in others).

**Proposed clarification:** Add a cross-cutting note after the Architecture section:

```markdown
### Configuration Precedence

All configurable parameters (lease TTL, idle timeout, wall-clock timeout, max retries)
follow a consistent precedence hierarchy (highest priority first):

1. **Plan metadata** on the specific task: `(meta task (id "{task}") (param "value"))`
2. **CLI flag** on the `hence spawn` invocation: `--lease-ttl`, `--idle-timeout`, etc.
3. **Built-in default** specified in each requirement

Plan metadata takes precedence over CLI flags because the plan author has more
context about individual task requirements than the operator running `hence spawn`.
```

**Source:** liveness-timeouts review Finding 6, lease-model review Finding 2.

---

## 4. ADR Updates Needed

### 4.1 ADR-006.4: Extend to Cover `permanently-failed` and `timeout`

**Current scope:** ADR-006.4 addresses retry claims defeating prior stale assertions.

**Missing:** The ADR does not address:
- Retry claims defeating prior **timeout** assertions (same pattern, different rule label).
- How `permanently-failed-{task}` interacts with the preference chain.
- Whether `permanently-failed` should be a terminal state that prevents further claims entirely (recommended) or a defeasible conclusion that could itself be defeated.

**Proposed extension (after line 698):**

```markdown
**Extension — timeout and permanent failure:**

The same preference requirement applies to timeout assertions: each retry claim
v{N+1} must include `(prefer r-cl-chain-v{N+1}-... r-timeout-v{N}-{task})` if the
prior failure was a timeout.

`permanently-failed-{task}` is a terminal state enforced at runtime (the spawn
command refuses to write further claims). It does NOT participate in the defeasible
preference chain — it is a guard that prevents the chain from being extended.
```

**Source:** retry-policy review Finding 5.

---

### 4.2 New ADR: Flat Atoms vs. Structured Predicates

**Context:** The plan convention uses flat kebab-case atoms (`failed-auth`, `completed-impl`, `claimed-auth`) where the task identifier is embedded in the atom name. This prevents variable-based matching (`(failed ?task)`) because the atom `failed-auth` has arity 0 while the predicate `(failed ?task)` has arity 1.

**Decision needed:** Accept O(D) per-dependency ground rules as the permanent approach, or plan a migration to structured predicates (which would affect all of REQ-005).

**Proposed ADR:**

```markdown
### ADR-006.5: Flat Atoms for Plan Facts

**Context:** Plan facts embed the task identifier in the atom name (`failed-auth`,
`completed-impl`). This is simple and requires no schema, but prevents variable-based
pattern matching across tasks (`(failed ?task)` cannot match `failed-auth`).

**Decision:** Retain flat atoms. Per-dependency ground rules are O(D) where D is the
number of dependency edges, which is acceptable for plans with ≤1,000 entries
(NFR-006.3). The simplicity of flat atoms outweighs the verbosity cost.

**Consequences:**
- **Positive:** No plan format migration required. Existing REQ-005 plans remain valid.
- **Positive:** Rules are explicit and auditable — each propagation edge is a named rule.
- **Negative:** Failure propagation rules scale linearly with dependency count.
- **Negative:** Universal rules (e.g., "all failures propagate") cannot be expressed
  in a single rule and require code generation per dependency edge.

**Alternative rejected:** Migrating to structured predicates (`(failed auth)` instead
of `failed-auth`) would enable variable matching but requires changes throughout the
plan generation pipeline, plan parsing, and `hence status` display logic.
```

**Source:** failure-propagation review Finding 3, spindle-compat review.

---

### 4.3 New ADR: Retry Policy Enforcement Mechanism

**Context:** REQ-006.11 requires concluding `permanently-failed-{task}` when retries are exhausted, but does not specify whether this is a runtime guard or a defeasible rule.

**Proposed ADR:**

```markdown
### ADR-006.6: Runtime Guard for Retry Limit Enforcement

**Context:** When a task exceeds its maximum retry count, it should be concluded as
`permanently-failed-{task}`. Two enforcement mechanisms are possible:
(A) A defeasible rule that counts versions and concludes permanent failure.
(B) A runtime guard in the spawn command that refuses to write the claim.

**Decision:** Runtime guard (B).

**Rationale:** Spindle's defeasible logic does not support counting or arithmetic
over versioned facts. A defeasible rule would need to enumerate all version
combinations (`if v1-stale AND v2-stale AND v3-stale then permanently-failed`),
which is fragile and version-limit-dependent. A runtime guard is simpler: before
writing claim-v{N}, check `N > max_retries + 1`. If exceeded, append
`permanently-failed-{task}` instead.

**Consequences:**
- **Positive:** Simple, correct, no spindle feature dependency.
- **Positive:** `permanently-failed` is a plain fact, compatible with existing
  propagation rule patterns.
- **Negative:** Enforcement is in the CLI, not in the plan's logic. A different
  client could bypass the guard. Acceptable because the threat model (ADR-006.3)
  is attribution, not access control.
```

**Source:** retry-policy review Finding 3.

---

## Summary

| Category | Count | Severity |
|----------|-------|----------|
| Spec text changes | 4 items | 2 critical (SPL syntax, phasing checklist), 2 medium |
| Over-specified sections | 2 items | Both medium — reclassify rather than remove |
| Missing spec coverage | 6 items | 2 critical (permanently-failed SPL, TemporalFilter), 4 medium |
| ADR updates | 3 items | 1 extension, 2 new ADRs |

**Cross-cutting finding:** The only implemented infrastructure from REQ-006 is the version-counting mechanism (used as retry counter) and the defeasible claim/unclaim chain pattern from REQ-005. All supervision features (supervisor identity, temporal leases, supervisor loop, activity monitoring, timeouts, stale assertions, failure propagation, retry enforcement) remain to be built. The implementation phasing section significantly overstates the current state.
