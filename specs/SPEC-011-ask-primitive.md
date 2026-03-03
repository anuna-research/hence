# SPEC-011: The Ask Primitive — Human-in-the-Loop Fact Elicitation

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-011 |
| **Title** | The Ask Primitive — Human-in-the-Loop Fact Elicitation |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-02-24 |
| **Author** | agent:architect |
| **Depends on** | REQ-005 (spawn), REQ-006 (supervision), REQ-007 (p2p-coordination) |

---

## 1. Overview

Hence plans operate on facts asserted by agents. Some facts cannot be derived autonomously — they require human judgment: which environment to target, which policy to apply, a credential, an architectural decision. Today there is no formal channel for an agent to surface this need. An agent hits an ambiguity, stalls or guesses, and the plan has no way to represent "this task is paused waiting for a human."

This specification defines the **ask primitive**: a declarative, plan-level mechanism for eliciting facts from humans. Plans declare what information they need and under what conditions; the reasoner surfaces unanswered questions as `pending-question-*` conclusions; humans answer via CLI or web in natural language; a transformer converts the answer to SPL facts that are asserted into the plan; the question closes automatically when the answer fact is present and the triggering rule's body is no longer satisfied.

The ask primitive requires **no new SPL syntax**. It is a convention over existing forms: a `(given LABEL)` fact annotated with `(meta LABEL (question "...") (for-task TASK) ...)` plus ordinary `(normally ...)` rules — one or more that derive `pending-question-LABEL` while required facts are unknown, and one or more that derive `FACT-known` markers when answer facts are present. The question closes because the need-rules' bodies become false, not through any special mechanism. The plan is the source of truth throughout.

---

## 2. User Profiles

### 2.1 Plan Author

```
# User: Plan Author
Role: Engineer writing SPL plans for multi-agent coordination
Goals:
  - Declare information the plan needs without knowing in advance who will provide it
  - Express that a task cannot proceed until a specific fact is known
  - Connect the question-closing condition to the plan's existing logic
Constraints:
  - Comfortable with SPL but should not need to write boilerplate; the pattern should be learnable in minutes
  - Needs the question to close automatically without manual cleanup
  - Must be able to express that the fact may also arrive from a non-human source (env var, prior task)
Daily workflow:
  1. Identify a fact the plan needs that no agent can determine autonomously
  2. Write (given ask-LABEL) and annotate it with (meta ask-LABEL (question "...") (for-task TASK) ...)
  3. Write one or more (normally r-need-* (not FACT-known) pending-question-LABEL) rules
  4. Write corresponding (normally r-answered-* FACT FACT-known) rules so the question closes when required facts arrive
  5. Run hence plan board to verify the question appears correctly
```

### 2.2 Human Respondent

```
# User: Human Respondent
Role: Engineer, operator, or decision-maker who answers questions about a running plan
Goals:
  - See what questions are pending without understanding SPL
  - Understand enough context to give a correct answer
  - Answer in plain English without writing SPL
  - Confirm the system's interpretation before it becomes a plan fact
Constraints:
  - May not know hence at all; should not need to
  - May be answering via hence.run web UI rather than CLI
  - May be one of several people who could answer; should not need to coordinate who answers
Daily workflow:
  1. Receive a notification or check hence inbox plan.spl
  2. Read the assembled context (plan summary, task description, agent findings, question note)
  3. Type a natural language answer
  4. Review the proposed SPL facts the transformer produced
  5. Confirm or edit, then submit
```

### 2.3 Agent Operator

```
# User: Agent Operator
Role: DevOps/platform engineer running hence agent watch in production
Goals:
  - The supervisor loop does not misread a human-blocked task as a stale or failed agent
  - Pending questions are surfaced visibly on the board and in --json output for monitoring
  - The plan resumes automatically when a question is answered, without operator intervention
Constraints:
  - Running unattended; cannot intervene manually in the supervisor loop
  - Needs pending questions to appear in structured output for alerting pipelines
  - Needs the idle timeout to be suppressed while waiting for human input
Daily workflow:
  1. Start hence agent watch plan.spl --spawn --agent claude
  2. Agent hits a task blocked on a pending question
  3. Monitoring system detects waiting-for-human-TASK on the board JSON
  4. Alert sent to relevant human via Slack/email (via post-assert hook or external tooling)
  5. Human answers; task resumes without operator action
```

---

## 3. Happy Paths

### 3.1 Happy Path: Plan Author Declares a Question, Human Answers via CLI

```
Preconditions:
  - Plan contains (given ask-db-host), (meta ask-db-host ...), and associated rules
  - hence agent watch is running the plan
  - task-deploy is ready but db-host-known and db-port-known are not derived

Steps:
  1. Reasoner evaluates plan — (not db-host-known) and (not db-port-known) are true
     → pending-question-db-host is derived
     → waiting-for-human-task-deploy is derived
     → task-deploy shows as WAITING on hence plan board
  2. Supervisor sees waiting-for-human-task-deploy, suppresses idle timeout
  3. Human runs: hence inbox plan.spl
     → Sees assembled brief: plan context, task description, agent findings, question
  4. Human runs: hence inbox answer ask-db-host plan.spl
     → Types: "use prod-db.internal, standard postgres port"
     → Transformer proposes:
          (given db-host "prod-db.internal")
          (given db-port 5432)
     → Human confirms
  5. hence asserts the proposed facts into the plan
  6. Reasoner re-evaluates: r-answered-db-host and r-answered-db-port fire
     → db-host-known and db-port-known are now derived
     → r-need-db-host and r-need-db-port rule bodies are false
     → pending-question-db-host is no longer derived
     → waiting-for-human-task-deploy is no longer derived
     → task-deploy proceeds normally

Postconditions:
  - db-host and db-port are plan facts, queryable and auditable
  - The question is closed; hence inbox no longer shows it
  - The supervisor resumes normal liveness monitoring

Failure modes:
  - Transformer produces wrong SPL → human edits before confirming
  - Human provides ambiguous answer → transformer asks for clarification before proposing SPL
  - Human declines proposed SPL → answer loop restarts
```

### 3.2 Happy Path: Human Answers via hence.run Web UI

```
Preconditions:
  - Plan is shared via hence.run or P2P passphrase
  - pending-question-db-host is derived and synced to peers

Steps:
  1. Human opens hence.run, navigates to plan
  2. "Questions" tab shows: ask-db-host [task-deploy] "What database host?"
  3. Human clicks the question, reads the assembled context card
  4. Human types answer in text field, clicks "Preview"
     → hence.run calls transformer, displays proposed SPL inline
  5. Human clicks "Assert" — facts are written into the plan
  6. Change syncs to all peers via set-union protocol
  7. Watching agents see the new facts on next poll

Postconditions:
  - Same as 3.1; question closed, facts in plan
  - No CLI interaction required from the human
```

### 3.3 Happy Path: Agent Discovers the Fact Itself (Question Never Fires)

```
Preconditions:
  - Plan contains (given ask-db-host), (meta ask-db-host ...), and associated rules
  - A prior task (task-infra) asserts (given db-host "auto-discovered.internal") and (given db-port 5432)

Steps:
  1. task-infra completes and asserts db-host and db-port as findings
  2. Reasoner evaluates: r-answered-db-host and r-answered-db-port fire
  3. (not db-host-known) and (not db-port-known) conditions in r-need-db-host and r-need-db-port are false
  4. pending-question-db-host is never derived
  5. task-deploy proceeds without a human question ever appearing

Postconditions:
  - Human was never asked; the question declaration was latent but never surfaced
  - hence inbox shows no pending questions
```

### 3.4 Happy Path: Two Humans Race to Answer (First Wins)

```
Preconditions:
  - Plan is shared P2P; alice and bob both have access
  - pending-question-db-host is visible to both

Steps:
  1. Alice runs hence inbox answer ask-db-host plan.spl, types her answer
  2. Bob sees the same question and begins answering simultaneously
  3. Alice confirms first; hence asserts her facts into the plan
  4. Plan syncs to Bob's peer; Bob's client re-evaluates
     → pending-question-db-host is already closed
     → Bob's inbox shows the question as answered
  5. Bob's in-progress answer is discarded

Postconditions:
  - Alice's answer is in the plan; Bob's is not
  - No conflict; set-union sync is idempotent
```

---

## 4. Requirements

### 4.1 Functional Requirements

#### REQ-001: Ask Convention Using Existing SPL Primitives

The system SHALL recognise the ask convention as: a `(given LABEL)` fact whose `(meta LABEL ...)` annotation includes a `question` key, a `for-task` key, and a `provides` key listing answer fact names, plus an associated `(normally r-need-LABEL ...)` rule FOR plan authors WITH no new SPL syntax required and the convention validatable by `hence plan validate` and queryable via `hence query describe LABEL`.

Trace:
- TEST-001
- CON-001

#### REQ-002: Pending Question Derivation

The system SHALL derive `pending-question-LABEL` as a defeasible conclusion whenever the associated `(normally r-need-LABEL ...)` rule fires FOR the reasoner WITH `pending-question-LABEL` appearing in `hence plan status` output and `hence plan board --json` under a dedicated `waiting` bucket.

Trace:
- TEST-002
- CON-004

#### REQ-003: Waiting-for-Human Task Status

The system SHALL derive `waiting-for-human-TASK` when any `pending-question-LABEL` with `(for-task TASK)` is currently derived, and SHALL make `waiting-for-human-TASK` available as a superiority target FOR agent operators so plan authors can write `(prefer r-waiting-for-human-TASK r-stale-vN-TASK)` to suppress idle timeouts.

Trace:
- TEST-003
- CON-005

#### REQ-004: Hence Inbox List Command

The system SHALL provide `hence inbox [file]` that lists all currently derived `pending-question-*` conclusions with their assembled context brief FOR human respondents WITH output showing: question label, associated task, question text, and how long the question has been pending.

Trace:
- TEST-004
- CON-002

#### REQ-005: Context Assembly

The system SHALL assemble a context brief for each pending question by combining: (1) plan title and description from `(meta plan ...)`, (2) task description and acceptance criteria from `(meta TASK ...)`, (3) all facts asserted by the task's agent since it last claimed the task, (4) the question's own `(context "...")` note if present, and (5) any facts named in `(show-facts ...)` FOR human respondents WITH the brief displayed before the answer prompt in `hence inbox answer` and rendered as a context card in the web UI.

Trace:
- TEST-005
- CON-002

#### REQ-006: Natural Language to SPL Transform

The system SHALL provide `hence inbox answer LABEL [file]` that: (1) displays the context brief, (2) prompts for a natural language answer, (3) calls a configured LLM provider with the full context bundle and the human's answer to produce SPL facts matching the `(provides ...)` shape, (4) displays the proposed facts for human review, and (5) on confirmation asserts them into the plan using `hence task assert` FOR human respondents WITH the transform using the globally configured provider from `~/.config/hence/config.toml`.

Trace:
- TEST-006
- CON-002
- CON-003

#### REQ-007: Human Confirmation Before Assertion

The system SHALL require explicit human confirmation before asserting transformer-produced SPL facts, providing options to confirm, decline, or edit the proposed SPL FOR human respondents WITH a decline returning to the answer prompt and an edit opening the proposed SPL in `$EDITOR`.

Trace:
- TEST-007
- CON-002

#### REQ-008: Question Closing via Rule Body Evaluation

The system SHALL close a pending question automatically when the body of every need-rule deriving `pending-question-LABEL` is no longer satisfied — specifically when the answer facts named in `(meta LABEL (provides ...))` are present and corresponding `r-answered-*` rules derive the required `FACT-known` markers — without requiring any explicit "close" command FOR all users WITH closure being a natural consequence of normal defeasible rule evaluation, requiring no new reasoning mechanism.

Trace:
- TEST-008
- CON-001

#### REQ-009: First-Wins Semantics for Concurrent Answers

The system SHALL implement first-wins semantics for concurrent answers in P2P plans: the first accepted answer closes the question, and subsequent `hence inbox answer` submissions for that label SHALL be rejected without asserting additional facts FOR agent operators WITH concurrent answers handled via the set-union sync protocol — once the answer facts are present at any peer, `r-answered-*` fires and `pending-question-LABEL` is no longer derived on all peers after sync.

Trace:
- TEST-009
- CON-002
- CON-005

#### REQ-010: Board and Status Display

The system SHALL display tasks with derived `waiting-for-human-TASK` in a distinct `WAITING` status on `hence plan board`, showing the pending question text alongside the task name, and SHALL include a `waiting` bucket in `hence plan board --json` output FOR agent operators WITH the JSON schema extended per CON-004.

Trace:
- TEST-010
- CON-004

#### REQ-011: Describe Support for Ask Declarations

The system SHALL support `hence query describe LABEL [file]` for labels that follow the ask convention (`(given LABEL)` with `(meta LABEL (question "...") ...)`), returning the question text, for-task association, context note, provides shape, and current open/closed state FOR plan authors and human respondents WITH output available in both human-readable and `--json` formats.

Trace:
- TEST-011
- CON-002

#### REQ-012: Web UI Question Answering

The system SHALL provide a Questions tab on hence.run that lists pending questions for a plan with their context cards, accepts natural language answers, displays transformer-proposed SPL for review, and asserts confirmed facts into the plan FOR human respondents WITH the web UI usable without any CLI knowledge.

Trace:
- TEST-012
- CON-006

#### REQ-013: Hook Events for Question Lifecycle

The supervisor SHALL fire a `post-question` hook when a `pending-question-LABEL` conclusion is **newly derived** (first appears in the conclusion diff between successive evaluation cycles) and a `post-question-closed` hook when a `pending-question-LABEL` conclusion **ceases to be derived** FOR agent operators and external notification systems WITH hooks following the SPEC-008/CON-004 hook contract, executed in `.hence/hooks/post-question` (local) and `~/.config/hence/hooks/post-question` (global) and provided the following additional environment variables:

```
HENCE_EVENT             post-question | post-question-closed
HENCE_QUESTION          question label (e.g. ask-db-host)
HENCE_QUESTION_TEXT     question text from (meta LABEL (question "..."))
HENCE_QUESTION_CONTEXT  context note from (meta LABEL (context "...")), empty string if absent
HENCE_TASK              for-task label (e.g. task-deploy)
HENCE_PLAN_TOKEN        hence.run plan access token, empty string if not using hence.run
```

Standard SPEC-008 variables (`HENCE_PLAN`, `HENCE_AGENT`, `HENCE_TIMESTAMP`) are also present. Hook scripts return within the SPEC-008 timeout; the supervisor does not wait for hook completion before resuming the poll cycle.

Trace:
- TEST-016
- CON-007

---

### 4.2 Non-Functional Requirements

#### NFR-001: Transform Latency

The natural language to SPL transform SHALL complete within 10 seconds UNDER normal LLM provider response times WITH 95th percentile, excluding cases where the provider itself is unavailable.

Trace:
- TEST-013
- OBS-001

#### NFR-002: Question Derivation Latency

`pending-question-LABEL` conclusions SHALL appear in `hence plan board` output within 100ms of the triggering fact being asserted UNDER plans with up to 500 rules and 2000 accumulated facts WITH 95th percentile.

Trace:
- TEST-014

#### NFR-003: Board JSON Schema Stability

The `waiting` bucket added to `hence plan board --json` SHALL be present in the response even when empty (as an empty array) to preserve schema stability FOR consumers of the JSON output.

Trace:
- TEST-015
- CON-004

---

## 5. Architecture Decisions

### ADR-001: Convention over Existing Primitives vs New SPL Form

**Context:** The ask primitive needs to live in the plan. The question is whether to introduce a new top-level SPL form `(ask LABEL ...)` or to express the entire pattern using existing forms.

| Approach | Pros | Cons |
|----------|------|------|
| New `(ask LABEL ...)` form | Explicit, discoverable, single place for all ask fields | Requires parser change in spindle-rust; adds language surface area; new form to document and maintain |
| Existing primitives: `(given LABEL)` + `(meta LABEL ...)` + `(normally ...)` rules | No parser changes; entirely in the plan's logic model; ask pattern is just a convention; hence inbox discovers asks by scanning for `question` meta key | Slightly more verbose; convention must be documented; plan validate must know the convention |

**Decision:** Express the ask primitive entirely in existing SPL primitives. No new language form.

**Rationale:**
- The ask pattern is fully expressible: `(given ask-LABEL)` declares the label; `(meta ask-LABEL (question "...") (for-task TASK) (provides FACT ...))` carries the tooling annotations; `(normally r-need-LABEL (not FACT-known) pending-question-LABEL)` is the firing rule; `(normally r-answered-LABEL FACT FACT-known)` is the closing rule. Nothing is missing.
- The question closes because the rule body `(not FACT-known)` becomes false when the answer is asserted — normal rule evaluation, no new mechanism in the reasoning engine.
- Keeping the language minimal reduces the surface area for plan authors to learn and for the parser to maintain. New language forms require parser changes in spindle-rust, documentation updates, and forward-compatibility consideration.
- `hence inbox` can discover all ask declarations by scanning for `(given LABEL)` facts whose `(meta LABEL ...)` includes a `question` key — no special AST node required.

**Consequences:**
- No changes to spindle-rust or the reasoning engine
- `hence plan validate` recognises the convention and checks: every `(given LABEL)` with a `question` meta key has an associated `(normally r-need-LABEL ...)` rule
- `hence query describe LABEL` already works for any labelled entity — no special case needed for asks

---

### ADR-002: Declarative (Plan-Level) vs Imperative (Agent-Level) Ask

**Context:** Questions could be surfaced either declaratively (the plan declares what it needs; questions arise from missing facts) or imperatively (a running agent calls `hence task ask "question" plan.spl` mid-execution).

| Approach | Pros | Cons |
|----------|------|------|
| Declarative (plan-level) | Questions are in the plan before execution; auditable; can fire from any rule, not just agent code; natural integration with undercutting; question never fires if fact arrives from elsewhere | Plan author must think ahead about what facts are needed |
| Imperative (agent-level `hence task ask`) | Agent can ask anything at runtime; no plan-author forethought needed | Questions are not in the plan until an agent runs; not auditable until fired; harder to express "close when X is asserted"; requires agent cooperation |

**Decision:** Declarative only for this specification. Imperative ask may be added in a future SPEC.

**Rationale:**
- The declarative model keeps everything in the plan's reasoning model — consistent with hence's core design principle that the plan is the source of truth.
- Questions declared in the plan are visible to reviewers before execution; imperative questions are hidden until an agent fires them.
- The undercutting rule pattern only works cleanly with declarative questions; imperative questions would require a separate "close" mechanism.
- The automatic close-when-fact-arrives behaviour (Happy Path 3.3) is impossible with imperative asks.

**Consequences:**
- Plan authors must identify information needs during plan authoring, not at agent runtime
- A future SPEC may add `hence task ask` as an imperative escape hatch for genuinely dynamic questions

---

### ADR-003: First-Wins vs Override Model for Concurrent Answers

**Context:** In P2P plans with multiple human respondents, two people may answer the same question concurrently. Three resolution models were considered.

| Model | Semantics | Complexity |
|-------|-----------|------------|
| First-wins | First accepted answer closes the question; later answer submissions for that label are rejected | Low; implemented as a pending-state check before assertion |
| Override | Later assertions can supersede earlier ones via defeasible superiority | Medium; requires plan author to express override policy |
| Quorum | Question requires N confirmations before closing | High; requires new counting mechanism outside the reasoning model |

**Decision:** First-wins, enforced by pending-state checks in the answer flow.

**Rationale:**
- First-wins is straightforward to enforce: once the first answer facts are asserted, `pending-question-LABEL` is no longer derived, and later `hence inbox answer` submissions for that label are rejected before assertion.
- The override model can be expressed by plan authors using existing `(prefer ...)` rules if needed, without building it into the ask primitive.
- Quorum would require a counting abstraction that does not exist in hence's current reasoning model and would add significant complexity for a rare use case.

**Consequences:**
- In high-stakes decisions, plan authors should name specific respondents via `(show-facts ...)` or social convention rather than relying on open answering
- A future enhancement could add `(min-respondents N)` to the ask declaration

---

### ADR-004: Transformer Invocation — Local Provider vs hence.run Hosted

**Context:** The NL→SPL transform requires an LLM call. It can run client-side (using the locally configured provider from `~/.config/hence/config.toml`) or server-side on hence.run (for the web UI and for clients without a configured provider).

| Approach | Pros | Cons |
|----------|------|------|
| Local provider only | No dependency on hence.run; uses existing provider infrastructure; private (answer text never leaves client) | Web UI cannot transform without a server-side component |
| hence.run hosted | Web UI works without client config; consistent transform quality | Answer text sent to hence.run; requires hence.run API key or plan access token |
| Both (local for CLI, hosted for web) | Best UX for each interface | Two code paths to maintain; must ensure consistent prompt/output |

**Decision:** Both: local provider for CLI (`hence inbox answer`), hence.run hosted transformer for web UI.

**Rationale:**
- The CLI has always used local providers; consistency and privacy are paramount there.
- The web UI has no local context; it must call hence.run's transformer endpoint.
- The prompt contract (CON-003) is shared; the transformer logic is the same on both sides.
- Privacy: the CLI path never sends the answer to hence.run; the web UI path does (user has explicitly chosen a hosted interface).

**Consequences:**
- CON-003 defines the shared transformer prompt contract
- hence.run must implement the transformer endpoint
- CLI and web UI must produce equivalent SPL given equivalent inputs

---

## 6. Contracts

### CON-001: Ask Convention — SPL Pattern

```
Interface: Ask pattern using existing SPL primitives (no new syntax)

Full pattern:

  ; 1. Declare the ask label as a given fact
  (given ask-LABEL)

  ; 2. Annotate with tooling metadata using existing (meta ...)
  (meta ask-LABEL
    (question STRING)          ; Required: question text for humans
    (for-task TASK-LABEL)      ; Required: which task this question blocks
    (context  STRING)          ; Optional: focused note for the human
    (show-facts LITERAL ...)   ; Optional: additional facts to surface in context brief
    (provides FACT-LABEL ...)) ; Required: names of facts the answer should produce

  ; 3. Annotate each answer fact with its type and description
  (meta FACT-LABEL
    (type TYPE)                ; string | int | float | bool
    (description STRING))

  ; 4. One or more rules that keep the question pending while required facts are unknown
  (normally r-need-LABEL-FACT
    (not FACT-known)
    pending-question-LABEL)

  ; 5. Corresponding rules that mark each fact as known when it appears
  (normally r-answered-LABEL-FACT
    FACT
    FACT-known)

  ; pending-question-LABEL closes naturally once all r-need-LABEL-* bodies are false.

Concrete example:

  (given ask-db-host)

  (meta ask-db-host
    (question "What database host should the API connect to?")
    (for-task task-deploy)
    (context  "First deploy to staging — no database exists yet")
    (provides db-host db-port))

  (meta db-host (type string) (description "hostname or IP address"))
  (meta db-port (type int)    (description "port number, default 5432"))

  (normally r-need-db-host
    (not db-host-known)
    pending-question-db-host)

  (normally r-need-db-port
    (not db-port-known)
    pending-question-db-host)

  (normally r-answered-db-host
    db-host
    db-host-known)

  (normally r-answered-db-port
    db-port
    db-port-known)

Discovery by hence inbox:
  Scans for (given LABEL) facts whose (meta LABEL ...) includes a (question ...) key.
  No special AST node required.

Validation checks (hence plan validate):
  - Every (given LABEL) with a (question) meta key MUST have at least one rule deriving pending-question-LABEL
  - (for-task TASK) MUST reference a declared task label
  - (provides FACT ...) MUST list at least one fact name

Implements:
- REQ-001
- REQ-008

Verified by:
- TEST-001
- TEST-008
```

### CON-002: Hence Inbox CLI Interface

```
Interface: hence inbox subcommand

Commands:
  hence inbox [file] [--json]
    Lists all currently pending questions.
    Output columns: label, for-task, question text, pending duration
    --json: array of question objects (see schema below)

  hence inbox answer LABEL [file] [--json]
    Interactive answer flow:
      1. Display assembled context brief
      2. Prompt for natural language answer
      3. Call transformer; display proposed SPL
      4. Prompt: [Y/n/edit]
         Y      → re-check label is still pending; if pending, assert facts and print confirmation; if closed, abort with exit code 2
         n      → discard, return to step 2
         edit   → open proposed SPL in $EDITOR, re-confirm on save

  hence inbox answer LABEL [file] --answer "TEXT" [--yes]
    Non-interactive: pass answer text directly; --yes skips confirmation.
    Intended for scripting and testing.

JSON schema for inbox list:
  [
    {
      "label":    "ask-db-host",
      "for_task": "task-deploy",
      "question": "What database host should the API connect to?",
      "context":  "First deploy to staging — no database exists yet",
      "provides": [
        { "fact": "db-host", "type": "string", "description": "hostname or IP" },
        { "fact": "db-port", "type": "int",    "description": "port, default 5432" }
      ],
      "pending_since": "2026-02-24T10:00:00Z"
    }
  ]

Exit codes:
  0   success (list printed, including empty list, or answer asserted)
  1   LABEL not found in plan
  2   LABEL is not currently pending (already answered or closed)
  3   transformer failed
  4   user declined (non-interactive --yes mode only)

Implements:
- REQ-004
- REQ-005
- REQ-006
- REQ-007
- REQ-011

Verified by:
- TEST-004
- TEST-005
- TEST-006
- TEST-007
```

### CON-003: Natural Language to SPL Transformer Prompt Contract

```
Interface: LLM transformer call (shared between CLI and web UI)

System prompt template:
  You are converting a human answer into Spindle Lisp (SPL) facts for a hence plan.
  Output ONLY the SPL facts. No explanation, no preamble, no markdown.
  Each fact on its own line.

User prompt template:
  Plan: {plan_title}
  {plan_description}

  Task: {task_label} — {task_description}
  Acceptance: {task_acceptance}

  Recent findings by agent:
  {agent_facts}

  Note: {question_context}

  Question: {question_text}

  Expected facts:
  {provides_list}  (one line per fact: name (type): description)

  Human answer: {answer_text}

Expected output format:
  (given FACT-NAME "VALUE")   ; for string type
  (given FACT-NAME 5432)      ; for int/float type
  (given FACT-NAME true)      ; for bool type

Validation of transformer output (client-side, before presenting to human):
  - Must be parseable as valid SPL
  - Must include at least one fact for each fact name listed in (provides FACT-LABEL ...)
  - Must not include facts not listed in (provides ...)

Clarification loop:
  If the human answer is ambiguous (transformer cannot produce valid SPL with confidence),
  the transformer MAY output a single clarification question prefixed with "CLARIFY: "
  instead of SPL facts. The client MUST detect this prefix and re-prompt the human.

Implements:
- REQ-006

Verified by:
- TEST-006
```

### CON-004: Board JSON Schema Extension

```
Interface: hence plan board --json (extended)

New field:
  The top-level response object gains a "waiting" key alongside the existing
  backlog / ready / in_progress / blocked / done buckets.

  "waiting": [
    {
      "name":         "task-deploy",
      "state":        "waiting",
      "assigned_to":  [],
      "pending_questions": [
        {
          "label":    "ask-db-host",
          "question": "What database host should the API connect to?"
        }
      ],
      "meta": { ... }
    }
  ]

  The "waiting" array MUST be present even when empty (as []).

Existing buckets:
  A task in "waiting" state MUST NOT appear in any other bucket.
  The "blocked" bucket is reserved for tasks blocked by upstream failures or
  dependency chains; "waiting" is exclusively for tasks pending human input.

Implements:
- REQ-002
- REQ-010
- NFR-003

Verified by:
- TEST-010
- TEST-015
```

### CON-005: Supervision Integration Contract

```
Interface: Interaction between ask primitive and supervision (REQ-006/spawn)

Derived literals:
  waiting-for-human-TASK
    Derived when any pending-question-LABEL with (for-task TASK) is currently derived.
    Plan authors MAY write superiority rules using this literal to suppress timeouts:

    (prefer r-waiting-for-human-task-deploy r-stale-v1-task-deploy)

    hence does NOT automatically generate this preference rule; the plan author
    writes it explicitly to opt into the suppression behaviour.

Supervisor behaviour:
  The supervisor observes waiting-for-human-TASK via hence plan status.
  When present, the supervisor SHOULD log "task-deploy: waiting for human input"
  and SHOULD NOT count elapsed time toward the idle timeout.
  When waiting-for-human-TASK is no longer derived (question answered), the
  supervisor resumes normal liveness monitoring from that moment.

First-wins in P2P:
  When the first peer asserts the answer facts, the plan file is updated via set-union sync.
  Other peers observe that pending-question-LABEL is no longer derived and MUST reject
  subsequent hence inbox answer submissions for that label (no additional assertions).
  The supervisor's next poll sees the new facts, re-evaluates the reasoner, and observes
  that waiting-for-human-TASK is no longer derived.
  No explicit "resume" signal is needed.

Implements:
- REQ-003
- REQ-009

Verified by:
- TEST-003
- TEST-009
```

### CON-006: Hence.run Web UI Questions Tab

```
Interface: https://hence.run/p/{TOKEN}/questions (or P2P equivalent)

Display requirements:
  - List all pending questions with status badge (OPEN / ANSWERED)
  - Each question shows: label, for-task, question text, pending duration
  - Clicking a question expands the context card:
      Plan title + description
      Task description + acceptance criteria
      Recent agent findings (last 10 facts asserted by task's agent)
      Question context note (if present)
      Provides shape (fact names and descriptions)
  - Text area for natural language answer
  - "Preview SPL" button → calls transformer endpoint → displays proposed facts inline
  - "Assert" button → writes facts to plan → question moves to ANSWERED
  - "Edit SPL" link → expands raw SPL editor before asserting

Transformer endpoint:
  POST /api/v1/transform
  Body: { plan_context: {...}, question: {...}, answer: "string" }
  Response: { spl: "...", clarification: "..." | null }
  Auth: plan access token (same as plan sync auth)

Implements:
- REQ-012

Verified by:
- TEST-012
```

### CON-007: Question Hook Event Contract

```
Interface: post-question and post-question-closed hook events

Detection mechanism:
  The supervisor evaluates the plan on each poll cycle and maintains a set of
  currently derived pending-question-* conclusions from the previous cycle.
  On each cycle it computes the diff:
    - Newly derived:  fire post-question for each new pending-question-LABEL
    - No longer derived: fire post-question-closed for each removed pending-question-LABEL

  This diff-based approach means:
    - A question that fires and closes within a single poll cycle will fire both events
    - A question that was already pending before the supervisor started will fire
      post-question on the first poll where it is observed (not when it was first derived)

Environment variables:
  HENCE_EVENT             "post-question" or "post-question-closed"
  HENCE_QUESTION          question label (e.g. "ask-db-host")
  HENCE_QUESTION_TEXT     question text string
  HENCE_QUESTION_CONTEXT  context note string, or "" if absent
  HENCE_TASK              for-task label (e.g. "task-deploy")
  HENCE_PLAN_TOKEN        hence.run access token, or ""
  HENCE_PLAN              path to plan file
  HENCE_AGENT             current agent identity
  HENCE_TIMESTAMP         ISO 8601 timestamp of the hook invocation

Example hook script (Slack notification):
  #!/bin/sh
  # .hence/hooks/post-question
  curl -s -X POST "$SLACK_WEBHOOK_URL" \
    -H "Content-Type: application/json" \
    -d "{
      \"text\": \":question: New question for *$HENCE_TASK*: $HENCE_QUESTION_TEXT\",
      \"attachments\": [{
        \"text\": \"$HENCE_QUESTION_CONTEXT\",
        \"footer\": \"hence | $HENCE_QUESTION\"
      }]
    }"

Timeout and isolation:
  Follows SPEC-008 hook contract: hooks run in a subprocess, isolated from the
  supervisor process, with a configurable timeout (default 5s). The supervisor
  does not wait for hook completion before resuming the poll cycle.

Implements:
- REQ-013

Verified by:
- TEST-016
```

---

## 7. Test Specifications

### TEST-001: Ask Declaration Parsing and Validation

**Verifies:** REQ-001, CON-001

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Valid declaration parses | Plan with well-formed ask convention: `(given ask-db-host)` + `(meta ask-db-host (question ...) (for-task ...) (provides ...))` + associated `r-need` rule | `hence plan validate plan.spl` | No errors; ask-db-host queryable via `hence query describe` |
| 2 | Missing (provides) rejected | `(given ask-x)` with `(meta ask-x (question "?") (for-task t))` — no provides | `hence plan validate` | Error: "ask-x missing (provides) block" |
| 3 | Missing rule warned | `(given ask-x)` with question meta but no `(normally r-need-x ...)` | `hence plan validate` | Warning: "ask-x has no associated (normally r-need-x ...) rule" |
| 4 | Orphaned for-task | `(for-task task-nonexistent)` | `hence plan validate` | Error: "ask-x references unknown task 'task-nonexistent'" |
| 5 | Duplicate label rejected | Two ask-convention declarations for label `ask-x` | `hence plan validate` | Error: "duplicate ask label 'ask-x'" |

### TEST-002: Pending Question Derivation

**Verifies:** REQ-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Question fires when fact absent | `(not db-host-known)` is true | Reasoner evaluates | `pending-question-db-host` is derived |
| 2 | Question silent when facts present | `(given db-host "x")` and `(given db-port 5432)` already in plan | Reasoner evaluates | `pending-question-db-host` is NOT derived |
| 3 | Question appears in plan status | `pending-question-db-host` derived | `hence plan status plan.spl` | `+d pending-question-db-host` in output |

### TEST-003: Waiting-for-Human Status Derivation

**Verifies:** REQ-003, CON-005

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Waiting derived from pending question | `pending-question-db-host` derived; `(for-task task-deploy)` | Reasoner evaluates | `waiting-for-human-task-deploy` is derived |
| 2 | Waiting clears when question closes | `db-host` and `db-port` asserted | Reasoner re-evaluates | `waiting-for-human-task-deploy` no longer derived |
| 3 | Preference suppresses stale | Plan has `(prefer r-waiting-for-human-task-deploy r-stale-v1-task-deploy)` | Reasoner with stale asserted | `waiting-for-human-task-deploy` defeats stale conclusion |

### TEST-004: Hence Inbox List Command

**Verifies:** REQ-004, CON-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Lists pending questions | Plan with two pending questions | `hence inbox plan.spl` | Both shown with label, task, question text, duration |
| 2 | Empty inbox | No pending questions | `hence inbox plan.spl` | Output indicates no pending questions; exit 0 |
| 3 | JSON output | Pending question exists | `hence inbox plan.spl --json` | Valid JSON array matching CON-002 schema |

### TEST-005: Context Brief Assembly

**Verifies:** REQ-005, CON-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Plan and task meta included | Plan with `(meta plan ...)` and `(meta task-deploy ...)` | `hence inbox answer ask-db-host` | Brief shows plan title, task description, acceptance criteria |
| 2 | Agent findings included | Agent asserted 3 facts for task-deploy | `hence inbox answer ask-db-host` | Brief shows those 3 facts |
| 3 | show-facts surfaces cross-task facts | `(show-facts staging-region)` in ask declaration; staging-region asserted by different task | `hence inbox answer ask-db-host` | staging-region appears in brief |
| 4 | Context note shown | `(context "First deploy")` in ask declaration | `hence inbox answer ask-db-host` | "First deploy" appears as NOTE in brief |

### TEST-006: Natural Language to SPL Transform

**Verifies:** REQ-006, CON-003

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Transform produces valid SPL | Answer: "use prod-db.internal, port 5432" | Transform called | Proposed SPL: `(given db-host "prod-db.internal")` `(given db-port 5432)` |
| 2 | Transform covers all provides facts | Provides declares db-host and db-port | Answer mentions both | Both facts appear in proposed SPL |
| 3 | Clarification triggered | Answer: "yes" (too ambiguous) | Transform called | Output prefixed with "CLARIFY:"; client re-prompts human |
| 4 | Provider unavailable | LLM provider unreachable | Transform called | Error message with exit code 3; plan unchanged |

### TEST-007: Human Confirmation Flow

**Verifies:** REQ-007, CON-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Confirm asserts facts | Proposed SPL shown | User types Y | Facts asserted into plan; inbox no longer shows question |
| 2 | Decline restarts | Proposed SPL shown | User types n | Answer prompt re-displayed; plan unchanged |
| 3 | Edit opens editor | Proposed SPL shown | User types edit | $EDITOR opens with SPL; on save, re-confirm shown |
| 4 | Non-interactive confirm | `--answer "text" --yes` | Answer provided | Facts asserted without prompt; exit 0 |
| 5 | Non-interactive decline | `--answer "text" --yes`; transformer fails | Transform error | Exit code 3; plan unchanged |

### TEST-008: Question Closing via Undercutting Rule

**Verifies:** REQ-008, CON-001

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Answer closes question | `(given db-host "x")` and `(given db-port 5432)` asserted | Reasoner re-evaluates | `pending-question-db-host` no longer derived |
| 2 | Partial answer does not close | Only `db-host` asserted; `db-port` still absent | Reasoner re-evaluates | Question remains open if plan author's rule requires both |
| 3 | Non-human source closes question | Prior task asserts `db-host` and `db-port` | Reasoner re-evaluates | Question never fires; see Happy Path 3.3 |

### TEST-009: First-Wins Concurrent Answers (P2P)

**Verifies:** REQ-009, CON-002, CON-005

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | First assertion wins | Alice asserts first; Bob attempts 2s later with different value | Both synced | Alice's values in plan; question closed; Bob's submission rejected with exit code 2 |
| 2 | Second answer does not reopen question | Question closed by Alice | Bob runs `hence inbox answer ask-db-host` | Command reports "label not pending"; `hence inbox` still shows answered; no new facts asserted |

### TEST-010: Board Display of Waiting Tasks

**Verifies:** REQ-010, CON-004

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Task appears in WAITING | `waiting-for-human-task-deploy` derived | `hence plan board plan.spl` | task-deploy shown as WAITING with question text |
| 2 | WAITING bucket in JSON | Pending question exists | `hence plan board --json` | `"waiting"` array contains task-deploy entry |
| 3 | Empty waiting bucket present | No pending questions | `hence plan board --json` | `"waiting": []` present in JSON |
| 4 | Task not in other buckets | task-deploy is WAITING | `hence plan board --json` | task-deploy absent from ready, blocked, in_progress |

### TEST-011: Describe Support

**Verifies:** REQ-011, CON-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Describe shows question details | Ask-convention label `ask-db-host` in plan via `(given ask-db-host)` + `(meta ask-db-host ...)` | `hence query describe ask-db-host plan.spl` | Shows question, for-task, context, provides shape, open/closed state |
| 2 | JSON output | Same | `hence query describe ask-db-host --json` | Valid JSON with all fields |
| 3 | Unknown label | `ask-nonexistent` not in plan | `hence query describe ask-nonexistent` | Error: "unknown label 'ask-nonexistent'" |

### TEST-012: Web UI Question Answering

**Verifies:** REQ-012, CON-006

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Questions tab shows pending | Plan has pending question, shared on hence.run | Human opens questions tab | Question shown with context card |
| 2 | Preview SPL works | Human types answer, clicks Preview | Transformer called | Proposed SPL displayed inline |
| 3 | Assert writes to plan | Human clicks Assert | Facts written to plan | Question moves to ANSWERED; watching agents see facts |
| 4 | Edit SPL works | Human clicks Edit SPL | Raw SPL editor shown | Human edits; Assert writes edited SPL |

### TEST-013: Transform Latency

**Verifies:** NFR-001

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Transform under threshold | Configured provider available | Measure over 100 calls with typical context | p95 ≤ 10s |

### TEST-014: Question Derivation Latency

**Verifies:** NFR-002

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Derivation under threshold | Plan with 500 rules, 2000 facts | Assert triggering fact; measure board update | p95 ≤ 100ms |

### TEST-015: Board JSON Schema Stability

**Verifies:** NFR-003, CON-004

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | Empty waiting array present | No pending questions | `hence plan board --json` | Response contains `"waiting": []` |

### TEST-016: Question Lifecycle Hook Events

**Verifies:** REQ-013, CON-007

| # | Scenario | Given | When | Then |
|---|----------|-------|------|------|
| 1 | post-question fires on new pending question | Supervisor running; `pending-question-db-host` newly derived | Next poll cycle | `post-question` hook invoked with `HENCE_QUESTION=ask-db-host`, `HENCE_QUESTION_TEXT`, `HENCE_TASK=task-deploy` |
| 2 | post-question-closed fires when question closes | `pending-question-db-host` was derived; answer asserted; no longer derived | Next poll cycle | `post-question-closed` hook invoked with same env vars |
| 3 | No duplicate fires | `pending-question-db-host` derived across multiple poll cycles | Three poll cycles | `post-question` fires exactly once (on first appearance) |
| 4 | Both hooks fire in same cycle | Question fires and closes within one poll interval | Next poll cycle | Both `post-question` and `post-question-closed` fired (in that order) |
| 5 | Env vars populated correctly | Plan with `(context "First deploy")` | `post-question` fires | `HENCE_QUESTION_CONTEXT="First deploy"`, `HENCE_PLAN_TOKEN=""` if no token |
| 6 | Hook timeout does not block supervisor | Hook script sleeps 60s; supervisor default timeout 5s | Hook invoked | Supervisor kills hook after 5s; poll cycle resumes |

---

## 8. Observability

### OBS-001: Ask Primitive Metrics

When `HENCE_DEBUG=1` or `--verbose` is set, the system SHALL log:
- Number of pending questions per plan evaluation
- Transform call duration (ms) per `hence inbox answer` invocation
- Whether a transform resulted in clarification vs SPL output
- Time-to-answer per question (from `pending-question-LABEL` derivation to assertion)
- Hook invocation events: which hook fired, duration, exit code (`post-question`, `post-question-closed`)

Format: structured key-value pairs to stderr, consistent with existing hook/validator observability.

---

## 9. Experiment Decision

| Factor | Rating | Notes |
|--------|--------|-------|
| Problem clarity | High | The need for human-in-the-loop fact elicitation is well-understood; the use cases are clear |
| Interface stability | High | No SPL grammar extension; ask uses existing `(given)/(meta)/(normally)` forms and `hence inbox` is a new command with no existing API to break |
| Technical novelty | Low | Ask convention + rule-body closure + LLM transform call; all components are routine |
| Data certainty | High | Answer facts follow existing plan fact model; no new data structures |
| Performance risk | Low | Transform is async; no hot path is affected |
| Safety/regulatory risk | Low | Answer facts are human-confirmed before assertion; no automated writes |
| Reversibility | High | Ask-convention declarations (`(given)/(meta)/(normally)`) are additive; removing them from a plan leaves a valid plan |

**Assessment:** 0 factors rated High for novelty/performance/data risk. **Start with SDD** (no experimentation phase needed).

---

## 10. Traceability Matrix

| REQ | CON | TEST | ADR |
|-----|-----|------|-----|
| REQ-001 | CON-001 | TEST-001 | ADR-001 |
| REQ-002 | CON-004 | TEST-002 | ADR-002 |
| REQ-003 | CON-005 | TEST-003 | ADR-002 |
| REQ-004 | CON-002 | TEST-004 | — |
| REQ-005 | CON-002 | TEST-005 | — |
| REQ-006 | CON-002, CON-003 | TEST-006 | ADR-004 |
| REQ-007 | CON-002 | TEST-007 | — |
| REQ-008 | CON-001 | TEST-008 | ADR-002 |
| REQ-009 | CON-002, CON-005 | TEST-009 | ADR-003 |
| REQ-010 | CON-004 | TEST-010 | — |
| REQ-011 | CON-002 | TEST-011 | ADR-001 |
| REQ-012 | CON-006 | TEST-012 | ADR-004 |
| REQ-013 | CON-007 | TEST-016 | — |
| NFR-001 | — | TEST-013 | ADR-004 |
| NFR-002 | — | TEST-014 | — |
| NFR-003 | CON-004 | TEST-015 | — |
