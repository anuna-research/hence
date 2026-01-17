# REQ-001: Process Mining for Defeasible Logic Rule Learning

## Overview

Mine structural patterns from DFL execution traces, producing a skeleton that LLM agents use to generate complete protocols.

**Implementation Target:** `spindle-racket` (DFL learning module)
**Integration Target:** `hence` (trace extraction, CLI)

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| Event Log Data Structures | **DONE** | `spindle-racket/src/mining/event-log.rkt` |
| Footprint Matrix | **DONE** | `spindle-racket/src/mining/footprint.rkt` |
| Alpha Algorithm | **DONE** | `spindle-racket/src/mining/alpha.rkt` |
| Conflict Detection | **DONE** | `spindle-racket/src/mining/conflicts.rkt` |
| DFL Conversion | **DONE** | `spindle-racket/src/mining/dfl-convert.rkt` |
| Mining Result & Serialization | **DONE** | `spindle-racket/src/mining/result.rkt` |
| Main API (`mine-rules`) | **DONE** | `spindle-racket/src/mining/main.rkt` |
| Variable Generalization | PARTIAL | `spindle-racket/src/mining/main.rkt` (placeholder) |
| Hence CLI Integration | PENDING | `hence` |
| Trace Extraction from DFL | PENDING | `hence` |

---

## Module Structure

```
spindle-racket/src/mining/
├── main.rkt           # Public API - exports mine-rules and all submodules
├── event-log.rkt      # Event, Case, EventLog data structures + JSON/XES parsing
├── footprint.rkt      # Footprint matrix construction and queries
├── alpha.rkt          # Alpha algorithm, Petri net structures
├── conflicts.rkt      # Conflict detection (XOR-choice, mutex)
├── dfl-convert.rkt    # Petri net to DFL conversion, learned-rule struct
└── result.rkt         # MiningResult struct, JSON/DFL serialization
```

**Usage:**
```racket
(require spindle-racket/src/mining)

;; Parse event log from JSON
(define log (json->event-log json-string))

;; Mine rules with default thresholds
(define result (mine-rules log))

;; Or with custom thresholds
(define result (mine-rules log
                            #:min-support 5
                            #:min-confidence 0.8))

;; Get results
(mining-result-rules result)         ; learned rules
(mining-result-conflicts result)     ; detected conflicts
(mining-result-choice-points result) ; choice points with frequencies

;; Serialize
(mining-result->json result)  ; JSON string
(mining-result->dfl result)   ; DFL format string
```

---

## Conceptual Model

```
┌─────────────────────┐
│ Plan Traces         │  ← issues/*.dfl (observed behavior)
│ - timestamped facts │
│ - agent actions     │
└──────────┬──────────┘
           │
           ▼
┌─────────────────────┐
│ hence learn         │  ← Process mining (Alpha algorithm)
│ - extract events    │
│ - discover patterns │
│ - output skeleton   │
└──────────┬──────────┘
           │
           ▼
┌─────────────────────┐
│ Mined Skeleton      │  ← Structural patterns (what happens)
│ - sequences         │     - frequencies
│ - conflicts         │     - candidate defeaters
└──────────┬──────────┘
           │
           ▼
┌─────────────────────┐
│ LLM Agent           │  ← Semantic reasoning (why it happens)
│ - infer intent      │
│ - add conditions    │
│ - set priorities    │
│ - write rationale   │
└──────────┬──────────┘
           │
           ▼
┌─────────────────────┐
│ Complete Protocol   │  ← Ready for human review
│ - rules + rationale │
│ - priorities        │
│ - edge cases        │
└─────────────────────┘
```

The mined skeleton provides **structural constraints** grounded in observed reality.
The LLM adds **semantic understanding** (intent, conditions, priorities).
Humans review and approve the final protocol.

---

## User Profiles

### User: LLM Agent (Primary)

**Role:** Autonomous agent using hence for plan coordination
**Goals:**
- Generate protocols from observed team behavior
- Ground protocol generation in actual practice (not hallucination)
- Produce rules with rationale for human review

**Workflow:**
1. Accumulate plan traces from completed issues
2. Call `hence learn issues/*.dfl --format json` to get mined skeleton
3. Reason about skeleton + trace annotations to infer intent
4. Generate complete protocol with `hence assert` commands
5. Submit protocol for human review

**Constraints:**
- Needs structured output (JSON) for parsing
- Needs sample annotations for context
- Cannot invent patterns not grounded in traces

---

### User: Plan Author (Secondary)

**Role:** Developer or team lead using hence for task coordination
**Goals:**
- Codify implicit team workflows as explicit DFL rules
- Validate existing rules against actual practice
- Review and approve LLM-generated protocols

**Constraints:**
- May have 10-100+ plan traces (issue plans, project plans)
- Expects learned rules to be human-readable
- Final approval authority on protocols

**Daily Workflow:**
1. Complete issues, each tracked with a `.dfl` plan
2. Periodically trigger learning (or LLM does automatically)
3. Review LLM-generated protocol proposals
4. Approve/modify/reject proposed rules

---

## Requirements

### REQ-001.1: Event Log Extraction

The system SHALL extract event logs from DFL plan files WITH the following attributes FOR each event:

| Attribute | Source | Required |
|-----------|--------|----------|
| case_id | File path or plan ID | Yes |
| timestamp | DISCOVERY block `timestamp:` or file birthtime | Yes |
| activity | Predicate name (abstracted) | Yes |
| agent | DISCOVERY block `agent:` | No |
| bindings | Parsed predicate arguments | Yes |

**Status:** PARTIAL - Event log structures implemented in spindle-racket; hence CLI integration pending

**Implementation:**
- `spindle-racket/src/mining/event-log.rkt` provides:
  - `event` struct with timestamp, activity, bindings, actor, annotations
  - `case` struct with id and events (auto-sorted by timestamp)
  - `event-log` struct with cases and metadata
  - `json->event-log` for parsing JSON format
  - `xes->event-log` for parsing XES (IEEE standard) format

**Acceptance Criteria:**
- [ ] Parses DISCOVERY blocks with YAML frontmatter *(pending hence integration)*
- [ ] Falls back to file birthtime for initial facts *(pending hence integration)*
- [ ] Abstracts predicates per naming conventions (e.g., `done_auth` → `(done, {task: auth})`) *(pending hence integration)*
- [x] Outputs XES or CSV format compatible with PM4Py *(XES parsing implemented)*

**Trace:**
- TEST-001.1
- CON-001 (Event Log Schema)

---

### REQ-001.2: Naming Convention Abstraction

The system SHALL abstract concrete predicates to parameterized activities USING configurable naming conventions.

**Status:** PENDING - Requires hence CLI integration

**Default Convention:**
```
{action}_{subject}           → activity: action, bindings: {task: subject}
{action}_{subject}_{actor}   → activity: action, bindings: {task: subject, agent: actor}
```

**Supported Actions (default):**
- `task`, `ready`, `claimed`, `blocked`, `unblocked`, `done`, `depends`, `assigned`

**Acceptance Criteria:**
- [ ] Parses predicates according to pattern
- [ ] Groups events by shared bindings (same task_id across events)
- [ ] Configurable via `hence.schema.yaml` (optional)
- [ ] Unknown predicates logged as warnings, passed through unabstracted

**Trace:**
- TEST-001.2
- REQ-001.5 (Schema Configuration)

---

### REQ-001.3: Process Discovery (Alpha Miner)

The system SHALL discover a process model from event logs USING the Alpha algorithm (or Inductive Miner).

**Status:** **DONE**

**Implementation:** `spindle-racket/src/mining/alpha.rkt`

**Inputs:**
- Abstracted event log (from REQ-001.2)

**Outputs:**
- Petri net representation (places, transitions, arcs)
- Inhibitor arcs (for defeater detection)

**Implemented Features:**
- `alpha-miner` function: `event-log? -> petri-net?`
- Petri net structures: `place`, `transition`, `arc`
- Start/end activity detection
- Maximal pairs algorithm for place generation
- Query functions: `petri-net-find-transition`, `transition-input-places`, etc.

**Footprint Matrix:** `spindle-racket/src/mining/footprint.rkt`
- `build-footprint` function: `event-log? -> footprint?`
- Relation types: causality (→), reverse (←), parallel (∥), unrelated (#)
- Query functions: `footprint-causal?`, `footprint-parallel?`, `footprint-causal-pairs`

**Acceptance Criteria:**
- [x] Detects causality: `a → b` (a precedes b in all traces)
- [x] Detects parallelism: `a ∥ b` (both orderings observed)
- [x] Detects choice: `a + b` (mutually exclusive)
- [ ] Handles traces with 1-100 events each *(needs testing)*
- [ ] Handles 10-1000 traces total *(needs testing)*
- [ ] Completes in ≤ 10 seconds for typical workloads *(needs benchmarking)*

**Trace:**
- TEST-001.3
- ADR-001 (Algorithm Selection)

---

### REQ-001.4: DFL Rule Extraction

The system SHALL convert discovered process models to defeasible logic rules.

**Status:** **DONE**

**Implementation:**
- `spindle-racket/src/mining/dfl-convert.rkt` - Petri net to DFL conversion
- `spindle-racket/src/mining/main.rkt` - `petri-net->dfl` function

**Mapping:**

| Petri Net Element | DFL Construct |
|-------------------|---------------|
| Transition with input places | Defeasible rule: `head :> body` |
| Inhibitor arc | Defeater: `head ~> inhibitor` |
| Choice (conflict) | Candidate for priority relation |

**Implemented Features:**
- `learned-rule` struct with rule, support, confidence, source fields
- `petri-net->dfl` function with `#:min-support` and `#:min-confidence` thresholds
- Support calculation based on trace sequence occurrences
- Confidence calculation: P(head | body)
- Defeater generation for inhibitor arcs

**Output Format:**
```dfl
# --- LEARNED RULE ---
# support: 47 traces
# confidence: 0.92
# learned_from: mining_run_2026-01-17
---
@id: :learned_r001
prov:wasGeneratedBy: <mining:run_2026-01-17>
hence:confidence: 0.92
---
done(T) :> claimed(T).
```

**Acceptance Criteria:**
- [x] Generates syntactically valid DFL
- [x] Includes provenance annotations (support, confidence, source)
- [x] Includes support/confidence metrics
- [ ] Variables use consistent naming (T for task, A for agent, B for blocker) *(generalization placeholder only)*

**Trace:**
- TEST-001.4
- CON-002 (Learned Rule Format)

---

### REQ-001.5: Schema Configuration (Optional)

The system SHALL support optional schema configuration FOR validation and abstraction.

**Level 0 (Default):** Built-in naming conventions, no file required

**Level 1 (YAML Schema):**
```yaml
# hence.schema.yaml
version: 1
actions: [task, ready, claimed, blocked, unblocked, done]
agents: [coder, tester, reviewer, security]
pattern: "{action}_{subject}[_{agent}]"
validate: true
```

**Level 2 (TTL Ontology - Future):**
```yaml
version: 2
ontology: hence.ttl
```

**Acceptance Criteria:**
- [ ] Works without any schema file (Level 0)
- [ ] Loads and applies YAML schema if present (Level 1)
- [ ] Schema enables validation errors on unknown predicates
- [ ] Graceful degradation if schema file is invalid

**Trace:**
- TEST-001.5

---

### REQ-001.6: Validation Report

The system SHALL produce a validation report FOR learned rules COMPARING against existing rules and held-out traces.

**Status:** PARTIAL - Conflict detection implemented; full validation report pending

**Implementation:** `spindle-racket/src/mining/conflicts.rkt`

**Implemented Features:**
- `conflict` struct with activities, type ('choice or 'mutex), and evidence
- `detect-conflicts` function: `event-log? petri-net? -> (listof conflict?)`
- XOR-choice detection from Petri net structure
- Mutex detection from shared predecessors + trace analysis
- Evidence tracking with trace counts and co-occurrence data

**Report Contents:**
- Rules accepted (high confidence, no conflicts)
- Rules flagged for review (low confidence or conflicts)
- Rules rejected (conflict with existing rules)
- Coverage statistics (% of traces explained)

**Acceptance Criteria:**
- [x] Identifies conflicts with existing DFL rules *(conflict detection implemented)*
- [ ] Computes held-out accuracy if sufficient traces
- [ ] Human-readable markdown output
- [x] Machine-readable JSON output *(via mining-result->json)*

**Trace:**
- TEST-001.6

---

### REQ-001.7: LLM-Consumable Skeleton Output

The system SHALL output mined skeletons in structured JSON format FOR LLM agent consumption.

**Status:** **DONE**

**Implementation:** `spindle-racket/src/mining/result.rkt`

**Implemented Features:**
- `mining-result` struct containing rules, conflicts, choice-points, petri-net, footprint, metadata
- `mining-result->json` function for JSON serialization
- `mining-result->dfl` function for DFL format output
- `choice-point` struct with predecessor, alternatives, frequencies

**JSON Structure:**

| Field | Type | Description |
|-------|------|-------------|
| `mining_run` | ISO-8601 | Timestamp of mining run |
| `traces` | integer | Number of traces processed |
| `events` | integer | Total events processed |
| `skeleton.rules` | array | Discovered rule patterns |
| `skeleton.conflicts` | array | Mutually exclusive patterns (defeater candidates) |
| `skeleton.choice_points` | array | Alternative paths with frequencies |
| `sample_annotations` | array | Example descriptions/justifications from traces |

**Rule Object:**

| Field | Type | Description |
|-------|------|-------------|
| `head` | string | Rule conclusion (with variables) |
| `body` | array | Rule preconditions |
| `type` | string | `defeasible`, `strict`, or `defeater` |
| `support` | integer | Number of traces exhibiting pattern |
| `confidence` | float | support / total_applicable_traces |

**Acceptance Criteria:**
- [x] Valid JSON output with `--format json` *(mining-result->json implemented)*
- [ ] Variables consistently named (T=task, A=agent, B=blocker) *(generalization placeholder only)*
- [ ] Includes sample annotations when `--include-annotations` specified *(pending hence integration)*
- [x] Conflicts include `suggestion` field for LLM guidance *(conflict evidence hash)*

**Trace:**
- TEST-001.7
- CON-004

---

### REQ-001.8: Grounded Protocol Generation

The system SHALL enable LLM agents to generate protocols GROUNDED in mined observations.

**Grounding Principle:**
LLM-generated rules MUST reference observations from the skeleton:
- Rule confidence derived from skeleton support/confidence
- Defeaters derived from skeleton conflicts
- Priorities derived from skeleton choice_points
- Conditions inferred from sample_annotations

**Workflow:**
1. LLM receives skeleton JSON
2. LLM reasons about patterns + annotations
3. LLM generates rules using `hence assert` with provenance
4. Each rule references the skeleton observation it's based on

**Acceptance Criteria:**
- [ ] LLM can parse skeleton JSON
- [ ] `hence assert` accepts `--justification` linking to skeleton
- [ ] Protocol rules traceable to mined observations
- [ ] Human reviewer can verify grounding

**Trace:**
- TEST-001.8

---

## Non-Functional Requirements

### NFR-001.1: Performance

Mining SHALL complete in ≤ 10 seconds FOR 1000 traces × 50 events UNDER typical hardware WITH 95th percentile.

**Trace:**
- TEST-001.7

---

### NFR-001.2: Correctness

Learned rules SHALL preserve trace behavior: replaying traces through `spindle-racket` with learned rules SHALL produce conclusions consistent with original assertions WITH 100% accuracy on training traces.

**Trace:**
- TEST-001.8

---

## Architecture Decisions

### ADR-001: Algorithm Selection

**Context:** Need to discover process models from event logs.

**Options Considered:**

| Algorithm | Pros | Cons |
|-----------|------|------|
| Alpha | Simple, ~200 LOC | Struggles with short loops |
| Alpha++ | Handles more patterns | More complex |
| Inductive Miner | Robust, handles noise | More complex |
| Heuristics Miner | Fast, noise-tolerant | Less formal guarantees |

**Decision:** Implement Alpha algorithm first, with abstraction layer allowing swap to Inductive Miner later.

**Rationale:**
- Alpha is simple enough to implement in pure Racket
- Our traces are relatively clean (agent-generated)
- Can upgrade if edge cases emerge

---

### ADR-002: Implementation Location

**Context:** Where should process mining be implemented?

**Decision:** Core algorithm in `spindle-racket`, trace extraction in `hence`.

**Rationale:**

| Component | Location | Reason |
|-----------|----------|--------|
| Alpha algorithm | spindle-racket | General DFL learning, reusable |
| Petri net → DFL conversion | spindle-racket | Uses spindle-racket data structures |
| Trace extraction | hence | Depends on hence naming conventions |
| CLI (`hence learn`) | hence | User-facing command |

---

## Contracts

### CON-001: Event Log Schema

```
EventLog:
  cases: list of Case

Case:
  id: string
  events: list of Event (ordered by timestamp)

Event:
  timestamp: ISO-8601 datetime
  activity: string
  bindings: dict of (string → string)
  agent: optional string
```

**Implements:** REQ-001.1
**Verified by:** TEST-001.1

---

### CON-002: Learned Rule Format

```
LearnedRule:
  rule: DFL rule (spindle-racket rule struct)
  provenance:
    mining_run: string (ID)
    timestamp: ISO-8601 datetime
    support: integer (trace count)
    confidence: float (0.0-1.0)
    source_traces: list of case_id
```

**Implements:** REQ-001.4
**Verified by:** TEST-001.4

---

### CON-003: Mining API (spindle-racket)

**Status:** **DONE**

**Implementation:** `spindle-racket/src/mining/main.rkt`

```racket
;; Core mining function - returns complete mining result
(define/contract (mine-rules log
                              #:min-support [min-support 2]
                              #:min-confidence [min-confidence 0.5]
                              #:generalize [generalize? #t])
  (->* (event-log?)
       (#:min-support exact-positive-integer?
        #:min-confidence (real-in 0 1)
        #:generalize boolean?)
       mining-result?)
  ...)

;; Event log construction (event-log.rkt)
(define/contract (make-event timestamp activity bindings
                             #:actor [actor #f]
                             #:annotations [annotations #hash()])
  (->* (string? string? hash?)
       (#:actor (or/c string? #f) #:annotations hash?)
       event?)
  ...)

(define/contract (make-case id events)
  (-> string? (listof event?) case?)
  ...)

(define/contract (make-event-log cases #:metadata [metadata #hash()])
  (->* ((listof case?)) (#:metadata hash?) event-log?)
  ...)

;; Parsers (event-log.rkt)
(define/contract (json->event-log json-string)
  (-> string? event-log?)
  ...)

(define/contract (xes->event-log xes-string)
  (-> string? event-log?)
  ...)

;; Alpha algorithm (alpha.rkt)
(define/contract (alpha-miner log)
  (-> event-log? petri-net?)
  ...)

;; Footprint matrix (footprint.rkt)
(define/contract (build-footprint log)
  (-> event-log? footprint?)
  ...)

;; Conflict detection (conflicts.rkt)
(define/contract (detect-conflicts log net)
  (-> event-log? petri-net? (listof conflict?))
  ...)

;; Serialization (result.rkt)
(define/contract (mining-result->json result)
  (-> mining-result? string?)
  ...)

(define/contract (mining-result->dfl result)
  (-> mining-result? string?)
  ...)
```

**Implements:** REQ-001.3, REQ-001.4
**Verified by:** TEST-001.3, TEST-001.4

---

### CON-004: Hence CLI Extension

```bash
hence learn <files...> [options]

Options:
  --format dfl|json         Output format (default: dfl for humans, json for LLM)
  --include-annotations     Include sample trace annotations in output
  --min-support N           Filter patterns with < N traces (default: 2)
  --min-confidence F        Filter patterns with < F confidence (default: 0.5)
  -o, --output FILE         Write to file instead of stdout
```

**Example: LLM Agent Usage**

```bash
$ hence learn issues/*.dfl --format json --include-annotations
```

```json
{
  "mining_run": "2026-01-17T14:30:00Z",
  "traces": 47,
  "events": 1284,
  "skeleton": {
    "rules": [
      {
        "head": "claimed(T)",
        "body": ["task(T)"],
        "type": "defeasible",
        "support": 47,
        "confidence": 1.0
      },
      {
        "head": "done(T)",
        "body": ["claimed(T)"],
        "type": "defeasible",
        "support": 47,
        "confidence": 1.0
      },
      {
        "head": "blocked(T, B)",
        "body": ["claimed(T)"],
        "type": "defeasible",
        "support": 12,
        "confidence": 0.26
      }
    ],
    "conflicts": [
      {
        "between": ["done(T)", "blocked(T, B)"],
        "observation": "mutually_exclusive",
        "suggestion": "defeater"
      }
    ],
    "choice_points": [
      {
        "activities": ["tested(T)", "hotfix_deployed(T)"],
        "observation": "alternative_paths",
        "frequencies": {"tested": 0.94, "hotfix_deployed": 0.06}
      }
    ]
  },
  "sample_annotations": [
    {
      "trace": "issue-023.dfl",
      "fact": "blocked_auth_api_spec",
      "description": "Need API spec from backend team",
      "agent": "coder"
    },
    {
      "trace": "issue-041.dfl",
      "fact": "claimed_refactor",
      "description": "Security review required for auth changes",
      "agent": "security"
    }
  ]
}
```

**Example: Human Usage**

```bash
$ hence learn issues/*.dfl
```

```
Learning from 47 plan traces (1,284 events)...

# === MINED SKELETON ===

# High confidence (≥0.9)
claimed(T) :> task(T).                    # 47/47 (100%)
done(T) :> claimed(T).                    # 47/47 (100%)
tested(T) :> implemented(T).              # 44/47 (94%)

# Medium confidence (0.5-0.9)
blocked(T, B) :> claimed(T).              # 12/47 (26%)
unblocked(T) :> blocked(T, B).            # 12/12 (100% of blocked)

# Detected conflicts (candidate defeaters)
# done(T) and blocked(T, B) are mutually exclusive
# → Suggest: done(T) ~> blocked(T, B).

# Choice points (alternative paths)
# After implemented(T): tested (94%) OR hotfix_deployed (6%)
```

**LLM Protocol Generation Workflow**

```bash
# 1. LLM calls learn to get skeleton
skeleton=$(hence learn issues/*.dfl --format json)

# 2. LLM reasons about skeleton and generates protocol rules

# 3. LLM asserts each rule with rationale
hence assert protocol.dfl "done(T) :> claimed(T)" \
    --description "Task completion requires claiming first" \
    --justification "Observed in 100% of 47 traces" \
    --confidence 1.0

hence assert protocol.dfl "done(T) ~> blocked(T, B)" \
    --description "Cannot complete while blocked" \
    --justification "done and blocked never co-occur in traces"

# 4. Human reviews protocol.dfl
```

**Implements:** REQ-001.1, REQ-001.4, REQ-001.6
**Verified by:** TEST-001.9

---

## Test Specifications

### TEST-001.1: Event Log Extraction

**Scenario:** Extract events from a plan with DISCOVERY blocks

**Given:**
```dfl
f1: >> task_auth
# --- DISCOVERY ---
---
timestamp: "2026-01-17T10:00:00Z"
agent: coder
---
f2: >> claimed_auth
# --- DISCOVERY ---
---
timestamp: "2026-01-17T11:00:00Z"
---
f3: >> done_auth
```

**When:** `hence extract-log plan.dfl`

**Then:**
```csv
case_id,timestamp,activity,bindings,agent
plan.dfl,2026-01-17T09:00:00Z,task,"{task:auth}",
plan.dfl,2026-01-17T10:00:00Z,claimed,"{task:auth}",coder
plan.dfl,2026-01-17T11:00:00Z,done,"{task:auth}",
```

---

### TEST-001.3: Alpha Miner Correctness

**Scenario:** Mine simple sequential workflow

**Given:** Event log with 10 traces, each: `task → claimed → done`

**When:** `mine-rules(log)`

**Then:** Discovered rules include:
- `claimed(T) :> task(T)`
- `done(T) :> claimed(T)`

---

### TEST-001.4: Defeater Detection

**Scenario:** Mine workflow with blocking

**Given:** Event log where:
- 8 traces: `claimed → done`
- 2 traces: `claimed → blocked → unblocked → done`

**When:** `mine-rules(log)`

**Then:** Discovered rules include:
- `done(T) :> claimed(T)`
- `blocked(T) :> claimed(T)`
- `done(T) ~> blocked(T)` (defeater: can't complete while blocked)

---

## Implementation Plan

### Phase 1: Core Algorithm (spindle-racket) ✅ COMPLETE

1. ✅ Define event-log, case, event data structures (`event-log.rkt`)
2. ✅ Implement footprint matrix construction (`footprint.rkt`)
3. ✅ Implement Alpha algorithm (`alpha.rkt`)
4. ✅ Implement Petri net → DFL conversion (`dfl-convert.rkt`)
5. ✅ Implement conflict detection (`conflicts.rkt`)
6. ✅ Implement mining result serialization (`result.rkt`)
7. ✅ Main API with `mine-rules` entry point (`main.rkt`)
8. 🔲 Unit tests for each component

### Phase 2: Trace Extraction (hence) 🔲 PENDING

1. 🔲 Parse DISCOVERY blocks for timestamps
2. 🔲 Implement naming convention abstraction
3. 🔲 Output CSV/XES format
4. 🔲 Integration with spindle-racket mining

### Phase 3: CLI & Validation 🔲 PENDING

1. 🔲 `hence extract-log` command
2. 🔲 `hence learn` command
3. 🔲 Validation report generation
4. 🔲 End-to-end tests with real plan traces

---

## Open Questions

1. **Priority learning:** How does the LLM infer superiority relations from choice_points?
   - Skeleton provides frequency data
   - LLM must infer *why* one path is preferred
   - May need additional context (e.g., task metadata)

2. **Incremental learning:** Can we update skeleton as new traces arrive?
   - Current design: batch mining
   - Future: incremental update without full recompute

3. **Noise handling:** How robust is Alpha to inconsistent agent behavior?
   - LLM agents may make varied decisions
   - Confidence thresholds filter noise
   - Sample annotations help LLM understand variance

4. **Annotation density:** How many sample_annotations are sufficient?
   - Too few: LLM lacks context for inference
   - Too many: output becomes unwieldy
   - Heuristic: 2-3 per unique pattern

5. **Human review UX:** How does human review LLM-generated protocol?
   - `hence diff protocol.dfl` against existing?
   - Annotation-based explanation of each rule?

---

## Traceability

```
REQ-001.1 → TEST-001.1 → CON-001
REQ-001.2 → TEST-001.2
REQ-001.3 → TEST-001.3 → ADR-001, CON-003
REQ-001.4 → TEST-001.4 → CON-002, CON-003
REQ-001.5 → TEST-001.5
REQ-001.6 → TEST-001.6 → CON-004
REQ-001.7 → TEST-001.7 → CON-004
REQ-001.8 → TEST-001.8
NFR-001.1 → TEST-001.9
NFR-001.2 → TEST-001.10
```
