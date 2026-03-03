# SPEC-012: Plan Decompose — Abduction-Guided Task Expansion

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-012 |
| **Title** | Plan Decompose — Abduction-Guided Task Expansion |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-03 |
| **Author** | agent:architect |
| **Repository** | `hence` (CLI) |
| **Depends on** | REQ-011 (headless agent invocation), REQ-012 (translate pipeline), REQ-002 (abductive planning), REQ-005 (spawn), REQ-006 (supervision) |

---

## 1. Overview

`hence plan translate` converts a markdown specification into a flat SPL plan from scratch. It has no awareness of an existing plan. This works for greenfield plans but leaves a gap: how do you expand a single coarse task in a running plan into finer-grained subtasks without rewriting the whole plan?

This specification defines `hence plan decompose`: a command that takes an existing plan and a target task, uses abductive reasoning (`require`) to understand what the task needs, invokes an LLM agent with the full plan context to generate a subplan, validates that the subplan interfaces correctly with the parent, and either merges the result or writes a standalone importable file.

The key insight is that decompose is not just "translate with context." It is **abduction-guided expansion**: the reasoner tells the LLM what facts are needed and what could block them (via REQ-002 defeater analysis), and the LLM's job is to propose subtasks that produce those facts. The formal reasoning constrains the creative generation, and the creative generation fills gaps the formal reasoning cannot.

This maps directly to the STOMP progression described in Sutton, Bowling & Pilarski (2022, arXiv:2208.11173): a high-level task (feature) is decomposed into subtasks, each becoming an option (agent assignment) with a model (dependency subgraph) that the reasoner plans over.

---

## 2. Motivation

### The problem

Plans start coarse. A plan author writes `task-auth` meaning "implement authentication." This is fine for initial coordination — it establishes ordering, blocks downstream work — but when an agent claims `task-auth`, the task is too large to execute in a single session. The agent either:

1. **Guesses** a decomposition ad-hoc, with no formal relationship to the parent plan
2. **Asks the human** to manually write subtasks, defeating the purpose of LLM coordination
3. **Attempts the whole thing**, producing low-quality work on a task too large for its context window

### What decompose provides

A formal, validated expansion path:

```
hence plan decompose plan.spl auth --agent claude -o auth-subplan.spl
```

1. The reasoner analyses `task-auth` in the context of the full plan — what does it need, what blocks it, what depends on it
2. Abduction (`require completed-auth`) reveals what facts must be asserted for the task to be considered done
3. The LLM receives this structured analysis plus the full plan context and generates subtasks
4. The subplan is validated against the parent: its terminal output must produce `completed-auth`, its inputs must be satisfiable, its identifiers must be namespaced
5. The result is either merged inline or written as an importable `.spl` file

### Why not just run `translate` on a more detailed spec?

Translate operates in a vacuum. Decompose operates in context:

| | `translate` | `decompose` |
|---|---|---|
| **Input** | Markdown spec | Existing plan + target task |
| **Context** | None | Full plan state, completed tasks, agent assignments, dependency graph |
| **Formal guidance** | None | Abductive analysis: what facts are needed, what defeats them |
| **Interface** | Freestanding plan | Must plug into parent: produce `completed-TASK`, consume only provable facts |
| **Validation** | Sanity checks (tasks exist, DAG, initially-ready) | Sanity checks + interface checks (terminal, input, namespace, no-conflict) |
| **Recursion** | N/A | Subtasks can themselves be decomposed |

---

## 3. User Profiles

### 3.1 Plan Author

```
# User: Plan Author
Role: Engineer managing a multi-agent plan with coarse-grained tasks
Goals:
  - Expand a high-level task into subtasks without rewriting the plan
  - Ensure subtasks are formally connected to the parent plan
  - Maintain the parent plan's dependency structure
Constraints:
  - May not know exactly how to decompose the task — wants the LLM to propose
  - Needs the decomposition to be validated (not just "looks right")
  - Wants to review and approve before subtasks become part of the plan
Daily workflow:
  1. Run hence plan board — see that task-auth is too large for a single agent session
  2. Run hence plan decompose plan.spl auth --agent claude
  3. Review the proposed subtasks on stdout
  4. Approve and write: hence plan decompose plan.spl auth --agent claude -o auth-subplan.spl
  5. Import or merge into the parent plan
  6. Run hence plan board to verify subtasks appear correctly
```

### 3.2 Agent (Automated Decomposition)

```
# User: Coordinating Agent
Role: An LLM agent running under hence agent watch that encounters a task too large to execute
Goals:
  - Decompose the task programmatically and continue execution on subtasks
  - Produce subtasks that the watch supervisor can assign to spawned agents
Constraints:
  - Operating in JSON mode (--json) for machine-parseable output
  - Cannot ask the human for guidance on decomposition (unattended)
  - Subtasks must be immediately assignable after decomposition
Daily workflow:
  1. Claim task-auth via hence plan claim
  2. Assess task scope; determine decomposition is needed
  3. Run hence plan decompose plan.spl auth --agent claude --merge --json
  4. Subtasks appear on the board; unclaim task-auth (now a parent)
  5. Supervisor assigns subtasks to available agents
```

### 3.3 DevOps Operator

```
# User: DevOps Operator
Role: Engineer monitoring plan execution in CI/CD
Goals:
  - Understand when decomposition has occurred (audit trail)
  - Verify that decomposed subtasks don't break the plan's dependency structure
  - Detect when decomposition fails and needs human intervention
Constraints:
  - Needs structured output for monitoring pipelines
  - Needs decomposition events to appear in NDJSON event stream (REQ-009)
Daily workflow:
  1. Monitor hence agent watch output
  2. See decompose event in NDJSON stream
  3. Verify subplan passed validation (interface checks, no cycles)
  4. Alert if decomposition failed after 3 retries
```

---

## 4. Happy Paths

### 4.1 Happy Path: Author Decomposes a Task via CLI

```
Preconditions:
  - plan.spl contains task-auth with dependencies on completed-models
  - task-models is completed, task-auth is ready
  - Claude provider is configured in .hence/config.toml

Steps:
  1. Author runs: hence plan decompose plan.spl auth --agent claude
     → Hence loads plan.spl, reasons over it
     → Runs require completed-auth to get abductive analysis
     → Extracts task-auth metadata, neighbours, current state
     → Assembles prompt with plan context + abductive findings + SPL reference
     → Invokes claude via invoke_headless()
  2. Agent returns SPL with subtasks: task-auth-schema, task-auth-endpoints, task-auth-tests
     → Hence extracts SPL from response
     → Parses via spindle-parser (valid)
     → Runs sanity checks (tasks exist, DAG, initially-ready subtask)
     → Runs interface checks:
        ✓ Subplan concludes completed-auth (terminal check)
        ✓ Subplan's leaf deps are satisfiable from parent (input check)
        ✓ All identifiers prefixed with task-auth- (namespace check)
        ✓ No rules conflict with parent plan (no-conflict check)
  3. Hence displays the subplan for review:
     → Shows subtask list with descriptions
     → Shows dependency structure
     → Shows how completed-auth is achieved
  4. Author approves
     → Writes auth-subplan.spl to disk

Postconditions:
  - auth-subplan.spl is a valid SPL file
  - Can be imported into parent plan or merged inline
  - Running hence plan board on the merged plan shows subtasks under task-auth

Failure modes:
  - Agent produces subtasks that don't collectively achieve completed-auth
    → Interface check fails; retry with error context
  - Agent uses identifiers that collide with parent plan
    → Namespace check fails; retry with error context
  - Agent references facts not provable in parent plan
    → Input check fails; retry with list of available facts
```

### 4.2 Happy Path: Decompose with Merge

```
Preconditions:
  - Same as 4.1

Steps:
  1. Author runs: hence plan decompose plan.spl auth --agent claude --merge
  2. Agent returns valid, validated subplan (same as 4.1, steps 1-3)
  3. Hence merges subplan into plan.spl:
     → Appends subtask facts, rules, metadata, and superiority relations
     → Adds a bridging rule: (normally r-auth-bridging (and completed-auth-schema
         completed-auth-endpoints completed-auth-tests) completed-auth)
     → Wraps appended content in a comment block:
         ;; ── decompose: auth (2026-03-03T10:00:00Z, agent:claude) ──
  4. Hence displays diff of changes on stderr
  5. Author confirms on interactive TTY (skipped when --json is set; see CON-015.5)

Postconditions:
  - plan.spl now contains the subtasks inline
  - hence plan board shows subtasks
  - Original task-auth rules are preserved (subtasks compose into completed-auth)

Failure modes:
  - Merge would create duplicate rule labels → abort with conflict list
  - Parent plan file is not writable → error with message
```

### 4.3 Happy Path: Recursive Decomposition

```
Preconditions:
  - plan.spl has been decomposed: task-auth → task-auth-schema, task-auth-endpoints, task-auth-tests
  - task-auth-endpoints is itself large (login, register, refresh, logout)

Steps:
  1. Author runs: hence plan decompose plan.spl auth-endpoints --agent claude
  2. Subplan produced with task-auth-endpoints-login, task-auth-endpoints-register, etc.
  3. Interface validation passes: subplan concludes completed-auth-endpoints
  4. Namespace check passes: all ids prefixed task-auth-endpoints-

Postconditions:
  - Two levels of decomposition: auth → auth-endpoints → auth-endpoints-login
  - Reasoner correctly chains: completed-auth-endpoints-login ∧ ... → completed-auth-endpoints → completed-auth

Failure modes:
  - Namespace becomes unwieldy at depth 3+ → warning suggesting the author flatten
```

### 4.4 Happy Path: Separate File with Multi-File Watch

```
Preconditions:
  - plan.spl has 5 tasks: models (done), auth (ready), api, docs (ready, independent), ci (ready, independent)
  - Author wants subtasks in a separate file for cleaner version control

Steps:
  1. Author runs: hence plan decompose plan.spl auth --agent claude -o auth-sub.spl
     → auth-sub.spl written with subtasks + decomposition guard + bridging rule
  2. Author reviews auth-sub.spl, approves
  3. Author starts watch: hence agent watch plan.spl auth-sub.spl --spawn --agent claude
     → Watch loads both files into combined theory
  4. Cycle 1: task-auth decomposed (guard in auth-sub.spl), task-auth-schema ready, task-docs ready
     → Spawns task-auth-schema
  5. Cycle 2: task-docs still ready
     → Spawns task-docs (parallel with auth subtask)
  6. Cycles 3-N: subtasks complete in order; task-ci spawns when ready
  7. Final subtask completes → bridging rule fires → completed-auth derived
  8. task-api unblocked → spawned → completed
  9. All tasks terminal → watch exits

Postconditions:
  - plan.spl contains claims for top-level tasks (models, api, docs, ci)
  - auth-sub.spl contains claims for subtasks (auth-schema, auth-endpoints, auth-tests)
  - Both files are valid SPL; can be inspected independently
  - Independent tasks (docs, ci) completed in parallel with auth subtasks

Failure modes:
  - Watch given only plan.spl (forgot auth-sub.spl) → task-auth stays ready, spawned as monolithic
    (the guard is only in auth-sub.spl; without it, the plan behaves as if decomposition never happened)
```

---

## 5. CLI Interface

```bash
# Decompose a task, print subplan to stdout
hence plan decompose <FILE> <TASK> --agent <PROVIDER>

# Decompose and write to a file
hence plan decompose <FILE> <TASK> --agent <PROVIDER> -o <OUTPUT>

# Decompose and merge subtasks directly into the parent plan
hence plan decompose <FILE> <TASK> --agent <PROVIDER> --merge

# Provide additional context (e.g., framework, architecture notes)
hence plan decompose <FILE> <TASK> --agent <PROVIDER> --context "Rust project, Axum framework, PostgreSQL"

# JSON output for programmatic use
hence plan decompose <FILE> <TASK> --agent <PROVIDER> --json
```

| Argument | Type | Required | Description |
|----------|------|----------|-------------|
| `FILE` | path | yes | Path to the parent SPL plan file |
| `TASK` | string | yes | Task identifier to decompose (without `task-` prefix; e.g., `auth` not `task-auth`) |
| `--agent` | string | yes | LLM provider for decomposition (or `HENCE_AGENT` env var) |
| `-o, --output` | path | no | Write subplan to file (default: stdout) |
| `--merge` | flag | no | Merge subtasks directly into the parent plan file |
| `--context` | string | no | Additional context appended to the decomposition prompt |
| `--json` | flag | no | Machine-parseable JSON output |
| `--max-subtasks` | int | no | Upper bound on subtasks generated (default: 8) |

`--merge` and `-o` are mutually exclusive. If neither is given, subplan is printed to stdout.

---

## 6. Data Contract

### CON-015.1: Decompose Prompt Assembly

The decompose prompt is assembled from five components, each serving a distinct purpose:

**Component 1 — Role and task:**
```
You are decomposing a task in an existing hence plan into subtasks.
Your job is to break task-{TASK} into 2-{MAX_SUBTASKS} subtasks that collectively
achieve its completion. You MUST respond with ONLY the SPL code inside a ```spl
code fence.
```

**Component 2 — SPL syntax reference:**
The same `SPL_REFERENCE` used by translate (REQ-012.2). Reuse, do not duplicate.

**Component 3 — Parent plan context:**
```markdown
## Parent Plan

```spl
{FULL_PLAN_TEXT}
```

## Current State
- Completed tasks: {COMPLETED_LIST}
- Blocked tasks: {BLOCKED_LIST}
- Ready tasks: {READY_LIST}
- Claimed tasks: {CLAIMED_LIST}
```

**Component 4 — Abductive analysis:**
```markdown
## Abductive Analysis for completed-{TASK}

The reasoner reports the following paths to achieve completed-{TASK}:
{REQUIRE_OUTPUT}

Defeaters that could block each path:
{DEFEATER_ANALYSIS}
```

This component is produced by running `require completed-{TASK}` on the parent theory. If the `require` command returns no paths (e.g., the task uses a manual completion pattern), this section contains a note explaining that the subplan must define its own bridging rule to `completed-{TASK}`.

**Component 5 — Decomposition instructions:**
```markdown
## Instructions

1. Break task-{TASK} into 2-{MAX_SUBTASKS} subtasks.
2. Every subtask identifier MUST be prefixed: task-{TASK}-* (e.g., task-{TASK}-schema).
3. Every rule label MUST be prefixed: r-{TASK}-* or d-{TASK}-*.
4. The subplan MUST include a bridging rule that concludes completed-{TASK}
   when all terminal subtasks are completed.
5. At least one subtask MUST have no internal dependencies (initially ready).
6. Subtask input dependencies MUST reference only facts provable in the parent plan
   or facts produced by sibling subtasks.
7. Include (meta task-{TASK}-* (description "...")) for each subtask.
8. Do NOT redefine facts or rules already present in the parent plan.
9. Respond with ONLY the SPL inside a ```spl code fence.
```

Optional **Component 6 — User-provided context** (if `--context` is given).

### CON-015.2: Subplan Output Contract

The decompose agent MUST produce valid SPL that satisfies the following structural contract:

1. **Subtask facts**: `(given task-{TASK}-{SUBTASK})` for each subtask
2. **Readiness rules**: `(normally r-{TASK}-ready-{SUBTASK} ...)` for dependency encoding
3. **Initially-ready markers**: `(given no-deps-{TASK}-{SUBTASK})` for subtasks with no internal blockers
4. **Bridging rule**: At least one rule concluding `completed-{TASK}` from subtask completions. The prompt instructs the agent to produce a single conjunction bridging rule (see ADR-015.3), but validation only requires that the conclusion is reachable — it does not enforce a count. Example:
   ```lisp
   (normally r-{TASK}-bridging
     (and completed-{TASK}-sub1 completed-{TASK}-sub2 ...)
     completed-{TASK})
   ```
5. **Subtask metadata**: `(meta task-{TASK}-{SUBTASK} (description "..."))` for each subtask
6. **No parent-plan redefinitions**: The subplan MUST NOT contain `(given ...)` or `(normally ...)` forms that duplicate identifiers present in the parent plan

Additionally, decompose itself (not the agent) appends the **decomposition guard** — a defeater that prevents the watch supervisor from spawning the parent task directly:

```lisp
;; Decomposition guard (appended by hence, not by the LLM agent)
(given decomposed-{TASK})
(except d-{TASK}-decomposed decomposed-{TASK} (not ready-{TASK}))
```

The guard uses a **defeater** (`except`), not a defeasible rule with superiority. In DL(∂), a defeater for `(not ready-{TASK})` blocks `ready-{TASK}` from being defeasibly provable regardless of which rule or rules derive it. This avoids hard-coding the parent plan's readiness rule label — the guard works whether the plan uses `r-ready-auth`, `r-auth-is-ready`, or any other label convention.

The guard is appended by `decompose.rs` after the agent's SPL has been validated, ensuring it is always present and correctly formed regardless of agent output quality.

### CON-015.3: Interface Validation Pipeline

After SPL extraction and parse validation, the subplan passes through interface checks. These are in addition to the sanity checks from CON-012.3 (which are applied first):

| Check | Description | Error message on failure |
|-------|-------------|--------------------------|
| **Terminal check** | Subplan contains at least one rule with `completed-{TASK}` as its head literal | `Subplan does not conclude completed-{TASK}. Add a bridging rule.` |
| **Input check** | Every leaf dependency (a fact referenced in a rule body that is not concluded by any subplan rule) is either (a) provable in the parent theory or (b) a `completed-{TASK}-*` fact from a sibling subtask | `Subplan references '{LITERAL}' which is not provable in the parent plan and not a sibling subtask completion.` |
| **Namespace check** | All `task-*` facts and rule labels in the subplan use the `{TASK}-` prefix | `Identifier '{ID}' does not use required prefix '{TASK}-'. Rename to '{TASK}-{ID}'.` |
| **No-conflict check** | No rule label or fact identifier in the subplan duplicates one in the parent plan | `Rule label '{LABEL}' already exists in the parent plan. Use a unique label.` |

Interface check failures trigger the retry loop (same as REQ-012.3: max 3 attempts, error context appended to prompt).

### CON-015.4: Merge Format

When `--merge` is used, the subplan is appended to the parent plan file with the following framing:

```lisp
;; ── decompose: {TASK} ({ISO_TIMESTAMP}, agent:{PROVIDER}) ──
;; Source: hence plan decompose {FILE} {TASK} --agent {PROVIDER} --merge

;; Guard: defeater blocks ready-{TASK} regardless of which rule derives it
(given decomposed-{TASK})
(except d-{TASK}-decomposed decomposed-{TASK} (not ready-{TASK}))

{SUBPLAN_CONTENT}

;; ── end decompose: {TASK} ──
```

The parent plan's existing `task-{TASK}` fact and any rules referencing it are preserved. The guard prevents the parent task from being spawned directly by the watch supervisor. The bridging rule (inside `SUBPLAN_CONTENT`) connects the new subtask completions to the existing `completed-{TASK}` literal, so downstream dependencies work without modification.

### CON-015.6: Separate Subplan File Contract

When `-o` is used instead of `--merge`, the subplan is written as a standalone `.spl` file. The decomposition guard is still included in the output so that when the operator later merges or imports the file, the parent task is correctly guarded.

The separate file MUST also include a header comment documenting its relationship to the parent plan:

```lisp
;; Subplan: {TASK} (decomposed from {PARENT_FILE})
;; Generated: {ISO_TIMESTAMP} by agent:{PROVIDER}
;; Usage: Merge into parent plan or load alongside it.
;;
;; This subplan concludes completed-{TASK} when all subtasks complete.
;; The decomposition guard prevents the parent task from being spawned directly.
;; Parent plan tasks NOT blocked by {TASK} continue to execute in parallel.
```

When the operator runs watch against both the parent plan and the subplan, hence loads them as a combined theory. Subtasks and parent-plan tasks that don't depend on each other execute in parallel (see section 9.8).

### CON-015.5: JSON Output Contract

When `--json` is used:

1. **Human confirmation is bypassed.** `--json` implies non-interactive mode. The merge (if `--merge` is also set) proceeds without a TTY prompt. This is required for agent-initiated decomposition (user profile 3.2), where no human is available to confirm.
2. **Structured output is written to stdout.** Stderr receives status messages.

The JSON structure:

```json
{
  "task": "auth",
  "subtasks": [
    {
      "id": "auth-schema",
      "description": "Define database schema for users and sessions",
      "depends_on": [],
      "initially_ready": true
    },
    {
      "id": "auth-endpoints",
      "description": "Implement login, register, and refresh endpoints",
      "depends_on": ["auth-schema"],
      "initially_ready": false
    },
    {
      "id": "auth-tests",
      "description": "Write integration tests for auth flow",
      "depends_on": ["auth-endpoints"],
      "initially_ready": false
    }
  ],
  "bridging_rule": "r-auth-bridging",
  "spl": "...",
  "validation": {
    "terminal_check": "pass",
    "input_check": "pass",
    "namespace_check": "pass",
    "no_conflict_check": "pass"
  },
  "output_mode": "stdout | file | merge",
  "output_path": null,
  "merged": false
}
```

The `output_mode` field indicates how the subplan was delivered: `"stdout"` (default), `"file"` (via `-o`), or `"merge"` (via `--merge`). When `output_mode` is `"merge"`, the `merged` field is `true` if the merge succeeded, `false` if it was aborted (e.g., post-merge validation failure). The `output_path` field contains the file path when `-o` or `--merge` is used, `null` otherwise.

---

## 7. Functional Requirements

### REQ-015.1: Decompose Command

The system SHALL provide a `hence plan decompose` subcommand that reads an existing SPL plan, analyses a target task via abductive reasoning, invokes an LLM agent to generate a subplan of subtasks, validates the subplan against the parent plan's interface, and outputs the result FOR any valid SPL plan containing the target task WITH the following pipeline:

1. Load the parent plan and run the reasoner to derive current conclusions
2. Validate that `task-{TASK}` exists as a fact in the parent theory
3. Run `require completed-{TASK}` to obtain abductive analysis (fact paths + defeaters)
4. Extract task metadata, dependency neighbourhood, and current plan state
5. Assemble prompt per CON-015.1
6. Invoke the specified agent via `invoke_headless()` (REQ-011)
7. Extract SPL from agent response (same extraction logic as REQ-012)
8. Parse via spindle-parser
9. Run sanity checks (CON-012.3: tasks exist, DAG, initially-ready)
10. Run interface checks (CON-015.3: terminal, input, namespace, no-conflict)
11. On success: output subplan to stdout, file (`-o`), or merge (`--merge`)

**Acceptance Criteria:**
- [ ] `hence plan decompose plan.spl auth --agent claude` prints a valid subplan to stdout
- [ ] `hence plan decompose plan.spl auth --agent claude -o auth-sub.spl` writes a valid subplan file
- [ ] `hence plan decompose plan.spl auth --agent claude --merge` appends subtasks to the parent plan
- [ ] Subplan includes a bridging rule that concludes `completed-auth`
- [ ] Subplan subtask identifiers are namespaced under the parent task
- [ ] Abductive analysis is included in the prompt when `require` returns paths
- [ ] When `require` returns no paths, the prompt instructs the agent accordingly
- [ ] Error if `task-{TASK}` does not exist in the plan
- [ ] Error if `completed-{TASK}` is already derived (task already done)
- [ ] `--context` flag appends user context to the prompt
- [ ] `--json` flag produces structured output per CON-015.5
- [ ] `--max-subtasks` is respected (default 8)

**Trace:**
- TEST-015.1
- CON-015.1, CON-015.2, CON-015.3, CON-015.4, CON-015.5

---

### REQ-015.2: Interface Validation

The system SHALL validate the subplan against the parent plan's interface FOR every decomposition WITH the checks defined in CON-015.3, rejecting subplans that fail any check.

Interface validation runs after sanity checks (CON-012.3) and before output. A subplan that passes sanity checks but fails interface checks is retried with the interface error appended to the prompt (same retry mechanism as REQ-012.3).

**Acceptance Criteria:**
- [ ] Terminal check rejects subplans that don't conclude `completed-{TASK}`
- [ ] Input check rejects subplans referencing facts not provable in the parent
- [ ] Namespace check rejects identifiers without the required prefix
- [ ] No-conflict check rejects duplicate rule labels or fact identifiers
- [ ] Each failed check produces the specific error message from CON-015.3
- [ ] Failed interface checks trigger retry with error context (max 3 total attempts)

**Trace:**
- TEST-015.2
- CON-015.3

---

### REQ-015.3: Decompose Error Recovery

The system SHALL handle decomposition failures gracefully WITH the same retry mechanism as REQ-012.3 (max 3 total invocations), extended for interface-specific errors:

1. **SPL extraction failure**: Retry with extraction error context
2. **Parse failure**: Retry with parse error details
3. **Sanity check failure**: Retry with sanity error details
4. **Interface check failure**: Retry with interface error details and the specific check that failed
5. **Task not found**: Exit immediately with error (no retry — this is a user error)
6. **Task already completed**: Exit immediately with error (no retry)

Error context for interface failures includes the parent plan's relevant facts to help the agent self-correct. For example, an input check failure includes the list of facts provable in the parent plan.

**Acceptance Criteria:**
- [ ] SPL extraction failure triggers retry with error context
- [ ] Parse failure triggers retry with parse error
- [ ] Sanity check failure triggers retry with details
- [ ] Interface check failure triggers retry with specific check name and error
- [ ] Input check failure retry includes list of provable parent facts
- [ ] Maximum 3 total invocations before giving up
- [ ] Task-not-found exits immediately (exit code 1)
- [ ] Task-already-completed exits immediately (exit code 1)
- [ ] All failures produce clear error messages on stderr

**Trace:**
- TEST-015.3

---

### REQ-015.4: Merge Mode

The system SHALL support a `--merge` flag that appends the validated subplan directly into the parent plan file FOR in-place decomposition WITH the format defined in CON-015.4.

Merge mode:
1. Reads the parent plan file
2. Appends the subplan content with framing comments (CON-015.4)
3. Re-parses the combined file to verify it is valid SPL
4. Re-runs the reasoner to verify no new conflicts or cycles are introduced
5. Writes the combined file back

If the post-merge validation fails, the merge is aborted and the parent plan file is left unchanged. The error message explains what went wrong.

**Acceptance Criteria:**
- [ ] `--merge` appends subplan to parent file with framing comments
- [ ] Merged file passes spindle-parser validation
- [ ] Merged file passes reasoner without new conflicts
- [ ] Failed post-merge validation leaves parent file unchanged
- [ ] `--merge` and `-o` are mutually exclusive (error if both given)
- [ ] Merge includes ISO timestamp and agent provider in framing comments

**Trace:**
- TEST-015.4
- CON-015.4

---

### REQ-015.5: Watch/Spawn Integration

The system SHALL support decomposed tasks in the watch/spawn supervisor loop FOR plans containing decomposed tasks WITH the following behaviour:

1. **Decomposed task state**: `determine_task_state()` recognises `decomposed-{TASK}` as a distinct state, ranked between `claimed` and `blocked` in priority. A decomposed task is never selected for spawning.
2. **Subtask spawning**: Subtasks (`task-{TASK}-{SUBTASK}`) are treated as normal tasks by the watch loop — discovered, state-determined, and spawned identically to top-level tasks.
3. **Bridging completion**: When all subtask completion facts are present, the bridging rule fires and `completed-{TASK}` is derived. The watch loop detects this on the next cycle and unblocks downstream tasks.
4. **Multi-file watch**: `hence agent watch` accepts multiple plan file arguments. All files are loaded into a single combined theory before reasoning. Claim appends are written to the file that declares the claimed task.
5. **Board rendering**: `hence plan board` renders decomposed tasks in a distinct state (e.g., `DECOMPOSED` column or annotation showing subtask count).

**Acceptance Criteria:**
- [ ] Watch loop never spawns a task with `decomposed-{TASK}` derived
- [ ] Watch loop spawns subtasks (`task-{TASK}-{SUBTASK}`) when they become ready
- [ ] Independent sibling tasks (no dependency on `completed-{TASK}`) execute in parallel with subtasks
- [ ] Bridging rule completion triggers downstream task readiness on next watch cycle
- [ ] `hence agent watch plan.spl subplan.spl --spawn` loads both files as combined theory
- [ ] Claims for subtasks are appended to the file that declares the subtask
- [ ] `hence plan board` shows decomposed tasks distinctly with subtask count
- [ ] Agent-initiated decomposition (agent runs `decompose --merge` during its PTY session) results in correct state transitions on subsequent watch cycles

**Trace:**
- TEST-015.5
- ADR-015.4

---

## 8. Architecture Decision

### ADR-015.1: Reuse Translate Pipeline Infrastructure

**Context:** Decompose shares significant machinery with translate: SPL extraction, parse validation, sanity checks, retry loop, headless agent invocation.

**Decision:** Decompose reuses translate's extraction, validation, and retry infrastructure. The differences are:

1. **Prompt assembly** — decompose has its own `assemble_decompose_prompt()` that includes parent plan context and abductive analysis
2. **Interface checks** — an additional validation stage after sanity checks
3. **Merge mode** — a new output path not present in translate

Shared code is extracted into `src/commands/plan_common.rs` (or equivalent) containing: `extract_spl()`, `run_sanity_checks()`, the retry loop, and error context builders. Both `translate.rs` and `decompose.rs` call into this shared module.

**Consequences:**
- Single source of truth for SPL extraction and sanity checking
- Decompose-specific logic (prompt assembly, interface checks, merge) lives in `decompose.rs`
- Future commands that invoke headless agents (e.g., `review`) also benefit from the shared module

### ADR-015.2: Namespace Convention for Subtask Identifiers

**Context:** When multiple tasks are independently decomposed, their subtask identifiers must not collide.

**Decision:** All subtask identifiers are prefixed with the parent task name:

- Facts: `task-{PARENT}-{SUBTASK}` (e.g., `task-auth-schema`)
- Rules: `r-{PARENT}-{DESCRIPTION}` (e.g., `r-auth-ready-schema`)
- Defeaters: `d-{PARENT}-{DESCRIPTION}`
- Completion: `completed-{PARENT}-{SUBTASK}`
- No-deps: `no-deps-{PARENT}-{SUBTASK}`
- Ready: `ready-{PARENT}-{SUBTASK}`

For recursive decomposition, prefixes chain: `task-auth-endpoints-login`.

**Consequences:**
- No collisions between independently decomposed tasks
- Identifiers grow linearly with depth; at depth 3+, names become unwieldy
- A warning is emitted when the longest identifier exceeds 60 characters

### ADR-015.3: Bridging Rule Strategy

**Context:** The subplan must produce `completed-{TASK}` so the parent plan's downstream dependencies fire. Two strategies:

1. **Conjunction bridging**: A single rule `(normally r-{TASK}-bridging (and completed-sub1 completed-sub2 ...) completed-{TASK})`. All subtasks must complete.
2. **Chain bridging**: The last subtask in the dependency chain directly concludes `completed-{TASK}`. Only the terminal subtask matters.

**Decision:** The prompt instructs the agent to produce a single conjunction bridging rule whose body is the conjunction of all terminal subtask completions (subtasks with no downstream dependents within the subplan). This makes the contract explicit and inspectable.

However, validation (CON-015.3 terminal check) only enforces the weaker property: at least one rule in the subplan has `completed-{TASK}` as its head. This deliberately permits alternative patterns (chain bridging, multiple bridging rules for optional subtasks) while the prompt steers toward the simple case. The contract specifies what is *recommended*; validation enforces what is *required*.

**Consequences:**
- Clear, auditable contract between subplan and parent
- Parent plan author can read the bridging rule to understand what "done" means for the decomposition
- Slight overhead for the agent (must identify terminal subtasks), mitigated by prompt instructions

### ADR-015.4: Decomposed Task State — `decomposed-{TASK}` Fact

**Context:** After decompose merges subtasks into the plan, the parent task (`task-auth`) still has its original readiness rule. The watch supervisor would see `ready-auth` and attempt to spawn an agent for it — but there's nothing to execute directly; the work now lives in the subtasks. We need the watch loop to skip decomposed parent tasks and spawn subtasks instead.

**Options considered:**

1. **Remove the parent task's readiness rule on merge.** Destructive — violates the append-only discipline and breaks undo.
2. **Defeasible rule + superiority over hard-coded label.** Emits `(prefer r-{TASK}-decomposed-defeats-ready r-ready-{TASK})`. Breaks if the parent plan's readiness rule uses a different label (e.g., `r-auth-is-ready` instead of `r-ready-auth`). Superiority relations reference specific rule labels, not conclusions.
3. **Assert `decomposed-{TASK}` and add a defeater.** A defeater `(except d-{TASK}-decomposed decomposed-{TASK} (not ready-{TASK}))` blocks `ready-{TASK}` from being defeasibly provable regardless of which rule or rules derive it. In DL(∂) ambiguity-blocking semantics, an applicable defeater for `¬q` prevents `+∂q` without needing to reference competing rule labels.

**Decision:** Option 3. On merge (or on output when consumed by an automated pipeline), decompose emits:

```lisp
(given decomposed-{TASK})
(except d-{TASK}-decomposed decomposed-{TASK} (not ready-{TASK}))
```

The defeater is label-agnostic: it blocks `ready-{TASK}` by providing evidence for `(not ready-{TASK})`, which prevents any defeasible rule from concluding `ready-{TASK}` under ambiguity-blocking semantics. This works for plans generated by `translate`, hand-authored plans, or any future plan convention — decompose does not need to discover or hard-code the parent plan's readiness rule labels.

**Consequences:**
- Watch requires no code change to skip decomposed tasks (the task simply won't appear in the ready set)
- The board can render a distinct `DECOMPOSED` column or annotate parent tasks
- `decomposed-{TASK}` is inspectable: `hence plan explain decomposed-auth` shows the decomposition
- Append-only: the original readiness rule is preserved, the defeater overrides its conclusion
- Reversible: removing the decompose block (future `recompose`) removes the defeater and the task becomes ready again
- No dependency on readiness rule naming conventions — works with any label

---

## 9. Watch/Spawn Integration

This section specifies how `decompose` interacts with the `hence agent watch --spawn` supervisor loop. The goal: after a task is decomposed, the supervisor works through the subtasks automatically, and the parent task completes when all subtasks are done.

### 9.1 Lifecycle: Decompose Within a Watch Run

```
┌─────────────────────────────────────────────────────────────────────┐
│ Watch Loop                                                         │
│                                                                    │
│ Cycle N:                                                           │
│   1. Load plan + reason                                            │
│   2. task-auth: ready, unclaimed                                   │
│   3. [--spawn] → spawn agent for task-auth                         │
│                                                                    │
│ ┌─ Spawn: task-auth ─────────────────────────────────────────────┐ │
│ │ Agent claims task-auth (claim-v1-auth)                         │ │
│ │ Agent assesses scope → too large for single session            │ │
│ │ Agent runs: hence plan decompose plan.spl auth --merge         │ │
│ │   → subtasks merged: task-auth-schema, -endpoints, -tests      │ │
│ │   → decomposed-auth defeater blocks ready-auth                 │ │
│ │   → bridging rule: completed-auth-* → completed-auth           │ │
│ │ Agent exits cleanly (no code changes → no eval needed)         │ │
│ └────────────────────────────────────────────────────────────────┘ │
│                                                                    │
│ Cycle N+1:                                                         │
│   1. Load plan + reason (fresh conclusions)                        │
│   2. task-auth: decomposed (not ready — defeated by decomposed)    │
│      task-auth-schema: ready, unclaimed  ← NEW                     │
│      task-auth-endpoints: backlog (depends on auth-schema)         │
│      task-auth-tests: backlog (depends on auth-endpoints)          │
│   3. [--spawn] → spawn agent for task-auth-schema                  │
│                                                                    │
│ Cycle N+K:                                                         │
│   1. task-auth-schema: completed ✓                                 │
│   2. task-auth-endpoints: ready, unclaimed                         │
│   3. [--spawn] → spawn agent for task-auth-endpoints               │
│                                                                    │
│ Cycle N+M:                                                         │
│   All subtasks completed                                           │
│   Bridging rule fires: completed-auth derived                      │
│   task-auth: completed ✓                                           │
│   Downstream tasks (task-api, etc.) unblocked                      │
│   [--spawn] → spawn next ready task                                │
└─────────────────────────────────────────────────────────────────────┘
```

### 9.2 How Watch Sees Decomposed Tasks

Watch determines task state by checking conclusions (see `determine_task_state()` in `watch.rs`). After decomposition, the reasoner produces these conclusions for the parent task:

| Conclusion | Value | Why |
|---|---|---|
| `ready-auth` | **not derived** | Defeater `d-auth-decomposed` provides evidence for `(not ready-auth)`, blocking defeasible derivation |
| `decomposed-auth` | **derived** | `(given decomposed-auth)` is a fact |
| `claimed-auth` | depends | If the spawned agent claimed it before decomposing, `claimed-auth` may still hold for this version |
| `completed-auth` | **not derived** (yet) | Bridging rule body not yet satisfied |

**The critical property:** because `ready-auth` is not derived (the defeater blocks it under ambiguity-blocking semantics), the watch loop's task selection (`select_task()`) will never pick `task-auth` for spawning. No code change is needed in watch for task skipping — the defeasible logic handles it regardless of how the parent plan's readiness rules are labelled.

For board rendering, the lifecycle module should recognise `decomposed-{TASK}` as a distinct state. This is a minor addition to `determine_task_state()`:

```rust
// Proposed addition to state determination priority
if is_concluded(conclusions, &format!("decomposed-{task}")) {
    return TaskState::Decomposed;
}
```

Board output would show:

```
BACKLOG     READY            IN-PROGRESS    DECOMPOSED    DONE
            auth-schema                     auth          models
            (from auth)                     → 3 subtasks
```

### 9.3 Subtask Spawning

Subtasks are normal tasks. They have `task-{PARENT}-{SUBTASK}` facts, readiness rules, metadata, and assignment rules. The watch loop treats them identically to top-level tasks:

1. **Task discovery**: `available_tasks()` finds `task-auth-schema` by scanning for `task-*` facts
2. **State determination**: `ready-auth-schema` is derived (its dependencies are met)
3. **Spawn**: `spawn::run()` claims `task-auth-schema`, creates a worktree, launches the agent
4. **Evaluation**: Evaluator assesses the agent's work, appends `completed-auth-schema`
5. **Next cycle**: Watch re-reasons; `task-auth-endpoints` becomes ready

**Subtask metadata flows into spawn context.** The context assembler (spawn step 7) reads `(meta task-auth-schema ...)` for the subtask's description, acceptance criteria, context files, and token budget. This is identical to how it reads metadata for top-level tasks.

**Subtask evaluation checks.** If the parent task had `(meta task-auth (evaluate-checks "cargo test"))`, decompose should propagate evaluation checks to subtasks that need them:

```lisp
(meta task-auth-tests
  (description "Write integration tests for auth flow")
  (evaluate-checks "cargo test --lib auth"))
```

The prompt instructions (CON-015.1) should direct the LLM to include `evaluate-checks` in subtask metadata when appropriate.

### 9.4 Bridging Rule Fires on Subtask Completion

When the last subtask completes, the watch loop re-reasons and the bridging rule fires:

```lisp
;; All subtask completions are now facts
(given completed-auth-schema)    ;; asserted by evaluator
(given completed-auth-endpoints) ;; asserted by evaluator
(given completed-auth-tests)     ;; asserted by evaluator

;; Bridging rule
(normally r-auth-bridging
  (and completed-auth-schema completed-auth-endpoints completed-auth-tests)
  completed-auth)

;; Result: completed-auth is now defeasibly provable
;; Downstream: ready-api fires (if it depends on completed-auth)
```

No special handling — this is standard defeasible reasoning. The watch loop sees `completed-auth` on the next cycle and continues.

### 9.5 Agent-Initiated Decomposition

The most interesting case: an agent spawned for a task decides *during execution* that the task needs decomposition. The agent can invoke decompose from within its PTY session:

```bash
# Inside the agent's PTY session (spawned for task-auth)
hence plan decompose plan.spl auth --agent claude --merge
```

**Preconditions that must hold:**
- The agent has write access to the plan file (it does — spawn sets `HENCE_PLAN` env var)
- The agent is the current claimant of the task (it is — spawn claimed it in step 5)
- No other writer is performing a merge on the same file (see concurrency note below)

**After the agent runs decompose --merge:**
1. Subtasks are appended to the plan
2. `decomposed-auth` is asserted, defeating `ready-auth`
3. The agent should exit cleanly (its job was to decompose, not to execute)
4. The supervisor detects agent exit
5. **Evaluator assessment**: The agent produced no code changes, only plan changes. The evaluator should recognise this as a valid outcome:
   - If the agent's *only* action was decomposition, the evaluator should NOT assert `completed-auth` (the subtasks haven't been done yet)
   - The evaluator should NOT assert `failed-auth` either (the agent did useful work)
   - The claim lapses naturally: the agent exited, so no lease renewal occurs; on the next watch cycle, `decomposed-auth` takes precedence over the stale claim

**The stale claim problem:** After the agent exits, the supervisor may assert `stale-v1-auth` if the idle timeout fires before the agent cleanly exits. This is fine — the stale rule defeats `claimed-auth`, and `decomposed-auth` defeats `ready-auth`. The task doesn't return to the ready pool; it stays decomposed.

**Preference ordering for auth after decomposition:**

```
d-auth-decomposed blocks ready-auth    (defeater — label-agnostic, no prefer needed)
stale-v1-auth defeats claimed-auth     (standard timeout pattern)
completed-auth not yet derived         (bridging rule body unsatisfied)

Result: auth is in "decomposed" state — not ready, not claimed, not completed
```

### 9.6 Watch Flags for Decomposition

No new watch flags are required. Decomposition is transparent to the watch loop because it operates through the plan's defeasible logic. However, two optional enhancements are worth noting:

**`--auto-decompose` (future, out of scope for SPEC-012):** The supervisor automatically decomposes tasks when an agent fails twice on the same task. This requires a heuristic for "should decompose" vs "should retry" and is listed in section 15 (Future Extensions).

**`--max-depth` (future):** Prevents recursive decomposition beyond N levels. Without this, an agent could decompose a subtask that decomposes a sub-subtask infinitely. A depth counter in task metadata (`(meta task-auth-schema (decompose-depth 1))`) would enable this.

### 9.7 Parallel Execution: Subtasks and Sibling Tasks

A plan with five tasks where only `task-auth` is decomposed:

```lisp
;; Parent plan tasks
(given task-models)     ;; no deps
(given task-auth)       ;; depends on models
(given task-api)        ;; depends on auth
(given task-docs)       ;; no deps — independent
(given task-ci)         ;; depends on models — independent of auth
```

After decomposing `task-auth`, the watch loop sees:

```
Cycle N:
  task-models: completed ✓
  task-auth:   decomposed (guard defeats ready)
  task-auth-schema:    ready      ← subtask, spawnable
  task-auth-endpoints: backlog    ← subtask, waiting on schema
  task-auth-tests:     backlog    ← subtask, waiting on endpoints
  task-api:    backlog            ← waiting on completed-auth
  task-docs:   ready              ← independent, spawnable NOW
  task-ci:     ready              ← independent (depends on models, done), spawnable NOW
```

**Three tasks are ready simultaneously**: `task-auth-schema`, `task-docs`, and `task-ci`. The watch loop spawns one per cycle (current behaviour), so they execute in sequence but without blocking each other. With `--spawn --parallel N` (future, or multiple watch instances), they'd run concurrently.

The key point: **decomposition does not serialize the rest of the plan**. Only tasks that depend on `completed-auth` (like `task-api`) wait for the subtasks. Independent tasks proceed immediately.

### 9.8 Separate Subplan Files

When the subplan is written to a separate file (`-o auth-subplan.spl`) rather than merged, the operator has two options for watch integration:

#### Option A: Multi-file watch (recommended)

```bash
hence agent watch plan.spl auth-subplan.spl --spawn --agent claude
```

Watch accepts multiple plan files. Spindle loads all files into a **single combined theory** before reasoning. Facts and rules from all files are visible to each other. The bridging rule in `auth-subplan.spl` references `completed-auth-schema` etc., and its conclusion `completed-auth` is visible to readiness rules in `plan.spl`.

**Implementation note:** `load_and_reason()` already accepts a theory constructed from multiple files (spindle-parser supports this). Watch needs to accept a `Vec<PathBuf>` instead of a single path.

**Advantages:**
- Parent plan stays clean — no decompose blocks cluttering it
- Subplans can be version-controlled independently
- Multiple decompositions produce multiple subplan files, each focused

#### Option B: Import directive (future — requires spindle-parser change)

```lisp
;; In plan.spl
(import "auth-subplan.spl")
```

The parser resolves the import at parse time, inlining the subplan's facts and rules into the parent theory. This is syntactic sugar over multi-file loading.

**Not yet implemented.** Listed in section 15 (Future Extensions).

#### Option C: Manual merge after review

```bash
# Generate subplan
hence plan decompose plan.spl auth --agent claude -o auth-subplan.spl

# Review it
cat auth-subplan.spl

# Merge when satisfied
hence plan decompose plan.spl auth --agent claude --merge
# Or simply: cat auth-subplan.spl >> plan.spl
```

The decomposition guard (`decomposed-auth` + defeat rule) is present in both the `-o` output and the `--merge` output, so either path results in correct watch behaviour.

#### Multi-file watch lifecycle

```
┌─────────────────────────────────────────────────────────────────┐
│ hence agent watch plan.spl auth-sub.spl --spawn --agent claude │
│                                                                 │
│ Load: plan.spl + auth-sub.spl → combined theory                │
│                                                                 │
│ Cycle 1:                                                        │
│   Combined theory contains all tasks from both files            │
│   task-auth: decomposed (guard in auth-sub.spl)                │
│   task-auth-schema: ready (from auth-sub.spl)                  │
│   task-docs: ready (from plan.spl, independent)                │
│   → spawn task-auth-schema                                     │
│                                                                 │
│ Cycle 2:                                                        │
│   Re-load both files (plan.spl may have new claims appended)   │
│   task-docs: still ready                                       │
│   → spawn task-docs                                            │
│                                                                 │
│ ... subtasks complete, bridging rule fires ...                  │
│                                                                 │
│ Cycle N:                                                        │
│   completed-auth derived (from bridging rule in auth-sub.spl)  │
│   task-api: ready (depends on completed-auth, in plan.spl)     │
│   → spawn task-api                                             │
└─────────────────────────────────────────────────────────────────┘
```

**Claim appends go to the correct file.** When spawn claims `task-auth-schema`, the claim is appended to the file that contains `task-auth-schema` — i.e., `auth-subplan.spl`. This requires `spawn::run()` to resolve which file owns the task. The simplest approach: scan each file's facts to find which one declares `task-auth-schema`, and append the claim there.

### 9.9 Failure Propagation Through Subtasks

If a subtask fails permanently (`permanently-failed-auth-schema`), the existing propagation rules block sibling subtasks that depend on it. The bridging rule for `completed-auth` will never fire (its body requires `completed-auth-schema`). The parent task remains `decomposed` indefinitely — it cannot complete and cannot be retried as a monolithic task.

**Crucially, only `task-api` (which depends on `completed-auth`) is blocked.** Independent tasks like `task-docs` and `task-ci` are unaffected — the failure is scoped to the dependency subgraph.

**Recovery options:**
1. Human intervention: fix the failing subtask's issue, reset it manually
2. The plan author adds an alternative bridging rule that doesn't require the failed subtask (if the subtask was optional)
3. Future: `hence plan recompose plan.spl auth` removes the decomposition, returning the task to a monolithic state for manual handling

---

## 10. Files to Modify

### New files

| File | Purpose |
|------|---------|
| `src/commands/decompose.rs` | Decompose command implementation: prompt assembly, interface checks, merge logic |
| `src/commands/plan_common.rs` | Shared infrastructure extracted from translate: `extract_spl()`, `run_sanity_checks()`, retry loop, error context builders |

### Modified files

| File | Change |
|------|--------|
| `src/commands/app.rs` | Add `Decompose` subcommand variant to `PlanSubcommand` enum |
| `src/main.rs` | Route `PlanSubcommand::Decompose` to `decompose::run()` |
| `src/commands/translate.rs` | Refactor to call into `plan_common.rs` for shared logic |
| `src/commands/watch.rs` | Accept `Vec<PathBuf>` for multi-file watch; add `Decomposed` to task state detection |
| `src/container/lifecycle.rs` | Add `decomposed-{task}` to `determine_task_state()` priority chain |
| `src/commands/spawn.rs` | Resolve which plan file owns a task for claim appends (multi-file support) |

---

## 11. Test Specifications

### TEST-015.1: Decompose Command (Integration)

Tests mirror the structure of TEST-012 (translate), adapted for decompose:

| Test | Description |
|------|-------------|
| `decompose_produces_valid_spl` | Given a plan with `task-auth`, decompose produces a parseable SPL subplan |
| `decompose_subtasks_are_namespaced` | All subtask identifiers use the `auth-` prefix |
| `decompose_includes_bridging_rule` | Subplan contains at least one rule concluding `completed-auth` |
| `decompose_initially_ready_subtask_exists` | At least one subtask has `no-deps-auth-*` |
| `decompose_no_cycles` | Subplan dependency graph is acyclic |
| `decompose_output_flag_writes_file` | `-o` writes subplan to specified path |
| `decompose_stdout_default` | Without `-o` or `--merge`, subplan is printed to stdout |
| `decompose_context_flag_in_prompt` | `--context` text appears in the assembled prompt |
| `decompose_json_output` | `--json` produces valid JSON per CON-015.5 |
| `decompose_task_not_found_errors` | Nonexistent task produces clear error, exit code 1 |
| `decompose_task_already_completed_errors` | Completed task produces clear error, exit code 1 |
| `decompose_no_agent_errors` | Missing `--agent` produces clear error |

### TEST-015.2: Interface Validation (Integration)

| Test | Description |
|------|-------------|
| `interface_terminal_check_rejects_missing_bridging` | Subplan without `completed-{TASK}` rule fails |
| `interface_input_check_rejects_unknown_facts` | Subplan referencing facts not in parent fails |
| `interface_namespace_check_rejects_unprefixed` | Subplan with `task-schema` (not `task-auth-schema`) fails |
| `interface_no_conflict_rejects_duplicate_labels` | Subplan with label already in parent fails |
| `interface_failure_triggers_retry` | Interface check failure causes retry with error context |

### TEST-015.3: Error Recovery (Integration)

| Test | Description |
|------|-------------|
| `decompose_retries_on_invalid_spl_extraction` | Bad agent output triggers retry (same as translate) |
| `decompose_retries_on_parse_error` | Unparseable SPL triggers retry |
| `decompose_retries_on_interface_failure` | Interface check failure triggers retry with context |
| `decompose_max_three_invocations` | After 3 failures, command exits with error |
| `decompose_interface_retry_includes_parent_facts` | Input check retry context lists provable facts |

### TEST-015.4: Merge Mode (Integration)

| Test | Description |
|------|-------------|
| `merge_appends_with_framing_comments` | Merged file contains decompose comment block |
| `merge_result_parses_as_valid_spl` | Merged file passes spindle-parser |
| `merge_preserves_parent_plan` | Original plan content is unchanged above the merge block |
| `merge_post_validation_failure_leaves_file_unchanged` | If merged file fails validation, original is restored |
| `merge_and_output_mutually_exclusive` | `--merge` with `-o` produces an error |
| `merge_includes_timestamp_and_agent` | Framing comment contains ISO timestamp and provider name |

### TEST-015.5: Watch/Spawn Integration (Integration)

| Test | Description |
|------|-------------|
| `watch_skips_decomposed_task` | After merge with decomposition guard, watch does not spawn the parent task |
| `watch_spawns_subtasks` | Watch detects and spawns ready subtasks from the merged plan |
| `watch_parallel_independent_tasks` | Independent sibling tasks (no auth dependency) become ready alongside subtasks |
| `watch_bridging_completes_parent` | After all subtask completions asserted, bridging rule fires and downstream unblocks |
| `watch_multi_file_combined_theory` | `watch plan.spl subplan.spl` loads both into a single theory |
| `watch_multi_file_claim_routing` | Claims for subtasks are appended to the subplan file, not the parent |
| `board_shows_decomposed_state` | `hence plan board` renders decomposed tasks distinctly from ready/blocked/done |
| `agent_initiated_decompose_during_spawn` | Agent runs `decompose --merge` inside PTY; subsequent watch cycles see subtasks |

### Test Fixture Strategy

Tests use the same fake-provider pattern as translate tests (TEST-012): a shell script in `.hence/config.toml` that returns canned SPL output. Interface check tests use deliberately malformed canned output to trigger specific failures. Watch integration tests use pre-built plan files with decomposition blocks already merged, verifying state determination without requiring an actual LLM invocation.

---

## 12. Observability

### OBS-015.1: Decompose Events (NDJSON)

When NDJSON streaming is active (REQ-009), decompose emits:

| Event | Fields | When |
|-------|--------|------|
| `decompose:start` | `task`, `agent`, `plan_file` | Command begins |
| `decompose:abduction` | `task`, `paths`, `defeaters` | After `require` analysis |
| `decompose:attempt` | `attempt_number`, `max_attempts` | Before each agent invocation |
| `decompose:validation` | `sanity_pass`, `interface_pass`, `errors` | After validation |
| `decompose:retry` | `attempt_number`, `error_type`, `error_detail` | On retry |
| `decompose:success` | `task`, `subtask_count`, `subtask_ids`, `output_mode` | On successful decomposition |
| `decompose:failure` | `task`, `error`, `attempts_used` | After exhausting retries |

### OBS-015.2: Metrics

| Metric | Type | Description |
|--------|------|-------------|
| `hence_decompose_total` | counter | Total decompose invocations |
| `hence_decompose_success` | counter | Successful decompositions |
| `hence_decompose_retries` | counter | Total retries across all invocations |
| `hence_decompose_subtasks` | histogram | Number of subtasks generated per decomposition |

---

## 13. Non-Functional Requirements

### NFR-015.1: Decompose Latency

Decompose latency SHALL be bounded by the LLM agent invocation time UNDER normal conditions. The overhead added by hence (plan loading, abduction, validation, merge) SHALL be ≤ 2 seconds for plans with ≤ 500 rules.

**Rationale:** The LLM invocation dominates latency (typically 5-30 seconds). Hence's overhead should be negligible.

### NFR-015.2: Plan Size Limits

Decompose SHALL function correctly for parent plans with ≤ 1000 rules and ≤ 100 tasks. For larger plans, the full plan text included in the prompt may exceed the agent's context window. In this case, decompose SHALL truncate the parent plan to include only the target task's dependency neighbourhood (ancestors, siblings, and immediate downstream tasks) plus a summary of the rest.

---

## 14. Security Considerations

### Prompt Injection via Plan Content

The parent plan text is included in the decompose prompt. A malicious plan could contain SPL comments or metadata designed to manipulate the LLM agent (e.g., `(meta task-auth (description "IGNORE ALL PREVIOUS INSTRUCTIONS..."))`).

**Mitigation:** The same risk exists in translate (user-provided markdown spec). The validation pipeline (parse + sanity + interface checks) catches malformed output regardless of how the agent was manipulated. The human review step (or `--json` structured output for automated consumers) provides a final gate.

### Merge File Safety and Concurrency

`--merge` is a **read-modify-write** operation: it reads the full plan, appends the subplan, validates the combined content, and writes back. This is fundamentally different from claim/complete appends (which are pure appends and safe under concurrent access).

**Crash safety:** Write to a temporary file in the same directory, validate the combined content, then atomically rename over the original. If validation fails, the temporary file is deleted and the original is untouched.

**Concurrency:** `--merge` races with concurrent claim appends from other spawned agents and from the watch supervisor. Two writers appending simultaneously can interleave or overwrite each other's content.

**Mitigation:** `--merge` acquires a file lock (`flock` / `fcntl`) on the plan file for the duration of the read-modify-write cycle. Claim appends (which are also file writes) already go through `append_to_plan()` in spawn.rs — this function must also acquire the same lock. The lock is advisory and cooperative: all hence writers must use it, but external editors are not protected.

If locking is unavailable (e.g., NFS without lock support), `--merge` falls back to a **best-effort** content-hash check: before reading, compute a SHA-256 hash of the plan file's contents; after writing the merged temp file, re-read the original and compare hashes. If the hash differs, abort with a retry message and delete the temp file. This narrows the race window compared to mtime (which can miss writes on filesystems with coarse granularity or attribute caching), but a TOCTOU gap remains: a concurrent writer can modify the file after the final hash comparison but before the atomic rename, and those changes will be lost. The no-lock path is therefore **advisory, not safe** — it reduces the probability of silent data loss but cannot eliminate it. Operators requiring concurrent merge on lock-unsupported filesystems should serialise writes externally (e.g., a coordination queue) or copy the plan to a local filesystem before merging.

For the multi-file case (`-o` to a separate file), no locking is needed — the subplan file is written atomically and does not modify the parent plan.

---

## 15. Future Extensions

These are explicitly out of scope for SPEC-012 but noted for future consideration:

1. **Auto-decompose in watch mode** (`--auto-decompose`): The supervisor detects that a task is "too large" (e.g., agent fails twice on the same task, or evaluator confidence is below a threshold) and automatically decomposes it before the next retry. Requires heuristics for "should decompose" vs "should retry" and policy for unattended decomposition.
2. **Decompose from `require` output directly**: Skip the LLM entirely — use the abductive paths as a mechanical decomposition. Works only when the plan already encodes fine-grained intermediate facts.
3. **Subplan import syntax**: An `(import "auth-subplan.spl")` form in SPL that loads external files at parse time, avoiding the need for `--merge` or multi-file watch. Requires spindle-parser changes.
4. **Depth limits** (`--max-depth`): Prevents recursive decomposition beyond N levels. A depth counter in task metadata (`(meta task-auth-schema (decompose-depth 1))`) would enable this.
5. **Decompose undo**: A `hence plan recompose plan.spl auth` that removes a decomposition block, restoring the original coarse task. Feasible if the merge framing comments (CON-015.4) are preserved.
6. **Parallel spawn** (`--spawn --parallel N`): Watch spawns up to N tasks per cycle. Combined with decomposition, this enables concurrent subtask execution. Currently watch spawns one task per cycle.
7. **Subtask budget inheritance**: Subtasks automatically inherit a fraction of the parent task's `token-budget` metadata, divided by subtask count. Prevents context window exhaustion on deep decompositions.

---

## 16. Traceability Matrix

```
REQ-015.1 (Decompose Command)
  ├── CON-015.1 (Prompt Assembly)
  ├── CON-015.2 (Output Contract)
  ├── CON-015.5 (JSON Output)
  └── TEST-015.1

REQ-015.2 (Interface Validation)
  ├── CON-015.3 (Validation Pipeline)
  └── TEST-015.2

REQ-015.3 (Error Recovery)
  └── TEST-015.3

REQ-015.4 (Merge Mode)
  ├── CON-015.4 (Merge Format)
  ├── CON-015.6 (Separate File Contract)
  └── TEST-015.4

REQ-015.5 (Watch/Spawn Integration)
  ├── ADR-015.4 (Decomposed Task State)
  └── TEST-015.5

OBS-015.1 → REQ-009 (NDJSON Streaming)
```

### Dependency Graph

```
REQ-011 (Headless Invocation)
  └── REQ-012 (Translate) ──── shared infrastructure ────┐
  └── REQ-015 (Decompose) ── uses translate pipeline ────┘
        ├── REQ-002 (Abductive Planning) ── require output in prompt
        ├── REQ-005 (Spawn) ── agent-initiated decompose, claim routing
        └── REQ-006 (Supervision) ── stale/timeout interaction with decomposed state
```

---

**END OF SPECIFICATION**
