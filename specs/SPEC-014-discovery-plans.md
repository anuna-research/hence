# SPEC-014: Exploration Workflow — Structured Discovery Within Hence Plans

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-014 |
| **Title** | Exploration Workflow — Structured Discovery Within Hence Plans |
| **Version** | 2.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-04 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) |
| **Depends on** | SPEC-012 (plan decompose), SPEC-013 (decompose stdin mode), REQ-002 (abductive planning) |

---

## 1. Overview

Hence plans coordinate agents around task graphs: declare tasks, wire dependencies, assign agents, execute. But not every task has a known solution path. An agent working on `task-auth` may discover that the authentication approach is wrong. An agent exploring a research question may need 15 iterations before the problem structure is clear enough to define subtasks. A performance optimisation task may require profiling, hypothesis testing, and dead-end elimination before concrete work can begin.

These are not different *plan types*. They are a different *activity pattern* within the same plan: **exploration** — iterative investigation where the agent claims a task, records findings, unclaims, and repeats until understanding is sufficient to decompose or complete the task.

Knuth's "Claude's Cycles" paper demonstrated this pattern: an LLM solving an open combinatorics problem through 31 iterative explorations, with structured documentation as the coordination artifact. The agent documented findings, defeated dead-end approaches, built on earlier results, and eventually synthesised a solution.

Hence's existing primitives — defeasible rules, `except` defeaters, `claims` with timestamps, `decompose --prompt-only/--stdin` — already support this workflow. What's missing is:

1. **`hence plan journal`** — a structured command for recording findings, defeating approaches, and linking discoveries (works on any plan, any task)
2. **`hence plan findings`** — a filtered view of exploration state across the plan (approaches, findings, insights)
3. **A discovery template** — `hence plan init --template discovery` scaffolds a plan that starts in exploration mode
4. **Naming conventions** — documented patterns for findings, approaches, insights that the commands enforce and query

These additions are orthogonal to plan structure. A plan can have structured tasks *and* exploration phases. An agent can explore within any task, then decompose it when ready. The `journal` and `findings` commands work on every plan — they simply look for `finding-*`, `approach-*`, `insight-*`, and `partial-*` conclusions regardless of how the plan was created.

---

## 2. Motivation

### 2.1 Exploration is a task-level activity, not a plan type

Consider a structured plan with three tasks: design, implement, test. The agent claims `task-design` and realises the problem is harder than expected. It needs to:

1. Try approach A → discover it's intractable → record the finding → defeat the approach
2. Try approach B → discover a useful structural property → record it
3. Build on the structural property to find approach C → record it as promising
4. Now it understands enough to complete design, or decompose it into subtasks

This is exploration happening *within a structured plan*. The agent doesn't need a "discovery plan" — it needs a way to record and query exploration state while working on `task-design`.

The same commands work for a greenfield exploration where the entire plan is one big open question. The difference is scope (one task vs. the whole plan), not mechanism.

### 2.2 What agents need

Without structured exploration support, agents use `task assert` to record arbitrary facts. This works but produces an unstructured bag of assertions. Agents need:

- **Consistent naming**: `finding-eN-slug`, `approach-NAME-defeated`, `insight-slug` — predictable names that can be queried
- **Linking metadata**: `builds-on`, `supersedes` — traceability between findings
- **Confidence tracking**: `high`, `medium`, `low` — helps synthesis prioritise
- **Approach lifecycle**: active → promising → defeated, with automatic defeater generation
- **Timestamped claims**: Every entry is wrapped in a `(claims ...)` block with agent identity and ISO 8601 timestamp
- **Filtered view**: See exploration state without wading through task lifecycle facts

The `journal` command is syntactic sugar over `task assert` — it produces the same claims blocks, just with enforced naming conventions. The `findings` command is a filtered view over `plan status` — it extracts and presents only exploration-related conclusions.

### 2.3 Exploration lifecycle within any task

The general pattern, applicable to any task in any plan:

```bash
# Phase 1: Iterative exploration within a task
hence task claim auth plan.spl
# ... investigate ...
hence plan journal plan.spl --exploration 1 --finding "oauth-too-complex" \
  --description "OAuth2 adds 3 dependencies and 500 LoC for our use case" \
  --confidence high --defeat oauth --approach session-tokens
hence task unclaim auth plan.spl

# Phase 2: More exploration (claim/unclaim cycle)
hence task claim auth plan.spl
hence plan journal plan.spl --exploration 2 --finding "jwt-fits" \
  --description "JWT with short-lived tokens fits our stateless constraint" \
  --confidence high --approach session-tokens --builds-on finding-e1-oauth-too-complex
hence task unclaim auth plan.spl

# Phase 3: Review state
hence plan findings plan.spl

# Phase 4: Task is now well-understood — complete it or decompose it
hence task claim auth plan.spl
hence task complete auth plan.spl
# OR: hence plan decompose auth plan.spl --prompt-only → generate → --stdin --merge
```

For a greenfield exploration, the discovery template provides a ready-made structure with an always-ready `explore` task, a synthesis gate, and a decomposition target. But the commands themselves are plan-agnostic.

---

## 3. User Profiles

### 3.1 Exploring Agent (Primary)

```
# User: Exploring Agent
Role: An LLM agent working on a task where the solution path is unclear
Goals:
  - Iteratively explore the problem space, recording findings
  - Defeat unviable approaches to avoid revisiting dead ends
  - Build on earlier findings to deepen understanding
  - Complete or decompose the task when understanding is sufficient
Constraints:
  - Operates programmatically (--json for machine-parseable output)
  - May run as Claude Code, Codex, or any hence-compatible agent
  - Exploration count and findings are unbounded — the agent decides when to stop
Daily workflow:
  1. hence task claim auth plan.spl
  2. Investigate the problem (read code, run experiments, analyse data)
  3. hence plan journal plan.spl --exploration 1 --finding "slug" --description "..." --confidence high
  4. hence task unclaim auth plan.spl
  5. Repeat steps 1-4 with increasing exploration numbers
  6. hence plan findings plan.spl — review accumulated state
  7. hence task claim auth plan.spl
  8. Either complete the task or decompose it:
     a. hence task complete auth plan.spl
     b. PROMPT=$(hence plan decompose auth plan.spl --prompt-only) → generate → --stdin --merge
```

### 3.2 Human Researcher

```
# User: Human Researcher
Role: A human using hence to coordinate their own open-ended investigation
Goals:
  - Track exploration progress across sessions
  - Record findings with confidence levels and cross-references
  - Get a clear view of which approaches are viable vs defeated
  - Know when to stop exploring and start executing
Constraints:
  - Works interactively at the terminal
  - May have long gaps between exploration sessions
  - Wants human-readable output (not JSON)
Daily workflow:
  1. hence plan findings plan.spl — review current state
  2. hence task claim explore plan.spl
  3. ... research work ...
  4. hence plan journal plan.spl --exploration 7 --finding "new-insight" \
       --description "..." --confidence medium --builds-on finding-e3-orbit-construction
  5. hence task unclaim explore plan.spl
  6. hence plan findings plan.spl — check updated state
```

### 3.3 Multi-Agent Team (Future)

```
# User: Multi-Agent Discovery Team
Role: Multiple LLM agents exploring different aspects of the same goal concurrently
Goals:
  - Different agents can explore different approaches in parallel
  - All agents' findings accumulate in the same plan
  - One agent can build on another agent's findings
  - Approach defeats are visible to all agents
Constraints:
  - Agents operate on a shared plan (local file, P2P, or hence.run)
  - Concurrent access semantics are governed by existing hence claim/unclaim
    behaviour (versioned chain cancellation) — this spec does not add new
    concurrency primitives
Note:
  - Multi-agent concurrent exploration on the *same task* depends on hence's
    existing claim versioning. This profile documents a plausible workflow but
    concurrent claim semantics are out of scope for SPEC-014. If concurrent
    exploration on a single task is needed, agents should claim different tasks
    or use separate explore-A / explore-B tasks.
```

---

## 4. Happy Paths

### 4.1 Happy Path: Exploration Within a Structured Plan

```
Preconditions:
  - plan.spl is a standard structured plan with task-auth (Ready)
  - HENCE_AGENT=dev is set

Steps:
  1. Agent claims auth
     → hence task claim auth plan.spl
     → Task is claimed by agent:dev

  2. Agent investigates and records first finding
     → hence plan journal plan.spl --exploration 1 --finding "oauth-too-complex" \
         --description "OAuth2 adds 3 dependencies and 500 LoC for our use case" \
         --confidence high --defeat oauth --approach session-tokens
     → Plan now contains:
       - (given finding-e1-oauth-too-complex)
       - (meta finding-e1-oauth-too-complex (description "...") (exploration "1")
           (confidence "high") (approach "session-tokens"))
       - (given approach-oauth-defeated)

  3. Agent unclaims to record progress without completing
     → hence task unclaim auth plan.spl
     → Auth task returns to Ready state

  4. Agent claims auth again, records second finding
     → hence task claim auth plan.spl
     → hence plan journal plan.spl --exploration 2 --finding "jwt-fits" \
         --description "JWT with short-lived tokens fits our stateless constraint" \
         --confidence high --approach session-tokens \
         --builds-on finding-e1-oauth-too-complex
     → hence task unclaim auth plan.spl

  5. Agent reviews accumulated findings
     → hence plan findings plan.spl
     → Output shows:
       Approaches:
         x oauth (DEFEATED)
         * session-tokens (active)
       Findings (2):
         e1  finding-e1-oauth-too-complex  [high]  session-tokens
             "OAuth2 adds 3 dependencies and 500 LoC for our use case"
         e2  finding-e2-jwt-fits           [high]  session-tokens
             "JWT with short-lived tokens fits our stateless constraint"
             <- builds-on: finding-e1-oauth-too-complex

  6. Agent now understands enough — completes the task
     → hence task claim auth plan.spl
     → (agent implements JWT auth)
     → hence task complete auth plan.spl

Postconditions:
  - auth is completed
  - Plan contains an exploration journal (2 findings, 1 defeated approach)
  - Downstream tasks (implement, test) can proceed

Failure modes:
  - Agent records a finding with an exploration number already used
    → Journal appends with a unique finding slug; exploration numbers are
      metadata, not unique keys
  - Agent decides exploration was insufficient after completing
    → Findings remain in the plan; agent can record additional findings at any time
```

### 4.2 Happy Path: Greenfield Discovery Using Template

```
Preconditions:
  - Agent has created a discovery plan: hence plan init --template discovery plan.spl
  - HENCE_AGENT=explorer is set
  - The plan contains task-goal (decomposition target, Backlog), task-explore
    (always ready), task-synthesize (gated on ready-to-synthesize),
    task-decompose-goal (gated on completed-synthesize)

Steps:
  1-5. Agent iterates claim/journal/unclaim on task-explore
       (same exploration pattern as 4.1 but using the dedicated explore task)

  6. Agent asserts ready to synthesise
     → hence task assert '(given ready-to-synthesize)' plan.spl
     → Synthesize task becomes Ready

  7. Agent claims and completes synthesize
     → hence task claim synthesize plan.spl
     → Agent documents strategy
     → hence task complete synthesize plan.spl
     → decompose-goal task becomes Ready

  8. Agent decomposes the goal
     → hence task claim decompose-goal plan.spl
     → PROMPT=$(hence plan decompose goal plan.spl --prompt-only)
       (targets task-goal — the actual goal task — producing subtasks under it)
     → Agent generates SPL from prompt
     → echo "$SPL" | hence plan decompose goal plan.spl --stdin --merge
     → task-goal is now decomposed; subtasks appear on the board
     → hence task complete decompose-goal plan.spl

  9. Agent executes generated subtasks
     → hence task next plan.spl
     → Shows goal-implement-X, goal-verify-Y, etc.

Postconditions:
  - Plan contains a full exploration journal
  - Goal has been decomposed into concrete subtasks
  - Subtasks are executable via normal hence task lifecycle

Failure modes:
  - Decompose generates invalid SPL
    → --stdin validation catches errors; agent retries (per SPEC-013)
  - Agent synthesises prematurely (insufficient findings)
    → Agent can always record more findings after synthesis;
      synthesize is a milestone, not a gate on further exploration
```

### 4.3 Happy Path: Defeating an Approach

```
Preconditions:
  - Plan with findings recorded for approach-algebraic

Steps:
  1. Agent determines algebraic approach is unviable
     → hence plan journal plan.spl --exploration 5 --finding "algebraic-dead-end" \
         --description "Algebraic construction requires field of characteristic > 7, \
         which contradicts constraint C3" --confidence high --defeat algebraic
     → Plan now contains:
       - (given finding-e5-algebraic-dead-end)
       - (given approach-algebraic-defeated)
       - Meta with confidence, description, and approach link

  2. Agent reviews findings
     → hence plan findings plan.spl
     → approach-algebraic shows as DEFEATED

Postconditions:
  - approach-algebraic-defeated is a concluded fact
  - Any rules gated on approach-algebraic being viable can use
    (except ... approach-algebraic-defeated ...) to self-disable

Failure modes:
  - Agent defeats an approach that was never explicitly declared
    → approach-NAME-defeated is asserted regardless; it's a fact, not
      constrained to pre-declared approaches
```

### 4.4 Happy Path: Findings Query with JSON Output

```
Preconditions:
  - Plan with multiple findings, approaches, and insights recorded

Steps:
  1. Agent runs: hence plan findings plan.spl --json
     → Output:
       {
         "approaches": [
           { "name": "brute-force", "status": "defeated" },
           { "name": "structural-analysis", "status": "active" }
         ],
         "findings": [
           {
             "name": "finding-e1-space-too-large",
             "exploration": 1,
             "description": "Search space is 2^40, brute force intractable",
             "confidence": "high",
             "approach": "brute-force",
             "builds_on": null,
             "supersedes": null
           }
         ],
         "insights": [
           { "name": "insight-symmetry-key", "description": "..." }
         ],
         "partials": []
       }

Postconditions:
  - Agent has machine-parseable view of all exploration state

Failure modes:
  - Plan has no exploration-related facts → empty arrays in JSON,
    human-readable message "No exploration findings recorded"
```

---

## 5. Naming Conventions

Exploration uses prefixed fact names to distinguish different kinds of assertions. These conventions are enforced by `hence plan journal` and queried by `hence plan findings`. They work in any plan — the commands scan conclusions by prefix regardless of how the plan was created.

### 5.1 Findings

| Pattern | Example | Description |
|---------|---------|-------------|
| `finding-eN-slug` | `finding-e3-orbit-construction` | Exploration N finding. N is the exploration number, slug is a kebab-case identifier. |

Findings are the primary output of exploration. Each finding records what was learned, with metadata linking it to an approach and optionally to earlier findings.

### 5.2 Approaches

| Pattern | Example | Description |
|---------|---------|-------------|
| `approach-NAME` | `approach-structural-analysis` | An approach being explored. Inferred from `approach` meta values on findings. |
| `approach-NAME-defeated` | `approach-brute-force-defeated` | The approach has been determined unviable. Asserted via `--defeat`. |
| `approach-NAME-promising` | `approach-structural-analysis-promising` | The approach has shown promise. Asserted via `--approach NAME --promising`. |

**Status precedence:** When multiple status facts exist for the same approach, the resolved status follows strict precedence: **defeated > promising > active**. This is deterministic — if both `approach-X-defeated` and `approach-X-promising` are concluded, the approach status is `defeated`. Rationale: a defeated approach is unviable regardless of earlier promise; promising overrides bare active because it carries more information.

Approach status facts work with hence's defeater mechanism:

```spl
; Block work on a defeated approach
(except d-block-brute-force approach-brute-force-defeated (not ready-brute-force-subtask))
```

### 5.3 Insights and Partials

| Pattern | Example | Description |
|---------|---------|-------------|
| `insight-slug` | `insight-symmetry-key` | A cross-cutting insight not tied to a specific exploration. |
| `partial-slug` | `partial-orbit-3-incomplete` | An incomplete result worth preserving. |

### 5.4 Metadata Keys

Journal entries carry metadata via `(meta ...)` blocks:

| Key | Type | Description |
|-----|------|-------------|
| `description` | string | Human-readable description of the finding |
| `exploration` | string | Exploration number (e.g., "3") |
| `confidence` | string | "high", "medium", or "low" |
| `approach` | string | The approach this finding relates to |
| `builds-on` | string | Name of an earlier finding this one extends |
| `supersedes` | string | Name of an earlier finding this one replaces |

### 5.5 Discovery Template Task Names

The discovery template (section 6.1) provides these tasks as a starting point. They are **not** reserved — any plan can use these names or different ones.

| Task | Description |
|------|-------------|
| `task-goal` | The actual goal to be achieved. Stays in Backlog until decomposed — never executed directly. This is the decomposition target for `hence plan decompose goal`. |
| `task-explore` | Always-ready exploration task. Claimed/unclaimed repeatedly; never completed. |
| `task-synthesize` | Gated on `ready-to-synthesize`. Agent reviews findings and documents strategy. |
| `task-decompose-goal` | Gated on `completed-synthesize`. Agent runs `hence plan decompose goal` to expand `task-goal` into concrete subtasks. |

---

## 6. CLI Interface

### 6.1 `hence plan init --template discovery`

Extends the existing `hence plan init` command with a `--template` flag.

```bash
hence plan init --template discovery plan.spl
```

| Flag | Type | Default | Description |
|------|------|---------|-------------|
| `--template` | string | `"default"` | Template to use. Valid values: `"default"`, `"discovery"`. |

When `--template discovery` is specified, the generated plan includes:

- `task-goal` (the decomposition target — stays in Backlog until decomposed), `task-explore`, `task-synthesize`, `task-decompose-goal` with metadata
- Readiness rules: explore always ready, synthesize gated on `ready-to-synthesize`, decompose-goal gated on `completed-synthesize`; goal has no readiness rule (Backlog — it will be decomposed, not executed)
- Assignment rules for a default `explorer` agent (explore, synthesize, decompose-goal — not goal)
- Comments documenting the naming conventions and exploration lifecycle

When `--template default` (or no `--template` flag), the existing template is used unchanged.

The template is a convenience starting point for plans that begin in exploration mode. The `journal` and `findings` commands work on **any** plan regardless of template — they scan conclusions by prefix, not by plan metadata.

### 6.2 `hence plan journal`

A structured assertion command for recording exploration findings. Works on any plan.

```bash
hence plan journal <FILE> \
  --exploration <N> \
  --finding <SLUG> \
  --description <TEXT> \
  [--confidence <LEVEL>] \
  [--approach <NAME>] \
  [--builds-on <FINDING>] \
  [--supersedes <FINDING>] \
  [--defeat <APPROACH>] \
  [--promising] \
  [--insight <SLUG>] \
  [--partial <SLUG>]
```

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `FILE` | positional/`-f`/`HENCE_PLAN` | yes | Plan file (follows standard resolution) |
| `--exploration` | integer | yes (finding mode only) | Exploration number |
| `--finding` | string | yes (finding mode only) | Finding slug (kebab-case) |
| `--description` | string | yes (all modes) | Human-readable description |
| `--confidence` | string | no (all modes) | Confidence level: `"high"`, `"medium"`, `"low"`. Default: none. |
| `--approach` | string | no (all modes) | Approach this entry relates to |
| `--builds-on` | string | no (all modes) | Name of earlier finding this extends (full name, e.g., `finding-e2-symmetry-group`) |
| `--supersedes` | string | no (all modes) | Name of earlier finding this replaces |
| `--defeat` | string | no (all modes) | Approach to defeat (asserts `approach-NAME-defeated`) |
| `--promising` | flag | no (all modes) | Mark the referenced `--approach` as promising (asserts `approach-NAME-promising`). Requires `--approach`. |
| `--insight` | string | no (insight mode) | Record a cross-cutting insight. Mutually exclusive with `--finding`/`--exploration`/`--partial`. |
| `--partial` | string | no (partial mode) | Record a partial result. Mutually exclusive with `--finding`/`--exploration`/`--insight`. |

**Modes:**

The journal command operates in one of three modes based on which primary flag is provided:

1. **Finding mode**: `--exploration N --finding slug` — records `finding-eN-slug`
2. **Insight mode**: `--insight slug` — records `insight-slug`
3. **Partial mode**: `--partial slug` — records `partial-slug`

All modes require `--description`. The following optional flags are available in **all three modes**: `--confidence`, `--approach`, `--builds-on`, `--supersedes`, `--defeat`, `--promising`.

**Output SPL:**

Finding mode with all options:

```spl
(claims agent:explorer
  :at "2026-03-04T12:00:00Z"
  (given finding-e3-orbit-construction)
  (meta finding-e3-orbit-construction
    (description "Can construct solutions per orbit; 4 orbits cover the full space")
    (exploration "3")
    (confidence "high")
    (approach "structural-analysis")
    (builds-on "finding-e2-symmetry-group")))
```

With `--defeat brute-force`:

```spl
(claims agent:explorer
  :at "2026-03-04T12:00:00Z"
  (given finding-e1-space-too-large)
  (given approach-brute-force-defeated)
  (meta finding-e1-space-too-large
    (description "Search space is 2^40, brute force intractable")
    (exploration "1")
    (confidence "high")
    (approach "brute-force")))
```

With `--approach structural-analysis --promising`:

```spl
(claims agent:explorer
  :at "2026-03-04T12:00:00Z"
  (given finding-e2-symmetry-group)
  (given approach-structural-analysis-promising)
  (meta finding-e2-symmetry-group
    (description "The structure has S4 symmetry")
    (exploration "2")
    (confidence "medium")
    (approach "structural-analysis")))
```

Insight mode:

```spl
(claims agent:explorer
  :at "2026-03-04T12:00:00Z"
  (given insight-symmetry-key)
  (meta insight-symmetry-key
    (description "Symmetry is the key structural property")))
```

**Post-assertion behaviour:**

After appending the claims block, the journal command:

1. Prints the assertion to stderr (same as `task assert`)
2. Runs `PostAssert` hooks
3. Syncs P2P if applicable
4. Shows next actions

### 6.3 `hence plan findings`

A filtered view of exploration-related conclusions and metadata. Works on any plan.

```bash
hence plan findings <FILE> [--json]
```

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `FILE` | positional/`-f`/`HENCE_PLAN` | yes | Plan file |
| `--json` | flag | no | Output structured JSON |

**Human-readable output:**

```
Exploration State

Approaches:
  x brute-force (DEFEATED)
  * structural-analysis (active)
  ~ algebraic (PROMISING)

Findings (3):
  e1  finding-e1-space-too-large         [high]   brute-force
      "Search space is 2^40, brute force intractable"
  e2  finding-e2-symmetry-group          [medium]  structural-analysis
      "The structure has S4 symmetry"
  e3  finding-e3-orbit-construction      [high]   structural-analysis
      "Can construct solutions per orbit" <- builds-on: finding-e2-symmetry-group

Insights:
  * insight-symmetry-key
    "Symmetry is the key structural property"

Partials: (none)
```

**JSON output:**

```json
{
  "approaches": [
    { "name": "brute-force", "status": "defeated" },
    { "name": "structural-analysis", "status": "active" },
    { "name": "algebraic", "status": "promising" }
  ],
  "findings": [
    {
      "name": "finding-e1-space-too-large",
      "exploration": 1,
      "description": "Search space is 2^40, brute force intractable",
      "confidence": "high",
      "approach": "brute-force",
      "builds_on": null,
      "supersedes": null
    }
  ],
  "insights": [
    {
      "name": "insight-symmetry-key",
      "description": "Symmetry is the key structural property"
    }
  ],
  "partials": []
}
```

**Implementation:** Load plan → reason → filter conclusions by prefix (`finding-`, `approach-`, `insight-`, `partial-`) → read metadata from theory for descriptions/confidence/links → format output.

---

## 7. Data Contracts

### CON-014.1: Discovery Template Contract

The discovery template generated by `hence plan init --template discovery` SHALL produce a valid SPL plan that:

- Passes `hence plan validate` without errors
- Declares `task-goal`, `task-explore`, `task-synthesize`, `task-decompose-goal`
- Declares metadata for all four tasks with `description` and `acceptance` keys
- `task-goal` has no readiness rule (Backlog — it is decomposed, not executed directly)
- Contains readiness rules: explore always ready, synthesize gated on `ready-to-synthesize`, decompose-goal gated on `completed-synthesize`
- Contains assignment rules for a default agent (explore, synthesize, decompose-goal — not goal)

### CON-014.2: Journal Output Contract

The `hence plan journal` command SHALL produce a `(claims ...)` block that:

- Is valid SPL (parseable by `spindle-parser`)
- Contains `agent:NAME` identity attribution
- Contains `:at "TIMESTAMP"` in ISO 8601 format
- Contains `(given FACT-NAME)` for the primary finding/insight/partial
- Optionally contains `(given approach-NAME-defeated)` when `--defeat` is used
- Optionally contains `(given approach-NAME-promising)` when `--promising` is used
- Contains `(meta FACT-NAME ...)` with at least a `description` key
- Contains `exploration`, `confidence`, `approach`, `builds-on`, `supersedes` meta keys only when the corresponding flags are provided

### CON-014.3: Findings Output Contract (JSON)

The `hence plan findings --json` command SHALL produce a JSON object with the following schema:

```json
{
  "approaches": [
    {
      "name": "string (approach name without 'approach-' prefix)",
      "status": "string ('active' | 'defeated' | 'promising')"
    }
  ],
  "findings": [
    {
      "name": "string (full finding name, e.g., 'finding-e1-slug')",
      "exploration": "number | null",
      "description": "string | null",
      "confidence": "string | null ('high' | 'medium' | 'low')",
      "approach": "string | null",
      "builds_on": "string | null",
      "supersedes": "string | null"
    }
  ],
  "insights": [
    {
      "name": "string (full insight name, e.g., 'insight-slug')",
      "description": "string | null"
    }
  ],
  "partials": [
    {
      "name": "string (full partial name, e.g., 'partial-slug')",
      "description": "string | null"
    }
  ]
}
```

All arrays MAY be empty. The object SHALL always contain all four keys.

**Approach status resolution:** When multiple status facts exist for the same approach, status is resolved by precedence: `defeated > promising > active`. Each approach appears exactly once in the `approaches` array.

### CON-014.4: Naming Convention Contract

The following naming conventions are enforced by `hence plan journal` and expected by `hence plan findings`:

| Fact pattern | Produced by | Example |
|--------------|------------|---------|
| `finding-eN-slug` | `--exploration N --finding slug` | `finding-e3-orbit-construction` |
| `approach-NAME-defeated` | `--defeat NAME` | `approach-brute-force-defeated` |
| `approach-NAME-promising` | `--approach NAME --promising` | `approach-structural-analysis-promising` |
| `insight-slug` | `--insight slug` | `insight-symmetry-key` |
| `partial-slug` | `--partial slug` | `partial-orbit-3-incomplete` |

The `findings` command discovers approach names by scanning for:
- Conclusions matching `approach-*-defeated` (strip suffix → approach name, status = defeated)
- Conclusions matching `approach-*-promising` (strip suffix → approach name, status = promising)
- Meta `approach` values on findings (approach name, status = active unless overridden)

Status precedence applies per approach: defeated > promising > active.

### CON-014.5: Text Escaping Contract

The `--description`, `--builds-on`, `--supersedes`, and other string-valued flags produce SPL string literals inside `(meta ...)` blocks. The journal command SHALL escape the following characters to ensure valid SPL output:

| Character | Escaping |
|-----------|----------|
| `"` (double quote) | `\"` |
| `\` (backslash) | `\\` |
| newline | `\n` |

The escaping is applied before wrapping the value in double quotes. The resulting `(meta ...)` block SHALL always produce valid SPL parseable by `spindle-parser`.

Slugs (`--finding`, `--insight`, `--partial`, `--approach`, `--defeat`) are validated to contain only `[a-z0-9-]` (lowercase alphanumeric and hyphens) and are NOT escaped — invalid characters produce a validation error.

---

## 8. Functional Requirements

### REQ-014.1: Discovery Template

The system SHALL provide a `--template` flag on `hence plan init` that accepts `"default"` or `"discovery"` FOR any valid output file path WITH the template content conforming to CON-014.1.

**Acceptance Criteria:**
- [ ] `hence plan init --template discovery plan.spl` creates a valid SPL plan
- [ ] `hence plan validate plan.spl` passes without errors on the generated template
- [ ] The template contains `task-goal`, `task-explore`, `task-synthesize`, `task-decompose-goal` with metadata
- [ ] `task-goal` has no readiness rule and appears in Backlog (decomposition target, not directly executed)
- [ ] The template contains readiness rules matching the exploration lifecycle
- [ ] `hence plan init plan.spl` (no `--template`) continues to produce the existing default template
- [ ] `hence plan init --template default plan.spl` produces the same output as no `--template`
- [ ] `hence plan init --template unknown plan.spl` produces an error listing valid templates
- [ ] Title and date are derived from filename and current date (same as existing init)

**Trace:**
- TEST-014.1
- CON-014.1

---

### REQ-014.2: Journal Command — Finding Mode

The system SHALL provide a `hence plan journal` command that records structured exploration findings as claims blocks in the plan file FOR any valid plan and agent combination WITH output conforming to CON-014.2 and escaping conforming to CON-014.5.

**Acceptance Criteria:**
- [ ] `hence plan journal plan.spl --exploration 1 --finding "slug" --description "text"` appends a valid claims block containing `(given finding-e1-slug)` and `(meta finding-e1-slug (description "text") (exploration "1"))`
- [ ] `--confidence high` adds `(confidence "high")` to the meta block
- [ ] `--approach structural-analysis` adds `(approach "structural-analysis")` to the meta block
- [ ] `--builds-on finding-e2-symmetry-group` adds `(builds-on "finding-e2-symmetry-group")` to the meta block
- [ ] `--supersedes finding-e1-old` adds `(supersedes "finding-e1-old")` to the meta block
- [ ] `--defeat brute-force` additionally asserts `(given approach-brute-force-defeated)` in the same claims block
- [ ] `--approach structural-analysis --promising` additionally asserts `(given approach-structural-analysis-promising)` in the same claims block
- [ ] The claims block includes agent identity and ISO 8601 timestamp
- [ ] The appended SPL is valid (passes `parse_spl_string()`)
- [ ] Double quotes, backslashes, and newlines in `--description` are escaped per CON-014.5
- [ ] PostAssert hooks are run after assertion
- [ ] P2P sync is triggered if applicable
- [ ] Next actions are shown after assertion
- [ ] Agent is resolved via `--agent` flag > `HENCE_AGENT` env var > Ed25519 identity (same as `task assert`)
- [ ] The command works on any plan, not only discovery-template plans

**Trace:**
- TEST-014.2
- CON-014.2, CON-014.5

---

### REQ-014.3: Journal Command — Insight Mode

The system SHALL accept `--insight slug` as an alternative to `--exploration N --finding slug`, recording `(given insight-slug)` with metadata FOR any valid plan file WITH the same agent identity, timestamp, and escaping semantics as finding mode.

**Acceptance Criteria:**
- [ ] `hence plan journal plan.spl --insight "symmetry-key" --description "text"` appends `(given insight-symmetry-key)` with metadata
- [ ] `--insight` is mutually exclusive with `--finding`, `--exploration`, and `--partial`
- [ ] `--confidence`, `--approach`, `--builds-on`, `--supersedes`, `--defeat`, `--promising` are accepted in insight mode
- [ ] `--description` is required in insight mode

**Trace:**
- TEST-014.3
- CON-014.2

---

### REQ-014.4: Journal Command — Partial Mode

The system SHALL accept `--partial slug` as an alternative to `--exploration N --finding slug`, recording `(given partial-slug)` with metadata FOR any valid plan file WITH the same agent identity, timestamp, and escaping semantics as finding mode.

**Acceptance Criteria:**
- [ ] `hence plan journal plan.spl --partial "orbit-3-incomplete" --description "text"` appends `(given partial-orbit-3-incomplete)` with metadata
- [ ] `--partial` is mutually exclusive with `--finding`, `--exploration`, and `--insight`
- [ ] `--confidence`, `--approach`, `--builds-on`, `--supersedes`, `--defeat`, `--promising` are accepted in partial mode
- [ ] `--description` is required in partial mode

**Trace:**
- TEST-014.4
- CON-014.2

---

### REQ-014.5: Journal Command — Validation

The system SHALL validate journal input and produce clear error messages FOR invalid combinations of flags.

**Acceptance Criteria:**
- [ ] Missing `--description` produces error: "Missing required flag: --description"
- [ ] `--finding` without `--exploration` produces error: "--finding requires --exploration"
- [ ] `--exploration` without `--finding` produces error: "--exploration requires --finding"
- [ ] `--finding` with `--insight` produces error: "--finding and --insight are mutually exclusive"
- [ ] `--finding` with `--partial` produces error: "--finding and --partial are mutually exclusive"
- [ ] `--insight` with `--partial` produces error: "--insight and --partial are mutually exclusive"
- [ ] `--promising` without `--approach` produces error: "--promising requires --approach"
- [ ] `--defeat` and `--promising` for the same approach are both accepted (different facts; `findings` resolves via precedence: defeated > promising > active)
- [ ] `--confidence` value not in `{"high", "medium", "low"}` produces error listing valid values
- [ ] Slugs (`--finding`, `--insight`, `--partial`, `--approach`, `--defeat`) containing characters outside `[a-z0-9-]` produce error

**Trace:**
- TEST-014.5

---

### REQ-014.6: Findings Command

The system SHALL provide a `hence plan findings` command that displays a filtered view of exploration-related conclusions (findings, approaches, insights, partials) and their metadata FOR any valid plan file WITH output conforming to CON-014.3 when `--json` is used.

**Acceptance Criteria:**
- [ ] `hence plan findings plan.spl` displays human-readable exploration state
- [ ] Approaches are listed with resolved status (defeated > promising > active)
- [ ] Findings are listed with exploration number, confidence, approach, and builds-on links
- [ ] Insights are listed with descriptions
- [ ] Partials are listed with descriptions
- [ ] Findings are sorted by exploration number ascending; ties broken by slug lexicographic ascending
- [ ] `hence plan findings plan.spl --json` outputs JSON conforming to CON-014.3
- [ ] A plan with no exploration-related facts shows "No exploration findings recorded" (human) or empty arrays (JSON)
- [ ] Approach discovery works by scanning: `approach-*-defeated`, `approach-*-promising`, and `approach` meta values on findings
- [ ] P2P pre-sync is triggered if applicable
- [ ] The command works on any plan, not only discovery-template plans

**Trace:**
- TEST-014.6
- CON-014.3

---

## 9. Non-Functional Requirements

### NFR-014.1: Journal Latency

The `hence plan journal` command SHALL complete WITHIN 2 seconds (excluding file I/O and P2P sync) UNDER plans with up to 100 findings WITH 95th percentile confidence.

**Rationale:** Journal follows the same pattern as `task assert` — SPL generation, parse validation, file append. No reasoning is required.

**Trace:**
- TEST-014.7

### NFR-014.2: Findings Latency

The `hence plan findings` command SHALL complete WITHIN 2 seconds (excluding file I/O and P2P sync) UNDER plans with up to 100 tasks and 200 findings WITH 95th percentile confidence.

**Rationale:** Findings loads and reasons over the plan (same as `plan board`), then filters conclusions. Performance should be comparable to `plan summary`.

**Trace:**
- TEST-014.8

---

## 10. Architecture Decisions

### ADR-014.1: Plan-Agnostic Commands vs Plan-Type Gating

**Context:** Should `journal` and `findings` only work on plans created with `--template discovery`, or on any plan?

**Options considered:**

1. **Plan-type gating**: Require `(meta plan (type "discovery"))` for journal/findings to work. Error on non-discovery plans.
2. **Plan-agnostic**: Commands work on any plan. They scan conclusions by prefix — if exploration facts exist, they're shown; if not, the output is empty.

**Decision:** Option 2 — plan-agnostic commands.

**Rationale:**
- Exploration is a task-level activity, not a plan-level property. A structured plan with one hard task benefits from `journal` just as much as a greenfield discovery plan.
- Type gating would force users to choose upfront whether their plan "is a discovery plan," which contradicts the reality that exploration needs emerge during execution.
- The commands are simple prefix filters over conclusions. There is no behavioral difference that requires type discrimination.
- The discovery template is a convenience starting point, not a prerequisite.

**Consequences:**
- `journal` and `findings` produce useful output on any plan that contains exploration facts
- On plans with no exploration facts, `findings` shows an empty state (not an error)
- No `(meta plan (type "discovery"))` marker is required or checked by any command

### ADR-014.2: Convenience Commands vs Pure Convention

**Context:** Should exploration be supported by new commands (`journal`, `findings`) or purely by conventions documented for use with existing commands (`task assert`, `plan status`)?

**Options considered:**

1. **Pure convention**: Document naming conventions. Agents use `task assert` to record findings. Users use `plan status | grep finding-` to query.
2. **Convenience commands**: Add `plan journal` (structured assertion) and `plan findings` (filtered query). Under the hood, `journal` produces the same claims blocks as `task assert`.
3. **Full discovery subsystem**: Add a discovery-specific data model, separate storage, dedicated API.

**Decision:** Option 2 — convenience commands.

**Rationale:**
- **Option 1** is fragile: agents must remember naming conventions, construct claims blocks manually, and grep through raw conclusions. The conventions exist only in documentation and are easily violated.
- **Option 2** encodes conventions in the CLI. `journal` enforces naming patterns, handles escaping, and produces well-formed claims. `findings` knows how to extract, resolve approach precedence, and present exploration state. The underlying data model is still standard SPL facts and meta — no new engine features.
- **Option 3** would duplicate functionality that defeasible facts + meta already provide. The whole point is that exploration works *because* hence's existing primitives (given, except, claims, meta) are general enough to represent exploration state.

**Consequences:**
- Two new command modules (~120 lines each) and one template file
- No changes to the reasoning engine, SPL parser, or core data model
- `task assert` remains fully functional for users who prefer raw SPL

### ADR-014.3: Explore Task Never Completed

**Context:** The discovery template's `explore` task is claimed/unclaimed repeatedly. Should it ever be completed?

**Decision:** The explore task is never completed. It remains ready throughout the plan lifecycle.

**Rationale:**
- Exploration is unbounded — there is no natural completion criterion
- Completing `explore` would remove it from the board, preventing further exploration
- The transition out of exploration is explicit: asserting `ready-to-synthesize` gates the synthesize task
- The explore task's metadata says `(acceptance "N/A — this task is claimed/unclaimed repeatedly")` to make this clear

**Consequences:**
- For discovery-template plans, the progress percentage (done/total) will never reach 100% if explore is counted. This is acceptable — progress is tracked via synthesize → decompose → concrete-subtask lifecycle, not by completing explore.
- For exploration within structured plans (happy path 4.1), the agent explores within a regular task and eventually completes it — no never-completed task exists.

### ADR-014.4: Template as Embedded String vs External File

**Context:** Should the discovery template be an external file loaded at runtime or an embedded string compiled into the binary?

**Decision:** External file in `src/commands/templates/discovery.spl`, included at compile time via `include_str!`.

**Rationale:**
- The template is plain SPL that can be validated independently (`hence plan validate src/commands/templates/discovery.spl`)
- `include_str!` embeds it in the binary, so there is no runtime file dependency
- The template file serves as self-documenting reference for the exploration pattern
- The existing default template in `init.rs` is a format string; adding `include_str!` for the discovery template is consistent with moving towards external template files

**Consequences:**
- New file: `src/commands/templates/discovery.spl`
- `init.rs` reads the template via `include_str!` and performs `{TITLE}`/`{DATE}` substitution

---

## 11. Test Specifications

### TEST-014.1: Discovery Template

**Verifies:** REQ-014.1

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Create discovery plan | `hence plan init --template discovery test.spl` | File created, contains `task-goal`, `task-explore`, `task-synthesize`, `task-decompose-goal` |
| 2 | Validate discovery plan | `hence plan validate test.spl` | No errors |
| 3 | Board shows tasks | `hence plan board test.spl` | Shows 4 tasks: goal (Backlog), explore (Ready), synthesize (Backlog), decompose-goal (Backlog) |
| 4 | Default template unchanged | `hence plan init test2.spl` | Produces existing default template (design, implement, test) |
| 5 | Explicit default template | `hence plan init --template default test3.spl` | Same output as scenario 4 |
| 6 | Unknown template | `hence plan init --template unknown test4.spl` | Exit non-zero, error lists valid templates |
| 7 | File already exists | `hence plan init --template discovery test.spl` (file exists) | Exit non-zero, "already exists" error |

### TEST-014.2: Journal — Finding Mode

**Verifies:** REQ-014.2

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Basic finding | `--exploration 1 --finding "slug" --description "text"` | Claims block with `(given finding-e1-slug)` and meta |
| 2 | All options | `--exploration 3 --finding "orbit" --description "text" --confidence high --approach sa --builds-on finding-e2-sym` | All meta keys present |
| 3 | With defeat | `--exploration 1 --finding "dead-end" --description "text" --defeat brute-force` | Contains both `(given finding-e1-dead-end)` and `(given approach-brute-force-defeated)` |
| 4 | With promising | `--exploration 2 --finding "progress" --description "text" --approach sa --promising` | Contains `(given approach-sa-promising)` |
| 5 | Valid SPL | Any valid journal command | Appended SPL passes `parse_spl_string()` |
| 6 | Agent identity | Set `HENCE_AGENT=explorer` | Claims block contains `agent:explorer` |
| 7 | Timestamp | Any command | Claims block contains `:at` with ISO 8601 timestamp |
| 8 | With supersedes | `--exploration 4 --finding "revised" --description "text" --supersedes finding-e1-original` | Meta contains `(supersedes "finding-e1-original")` |
| 9 | Description with quotes | `--description 'He said "hello"'` | Meta contains `(description "He said \"hello\"")` — valid SPL |
| 10 | Description with backslash | `--description 'path\\to\\file'` | Meta contains escaped backslashes — valid SPL |
| 11 | Description with newline | `--description "line1\nline2"` | Meta contains `(description "line1\nline2")` — valid SPL |
| 12 | On structured plan | Journal on a plan created with default template | Works; finding appended to plan |

### TEST-014.3: Journal — Insight Mode

**Verifies:** REQ-014.3

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Basic insight | `--insight "symmetry-key" --description "text"` | Claims block with `(given insight-symmetry-key)` |
| 2 | Insight with all options | `--insight "key" --description "text" --confidence high --approach sa --builds-on finding-e1-x --supersedes insight-old` | Meta includes all provided keys |
| 3 | Insight with defeat | `--insight "dead-end" --description "text" --defeat brute-force` | Contains `(given approach-brute-force-defeated)` |

### TEST-014.4: Journal — Partial Mode

**Verifies:** REQ-014.4

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Basic partial | `--partial "orbit-3-incomplete" --description "text"` | Claims block with `(given partial-orbit-3-incomplete)` |
| 2 | Partial with all options | `--partial "x" --description "text" --confidence low --approach sa --builds-on finding-e1-y --supersedes partial-old` | Meta includes all provided keys |

### TEST-014.5: Journal — Validation

**Verifies:** REQ-014.5

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Missing description | `--exploration 1 --finding "x"` | Error: missing --description |
| 2 | Finding without exploration | `--finding "x" --description "text"` | Error: --finding requires --exploration |
| 3 | Exploration without finding | `--exploration 1 --description "text"` | Error: --exploration requires --finding |
| 4 | Finding + insight | `--exploration 1 --finding "x" --insight "y" --description "text"` | Error: mutually exclusive |
| 5 | Finding + partial | `--exploration 1 --finding "x" --partial "y" --description "text"` | Error: mutually exclusive |
| 6 | Insight + partial | `--insight "x" --partial "y" --description "text"` | Error: mutually exclusive |
| 7 | Promising without approach | `--exploration 1 --finding "x" --description "text" --promising` | Error: --promising requires --approach |
| 8 | Invalid confidence | `--exploration 1 --finding "x" --description "text" --confidence extreme` | Error: invalid confidence level |
| 9 | No mode flags | `--description "text"` | Error: specify one of --finding, --insight, or --partial |
| 10 | Invalid slug characters | `--exploration 1 --finding "My Finding!" --description "text"` | Error: slug must match `[a-z0-9-]` |
| 11 | Uppercase slug | `--exploration 1 --finding "CamelCase" --description "text"` | Error: slug must match `[a-z0-9-]` |

### TEST-014.6: Findings Command

**Verifies:** REQ-014.6

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Empty plan | Any plan with no journal entries | "No exploration findings recorded" (human) or empty arrays (JSON) |
| 2 | Single finding | Plan with one journal entry | Finding listed with exploration number and description |
| 3 | Multiple findings | Plan with 3 findings across 2 approaches | Findings sorted by exploration number; approaches listed with status |
| 4 | Defeated approach | Plan with approach-brute-force-defeated | Approach shows as DEFEATED |
| 5 | Promising approach | Plan with approach-sa-promising | Approach shows as PROMISING |
| 6 | Active approach | Finding with approach meta but no defeated/promising | Approach shows as active |
| 7 | Builds-on links | Finding with builds-on meta | Link shown in output |
| 8 | JSON output | `--json` flag | Output matches CON-014.3 schema |
| 9 | Insights and partials | Plan with insight-x and partial-y | Both listed in respective sections |
| 10 | Mixed with non-exploration facts | Plan with regular tasks + exploration facts | Only exploration facts shown |
| 11 | Approach status precedence | Plan with both `approach-X-defeated` and `approach-X-promising` concluded | Approach X shows as DEFEATED (defeated > promising > active) |
| 12 | Duplicate exploration numbers | Two findings with exploration 3 but different slugs | Both listed; sorted by exploration number, then by slug lexicographically |
| 13 | On structured plan | Findings on a plan created with default template that has journal entries | Works; shows exploration state |

### TEST-014.7: Journal Latency

**Verifies:** NFR-014.1

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Small plan | Journal entry on 10-task plan | Completes in < 500ms |
| 2 | Large plan | Journal entry on 100-task, 100-finding plan | Completes in < 2s |

### TEST-014.8: Findings Latency

**Verifies:** NFR-014.2

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Small plan | Findings on 10-finding plan | Completes in < 500ms |
| 2 | Large plan | Findings on 100-task, 200-finding plan | Completes in < 2s |

---

## 12. Observability

### OBS-014.1: Journal Event Hooks

The `PostAssert` hook fires after every `hence plan journal` invocation (since journal delegates to the assert pipeline). Hook scripts receive the same `HENCE_PLAN`, `HENCE_TASK`, and `HENCE_AGENT` environment variables as regular assert hooks.

---

## 13. Implementation Notes

### Scope of changes

1. **`src/commands/templates/discovery.spl`** (new) — Discovery plan template (~60 lines of SPL). Embedded via `include_str!`.
2. **`src/commands/init.rs`** (modify) — Accept `template: &str` parameter. `"discovery"` loads embedded template with `{TITLE}`/`{DATE}` substitution. `"default"` uses existing logic.
3. **`src/commands/app.rs`** (modify) — Add `--template` flag to `Init` variant. Add `Journal` and `Findings` variants to `PlanCommands`.
4. **`src/commands/journal.rs`** (new, ~120 lines) — Follows `assert.rs` pattern. Builds SPL from flags, escapes text per CON-014.5, validates, appends, hooks, sync.
5. **`src/commands/findings.rs`** (new, ~150 lines) — Follows `summary.rs` pattern. Loads plan, reasons, filters conclusions by prefix, reads metadata, resolves approach precedence, formats output.
6. **`src/commands/mod.rs`** (modify) — Add `pub mod journal;` and `pub mod findings;`.
7. **`src/main.rs`** (modify) — Add dispatch arms for `Journal` and `Findings`. Update `print_bare_help()`.
8. **`src/task.rs`** (modify) — Add `extract_findings()`, `extract_approaches()`, `extract_insights()`, `extract_partials()` helpers following the `extract_completed()` pattern.
9. **`docs/plan-authoring.html`** (modify) — Add "Exploration Workflow" documentation section.

### No changes to

- SPL parser (`spindle-parser`)
- Reasoning engine (`spindle-core`)
- Lifecycle module (`lifecycle.rs`)
- Error types (`error.rs`)
- P2P/remote modules

### Purity Boundary Map

**Pure Core (no I/O, no shared state, deterministic):**
- `journal.rs::build_journal_spl(...)` — Constructs the claims block string from structured input. Handles text escaping.
- `findings.rs::extract_exploration_state(...)` — Filters conclusions and metadata into exploration state struct. Resolves approach precedence.
- `task.rs::extract_findings()`, `extract_approaches()`, etc. — Conclusion filtering

**Effectful Shell (orchestrates I/O, calls pure core):**
- `journal.rs::run(...)` — Resolves agent, calls builder, validates SPL, appends to file, runs hooks, syncs
- `findings.rs::run(...)` — Loads plan, reasons, calls extractor, formats and prints output

**Boundary Contracts:**
- `JournalInput` struct → `build_journal_spl()` → `String` (SPL)
- `Vec<Conclusion>` + `Theory` → `extract_exploration_state()` → `ExplorationState` struct → JSON or human text

### Migration

No breaking changes. `hence plan init` continues to work identically without `--template`. All new functionality is additive. Commands work on existing plans without modification.

---

**END OF SPECIFICATION**
