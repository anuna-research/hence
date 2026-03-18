# SPEC-019: Epistemic Vocabulary for Agent Coordination

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-019 |
| **Title** | Epistemic Vocabulary for Agent Coordination |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-18 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) + `spindle-rust` (engine) |
| **Depends on** | spindle-rust trust module (`crates/spindle-core/src/trust.rs`), modal operators (`crates/spindle-core/src/mode.rs`) |
| **Motivated by** | SPEC-017/REQ-017-A (autonomous learning: System M telemetry), SPEC-018/OBS-018-A (thought partners: agent knowledge-state modelling) |

---

## 1. Problem Statement

Agents coordinated by Hence report **what happened** — task claimed, task blocked, task complete — but not **how certain they are** about what they observed, decided, or produced. Plans route tasks based on availability and capability, but cannot express or reason about an agent's confidence, knowledge gaps, or surprise at unexpected findings.

Two independent research analyses (SPEC-017, SPEC-018) converge on the same gap: Hence needs a structured way for agents to report epistemic state, and for plans to condition on it.

### 1.1 What Exists Today

spindle-rust already provides substantial infrastructure:

| Capability | Mechanism | SPL Syntax |
|------------|-----------|------------|
| Source attribution | Claims blocks | `(claims agent:alice ...)` |
| Trust weighting | Per-source trust values | `(trusts agent:alice 0.9)` |
| Trust propagation | Weakest-link through derivation chains | Automatic in pipeline |
| Time decay | Exponential, linear, step-function | `(decays agent:sensor exponential 3600.0)` |
| Decision thresholds | Named threshold levels | `(threshold actionable 0.7)` |
| Partial defeat | Diminishment — defeaters reduce but don't eliminate | Automatic in pipeline |
| Modal operators | Deontic: `[O]`, `[P]`, `[F]`; custom: `Mode::new("K")` | Rust/WASM API only — **no SPL syntax** |
| Explanation | Natural language trust derivation traces | `TrustExplanation::to_natural_language()` |

### 1.2 What Is Missing

| Gap | Description |
|-----|-------------|
| **No epistemic naming convention** | Agents can assert anything, but there is no standard vocabulary for confidence, uncertainty, knowledge, novelty. Plans cannot portably condition on these signals without ad-hoc atom naming. |
| **No epistemic modal operators in SPL** | Custom modes exist in the Rust API (`Mode::new("K")`), but SPL has no syntax for them. Plans cannot express `[K]agent-knows-X` or `[B]agent-believes-Y`. |
| **No CLI support for modals** | `hence plan status --trust` outputs trust-weighted conclusions but cannot display or filter by modal operators. |
| **No capacity convention** | No standard way to express agent workload or resource constraints as plan-visible signals. |
| **No compositional epistemic predicates** | "Agent is confident about task X" requires a separate atom per agent-task pair. No pattern compresses this. |

### 1.3 Design Constraints

1. **Convention-first**: The SPL engine is general-purpose. Epistemic features should be conventions layered on existing primitives wherever possible, not new engine constructs. New engine work is justified only where conventions are unworkable (ADR-018-A precedent).
2. **Backward-compatible**: Existing plans must remain valid. All additions are opt-in.
3. **LLM-agent ergonomic**: LLM agents are the primary consumer. The vocabulary must be documented in `hence llm spl` so agents adopt it automatically.
4. **Human-readable**: Human plan authors must be able to read and write epistemic predicates without learning a new sublanguage.

---

## 2. User Profiles

### 2.1 LLM Agent Executing a Plan

```
Role: Autonomous LLM agent (Claude, GPT, etc.) executing tasks in a Hence plan
Goals: Complete assigned tasks; report findings accurately; signal when uncertain
Constraints: Operates via CLI; follows `hence llm spl` reference; limited to text I/O
Daily workflow:
  1. `hence task next plan.spl` — find assigned work
  2. Claim task, execute it
  3. Assert findings via `hence task assert`
  4. Complete or block task
```

**Key need**: A documented convention for *what* to assert when uncertain, so the agent doesn't invent ad-hoc atom names that no rule in the plan will match.

### 2.2 Human Plan Author

```
Role: Engineer or coordinator writing Hence plans for mixed human/LLM teams
Goals: Write plans that route tasks intelligently based on agent capability and confidence
Constraints: Familiar with SPL basics; may not know trust module details
Daily workflow:
  1. Write plan with tasks, agents, assignment rules
  2. Run `hence plan validate` to check correctness
  3. Observe execution via `hence plan board`
  4. Adjust plan based on outcomes
```

**Key need**: Standard epistemic predicates to use in rule preconditions, with clear semantics documented alongside existing patterns.

### 2.3 Plan Debugger

```
Role: Agent or human diagnosing unexpected plan behaviour
Goals: Understand why a task was assigned to a particular agent, or why an escalation did/didn't fire
Constraints: Uses `explain`, `why-not`, `require` queries
Daily workflow:
  1. Observe unexpected assignment or stalled task
  2. `hence query explain` or `hence query why-not` to trace reasoning
  3. Identify missing epistemic signal or trust threshold issue
```

**Key need**: Epistemic predicates must appear in explanation output with human-readable descriptions.

---

## 3. Requirements

### REQ-019-001: Epistemic Predicate Naming Convention

The system SHALL define a standard naming convention for epistemic predicates that agents use to report their internal state.

**Convention**:

| Signal | Predicate Pattern | Values | Semantics |
|--------|-------------------|--------|-----------|
| Confidence | `confidence-TASK-LEVEL` | `high`, `medium`, `low` | Agent's self-assessed certainty about task output quality |
| Knowledge | `knows-AGENT-DOMAIN` | boolean (present = true) | Agent declares familiarity with a domain or concept |
| Uncertainty | `uncertain-TASK` | boolean (present = true) | Agent flags a task where it cannot confidently assess quality |
| Novelty | `novel-finding-TASK` | boolean (present = true) | Agent encountered something unexpected during task execution |
| Blocked-reason | `needs-review-TASK` | boolean (present = true) | Agent completed work but wants human/senior review |
| Capacity | `at-capacity-AGENT` | boolean (present = true) | Agent has reached its concurrent task limit |

**Rationale**: SPL atoms are flat strings. The convention uses hyphenated compound names that are self-documenting, grep-friendly, and match existing SPL conventions (`ready-TASK`, `assign-to-TASK-AGENT`). Categorical values (high/medium/low) are encoded in the atom name rather than as a separate value, consistent with how SPL encodes all state.

**Acceptance criteria**:
- Convention is documented in `hence llm spl` output
- Convention is documented in SPL authoring guide
- All predicate patterns are valid SPL atoms (no special characters, no spaces)
- Existing plans without epistemic predicates remain valid and unchanged

Trace:
- TEST-019-001
- SPEC-017/REQ-017-A
- SPEC-018/REQ-018-A

---

### REQ-019-002: Epistemic Assertion via Claims

The system SHALL support agents asserting epistemic predicates through the existing `claims` block mechanism, preserving source attribution.

**Interaction pattern**:

```bash
# Agent asserts confidence during task execution
hence task assert '(claims agent:alice (given confidence-REVIEW-low))' plan.spl --agent alice

# Agent asserts domain knowledge
hence task assert '(claims agent:bob (given knows-bob-auth))' plan.spl --agent bob

# Agent flags unexpected finding
hence task assert '(claims agent:alice (given novel-finding-DATASYNC))' plan.spl --agent alice
```

**Rationale**: `claims` blocks already provide source attribution, timestamp metadata, and trust-weighted propagation. Epistemic assertions through `claims` automatically inherit the trust machinery — a low-trust agent's confidence claim carries less weight than a high-trust agent's.

**Acceptance criteria**:
- `hence task assert` accepts `(claims ...)` blocks containing epistemic predicates
- Source attribution is preserved in the plan state
- Trust weighting applies to epistemic assertions identically to any other claim
- `hence query explain` traces epistemic predicates through their source

Trace:
- TEST-019-002
- CON-019-001

---

### REQ-019-003: Epistemic-Conditioned Assignment Rules

Plan authors SHALL be able to write assignment and readiness rules that condition on epistemic predicates using standard SPL rule syntax.

**Example patterns**:

```spl
;; ── Confidence-based escalation ──────────────────────────
;; If agent reports low confidence on a task, escalate to senior
(rule r-escalate-low-confidence
  (confidence-REVIEW-low)
  (agent-senior-available)
  =>
  (assign-to-REVIEW-senior))

(rule r-default-assign-review
  (ready-REVIEW)
  (agent-junior-available)
  =>
  (assign-to-REVIEW-junior))

;; Escalation beats default
(sup r-escalate-low-confidence r-default-assign-review)

;; ── Knowledge-gated assignment ───────────────────────────
;; Only assign auth tasks to agents who declare auth knowledge
(rule r-assign-auth
  (ready-AUTHFIX)
  (agent-alice-available)
  (knows-alice-auth)
  =>
  (assign-to-AUTHFIX-alice))

;; ── Novelty-triggered investigation ──────────────────────
;; If agent found something novel, spawn a review task
(rule r-novel-triggers-review
  (novel-finding-DATASYNC)
  (task-DATASYNC-REVIEW)
  =>
  (ready-DATASYNC-REVIEW))

;; ── Capacity-aware assignment ────────────────────────────
;; Don't assign to agents at capacity
(rule r-assign-if-available
  (ready-DEPLOY)
  (agent-bob-available)
  ~(at-capacity-bob)
  =>
  (assign-to-DEPLOY-bob))
```

**Rationale**: No new rule syntax is required. Epistemic predicates are standard atoms that participate in defeasible reasoning, superiority, and negation-as-failure identically to any other predicate. The value is in the documented patterns, not in engine changes.

**Acceptance criteria**:
- All example patterns above are valid SPL and produce correct derivations
- Epistemic predicates participate in superiority relations, defeat, and negation-as-failure
- `hence query why-not` correctly diagnoses missing epistemic preconditions
- `hence query require` correctly identifies epistemic predicates as satisfying conditions

Trace:
- TEST-019-003

---

### REQ-019-004: Trust-Weighted Epistemic Signals

The system SHALL enable plan authors to weight epistemic assertions by source trust, so that confidence reports from high-trust agents carry more influence than those from low-trust agents.

**Interaction**:

```spl
;; Trust configuration
(trusts agent:senior 0.95)
(trusts agent:junior 0.5)
(threshold reliable-signal 0.7)

;; Both agents claim confidence on the same task
(claims agent:senior
  (given confidence-REVIEW-high))

(claims agent:junior
  (given confidence-REVIEW-low))

;; Plan rules can condition on trust-weighted conclusions
;; Senior's claim passes the 'reliable-signal' threshold; junior's does not
```

**Rationale**: This is already fully implemented in spindle-rust's trust module. The requirement is to document the interaction between epistemic conventions and trust weighting, and to ensure `hence plan status --trust` displays epistemic conclusions with their trust degrees.

**Acceptance criteria**:
- Epistemic predicates asserted via `claims` are trust-weighted through the standard pipeline
- `hence plan status --trust` displays trust degrees for epistemic conclusions
- Weakest-link propagation applies: a rule deriving `assign-to-REVIEW-senior` from `confidence-REVIEW-low` inherits the trust of the confidence claim
- Conflicting epistemic claims from differently-trusted sources resolve via standard defeat/superiority

Trace:
- TEST-019-004

---

### REQ-019-005: Epistemic Decay

The system SHALL support time-based decay of epistemic assertions, so that stale confidence reports and knowledge claims lose influence over time.

**Interaction**:

```spl
;; Agent confidence decays with a 2-hour half-life
(decays agent:sensor exponential 7200.0)

;; Agent knowledge claims expire after 24 hours (step function)
(decays agent:contractor step 86400.0)
```

**Rationale**: Already implemented in spindle-rust. Epistemic assertions are claims; claims support decay. The requirement is to document decay as an epistemic pattern and provide guidance on appropriate decay models for different signal types.

**Guidance**:

| Signal Type | Recommended Decay | Rationale |
|-------------|-------------------|-----------|
| Confidence (per-task) | Exponential, half-life 1–4 hours | Confidence in task output degrades as context drifts |
| Knowledge (domain) | Step function, 7–30 days | Domain knowledge is either current or stale; gradual decay is misleading |
| Novelty | Step function, 1–24 hours | Novel findings are actionable briefly; after review, the finding is absorbed |
| Capacity | No decay (manually asserted/retracted) | Capacity is a current state, not a decaying signal |

**Acceptance criteria**:
- Decay models apply to epistemic predicates asserted via `claims`
- `hence plan status --trust --at TIME` correctly shows decayed epistemic assertions at a past or future time
- Decay guidance is documented in SPL authoring guide

Trace:
- TEST-019-005

---

### REQ-019-006: LLM Reference Integration

The `hence llm spl` output SHALL include the epistemic vocabulary convention, with a complete annotated example showing confidence-based escalation, knowledge-gated assignment, and trust-weighted epistemic signals.

**Location**: Added as a new section "Epistemic Vocabulary" in the LLM reference, after the existing Plan Pattern Example and before Comments.

**Content requirements**:
- Predicate naming table (from REQ-019-001)
- Assertion syntax examples using `hence task assert` with `claims` blocks
- Rule pattern examples (escalation, knowledge-gating, novelty-triggered review, capacity-aware assignment)
- Trust + decay interaction example
- Guidance on when to assert each signal type

**Rationale**: LLM agents are the primary consumers of the epistemic vocabulary. If it is not in `hence llm spl`, agents will not use it. This is the single highest-leverage deliverable in the spec.

**Acceptance criteria**:
- `hence llm spl` output includes the epistemic vocabulary section
- An LLM agent given only the `hence llm spl` output can correctly write plans with epistemic predicates and assert epistemic state during execution
- The section is self-contained (does not require reading external documentation)

Trace:
- TEST-019-006

---

### REQ-019-007: Validate Epistemic Consistency

`hence plan validate` SHALL warn when a plan contains epistemic-conditioned rules but no agent is configured to produce the required epistemic predicates.

**Example**: A plan has `(rule r-escalate (confidence-REVIEW-low) => (assign-to-REVIEW-senior))` but no `claims` block or `given` declares `confidence-REVIEW-low`, and no task description instructs agents to assert confidence. This is a likely authoring error — the escalation rule will never fire.

**Behaviour**:
- **Warning** (not error): "Rule `r-escalate` depends on epistemic predicate `confidence-REVIEW-low` which has no source declaration. Consider adding guidance in task metadata or a `(given ...)` default."
- Only triggers for predicates matching the epistemic naming convention (REQ-019-001)
- Suppressed if the predicate appears in any `claims` block, `given`, or task assertion

**Rationale**: Epistemic predicates are useless if never asserted. A dangling epistemic precondition is the most common authoring error this vocabulary introduces. Catching it at validation time prevents silent failures during execution.

**Acceptance criteria**:
- `hence plan validate` produces a warning for unreachable epistemic predicates
- Warning includes the rule label and the missing predicate
- Warning does not fire when the predicate has a source (claims, given, or expected via task assert)
- `--strict` mode elevates the warning to an error
- No false positives for non-epistemic predicates

Trace:
- TEST-019-007

---

## 4. Non-Functional Requirements

### NFR-019-001: Zero Engine Changes for Core Convention

The epistemic naming convention (REQ-019-001), assertion pattern (REQ-019-002), and rule conditioning (REQ-019-003) SHALL NOT require any changes to the spindle-rust reasoning engine, parser, or pipeline.

**Metric**: Zero lines changed in `spindle-core` or `spindle-parser` for these three requirements.

**Rationale**: The convention-first design constraint (Section 1.3) requires that the epistemic vocabulary works on existing infrastructure. Engine changes are reserved for features that cannot be achieved through convention alone (REQ-019-007 validation is the exception — it requires parser-level pattern recognition).

Trace:
- TEST-019-008

### NFR-019-002: Backward Compatibility

All existing plans SHALL produce identical reasoning results after the epistemic vocabulary is added.

**Metric**: The full Hence test suite passes without modification. No existing plan file requires changes.

Trace:
- TEST-019-009

---

## 5. Architecture Decisions

### ADR-019-A: Flat Atoms Over Modal Operators for Epistemic State

**Context**: spindle-rust supports custom modal operators via `Mode::new("K")` in the Rust API. An alternative design would express epistemic state as modal literals: `[K]alice-auth` (alice knows auth), `[B]confidence-REVIEW-high` (believed confident). This is more formally correct from an epistemic logic perspective.

**Decision**: Use flat atoms (`knows-alice-auth`, `confidence-REVIEW-high`) rather than modal operators for the epistemic vocabulary.

**Rationale**:
1. **No SPL syntax for custom modals**: Modal operators are Rust/WASM API only. Adding SPL modal syntax is a significant parser change that should be justified on its own merits, not pulled in as a dependency of the epistemic vocabulary.
2. **CLI transparency**: Flat atoms appear in `hence plan board`, `hence plan status`, `hence query explain` without any rendering changes. Modal literals would require new display logic in every output command.
3. **LLM ergonomics**: LLM agents process flat atoms more reliably than nested modal expressions. `confidence-REVIEW-low` is unambiguous; `[B]confidence(REVIEW, low)` introduces parsing complexity.
4. **Sufficient expressiveness**: The coordination use cases identified in SPEC-017 and SPEC-018 do not require modal reasoning (e.g., nested beliefs, common knowledge, public announcement). They require signal routing — "if agent says X, do Y" — which flat atoms handle.

**Trade-off**: Flat atoms cannot express epistemic nesting ("Alice believes Bob knows X") or modal interactions (knowledge implies belief). If future requirements demand these, a modal extension (tracked as a separate spec) would be warranted. This decision does not preclude that path.

**Consequences**:
- No engine changes for core epistemic features
- No parser changes for core epistemic features
- Vocabulary is immediately usable in current Hence
- Formal epistemic reasoning (KD45, S5) is out of scope

### ADR-019-B: Categorical Levels Over Continuous Values

**Context**: Confidence could be expressed as a continuous value (0.0–1.0) via the trust system, or as categorical levels (high/medium/low) via named atoms.

**Decision**: Use categorical levels encoded in atom names. Trust values provide the continuous weighting layer underneath.

**Rationale**:
1. **Rule authoring**: `(confidence-REVIEW-low)` is a clear precondition. `(confidence-REVIEW 0.37)` requires numeric comparison, which SPL does not support in rule bodies.
2. **Two-layer model**: The categorical level is the *agent's self-report* (what the agent thinks). The trust value is the *system's assessment of that report* (how much to believe the agent). These are orthogonal. An untrusted agent claiming `confidence-REVIEW-high` gets trust-discounted; a trusted agent claiming `confidence-REVIEW-low` is taken seriously. Conflating the two into a single number loses this distinction.
3. **Simplicity**: Three levels (high/medium/low) cover the coordination use cases. Finer granularity is false precision for task routing.

**Trade-off**: Three levels may be too coarse for some domains. Plan authors can extend with additional levels (`very-high`, `negligible`) at the cost of more rule permutations.

### ADR-019-C: Validation Warning Requires Pattern Recognition

**Context**: REQ-019-007 asks `plan validate` to warn about dangling epistemic predicates. This requires the validator to recognise which atoms are epistemic (match the naming convention) versus ordinary predicates.

**Decision**: Implement pattern-matching in `plan validate` (in `main.rkt` for the Racket CLI) that checks atoms against the epistemic naming prefixes: `confidence-`, `knows-`, `uncertain-`, `novel-finding-`, `needs-review-`, `at-capacity-`.

**Rationale**: The alternative — requiring authors to explicitly declare epistemic predicates — adds ceremony without benefit. The naming convention is already structured enough for reliable pattern matching. False positives are unlikely given the specific prefixes.

**Consequences**:
- Requires a change to `cmd-validate` in `main.rkt`
- The prefix list must be maintained if new epistemic predicates are added
- Pattern matching is a heuristic — creative naming could cause false positives (mitigated by the specificity of the prefixes)

---

## 6. Contract Specifications

### CON-019-001: Epistemic Assertion via `task assert`

**Endpoint**: `hence task assert <spl> <file> --agent <name> [--task TASK]`

**Pre-conditions**:
- `<spl>` is a valid SPL fragment containing a `(claims ...)` block or `(given ...)` fact
- If `(claims ...)`, the source identifier matches `--agent` or the agent's registered identity
- `<file>` is a valid, existing plan file

**Post-conditions**:
- Epistemic predicate is added to the plan's fact base
- Source attribution is preserved (if via `claims`)
- Timestamp metadata is recorded
- Subsequent `hence plan status --trust` reflects the new assertion with trust weighting

**Error model**:
- Invalid SPL syntax → error with parse location
- Agent identity mismatch (claims source ≠ --agent) → warning (not error — agents may assert on behalf of others if the plan permits)
- File not found → error

Implements:
- REQ-019-002

Verified by:
- TEST-019-002

---

## 7. Test Specifications

### TEST-019-001: Epistemic Predicate Naming Validity

**Verifies**: REQ-019-001

**Scenario**: All predicate patterns from the naming convention are syntactically valid SPL atoms.

```
Given: A plan containing each epistemic predicate pattern as a (given ...) fact
When:  `hence plan validate plan.spl` is run
Then:  No parse errors or validation errors
And:   All predicates appear in `hence plan status` output
```

**Test cases**:
- `(given confidence-REVIEW-high)` — valid
- `(given confidence-REVIEW-medium)` — valid
- `(given confidence-REVIEW-low)` — valid
- `(given knows-alice-auth)` — valid
- `(given uncertain-DEPLOY)` — valid
- `(given novel-finding-DATASYNC)` — valid
- `(given needs-review-AUTHFIX)` — valid
- `(given at-capacity-bob)` — valid

---

### TEST-019-002: Claims-Based Epistemic Assertion

**Verifies**: REQ-019-002, CON-019-001

**Scenario**: Agent asserts epistemic state via claims block and it propagates through trust.

```
Given: A plan with:
  (trusts agent:alice 0.9)
  (threshold reliable 0.7)
When:  Agent runs: hence task assert '(claims agent:alice (given confidence-REVIEW-low))' plan.spl --agent alice
Then:  `hence plan status --trust` shows confidence-REVIEW-low with trust degree 0.9
And:   `hence query explain confidence-REVIEW-low plan.spl` shows source: agent:alice
And:   The conclusion is above the 'reliable' threshold
```

---

### TEST-019-003: Epistemic-Conditioned Escalation Rule

**Verifies**: REQ-019-003

**Scenario**: Low confidence triggers escalation to senior agent via superiority.

```
Given: A plan with:
  (given task-REVIEW)
  (given agent-junior-available)
  (given agent-senior-available)

  (rule r-default (ready-REVIEW) (agent-junior-available) => (assign-to-REVIEW-junior))
  (rule r-escalate (confidence-REVIEW-low) (agent-senior-available) => (assign-to-REVIEW-senior))
  (sup r-escalate r-default)

  ;; Initially no confidence assertion
When:  `hence task next plan.spl --agent junior` is run
Then:  Task REVIEW is assigned to junior (default rule fires, escalation precondition unmet)

When:  Agent asserts: (given confidence-REVIEW-low)
And:   `hence task next plan.spl --agent senior` is run
Then:  Task REVIEW is assigned to senior (escalation rule fires and defeats default)

When:  `hence query why-not assign-to-REVIEW-junior plan.spl` is run
Then:  Output shows r-default is defeated by r-escalate via superiority
```

---

### TEST-019-004: Trust-Weighted Conflicting Epistemic Claims

**Verifies**: REQ-019-004

**Scenario**: Two agents make conflicting confidence claims; trust weighting resolves.

```
Given: A plan with:
  (trusts agent:senior 0.95)
  (trusts agent:junior 0.4)
  (threshold reliable 0.7)

  (claims agent:senior (given confidence-REVIEW-high))
  (claims agent:junior (given confidence-REVIEW-low))

When:  `hence plan status --trust plan.spl` is run
Then:  confidence-REVIEW-high has trust degree 0.95 (above reliable threshold)
And:   confidence-REVIEW-low has trust degree 0.4 (below reliable threshold)
```

---

### TEST-019-005: Epistemic Decay Over Time

**Verifies**: REQ-019-005

**Scenario**: Confidence claim decays exponentially.

```
Given: A plan with:
  (trusts agent:sensor 0.9)
  (decays agent:sensor exponential 3600.0)
  (threshold actionable 0.5)

  (claims agent:sensor :at "2026-03-18T10:00:00Z"
    (given confidence-READING-high))

When:  `hence plan status --trust --at "2026-03-18T10:00:00Z" plan.spl` is run
Then:  confidence-READING-high has trust degree 0.9 (fresh, above actionable)

When:  `hence plan status --trust --at "2026-03-18T11:00:00Z" plan.spl` is run
Then:  confidence-READING-high has trust degree ~0.45 (1 half-life, below actionable)

When:  `hence plan status --trust --at "2026-03-18T12:00:00Z" plan.spl` is run
Then:  confidence-READING-high has trust degree ~0.225 (2 half-lives, well below actionable)
```

---

### TEST-019-006: LLM Reference Contains Epistemic Section

**Verifies**: REQ-019-006

**Scenario**: `hence llm spl` output includes epistemic vocabulary documentation.

```
When:  `hence llm spl` is run
Then:  Output contains a section titled "Epistemic Vocabulary" (or equivalent)
And:   Section contains the predicate naming table
And:   Section contains at least one complete plan example with epistemic rules
And:   Section contains `hence task assert` examples with claims blocks
```

---

### TEST-019-007: Validation Warns on Dangling Epistemic Predicates

**Verifies**: REQ-019-007

**Scenario**: Plan has epistemic rules but no source for the epistemic predicates.

```
Given: A plan with:
  (rule r-escalate (confidence-REVIEW-low) => (assign-to-REVIEW-senior))
  ;; No (given confidence-REVIEW-low) and no claims block

When:  `hence plan validate plan.spl` is run
Then:  Output contains warning mentioning r-escalate and confidence-REVIEW-low

Given: The same plan with added: (given confidence-REVIEW-low)
When:  `hence plan validate plan.spl` is run
Then:  No warning about confidence-REVIEW-low
```

---

### TEST-019-008: No Engine Changes for Convention Requirements

**Verifies**: NFR-019-001

**Scenario**: spindle-rust codebase is unchanged.

```
Given: The git state of spindle-rust before SPEC-019 implementation
When:  REQ-019-001, REQ-019-002, REQ-019-003 are implemented
Then:  `git diff` in spindle-rust shows zero changes in crates/spindle-core/ and crates/spindle-parser/
```

---

### TEST-019-009: Full Backward Compatibility

**Verifies**: NFR-019-002

**Scenario**: Existing test suite passes unchanged.

```
Given: The existing Hence test suite
When:  All SPEC-019 changes are applied
Then:  All existing tests pass without modification
And:   All existing plan files produce identical reasoning results
```

---

## 8. Implementation Strategy

### Phase 1: Convention + Documentation (REQ-019-001, REQ-019-003, REQ-019-006)

**Scope**: Documentation only. Zero code changes.

**Deliverables**:
1. Add "Epistemic Vocabulary" section to `hence llm spl` output in `cmd-llm-spl` (`main.rkt`)
2. Update the Plan Pattern Example in `hence llm spl` to include one epistemic rule
3. Document epistemic assertion patterns in the SPL authoring guide

**Verification**: TEST-019-001, TEST-019-003, TEST-019-006

**Rationale**: The highest-leverage deliverable. Once in `hence llm spl`, every LLM agent sees the vocabulary. Plans can immediately use epistemic predicates. Trust weighting and decay work automatically via existing infrastructure.

### Phase 2: Assertion Integration (REQ-019-002, REQ-019-004, REQ-019-005)

**Scope**: Verify and document that `hence task assert` correctly handles claims-based epistemic assertions with trust and decay. May require minor CLI adjustments if `task assert` does not currently pass through `claims` blocks correctly.

**Deliverables**:
1. Integration tests for epistemic claims through `task assert`
2. Verify `--trust` output renders epistemic conclusions
3. Document decay guidance per signal type

**Verification**: TEST-019-002, TEST-019-004, TEST-019-005

### Phase 3: Validation Enhancement (REQ-019-007)

**Scope**: Add epistemic predicate pattern recognition to `cmd-validate`.

**Deliverables**:
1. Pattern matcher for epistemic prefixes in `cmd-validate` (`main.rkt`)
2. Warning generation for unreachable epistemic predicates
3. `--strict` escalation to error

**Verification**: TEST-019-007

---

## 9. Relationship to Existing Specs

| Spec | Relationship |
|------|-------------|
| **SPEC-017** (autonomous learning) | REQ-017-A is fully subsumed by this spec. REQ-017-E (agent reputation) builds on the epistemic vocabulary as a future extension. |
| **SPEC-018** (thought partners) | REQ-018-A (knowledge-state predicates) is subsumed by `knows-AGENT-DOMAIN`. REQ-018-B (capacity) is subsumed by `at-capacity-AGENT`. |
| **SPEC-012** (plan decompose) | Decomposed subtasks can inherit parent task epistemic state — a subtask spawned from a low-confidence parent should carry that signal. |
| **SPEC-014** (discovery plans) | Epistemic signals enable discovery plans to branch based on agent certainty — "if confident, proceed; if uncertain, investigate further." |
| **spindle-rust trust module** | Provides the engine infrastructure. This spec layers conventions on top. No engine changes required for Phase 1–2. |

---

## 10. Open Questions

1. **Should `confidence` have a fourth level?** Some domains need `none` (agent cannot assess quality at all) distinct from `low` (agent assessed quality and found it lacking). Adding `confidence-TASK-none` is trivially backward-compatible.

2. **Composite epistemic state**: Should there be a pattern for "agent is confident about sub-aspect X but uncertain about sub-aspect Y of the same task"? Current convention requires separate predicates per sub-aspect. This may be verbose for complex tasks.

3. **Epistemic retraction**: When an agent revises its confidence (initially low, then high after more investigation), should it retract the old assertion? SPL does not support retraction of givens. The workaround is superiority: a later confidence-high rule defeats an earlier confidence-low rule. This should be documented as the standard pattern.

4. **Cross-plan epistemic state**: If an agent builds confidence in one plan, can that carry to another? Currently, each plan is isolated. This connects to SPEC-017's REQ-017-D (execution telemetry across plans).

---

**END OF SPEC**
