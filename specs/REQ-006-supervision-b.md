# REQ-006: Agent Supervision — Leases, Liveness, and Failure Propagation

## Overview

The `hence spawn` subsystem (REQ-005) provisions and executes agents against plan tasks but treats execution as a synchronous, fire-and-forget lifecycle. Once an agent is spawned, there is no mechanism to detect whether it is still making progress, to reclaim a task from a stalled agent, or to propagate failure through the dependency graph when a task cannot be completed.

REQ-006 introduces a supervision layer that separates three roles — **supervisor**, **agent**, and **evaluator** — with distinct identities, trust boundaries, and responsibilities. The supervisor holds a time-bounded lease on a task, monitors agent liveness through passive observation, and asserts staleness when activity ceases. The plan's defeasible logic propagates failure consequences through the dependency graph without procedural coordination code.

**Repository:** `hence` (CLI), `spindle-rust` (reasoning engine)
**Depends on:** REQ-005 (spawn lifecycle), REQ-004 (remote plan signing), spindle-rust temporal reasoning (Allen's Interval Algebra, `active-at`/`past-at`/`future-at` state queries, as-of reference time filtering)

---

## Design Lineage

The supervision model draws from BEAM/OTP (Erlang, 1986–1998) where the separation of workers and supervisors, combined with process linking and monitor patterns, has been battle-tested for nearly four decades. The key insight ported to Hence: **recovery is a separate concern from execution.** Agents should fail fast; the plan and its supervisors handle retry, escalation, and failure propagation.

| BEAM/OTP Primitive | Hence Equivalent | Mechanism |
|--------------------|-----------------|-----------|
| Erlang process (isolated state) | Agent in git worktree | Worktree isolation per task |
| Supervisor | Spawn process | Holds lease, monitors agent, reports results |
| Process monitor | Passive liveness observation | PTY output + worktree mtime tracking |
| Process linking | Dependency-aware failure propagation | Defeasible rules over the plan |
| Supervisor restart strategies | Retry policy in plan metadata | Per-task or plan-level max retries, backoff |
| Message passing | Plan-as-shared-log | Append-only claims with Ed25519 signatures |
| `:global` registry | The plan itself | Query plan to discover who claimed what |

**Key divergences from BEAM:** Heartbeats are observation-based (passive), not cooperation-based (active). The agent never reports its own health — the supervisor observes side effects. Failure propagation is declarative (defeasible rules in the plan) rather than procedural (exit signals in a runtime). The plan is the coordination point, not an in-memory VM.

---

## Architecture

### Role Separation

The current `agent_id` conflates three distinct roles into a single identity. REQ-006 separates them:

| Role | Responsibility | Identity | Attribution Boundary |
|------|---------------|----------|----------------------|
| **Supervisor** | Holds lease, monitors liveness, renews or asserts staleness, reports results | `supervisor:{ed25519-pubkey-prefix}` | Signs lifecycle claims (lease, renewal, stale, timeout) |
| **Agent** | Performs task work in the worktree | `agent:{ed25519-pubkey-prefix}` | Signs worktree commits (git author); no plan claims |
| **Evaluator** | Assesses agent output quality and correctness | `evaluator:{ed25519-pubkey-prefix}` | Signs result assessments in plan |

No single entity holds all three powers:
- The **agent** cannot claim its own work is complete — the evaluator decides.
- The **agent** cannot renew its own lease — the supervisor does, based on observed activity.
- The **evaluator** cannot extend a lease — it reports what it observes.
- The **supervisor** cannot assess quality — it only manages lifecycle.

```
  ┌─────────────────────────────────────────────────────┐
  │                    Plan (SPL)                        │
  │                                                     │
  │  Claims, leases, stale assertions, completions,     │
  │  failure propagation — all as defeasible facts       │
  │                                                     │
  │  Reasoner: spindle-rust with temporal semantics     │
  │  Coordination: reference_time = now                 │
  └──────────┬─────────────────┬──────────────┬─────────┘
             │                 │              │
        plan write        plan write     plan read
        (lifecycle)       (results)      (task work)
             │                 │              │
  ┌──────────▼───────┐ ┌──────▼──────┐ ┌─────▼──────────┐
  │   Supervisor     │ │  Evaluator  │ │     Agent       │
  │                  │ │             │ │                  │
  │  spawn process   │ │  assesses   │ │  LLM in PTY     │
  │  holds lease     │ │  output     │ │  works in       │
  │  monitors agent  │ │  reports    │ │  worktree       │
  │  asserts stale   │ │  confidence │ │  no plan access │
  │  reports merge   │ │             │ │                  │
  └────────┬─────────┘ └─────────────┘ └────────┬────────┘
           │                                     │
           │           PTY handle                │
           ├─────────────────────────────────────┤
           │        observe: stdout, mtime       │
           └─────────────────────────────────────┘
```

### Lease Model

A lease is a time-bounded claim on a task. The supervisor writes the initial lease and renews it based on observed agent activity. If the supervisor observes inactivity beyond a threshold, it asserts a stale fact that defeats the claim through defeasible logic.

**Lease lifecycle:**

```
1. Supervisor writes initial claim       → task is claimed
2. Agent works in worktree               → supervisor observes activity
3. Supervisor renews lease periodically   → claim stays active
4. Agent stops producing output           → supervisor observes inactivity
5. Supervisor asserts stale               → defeasible rule defeats claim
6. Task becomes available                 → another supervisor may claim it
```

**The plan is the coordination point.** Any process that loads the plan and reasons with `reference_time: now` will reach the same conclusion about which claims are active and which are stale. No central lease server. No coordinator process. The temporal semantics and defeasible logic are the coordination mechanism.

### Stale Claim Rule

Rather than encoding expiry as temporal bounds on the claim itself, staleness is a separate assertion made by the supervisor. This is a positive fact ("I observed inactivity") rather than an absence ("no renewal was seen"), which is easier to reason about and audit.

The stale assertion defeats the original claim via a defeasible preference rule. This uses the existing chain cancellation pattern from REQ-005's claim versioning.

### Failure Propagation

When a task fails (or its claim goes stale), downstream tasks that depend on it should not wait indefinitely. Failure propagation is expressed as defeasible rules in the plan — the reasoner concludes `upstream-blocked-{task}` when a dependency has failed or gone stale.

This is analogous to BEAM's process linking: linked processes receive exit signals when their partner dies. In Hence, "linked" tasks (those connected by dependency edges) receive failure consequences through the reasoner.

---

### Configuration Precedence

All configurable parameters (lease TTL, idle timeout, wall-clock timeout, max retries) follow a consistent precedence hierarchy (highest priority first):

1. **Plan metadata** on the specific task: `(meta task (id "{task}") (param "value"))`
2. **CLI flag** on the `hence spawn` invocation: `--lease-ttl`, `--idle-timeout`, etc.
3. **Built-in default** specified in each requirement

Plan metadata takes precedence over CLI flags because the plan author has more context about individual task requirements than the operator running `hence spawn`.

---

## Functional Requirements

### 1. Role Separation and Identity

#### REQ-006.1: Supervisor Identity

The system SHALL distinguish the supervisor (spawn process) from the agent (LLM worker) in all plan claims by using a `supervisor:{id}` category for lifecycle claims (lease, renewal, stale, delegation) and reserving `agent:{id}` for the agent's own cryptographic identity FOR spawn operators WITH supervisor identity derived from the spawn process's Ed25519 keypair at `~/.config/hence/identity.json`.

**Rationale:** The supervisor and agent may run on different machines with different cryptographic identities. The entity that manages the lease (supervisor) is not the entity that does the work (agent). Conflating them prevents independent identity verification and breaks the trust model when agents are remote.

**Acceptance Criteria:**
- [ ] Supervisor claims use `supervisor:{pubkey-prefix}` category
- [ ] Agent delegation is recorded as a fact linking supervisor to agent identity
- [ ] Existing `agent:{id}` claims continue to identify the worker, not the lifecycle manager
- [ ] `hence whoami` displays both supervisor and agent identity when applicable
- [ ] Remote plan claims carry the supervisor's Ed25519 signature for lifecycle operations

**Trace:**
- TEST-006.1
- CON-006.1

---

#### REQ-006.2: Agent Delegation Record

The system SHALL record the delegation of a task from supervisor to agent as an explicit fact in the plan, linking the supervisor identity, agent identity, task identifier, and version FOR spawn operators WITH the delegation fact signed by the supervisor's Ed25519 key.

**Rationale:** Audit trail requires knowing which supervisor assigned which agent to which task. When agents have independent cryptographic identities (e.g., on remote machines), the delegation record establishes the chain of authority.

**SPL Form:**

```lisp
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:00:00Z"
  (given delegated-auth-v1-to-agent:e5f6g7h8))
```

**Acceptance Criteria:**
- [ ] Delegation fact includes supervisor identity, agent identity, task ID, and version
- [ ] Delegation is signed by the supervisor's Ed25519 key
- [ ] Plan query can resolve which agent is working on which task via delegation facts
- [ ] Delegation fact is appended atomically with the task claim

**Trace:**
- TEST-006.2

---

### 2. Lease Management

#### REQ-006.3: Initial Lease Claim

The system SHALL write task claims as time-bounded leases using `(during ...)` temporal bounds, where the start time is the claim timestamp and the end time is the start time plus a configurable TTL FOR spawn operators WITH the default TTL of 30 minutes, overridable by plan metadata `(meta task (id "{task}") (lease-ttl "PT30M"))` or the `--lease-ttl` flag.

**Rationale:** A claim without temporal bounds is a permanent grant. If the supervisor crashes, the claim sits forever and the task is permanently stuck. Time-bounded claims expire naturally — any reader of the plan reasoning at `reference_time: now` will see expired claims filtered out by spindle's `TemporalFilter` pipeline stage.

**SPL Form:**

```lisp
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:00:00Z"
  (given (during (leased-auth-v1)
    (moment "2026-02-19T10:00:00Z")
    (moment "2026-02-19T10:30:00Z")))
  (given delegated-auth-v1-to-agent:e5f6g7h8)
  (given claim-v1-auth-by-e5f6g7h8)
  (normally r-cl-state-v1-auth-by-e5f6g7h8 claim-v1-auth-by-e5f6g7h8 state-claimed-v1-auth-by-e5f6g7h8)
  (normally r-cl-chain-v1-auth-by-e5f6g7h8 state-claimed-v1-auth-by-e5f6g7h8 claimed-auth))
```

**Note:** The complete claim includes the delegation record, claim trigger fact, and the two-step defeasible chain (state rule + chain rule) from REQ-005's claim versioning pattern. The chain rule label (`r-cl-chain-v{N}-{task}-by-{agent_short}`) is referenced by stale/timeout preference rules.

**Acceptance Criteria:**
- [ ] Task claims include `(during ...)` temporal bounds with start and end times
- [ ] Default TTL is 30 minutes (ISO 8601 duration `PT30M`)
- [ ] Plan metadata `lease-ttl` on the task overrides the default
- [ ] `--lease-ttl` flag overrides the default (plan metadata takes precedence)
- [ ] Claim fact is filtered out by spindle's `TemporalFilter` when `reference_time > end`
- [ ] Expired lease causes the task to appear as available in `hence status` and task selection

**Trace:**
- TEST-006.3
- CON-006.2

---

#### REQ-006.4: Lease Renewal

The system SHALL renew active leases by appending a new `(during ...)` fact with an extended end time when the supervisor observes continued agent activity FOR spawn operators WITH renewal appended only when the supervisor has evidence of agent activity since the last renewal.

**Rationale:** The supervisor — not the agent — renews the lease. The agent is an opaque LLM process that cannot be reliably instructed to send heartbeats. The supervisor observes activity passively (PTY output, worktree file changes) and renews on the agent's behalf.

**SPL Form:**

```lisp
;; Renewal extends the lease window
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:08:00Z"
  (given (during (leased-auth-v1)
    (moment "2026-02-19T10:08:00Z")
    (moment "2026-02-19T10:38:00Z"))))
```

**Acceptance Criteria:**
- [ ] Supervisor appends a renewal claim with new temporal bounds when activity is observed
- [ ] Renewal is only appended when there is evidence of activity since the last renewal
- [ ] Renewal interval is configurable (default: renew when 50% of remaining TTL has elapsed)
- [ ] The most recent `(during (leased-{task}) ...)` fact determines the active lease window
- [ ] Renewal claims are signed by the supervisor's Ed25519 key

**Trace:**
- TEST-006.4

---

### 3. Liveness Observation

#### REQ-006.5: Passive Activity Monitoring

The system SHALL monitor agent liveness through passive observation of side effects — PTY output (stdout/stderr activity) and worktree file modifications (mtime changes) — without requiring the agent to actively report its status FOR spawn operators WITH the supervisor tracking `last_activity_at` as the most recent timestamp of either PTY output or worktree file change.

**Rationale:** LLM agents cannot reliably follow timing instructions ("send a heartbeat every 2 minutes"). Passive observation is more robust: the supervisor watches what the agent does, not what it says about itself. This is the same principle behind the evaluator — don't trust the agent to assess its own work.

**Acceptance Criteria:**
- [ ] Supervisor tracks PTY output timestamps (any stdout/stderr activity)
- [ ] Supervisor tracks worktree file modification times
- [ ] `last_activity_at` is updated to the most recent of PTY output or file change
- [ ] Monitoring does not require agent cooperation or modification
- [ ] Monitoring overhead is negligible (no polling more than once per second)

**Trace:**
- TEST-006.5
- OBS-006.1

---

#### REQ-006.6: Idle Timeout and Stale Assertion

The system SHALL assert a `stale-{task}` fact in the plan when the supervisor observes no agent activity for a configurable idle timeout period FOR spawn operators WITH the default idle timeout of 5 minutes, overridable by plan metadata `(meta task (id "{task}") (idle-timeout "PT5M"))` or the `--idle-timeout` flag.

**Rationale:** An idle agent is likely stuck — waiting for input that will never come, hung on an API call, or looping without producing output. The supervisor's stale assertion is a positive fact ("I observed inactivity and I'm reporting it") rather than a temporal absence ("no renewal was seen"). This is easier to reason about, audit, and attribute — the stale assertion has a signer and a timestamp.

**SPL Form:**

```lisp
;; Supervisor observes inactivity and asserts stale
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:35:00Z"
  (given stale-v1-auth)
  (normally r-stale-v1-auth stale-v1-auth (not claimed-auth))
  (prefer r-stale-v1-auth r-cl-chain-v1-auth-by-{agent_short}))
```

**Acceptance Criteria:**
- [ ] Supervisor asserts `stale-v{N}-{task}` after idle timeout with no observed activity
- [ ] Default idle timeout is 5 minutes (ISO 8601 duration `PT5M`)
- [ ] Plan metadata `idle-timeout` on the task overrides the default
- [ ] `--idle-timeout` flag overrides the default (plan metadata takes precedence)
- [ ] Stale assertion includes a defeasible rule that defeats the original claim
- [ ] Stale assertion includes a preference rule giving staleness priority over the claim chain
- [ ] After stale assertion, the task appears as available in task selection
- [ ] Stale assertion is signed by the supervisor's Ed25519 key
- [ ] Supervisor kills the agent PTY after asserting stale

**Trace:**
- TEST-006.6
- OBS-006.2

---

#### REQ-006.7: Wall-Clock Timeout

The system SHALL kill the agent and assert `timeout-{task}` when the total elapsed wall-clock time exceeds a configurable maximum FOR spawn operators WITH the default wall-clock timeout of 60 minutes, overridable by plan metadata `(meta task (id "{task}") (timeout "PT60M"))` or the `--timeout` flag.

**Rationale:** Even an active agent may be off-task (endlessly refactoring, pursuing a dead end). Wall-clock timeout is the outer bound on any single execution attempt. It catches cases that idle timeout misses — an agent that produces output continuously but makes no useful progress.

**SPL Form:**

```lisp
;; Timeout assertion (defeats claim, same pattern as stale)
(claims supervisor:a1b2c3d4
  :at "2026-02-19T11:00:00Z"
  (given timeout-v1-auth)
  (normally r-timeout-v1-auth timeout-v1-auth (not claimed-auth))
  (prefer r-timeout-v1-auth r-cl-chain-v1-auth-by-{agent_short}))
```

**Acceptance Criteria:**
- [ ] Supervisor kills agent PTY when wall-clock time exceeds timeout
- [ ] Default wall-clock timeout is 60 minutes (ISO 8601 duration `PT60M`)
- [ ] Plan metadata `timeout` on the task overrides the default
- [ ] `--timeout` flag overrides the default (plan metadata takes precedence)
- [ ] Timeout fact is distinct from stale (different failure reason for retry decisions)
- [ ] Timeout assertion includes defeasible rule defeating the claim (same pattern as stale)
- [ ] Timeout assertion is signed by the supervisor's Ed25519 key

**Trace:**
- TEST-006.7

---

### 4. Spawn Loop Refactor

#### REQ-006.8: Event-Driven Supervisor Loop

The system SHALL replace the current blocking PTY wait in `spawn.rs` with an event-driven supervisor loop that concurrently monitors PTY status, tracks agent activity, manages lease renewal, and enforces timeouts FOR spawn operators WITH the loop executing as a single-threaded event loop (no async runtime required).

**Rationale:** The current spawn lifecycle blocks on PTY exit (`pty::spawn_agent` returns only when the agent exits). This prevents lease renewal, activity monitoring, and timeout enforcement during execution. The supervisor loop interleaves these concerns without requiring an async runtime.

**Loop structure:**

```
spawn agent via PTY
write initial lease claim
start idle timer, start wall-clock timer

loop (poll interval: 1 second):
  1. Check PTY: exited? → break
  2. Check PTY output: any since last check?
     → yes: update last_activity_at, reset idle timer
  3. Check worktree: any file mtime changes?
     → yes: update last_activity_at, reset idle timer
  4. Check idle timer: exceeded idle timeout?
     → yes: assert stale, kill PTY, break
  5. Check wall-clock timer: exceeded timeout?
     → yes: assert timeout, kill PTY, break
  6. Check lease: renewal due? (remaining TTL < 50%)
     → yes, if activity since last renewal: append renewal claim
  7. Sleep until next poll interval

proceed to evaluation
```

**Acceptance Criteria:**
- [ ] Supervisor loop polls PTY status, activity, and timers at configurable interval (default 1s)
- [ ] PTY exit is detected within one poll interval
- [ ] Activity tracking updates `last_activity_at` from PTY output and worktree changes
- [ ] Lease renewal is appended when remaining TTL drops below 50% and activity has been observed
- [ ] Idle timeout triggers stale assertion and PTY kill
- [ ] Wall-clock timeout triggers timeout assertion and PTY kill
- [ ] Loop operates without an async runtime (synchronous polling)

**Trace:**
- TEST-006.8
- CON-006.3

---

### 5. Failure Propagation

#### REQ-006.9: Stale Claim Defeats Active Claim

The system SHALL include a defeasible rule with each stale assertion such that the stale fact defeats the active claim for the task, causing the task to no longer be concluded as `claimed-{task}` FOR the plan reasoner WITH the preference rule giving the stale assertion priority over the claim chain.

**Rationale:** This uses the existing defeasible logic machinery. A stale assertion is a more specific, more recent fact than the original claim. The preference rule ensures the reasoner resolves the conflict in favour of staleness. No procedural "revoke claim" operation is needed — the claim is defeated by logic, not deleted from the log.

**SPL Pattern:**

```lisp
;; Original claim (v1)
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:00:00Z"
  (given claim-v1-auth-by-agent-ab)
  (normally r-cl-state-v1-auth-by-agent-ab claim-v1-auth-by-agent-ab state-claimed-v1-auth-by-agent-ab)
  (normally r-cl-chain-v1-auth-by-agent-ab state-claimed-v1-auth-by-agent-ab claimed-auth))

;; Stale assertion (defeats v1 claim)
(claims supervisor:a1b2c3d4
  :at "2026-02-19T10:35:00Z"
  (given stale-v1-auth)
  (normally r-stale-v1-auth stale-v1-auth (not claimed-auth))
  (prefer r-stale-v1-auth r-cl-chain-v1-auth-by-agent-ab))

;; Retry claim (v2) — MUST include preference over stale-v1
(claims supervisor:a1b2c3d4
  :at "2026-02-19T11:00:00Z"
  (given claim-v2-auth-by-agent-cd)
  (normally r-cl-state-v2-auth-by-agent-cd claim-v2-auth-by-agent-cd state-claimed-v2-auth-by-agent-cd)
  (normally r-cl-chain-v2-auth-by-agent-cd state-claimed-v2-auth-by-agent-cd claimed-auth)
  ;; v2 chain must defeat v1 stale, otherwise both conflict on claimed-auth
  (prefer r-cl-chain-v2-auth-by-agent-cd r-stale-v1-auth))
```

**After stale-v1 only:** `claimed-auth` is NOT concluded. The task is available for a new claim (v2).

**After claim-v2:** `claimed-auth` IS concluded — v2 chain beats v1 stale via preference rule.

**Critical invariant:** Each retry claim v{N+1} MUST include `(prefer r-cl-chain-v{N+1}-... r-stale-v{N}-{task})` for all prior stale assertions, and `(prefer r-cl-chain-v{N+1}-... r-timeout-v{N}-{task})` if the prior failure was a timeout. Without this preference, the prior stale/timeout rule `(not claimed-{task})` conflicts with the new chain rule `claimed-{task}`, and the reasoner concludes neither — the task becomes permanently ambiguous.

**Acceptance Criteria:**
- [ ] Stale assertion includes `(normally r-stale-v{N}-{task} stale-v{N}-{task} (not claimed-{task}))`
- [ ] Stale assertion includes `(prefer r-stale-v{N}-{task} r-cl-chain-v{N}-{task}-by-{agent_short})`
- [ ] After reasoning, `claimed-{task}` is not concluded when stale has been asserted
- [ ] A new claim (v{N+1}) includes `(prefer r-cl-chain-v{N+1}-... r-stale-v{N}-{task})` to defeat prior stale
- [ ] A new claim (v{N+1}) includes `(prefer r-cl-chain-v{N+1}-... r-timeout-v{N}-{task})` if prior failure was a timeout
- [ ] After retry claim, `claimed-{task}` IS concluded (new chain beats old stale)
- [ ] The stale assertion is append-only — it does not modify or delete the original claim

**Trace:**
- TEST-006.9

---

#### REQ-006.10: Dependency Failure Propagation

The system SHALL propagate task failure through the dependency graph by concluding `upstream-blocked-{task}` for any task whose dependency has been concluded as `failed-{dependency}`, `stale-{dependency}`, or `timeout-{dependency}` FOR the plan reasoner WITH propagation expressed as defeasible rules, either declared per-plan or injected as default rules by the spawn subsystem.

**Rationale:** In BEAM, process links propagate exit signals through linked processes. In Hence, dependencies are the links and failure propagation is the exit signal. Without propagation, a downstream task waits indefinitely for a dependency that will never complete. This is analogous to `one_for_one` supervision — each failed dependency independently blocks its dependents.

**SPL Pattern (per-dependency):**

```lisp
;; If auth fails, tasks blocked by auth are upstream-blocked
;; Direct failure propagation:
(normally r-propagate-impl-from-auth
  failed-auth
  upstream-blocked-impl)

;; Stale propagation (versioned — one rule per stale assertion):
(normally r-propagate-stale-v1-impl-from-auth
  stale-v1-auth
  upstream-blocked-impl)

;; Timeout propagation (versioned — one rule per timeout assertion):
(normally r-propagate-timeout-v1-impl-from-auth
  timeout-v1-auth
  upstream-blocked-impl)

;; Permanently-failed propagation:
(normally r-propagate-permfail-impl-from-auth
  permanently-failed-auth
  upstream-blocked-impl)

;; Transitive propagation: upstream-blocked also propagates downstream.
;; Without this rule, only direct dependents are blocked — transitive
;; dependents (B depends on A, C depends on B, A fails) are missed.
(normally r-propagate-impl-blocked-to-api
  upstream-blocked-impl
  upstream-blocked-api)
```

**Note on transitivity:** Per-dependency rules that only trigger on `failed-{task}` or `stale-v{N}-{task}` do NOT achieve transitive propagation. If A fails, B is upstream-blocked, but C (which depends on B) is not — because the C rule checks for `failed-B`, not `upstream-blocked-B`. Transitive propagation requires additional rules that trigger on `upstream-blocked-{dependency}` for each downstream task.

**SPL Pattern (plan-level default — ASPIRATIONAL, see compatibility note):**

```lisp
;; Universal failure propagation rule (aspirational — not currently viable)
(normally r-propagate-failure
  (and (failed ?task) (blocked-by ?dependent ?task))
  (upstream-blocked ?dependent))
```

**Compatibility note:** This pattern requires multi-arity predicates (`(failed ?task)`) but the current plan convention uses flat kebab-case atoms (`failed-auth`). These are fundamentally incompatible — `failed-auth` (arity 0) can never unify with `(failed ?task)` (arity 1). Until the plan convention is changed to use structured predicates or spindle adds atom-pattern matching, use per-dependency ground rules instead (see pattern above). See ADR-006.5.

**Acceptance Criteria:**
- [ ] Tasks with a failed, stale, timed-out, or permanently-failed dependency are concluded as `upstream-blocked-{task}`
- [ ] Propagation is transitive: if A blocks B blocks C, and A fails, both B and C are upstream-blocked
- [ ] Transitive propagation requires rules that trigger on `upstream-blocked-{dep}` (not only `failed-{dep}`)
- [ ] Upstream-blocked tasks are excluded from task selection (not available for spawning)
- [ ] Propagation rules are generated by the spawn subsystem when writing the initial plan claim
- [ ] Propagation does not modify existing facts — it adds new conclusions via defeasible rules
- [ ] `hence status` displays upstream-blocked tasks with the reason (which dependency failed)
- [ ] Propagation rules trigger on all failure types: `failed-{dep}`, `stale-v{N}-{dep}`, `timeout-v{N}-{dep}`, and `permanently-failed-{dep}`

**Dependency graph extraction:** The propagation rule generator must obtain the dependency graph. Two approaches:

1. **Parse readiness rules:** Scan existing `(normally r-ready-{task} ...)` rules for `completed-{dep}` conditions. Extract `dep → task` edges from the rule bodies.

2. **Explicit dependency facts:** Require plan metadata or task definitions to include explicit `(depends-on {task} {dep})` facts.

Approach 1 is preferred because it requires no plan format changes and works with existing plans. The generator scans all `normally` rules matching the pattern `r-ready-{task}` and extracts antecedent atoms of the form `completed-{dep}`.

**Trace:**
- TEST-006.10

---

#### REQ-006.11: Retry Policy

The system SHALL support per-task retry policies that control how many times a failed, stale, or timed-out task may be re-attempted before being marked as permanently failed FOR spawn operators WITH the default retry policy of 2 retries (3 total attempts), overridable by plan metadata `(meta task (id "{task}") (max-retries 2))`.

**Rationale:** Transient failures (API outages, agent confusion) should be retried. Persistent failures (impossible task, missing dependency) should not be retried indefinitely. The retry count is tracked by the version number already present in claims (`v1`, `v2`, `v3`). When the version exceeds `max-retries + 1`, the task is permanently failed and failure propagates to dependents.

**Enforcement mechanism:** The spawn command checks `current_version > max_retries + 1` before writing a claim. If exceeded, it appends a `permanently-failed` fact instead of a new claim. See ADR-006.6.

**SPL Form:**

```lisp
;; Runtime guard: spawn refuses to write claim-v4 when max-retries=2
;; Instead, appends permanently-failed fact
(claims supervisor:a1b2c3d4
  :at "2026-02-19T12:00:00Z"
  (given permanently-failed-auth))
```

`permanently-failed-{task}` is a terminal state. It does not interact with the claim/stale preference chain — once concluded, no further claims should be written. Failure propagation rules (REQ-006.10) trigger on `permanently-failed-{dep}` in addition to `failed-`, `stale-`, and `timeout-` triggers.

**Acceptance Criteria:**
- [ ] Default max retries is 2 (3 total attempts: v1, v2, v3)
- [ ] Plan metadata `max-retries` on the task overrides the default
- [ ] Retry count is derived from the claim version number (no separate counter)
- [ ] When version exceeds max-retries + 1, the spawn command refuses to claim and appends `permanently-failed-{task}`
- [ ] Permanently failed tasks trigger failure propagation to dependents
- [ ] `hence status` displays retry count and remaining attempts for failed tasks

**Trace:**
- TEST-006.11

---

### 6. Merge Step (Renamed from Merge Coordinator)

#### REQ-006.12: Merge Step

The system SHALL rename the "merge coordinator" (REQ-005.25) to "merge step" in all documentation, code comments, module documentation, and user-facing messages to accurately reflect that merging is a sequential step in the spawn lifecycle, not a persistent coordinating actor FOR all consumers WITH no change to the merge logic itself — only naming and documentation.

**Rationale:** The merge operation is a function call (`merge::merge_task_branch()`) invoked at step 11 of the spawn lifecycle. It is not a long-lived process, not an actor, and not a coordinator. Calling it a "coordinator" implies a persistent subsystem that manages state across multiple agents. The file lock serializes concurrent access; the function performs a single merge. "Merge step" accurately describes both the operation and its place in the lifecycle.

**Acceptance Criteria:**
- [ ] `src/context/merge.rs` module-level doc comment updated from "Merge Coordinator" to "Merge step"
- [ ] All references to "merge coordinator" in `specs/REQ-005-spawn.md` updated to "merge step"
- [ ] All references in `spawn.md` updated
- [ ] All references in `src/commands/spawn.rs` comments updated
- [ ] All references in test specifications updated
- [ ] No changes to merge logic, file lock behaviour, or API signatures

**Trace:**
- TEST-006.12

---

## Non-Functional Requirements

### NFR-006.1: Lease Renewal Latency

Lease renewal (plan append) SHALL complete in ≤ 500 ms UNDER normal conditions WITH 95th percentile, to avoid supervisors falling behind on renewal during the poll loop.

**Trace:**
- TEST-006.13
- OBS-006.3

---

### NFR-006.2: Liveness Detection Latency

The supervisor SHALL detect agent inactivity within 2 poll intervals (default: 2 seconds) of the last observed activity WITH 99th percentile.

**Implementation note:** Worktree mtime scanning performs a full recursive directory walk (skipping `.git` and dotfiles) on each poll cycle. For worktrees with very large file counts (100k+ files), the scan may exceed the poll interval. The implementation is correct for typical worktrees; if performance becomes an issue, a filesystem event API (inotify/FSEvents) could replace polling without changing the supervision contract. Initial implementation may use depth-limited scanning (e.g., top 3 levels) and cache the file list between polls. On macOS (HFS+), mtime has 1-second resolution; the idle timeout (default 5 minutes) provides sufficient margin.

**Trace:**
- TEST-006.14
- OBS-006.1

---

### NFR-006.3: Failure Propagation Latency

Failure propagation through the dependency graph SHALL complete within a single reasoning cycle (≤ 1 second for plans with ≤ 1,000 entries) WITH the reasoner invoked at the next `hence watch` poll interval.

**Trace:**
- TEST-006.15

---

## Contract Specifications

### CON-006.1: Supervisor Claim Format

```
Claim Category: supervisor:{ed25519-pubkey-8char-prefix}
Signature: Ed25519 over canonicalized JSON payload (same as REQ-004)

Lifecycle claim types:
  - Lease:      (given (during (leased-v{N}-{task}) (moment "{start}") (moment "{end}")))
  - Delegation: (given delegated-v{N}-{task}-to-agent:{pubkey-prefix})
  - Renewal:    (given (during (leased-v{N}-{task}) (moment "{new-start}") (moment "{new-end}")))
  - Stale:      (given stale-v{N}-{task})
  - Timeout:    (given timeout-v{N}-{task})

All lifecycle claims are signed by the supervisor's Ed25519 key.
Agent claims (work output) are signed by the agent's Ed25519 key.
Evaluator claims (results) are signed by the evaluator's Ed25519 key.
```

**Implements:**
- REQ-006.1
- REQ-006.2
- REQ-006.3

**Verified by:**
- TEST-006.1
- TEST-006.3

---

### CON-006.2: Lease Temporal Contract

```
Lease temporal bounds:
  start: ISO 8601 timestamp (claim time), expressed as (moment "RFC3339")
  end:   start + TTL (ISO 8601 duration, default PT30M), expressed as (moment "RFC3339")

Renewal:
  new start: renewal timestamp, expressed as (moment "RFC3339")
  new end:   new start + TTL, expressed as (moment "RFC3339")

Active lease:  reference_time >= start AND reference_time <= end
Expired lease: reference_time > end (filtered by TemporalFilter)

Spindle pipeline: TemporalFilter evaluates (during ...) bounds at reference_time
                  before reasoning. Expired leases are removed from the theory.
                  Hence must pass reference_time: now in PrepareOptions when
                  invoking plan::load_and_reason() for status, task selection,
                  and hence watch — otherwise TemporalFilter is never invoked
                  and expired leases remain active indefinitely.
```

**Implements:**
- REQ-006.3
- REQ-006.4

**Verified by:**
- TEST-006.3
- TEST-006.4

---

### CON-006.3: Supervisor Loop Interface

```
Input:
  - PTY handle (from pty::spawn_agent)
  - Plan file path or remote URL
  - Supervisor identity (Ed25519 keypair)
  - Configuration: lease_ttl, idle_timeout, wall_clock_timeout, poll_interval

Output:
  - AgentExitReason: Completed | Stale | Timeout | Crashed
  - Updated plan (lease claims, stale/timeout assertions appended)

Loop events:
  - PtyOutput(bytes)       → update last_activity_at
  - WorktreeChange(path)   → update last_activity_at
  - PtyExited(exit_code)   → break loop, return exit reason
  - IdleTimeout            → assert stale, kill PTY, break
  - WallClockTimeout       → assert timeout, kill PTY, break
  - LeaseRenewalDue        → append renewal claim if activity observed
```

**Implements:**
- REQ-006.8

**Verified by:**
- TEST-006.8

---

## Observability

| ID | Signal | Source | Requirement |
|----|--------|--------|-------------|
| OBS-006.1 | `supervisor.activity.last_seen_ms` | Supervisor loop | NFR-006.2 |
| OBS-006.2 | `supervisor.stale.asserted` | Stale assertion | REQ-006.6 |
| OBS-006.3 | `supervisor.lease.renewal_ms` | Lease renewal | NFR-006.1 |
| OBS-006.4 | `supervisor.timeout.wall_clock` | Wall-clock timeout | REQ-006.7 |
| OBS-006.5 | `supervisor.retry.count` | Retry attempts | REQ-006.11 |
| OBS-006.6 | `reasoner.propagation.upstream_blocked` | Failure propagation | REQ-006.10 |

---

## Architecture Decision Records

### ADR-006.1: Stale Assertion vs. Temporal Lease Expiry

**Context:** Two approaches exist for handling abandoned tasks: (A) temporal lease expiry, where the claim's `(during ...)` bounds naturally expire and the `TemporalFilter` removes it; and (B) stale assertion, where the supervisor writes an explicit `stale-{task}` fact that defeats the claim through defeasible logic.

**Decision:** Use both. Temporal lease bounds (A) provide a safety net — if the supervisor crashes, the lease expires naturally without any process writing an expiry fact. Stale assertions (B) provide early reclamation — the supervisor can revoke a claim before the lease expires when it observes inactivity.

**Consequences:**
- **Positive:** Defence in depth — stale handles the common case (idle agent), lease expiry handles the catastrophic case (supervisor crash).
- **Positive:** Stale assertions are auditable — they carry a signer, timestamp, and can be queried. Lease expiry is silent (a fact simply disappears from the active theory).
- **Negative:** Two mechanisms for the same conceptual operation (claim revocation). Documented here to avoid confusion.

---

### ADR-006.2: Passive vs. Active Heartbeats

**Context:** Two approaches exist for detecting agent liveness: (A) active heartbeats, where the agent periodically runs a command (e.g., `hence heartbeat`); and (B) passive observation, where the supervisor monitors side effects (PTY output, file changes).

**Decision:** Passive observation (B).

**Rationale:** LLM agents are opaque processes that cannot reliably follow timing instructions. Telling an agent "run `hence heartbeat` every 2 minutes" is fragile — the agent may forget, deprioritize it, or interpret it differently. Passive observation requires no agent cooperation and works with any agent provider. This follows the same principle as the evaluator: don't trust the agent to assess its own state.

**Consequences:**
- **Positive:** Works with all 22+ agent providers without modification.
- **Positive:** Cannot be gamed — an agent cannot falsely report liveness.
- **Negative:** A long API call (agent thinking, waiting for LLM response) produces no PTY output or file changes, which may look like inactivity. Idle timeout must be calibrated to accommodate normal thinking pauses.

---

### ADR-006.3: Supervisor as Plan Writer, Agent as Worktree Writer

**Context:** The current architecture has the spawn process (supervisor) writing claims to the plan on behalf of the agent. REQ-006 formalizes this by giving the supervisor and agent separate identities and distinct write responsibilities.

**Decision:** The supervisor writes to the plan. The agent writes to the worktree. Role separation is for **attribution and auditability**, not access-control enforcement.

**Rationale:** All three roles (supervisor, agent, evaluator) run on the same machine with the same filesystem permissions. Enforcing access-control boundaries would be theatre — the agent process can read the plan file, the supervisor can touch the worktree. The actual threat model is not adversarial agents; these are processes spawned by the user. What matters is knowing **who signed what** when auditing the plan log. The agent should not write plan claims because: (1) it could falsely claim completion, bypassing the evaluator; (2) it could renew its own lease indefinitely, defeating the timeout mechanism; (3) it could interfere with other agents' claims. These are conventions enforced by the supervisor's claim-signing protocol, not filesystem permissions.

**Consequences:**
- **Positive:** Clear attribution — each role's actions are signed with its own Ed25519 key and are independently verifiable.
- **Positive:** Agent commits in the worktree carry the agent's identity (git author), not the supervisor's.
- **Neutral:** Boundaries are convention-based, not enforcement-based. A compromised agent could write to the plan file, but the signature attribution would reveal the discrepancy.
- **Negative:** Agent cannot report progress or status to the plan directly. If needed, a future extension could allow the supervisor to relay agent-reported status (observed via worktree convention files).

---

### ADR-006.4: Retry Claim Must Defeat Prior Stale/Timeout Assertions

**Context:** When a task goes stale (stale-v1 asserted) and is retried (claim-v2 written), both `r-stale-v1-auth` (concluding `(not claimed-auth)`) and `r-cl-chain-v2-...` (concluding `claimed-auth`) are applicable. Without a preference between them, the reasoner has an unresolved conflict and concludes neither `claimed-auth` nor `(not claimed-auth)` — the task becomes permanently ambiguous.

**Decision:** Each retry claim v{N+1} MUST include `(prefer r-cl-chain-v{N+1}-... r-stale-v{N}-{task})` — and also `(prefer ... r-timeout-v{N}-{task})` if the prior failure was a timeout — to ensure the new claim defeats all prior stale/timeout assertions.

**Rationale:** Defeasible logic requires explicit superiority declarations to resolve conflicts. The stale rule for v{N} concludes `(not claimed-{task})` globally, not just for v{N}. A new claim must explicitly declare superiority over the prior stale rule to recover the `claimed-{task}` conclusion. This was verified empirically: without the preference, spindle-rust correctly leaves both conclusions ambiguous.

**Consequences:**
- **Positive:** Retry semantics are sound — a new claim always wins over prior stale/timeout assertions.
- **Positive:** The preference chain is auditable — each retry declares which prior failure it supersedes.
- **Negative:** The claim generation code must track prior stale/timeout rule labels to reference them in preferences. This requires scanning the plan for prior assertions when writing a retry claim.

**Extension — permanent failure:**

`permanently-failed-{task}` is a terminal state enforced at runtime (the spawn command refuses to write further claims). It does NOT participate in the defeasible preference chain — it is a guard that prevents the chain from being extended. See ADR-006.6.

---

### ADR-006.5: Flat Atoms for Plan Facts

**Context:** Plan facts embed the task identifier in the atom name (`failed-auth`, `completed-impl`). This is simple and requires no schema, but prevents variable-based pattern matching across tasks (`(failed ?task)` cannot match `failed-auth`).

**Decision:** Retain flat atoms. Per-dependency ground rules are O(D) where D is the number of dependency edges, which is acceptable for plans with ≤1,000 entries (NFR-006.3). The simplicity of flat atoms outweighs the verbosity cost.

**Consequences:**
- **Positive:** No plan format migration required. Existing REQ-005 plans remain valid.
- **Positive:** Rules are explicit and auditable — each propagation edge is a named rule.
- **Negative:** Failure propagation rules scale linearly with dependency count.
- **Negative:** Universal rules (e.g., "all failures propagate") cannot be expressed in a single rule and require code generation per dependency edge.

**Alternative rejected:** Migrating to structured predicates (`(failed auth)` instead of `failed-auth`) would enable variable matching but requires changes throughout the plan generation pipeline, plan parsing, and `hence status` display logic.

---

### ADR-006.6: Runtime Guard for Retry Limit Enforcement

**Context:** When a task exceeds its maximum retry count, it should be concluded as `permanently-failed-{task}`. Two enforcement mechanisms are possible: (A) A defeasible rule that counts versions and concludes permanent failure. (B) A runtime guard in the spawn command that refuses to write the claim.

**Decision:** Runtime guard (B).

**Rationale:** Spindle's defeasible logic does not support counting or arithmetic over versioned facts. A defeasible rule would need to enumerate all version combinations (`if v1-stale AND v2-stale AND v3-stale then permanently-failed`), which is fragile and version-limit-dependent. A runtime guard is simpler: before writing claim-v{N}, check `N > max_retries + 1`. If exceeded, append `permanently-failed-{task}` instead.

**Consequences:**
- **Positive:** Simple, correct, no spindle feature dependency.
- **Positive:** `permanently-failed` is a plain fact, compatible with existing propagation rule patterns.
- **Negative:** Enforcement is in the CLI, not in the plan's logic. A different client could bypass the guard. Acceptable because the threat model (ADR-006.3) is attribution, not access control.

---

## Test Specifications

### TEST-006.1: Supervisor Identity Distinction

Verify that supervisor lifecycle claims use `supervisor:{id}` category and are distinct from `agent:{id}` claims.

**Scenarios:**
1. Spawn a task → verify the lease claim uses `supervisor:` prefix
2. Verify delegation fact links `supervisor:{id}` to `agent:{id}`
3. Verify `hence whoami` displays supervisor identity
4. Verify remote plan claims carry supervisor's Ed25519 signature

---

### TEST-006.2: Agent Delegation Record

Verify delegation facts are written and queryable.

**Scenarios:**
1. Spawn a task → verify delegation fact in plan
2. Query plan for agent assigned to task → returns correct agent identity
3. Verify delegation is atomic with claim (both appear or neither)

---

### TEST-006.3: Lease Temporal Bounds

Verify leases use temporal bounds and expire correctly.

**Scenarios:**
1. Write a lease with TTL 10 minutes → reason at T+5 → `leased-{task}` is active
2. Same lease → reason at T+15 → `leased-{task}` is filtered out
3. Write a lease with plan metadata TTL override → verify overridden TTL is used
4. Verify expired lease causes task to appear available in task selection

---

### TEST-006.4: Lease Renewal

Verify supervisors renew leases based on activity.

**Scenarios:**
1. Supervisor observes PTY output → verify renewal claim appended with extended end time
2. Supervisor observes no activity → verify no renewal appended
3. Verify renewed lease extends the active window (reason at T+original_TTL → still active)
4. Verify renewal is signed by supervisor's key

---

### TEST-006.5: Passive Activity Monitoring

Verify liveness detection from PTY output and worktree changes.

**Scenarios:**
1. Agent writes to PTY → `last_activity_at` updated
2. Agent modifies a file in worktree → `last_activity_at` updated
3. No activity → `last_activity_at` unchanged
4. Verify monitoring overhead is < 1% CPU at 1-second poll interval

---

### TEST-006.6: Idle Timeout and Stale Assertion

Verify stale assertion on inactivity.

**Scenarios:**
1. Agent stops producing output → after idle timeout → `stale-{task}` asserted in plan
2. Verify stale includes defeasible rule defeating the claim
3. Verify preference rule gives stale priority over claim chain
4. Reason over plan → `claimed-{task}` is NOT concluded
5. Verify task appears available for new claim
6. Verify PTY is killed after stale assertion
7. Verify plan metadata `idle-timeout` override is respected

---

### TEST-006.7: Wall-Clock Timeout

Verify wall-clock timeout kills agent and records timeout.

**Scenarios:**
1. Agent runs for longer than wall-clock timeout → PTY killed → `timeout-{task}` asserted
2. Verify timeout is distinct from stale in plan facts
3. Verify plan metadata `timeout` override is respected

---

### TEST-006.8: Supervisor Event Loop

Verify the supervisor loop handles all events correctly.

**Scenarios:**
1. Agent exits normally → loop breaks, proceeds to evaluation
2. Agent goes idle → stale asserted, PTY killed, loop breaks
3. Agent exceeds wall-clock → timeout asserted, PTY killed, loop breaks
4. Activity observed → lease renewed at 50% TTL remaining
5. No activity → lease NOT renewed
6. Multiple events in same poll cycle → all handled correctly

---

### TEST-006.9: Stale Defeats Claim

Verify defeasible logic correctly handles stale assertions and retry claim preferences.

**Scenarios:**
1. Write claim-v1 → reason → `claimed-{task}` concluded
2. Write stale-v1 → reason → `claimed-{task}` NOT concluded
3. Write claim-v2 after stale-v1 **without** preference over stale-v1 → reason → `claimed-{task}` NOT concluded (ambiguity — both stale and claim rules conflict with no preference)
4. Write claim-v2 after stale-v1 **with** `(prefer r-cl-chain-v2-... r-stale-{task}-v1)` → reason → `claimed-{task}` concluded (new claim wins)
5. Write stale-v2 after claim-v2 → reason → `claimed-{task}` NOT concluded
6. Full cycle: claim-v1 → stale-v1 → claim-v2 (with pref) → stale-v2 → neither `claimed-{task}` nor ambiguity

---

### TEST-006.10: Dependency Failure Propagation

Verify failure propagates through dependency graph, including transitive chains.

**Scenarios:**
1. Task A fails, Task B depends on A → reason → `upstream-blocked-B` concluded
2. Task A fails, B depends on A, C depends on B → A fails → verify both B and C upstream-blocked (transitive) — requires rules that propagate from `upstream-blocked-B` to `upstream-blocked-C`, not only from `failed-A`
3. Task A stale (versioned `stale-v1-A`), B depends on A → `upstream-blocked-B` concluded
4. Task A timeout, B depends on A → `upstream-blocked-B` concluded
5. Task A fails, B and C both depend on A → both upstream-blocked
6. Verify propagation rules include `upstream-blocked-{dep} → upstream-blocked-{downstream}` for each transitive dependency
7. `hence status` displays upstream-blocked tasks with the reason (which dependency failed)

---

### TEST-006.11: Retry Policy

Verify retry limits are enforced.

**Scenarios:**
1. Task fails at v1, retried at v2, succeeds → completed
2. Task fails at v1, v2, v3 (max-retries=2) → `permanently-failed-{task}`
3. Permanently failed task propagates failure to dependents
4. Plan metadata `max-retries` override respected
5. Version counter derived from claim version (no separate state)

---

### TEST-006.12: Merge Step Rename

Verify all references to "merge coordinator" are updated.

**Scenarios:**
1. `src/context/merge.rs` module doc says "Merge step"
2. No occurrence of "merge coordinator" in codebase (case-insensitive search)
3. Merge logic and file lock behaviour unchanged

---

## Implementation Phasing

### Phase 0: PTY Architecture (prerequisite)
0. [ ] Refactor `pty::spawn_agent()` to return PTY handle and child PID to caller, enabling non-blocking monitoring from the supervisor loop (CON-006.3)

### Phase 1: Role Separation and Naming
1. [x] Rename merge coordinator to merge step (REQ-006.12)
2. [ ] Introduce `supervisor:{id}` claim category (REQ-006.1)
3. [ ] Write delegation records in spawn (REQ-006.2)

### Phase 2: Lease and Liveness
4. [ ] Add temporal bounds to task claims (REQ-006.3)
5. [ ] Configure `PrepareOptions` with `reference_time: now` so that spindle's `TemporalFilter` filters expired `(during ...)` facts before reasoning
6. [ ] Implement supervisor event loop (REQ-006.8)
7. [ ] Passive activity monitoring (REQ-006.5)
8. [ ] Lease renewal from supervisor loop (REQ-006.4)

### Phase 3: Timeout and Staleness
9. [ ] Idle timeout detection and stale assertion (REQ-006.6)
10. [ ] Wall-clock timeout (REQ-006.7)
11. [ ] Stale defeats claim via defeasible logic (REQ-006.9)

### Phase 4: Failure Propagation and Retry
12. [ ] Retry claim must include preference over prior stale/timeout (ADR-006.4) — claim generation must emit `(prefer r-cl-chain-v{N+1}-... r-stale-v{N}-{task})` for retry claims
13. [ ] Implement `generate_propagation_rules()` — function does not exist and must be written; must be called during claim writing with task dependency graph
14. [ ] Add transitive propagation rules — rules must trigger on both `failed-{task}` and `upstream-blocked-{task}` for transitivity
15. [ ] Retry policy enforcement (REQ-006.11) — add `max_retries` field to `TaskMeta`, parse from plan metadata in `extract_task_meta()`, add version validation before claim, and `permanently-failed-{task}` generation
16. [ ] Evaluator result claims — evaluator computes results but never appends signed `(claims evaluator:{id} ...)` to plan
17. [ ] `hence status` integration — display upstream-blocked, retry count, and supervision state

---

## User Guide

This section provides practical guidance for operators using the supervision features.

### Quick Start

Supervision is automatic — `hence agent spawn` runs the supervisor loop by default. No additional flags are required for default behaviour (30-minute lease, 5-minute idle timeout, 60-minute wall-clock timeout, 2 retries).

```bash
# Basic spawn with default supervision
hence agent spawn plan.spl --agent claude

# Custom timeouts for a long-running task
hence agent spawn plan.spl --agent claude --idle-timeout PT10M --timeout PT2H

# Watch with supervision (each spawned agent gets its own supervisor)
hence agent watch plan.spl --spawn --agent claude
```

### Per-Task Configuration via Plan Metadata

Plan metadata takes precedence over CLI flags. Use this for tasks with known special requirements:

```lisp
;; A heavy refactoring task that needs more time
(meta task (id "heavy-refactor")
  (timeout "PT2H")         ;; 2 hours wall-clock
  (idle-timeout "PT10M")   ;; 10 minutes idle (LLM thinking pauses)
  (max-retries 3))         ;; 4 total attempts

;; A quick lint fix that should fail fast
(meta task (id "fix-lint")
  (timeout "PT10M")
  (idle-timeout "PT2M")
  (max-retries 0))         ;; No retries — 1 attempt only
```

### When to Use Which Timeout

| Scenario | Relevant Timeout | Guidance |
|----------|-----------------|----------|
| Agent is stuck waiting for input | **Idle timeout** | Detects no PTY output or file changes. Default 5 min is usually sufficient. |
| Agent is producing output but off-task | **Wall-clock timeout** | Catches endless refactoring or rabbit-hole exploration. Default 60 min. |
| Agent hits a transient API error | **Max retries** | The task will be retried with a fresh agent. Default 2 retries. |
| Supervisor crashes mid-task | **Lease TTL** | The lease expires naturally via temporal filtering. Default 30 min. |

**Calibrating idle timeout:** LLM agents may have long thinking pauses (waiting for API responses, processing large files). If you see false stale assertions, increase the idle timeout. A value of 10 minutes (`PT10M`) works well for complex tasks.

### Interpreting Status Output

```bash
$ hence plan status plan.spl
Task supervision:
  auth -> done (confidence: 0.85)
  impl -> in-progress (attempt 2/3, stale: v1, lease active, delegated to agent:e5f6)
  api  -> upstream-blocked (blocked by: impl [stale-v1])
  deploy -> backlog
```

| Field | Meaning |
|-------|---------|
| `attempt 2/3` | Second attempt out of 3 allowed (max-retries=2) |
| `stale: v1` | First attempt went stale (idle timeout) |
| `lease active` | Current lease is within temporal bounds |
| `delegated to agent:e5f6` | Agent identity working the task |
| `confidence: 0.85` | Evaluator's quality assessment (0.0–1.0) |
| `blocked by: impl [stale-v1]` | Upstream dependency `impl` is blocking due to stale v1 |

### Troubleshooting

**"My task is stuck as claimed but the agent exited"**
The supervisor may have crashed before asserting stale or completing evaluation. The lease will expire after the TTL (default 30 min). To check: `hence plan status plan.spl --at <future-time>` to see what the plan looks like after the lease expires.

**"Task keeps going stale"**
The idle timeout may be too short for the task. Increase it via plan metadata: `(meta task (id "X") (idle-timeout "PT10M"))`. Common with tasks that involve long LLM thinking pauses or large file processing.

**"Task is upstream-blocked but the dependency looks fine"**
Check for versioned stale/timeout assertions on the dependency: `hence query explain upstream-blocked-{task} plan.spl`. A prior stale assertion on the dependency may still be active if no successful retry has occurred.

**"Task is permanently failed"**
The task exhausted all retry attempts. Check the plan for `permanently-failed-{task}` and review the evaluator results for each attempt. Consider increasing `max-retries` in the task metadata if the failures are transient.

---

**END OF SPECIFICATION**
