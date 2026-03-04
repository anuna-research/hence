# SPEC-013: Decompose Stdin Mode — Agent-Reentrant Decomposition

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-013 |
| **Title** | Decompose Stdin Mode — Agent-Reentrant Decomposition |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-04 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) |
| **Depends on** | SPEC-012 (plan decompose), CON-015.1 (prompt assembly), CON-015.3 (interface validation) |

---

## 1. Overview

SPEC-012 defines `hence plan decompose` as a command that assembles a rich prompt (plan context, abductive analysis, SPL reference), invokes an LLM agent to generate a subplan, and validates the result. The current implementation delivers the prompt by spawning a **new agent process** via `invoke_headless()`.

This creates an inescapable problem: **an LLM agent cannot call `decompose` on itself.** When Claude Code runs `hence plan decompose --agent claude`, hence spawns a child `claude` process. But Claude Code blocks nested sessions — the child process detects `CLAUDECODE=1` in the environment and exits immediately. Even if the environment guard is stripped, the child competes with the parent for API connections, lock files, and rate limits. The same problem applies to any agent that uses process-level singletons or session guards.

This is not an edge case. The primary user of `decompose` is the coordinating agent (SPEC-012 user profile 3.2): an LLM agent that encounters a task too large for a single session and wants to break it down. If the agent cannot call `decompose`, the entire agent-driven decomposition workflow is broken.

The solution separates the two roles that `decompose` conflates:

1. **Orchestration** — prompt assembly, abductive analysis, validation, merge (done by `hence`)
2. **Generation** — producing SPL from a prompt (done by an LLM)

When the caller *is already an LLM*, only the orchestration is needed. The LLM can process the prompt itself. Two new flags enable this:

- `--prompt-only` — emit the assembled prompt and exit (no agent invocation, no validation)
- `--stdin` — read the LLM's SPL response from stdin instead of spawning an agent (full validation pipeline)

Together, these allow any LLM agent to decompose tasks by reusing its own inference capability, while retaining all of hence's formal validation.

---

## 2. Motivation

### The nesting problem

The current decompose architecture assumes the LLM capability is external — a process to be spawned. This assumption breaks when the caller is itself an LLM agent:

| Scenario | What happens | Result |
|----------|-------------|--------|
| Human at terminal | `hence plan decompose --agent claude` spawns a fresh `claude` process | Works |
| Claude Code agent | Same command spawns a child `claude` inside the parent session | Child rejected (`CLAUDECODE=1`), or hangs on shared resources |
| Any agent with session guards | Child process conflicts with parent | Same failure class |

### What agents actually need

The agent does not need hence to invoke an LLM — it *is* an LLM. What it needs is:

1. The **assembled prompt** — plan context, abductive analysis, SPL reference, decomposition instructions (CON-015.1 components 1–6)
2. The **validation pipeline** — parse, sanity checks, interface checks (CON-015.3) applied to the SPL it generates
3. The **merge/output** capability — write to file, merge into parent, or emit JSON

Splitting these apart lets the agent call `decompose` without spawning a nested process:

```bash
# Step 1: Get the prompt (hence does orchestration)
PROMPT=$(hence plan decompose design plan.spl --prompt-only)

# Step 2: Agent processes the prompt (agent does generation)
# ... agent reads $PROMPT, produces SPL ...

# Step 3: Feed back for validation + merge (hence does orchestration)
echo "$SPL" | hence plan decompose design plan.spl --stdin --merge
```

### Why not just have the agent write SPL and use `task assert`?

The agent *could* skip `decompose` entirely and write raw SPL. But it would lose:

- **Abductive guidance** — the `require completed-{TASK}` analysis that tells the agent what facts are needed and what could block them
- **Interface validation** — terminal check, input check, namespace check, no-conflict check (CON-015.3)
- **Decomposition guard** — the `except` defeater that prevents the parent task from being spawned directly
- **Merge framing** — timestamped comment blocks, source provenance
- **Retry-compatible error feedback** — structured error context that helps the agent self-correct

These are the valuable parts of `decompose`. The LLM invocation is the only part that needs to be swappable.

---

## 3. User Profiles

### 3.1 Coordinating Agent (Primary)

```
# User: Coordinating Agent
Role: An LLM agent (e.g., Claude Code, Codex) running a hence plan that encounters a task too large to execute directly
Goals:
  - Decompose the task using its own LLM capability (no subprocess spawning)
  - Benefit from hence's abductive analysis and formal validation
  - Merge the result back into the plan and continue execution
Constraints:
  - Cannot spawn a nested instance of itself (session guards, resource conflicts)
  - Operates programmatically (--json for machine-parseable output)
  - May need to retry if its generated SPL fails validation
Daily workflow:
  1. Claim task-auth via hence task claim
  2. Assess task scope; determine decomposition is needed
  3. Get the decomposition prompt: hence plan decompose auth plan.spl --prompt-only
  4. Process the prompt internally, generate SPL
  5. Feed back for validation: echo "$SPL" | hence plan decompose auth plan.spl --stdin --merge --json
  6. If validation fails, read error context, regenerate, retry step 5
  7. Subtasks appear on the board; continue with subtask execution
```

### 3.2 Pipeline/CI Orchestrator

```
# User: Pipeline Orchestrator
Role: A non-LLM automation script that delegates generation to an external LLM API
Goals:
  - Decompose tasks as part of an automated pipeline
  - Use a specific LLM API (not a CLI agent) for generation
  - Retain hence's full validation
Constraints:
  - Cannot use --agent because the LLM is accessed via HTTP API, not a CLI tool
  - Needs --prompt-only to get the prompt, then calls the API directly
  - Needs --stdin to feed the response back for validation
Daily workflow:
  1. PROMPT=$(hence plan decompose auth plan.spl --prompt-only)
  2. SPL=$(curl -s https://api.anthropic.com/v1/messages -d "{...prompt...}")
  3. echo "$SPL" | hence plan decompose auth plan.spl --stdin --merge --json
  4. Check exit code and JSON output for success/failure
```

### 3.3 Human Author (Existing — Unchanged)

The existing `--agent` workflow (SPEC-012 user profile 3.1) continues to work unchanged. `--prompt-only` and `--stdin` are additive; no existing behaviour is modified.

---

## 4. Happy Paths

### 4.1 Happy Path: Agent Decomposes via Prompt-Only + Stdin

```
Preconditions:
  - plan.spl contains task-design with no unmet dependencies (ready)
  - Agent is running inside a Claude Code session (cannot spawn nested claude)

Steps:
  1. Agent runs: hence plan decompose design plan.spl --prompt-only
     → Hence loads plan.spl, reasons over it
     → Runs require completed-design for abductive analysis
     → Assembles the full prompt per CON-015.1 (components 1–6)
     → Prints the prompt to stdout
     → Exits with code 0 (no agent invocation, no validation)
  2. Agent reads the prompt from stdout
     → Agent processes the prompt using its own LLM capability
     → Agent generates SPL with subtasks: task-design-research, task-design-architecture, task-design-review
  3. Agent runs: echo "$SPL" | hence plan decompose design plan.spl --stdin --merge
     → Hence loads plan.spl again
     → Reads SPL from stdin
     → Extracts SPL (same extraction logic as SPEC-012)
     → Parses via spindle-parser (valid)
     → Runs sanity checks (tasks exist, DAG, initially-ready subtask)
     → Runs interface checks (CON-015.3: terminal, input, namespace, no-conflict)
     → All checks pass
     → Appends decomposition guard + subplan to plan.spl (CON-015.4 merge format)
  4. Agent confirms merge succeeded

Postconditions:
  - plan.spl now contains subtasks under task-design
  - hence plan board shows subtasks
  - No nested agent process was spawned

Failure modes:
  - Agent generates SPL that fails interface checks
    → --stdin exits with non-zero code and error message on stderr
    → Agent reads error, regenerates SPL, retries step 3
  - Agent generates SPL that fails to parse
    → Same: non-zero exit, error on stderr, agent retries
  - Stdin is empty (agent produced no output)
    → Exit code 2, error: "No SPL received on stdin"
```

### 4.2 Happy Path: Prompt-Only with JSON

```
Preconditions:
  - Same as 4.1

Steps:
  1. Agent runs: hence plan decompose design plan.spl --prompt-only --json
     → Outputs JSON with the assembled prompt:
       {
         "task": "design",
         "prompt": "You are decomposing a task...",
         "abductive_analysis": "The reasoner reports...",
         "parent_state": { "completed": [], "ready": ["design"], ... }
       }
  2. Agent parses JSON, extracts "prompt" field
  3. Agent processes prompt, generates SPL
  4. Agent runs: echo "$SPL" | hence plan decompose design plan.spl --stdin --merge --json
     → Outputs JSON per CON-015.5 with validation results

Postconditions:
  - Fully machine-parseable round-trip; no human interaction required

Failure modes:
  - JSON parse error in agent → agent bug, not hence's concern
```

### 4.3 Happy Path: Stdin with Validation Failure and Retry

```
Preconditions:
  - plan.spl contains task-implement depending on completed-design
  - design is completed

Steps:
  1. Agent runs: hence plan decompose implement plan.spl --prompt-only
     → Gets prompt with abductive analysis
  2. Agent generates SPL but forgets the bridging rule (no rule concludes completed-implement)
  3. Agent runs: echo "$SPL" | hence plan decompose implement plan.spl --stdin --json
     → Hence reads stdin, parses SPL
     → Terminal check fails: "Subplan does not conclude completed-implement"
     → Exit code 2
     → JSON output includes validation errors:
       {
         "task": "implement",
         "error": "interface_check_failed",
         "checks": {
           "terminal_check": { "status": "fail", "message": "Subplan does not conclude completed-implement. Add a bridging rule." },
           "input_check": { "status": "pass" },
           "namespace_check": { "status": "pass" },
           "no_conflict_check": { "status": "pass" }
         },
         "spl_received": "..."
       }
  4. Agent reads the error, adds the bridging rule, retries step 3
  5. All checks pass on second attempt

Postconditions:
  - Valid subplan written/merged on second attempt
  - Agent handled retry itself (no hence-internal retry loop for --stdin)

Failure modes:
  - Agent fails to self-correct after multiple attempts → agent's responsibility to escalate or abort
```

### 4.4 Happy Path: Pipeline Orchestrator with External API

```
Preconditions:
  - plan.spl with task-auth ready
  - CI script with access to Anthropic API

Steps:
  1. Script runs: PROMPT=$(hence plan decompose auth plan.spl --prompt-only)
  2. Script calls Anthropic API: curl -s https://api.anthropic.com/v1/messages \
       -H "x-api-key: $KEY" -d '{"model":"claude-sonnet-4-6","messages":[{"role":"user","content":"'"$PROMPT"'"}]}'
  3. Script extracts content from API response
  4. Script runs: echo "$CONTENT" | hence plan decompose auth plan.spl --stdin --merge --json
  5. Script checks exit code and JSON output

Postconditions:
  - Decomposition completed using external API call
  - Full validation applied by hence

Failure modes:
  - API returns non-SPL content → extraction fails, exit code 2
  - API rate-limited → script's responsibility to retry API call
```

---

## 5. CLI Interface Changes

### Existing interface (unchanged)

```bash
hence plan decompose <TASK> [FILE] --agent <PROVIDER> [--merge] [-o FILE] [--json] [--context CTX]
```

### New flags

```bash
# Emit the assembled prompt to stdout, then exit (no agent invocation)
hence plan decompose <TASK> [FILE] --prompt-only [--json] [--context CTX]

# Read LLM response from stdin instead of spawning an agent
echo "$SPL" | hence plan decompose <TASK> [FILE] --stdin [--merge] [-o FILE] [--json]
```

| Flag | Type | Description |
|------|------|-------------|
| `--prompt-only` | flag | Emit the assembled decomposition prompt to stdout and exit. Performs plan loading, abductive analysis, and prompt assembly (CON-015.1) but skips agent invocation and validation. |
| `--stdin` | flag | Read the LLM's SPL response from stdin instead of invoking an agent. Runs the full validation pipeline (parse, sanity checks, interface checks) on the received SPL. |

### Flag Interactions

| Combination | Behaviour |
|-------------|-----------|
| `--agent X` (existing) | Spawn agent X, full pipeline. Unchanged. |
| `--prompt-only` | Emit prompt to stdout, exit 0. No validation, no output/merge. |
| `--prompt-only --json` | Emit prompt as JSON object (see CON-013.1). |
| `--prompt-only --context "..."` | Include user context in assembled prompt. |
| `--stdin` | Read SPL from stdin, validate, output to stdout. |
| `--stdin --merge` | Read SPL from stdin, validate, merge into plan file. |
| `--stdin -o FILE` | Read SPL from stdin, validate, write to file. |
| `--stdin --json` | Read SPL from stdin, validate, output JSON (CON-013.2). |
| `--prompt-only --stdin` | **Error**: mutually exclusive. |
| `--prompt-only --agent X` | **Error**: mutually exclusive. |
| `--stdin --agent X` | **Error**: mutually exclusive. |
| `--prompt-only --merge` | **Error**: `--merge` requires a generation source. |
| `--prompt-only -o FILE` | **Error**: `--prompt-only` does not produce a subplan. |
| `--stdin` (no input on stdin) | **Error**: "No SPL received on stdin" (exit 2). |

### `--agent` becomes optional

Currently `--agent` is effectively required (decompose needs an LLM). With `--prompt-only` and `--stdin`, `--agent` is only required when neither `--prompt-only` nor `--stdin` is specified. Exactly one of `--agent`, `--prompt-only`, or `--stdin` must be provided.

---

## 6. Data Contracts

### CON-013.1: Prompt-Only Output Contract

When `--prompt-only` is used without `--json`, the raw prompt string is written to stdout. This is the exact text that would be passed to the agent via `invoke_headless()` — the same string assembled by CON-015.1.

When `--prompt-only --json` is used, a structured JSON object is written to stdout:

```json
{
  "task": "design",
  "prompt": "You are decomposing a task in an existing hence plan...",
  "components": {
    "role_and_task": "You are decomposing a task...",
    "spl_reference": "(truncated — full SPL reference)",
    "parent_plan": "```spl\n...\n```\n\n## Current State\n...",
    "abductive_analysis": "## Abductive Analysis for completed-design\n...",
    "instructions": "## Instructions\n1. Break task-design into...",
    "user_context": "Rust project, Axum framework"
  },
  "parent_state": {
    "completed": ["task-models"],
    "blocked": [],
    "ready": ["task-design"],
    "claimed": []
  },
  "max_subtasks": 8
}
```

The `components` field provides each CON-015.1 component separately, allowing agents to process them individually if desired. The `prompt` field contains the full assembled prompt (concatenation of all components).

The `user_context` component is `null` if `--context` was not provided.

### CON-013.2: Stdin Validation Output Contract

When `--stdin` is used, the validation pipeline runs on the received SPL. Exit codes:

| Exit code | Meaning |
|-----------|---------|
| 0 | Validation passed, subplan output/merged successfully |
| 2 | Validation failed (parse error, sanity check, or interface check) |

On failure (`--stdin --json`), the JSON output includes detailed check results:

```json
{
  "task": "design",
  "error": "interface_check_failed",
  "checks": {
    "parse": { "status": "pass" },
    "sanity": { "status": "pass" },
    "terminal_check": { "status": "fail", "message": "Subplan does not conclude completed-design. Add a bridging rule." },
    "input_check": { "status": "pass" },
    "namespace_check": { "status": "pass" },
    "no_conflict_check": { "status": "pass" }
  },
  "spl_received": "...(the SPL that was submitted)..."
}
```

On success, the output matches CON-015.5 (existing JSON output contract for decompose).

Without `--json`, failure messages are written to stderr (same format as existing decompose errors).

### CON-013.3: Stdin SPL Extraction

The SPL extraction from stdin uses the same `extract_spl()` function as the existing agent-output path (SPEC-012). This means stdin can contain:

1. SPL inside a `` ```spl `` or `` ```lisp `` code fence
2. SPL inside a bare `` ``` `` code fence (if it contains `(`)
3. Raw SPL starting with `(` or `;;`
4. An LLM response containing explanatory text around a code fence (the fence is extracted)

This is intentional: the agent calling `--stdin` may pipe its raw LLM output (including conversational preamble) and `extract_spl()` handles the extraction.

### CON-013.4: No Internal Retry for Stdin

When `--stdin` is used, the internal retry loop (SPEC-012 REQ-015.3, max 3 attempts) is **not** used. Each `--stdin` invocation is a single validation pass. Retry logic is the caller's responsibility.

Rationale: the retry loop is designed around re-invoking the agent with appended error context. With `--stdin`, the caller controls the generation — it needs to see the error, decide how to regenerate, and call `--stdin` again. Hence cannot retry on behalf of a caller it does not control.

---

## 7. Functional Requirements

### REQ-013.1: Prompt-Only Flag

The system SHALL provide a `--prompt-only` flag on `hence plan decompose` that performs plan loading, abductive analysis, and prompt assembly (CON-015.1), writes the assembled prompt to stdout, and exits with code 0 WITHOUT invoking any agent or running any validation FOR any valid plan and task combination.

**Acceptance Criteria:**
- [ ] `hence plan decompose design plan.spl --prompt-only` prints the assembled prompt to stdout
- [ ] The prompt contains all CON-015.1 components (role, SPL reference, parent plan, abductive analysis, instructions)
- [ ] `--context "..."` is included in the prompt when provided
- [ ] `--prompt-only --json` outputs the structured JSON per CON-013.1
- [ ] Exit code is 0 on success
- [ ] Exit code is non-zero if the plan cannot be loaded or the task does not exist
- [ ] `--prompt-only` is mutually exclusive with `--agent` and `--stdin`
- [ ] `--prompt-only` is mutually exclusive with `--merge` and `-o`
- [ ] `--max-subtasks` is reflected in the assembled prompt

**Trace:**
- TEST-013.1
- CON-013.1, CON-015.1

---

### REQ-013.2: Stdin Flag

The system SHALL provide a `--stdin` flag on `hence plan decompose` that reads SPL from standard input, runs the full validation pipeline (parse, sanity checks per CON-012.3, interface checks per CON-015.3), appends the decomposition guard, and outputs the result FOR any valid SPL received on stdin WITH the same output modes as existing decompose (`stdout`, `-o`, `--merge`).

**Acceptance Criteria:**
- [ ] `echo "$SPL" | hence plan decompose design plan.spl --stdin` validates and prints the subplan to stdout
- [ ] `echo "$SPL" | hence plan decompose design plan.spl --stdin --merge` validates and merges into the plan file
- [ ] `echo "$SPL" | hence plan decompose design plan.spl --stdin -o sub.spl` validates and writes to file
- [ ] `echo "$SPL" | hence plan decompose design plan.spl --stdin --json` outputs JSON per CON-013.2
- [ ] SPL extraction uses `extract_spl()` (supports code fences and raw SPL)
- [ ] Parse errors produce exit code 2 with descriptive error message
- [ ] Sanity check failures produce exit code 2 with descriptive error message
- [ ] Interface check failures produce exit code 2 with per-check error details
- [ ] Empty stdin produces exit code 2 with "No SPL received on stdin"
- [ ] The decomposition guard is appended to validated SPL (same as existing decompose)
- [ ] `--stdin` is mutually exclusive with `--agent` and `--prompt-only`
- [ ] No internal retry loop (CON-013.4)
- [ ] `--context` is accepted but ignored (context is for prompt assembly, not validation)

**Trace:**
- TEST-013.2
- CON-013.2, CON-013.3, CON-013.4, CON-015.3

---

### REQ-013.3: Agent Flag Becomes Optional

The system SHALL accept exactly one of `--agent`, `--prompt-only`, or `--stdin` FOR every invocation of `hence plan decompose`, producing a clear error message if none or more than one is provided.

**Acceptance Criteria:**
- [ ] `hence plan decompose design plan.spl` (no flag) produces error: "Specify one of --agent, --prompt-only, or --stdin"
- [ ] Two or more of the flags together produces error: "--agent, --prompt-only, and --stdin are mutually exclusive"
- [ ] Exactly one flag present: proceeds normally
- [ ] `HENCE_AGENT` env var satisfies `--agent` requirement (existing behaviour preserved)

**Trace:**
- TEST-013.3

---

### REQ-013.4: Environment Sanitisation for Headless Invocation

The system SHALL remove environment variables that prevent nested agent sessions when spawning agent processes via `invoke_headless()` FOR all providers, including but not limited to `CLAUDECODE` and `CLAUDE_CODE_ENTRYPOINT`.

**Rationale:** Even when `--agent` is used (not `--stdin`), the spawned agent should not be blocked by the caller's environment. This fixes the case where a human running inside a Claude Code terminal uses `--agent claude` and the child process is rejected.

**Acceptance Criteria:**
- [ ] `invoke_headless()` removes `CLAUDECODE` from the child process environment
- [ ] `invoke_headless()` removes `CLAUDE_CODE_ENTRYPOINT` from the child process environment
- [ ] Existing agent invocations continue to work when these env vars are not set
- [ ] The env var removal is provider-agnostic (applied to all providers)

**Trace:**
- TEST-013.4

---

## 8. Non-Functional Requirements

### NFR-013.1: Prompt-Only Latency

The `--prompt-only` flag SHALL complete WITHIN 2 seconds (excluding plan file I/O) UNDER plans with up to 100 tasks WITH 95th percentile confidence.

**Rationale:** `--prompt-only` performs no LLM invocation, so latency should be dominated by the reasoner's abductive analysis. Agents calling this as part of their workflow should not experience noticeable delay.

**Trace:**
- TEST-013.5

### NFR-013.2: Stdin Validation Latency

The `--stdin` flag SHALL complete validation WITHIN 1 second (excluding plan file I/O and stdin read time) UNDER subplans with up to 20 subtasks WITH 95th percentile confidence.

**Rationale:** Validation is deterministic computation (parse + check), no LLM invocation. Should be near-instantaneous.

**Trace:**
- TEST-013.6

---

## 9. Architecture Decisions

### ADR-013.1: Two Flags vs Single Pipe-Through Mode

**Context:** We need agents to call `decompose` without spawning a nested process.

**Options considered:**

1. **Single `--pipe` flag**: Print prompt to stderr, read SPL from stdin, validate and output. One invocation handles the full round-trip.
2. **Two flags (`--prompt-only` + `--stdin`)**: Separate prompt emission from validation. Two invocations for a full round-trip.
3. **In-process LLM SDK**: Link an LLM SDK directly into hence, avoiding subprocess spawning entirely.

**Decision:** Option 2 — two separate flags.

**Rationale:**
- **Composability**: Each flag does one thing. They can be used independently (e.g., `--prompt-only` for prompt inspection/debugging, `--stdin` for validating hand-written SPL).
- **No coupling**: The agent controls when and how it generates SPL. Hence does not need to manage stdin/stdout synchronisation within a single process invocation.
- **Retry ownership**: With `--pipe`, hence would need to signal "validation failed, send another attempt" over a bidirectional channel. With two flags, the agent sees the error, decides what to do, and calls `--stdin` again.
- **Testability**: Each flag can be tested in isolation. `--prompt-only` tests prompt assembly; `--stdin` tests validation. No need to mock bidirectional IPC.
- **Option 3 rejected**: Adding an LLM SDK dependency to hence would couple it to specific providers, increase binary size, and require API key management — all concerns that belong to the agent, not the coordination tool.

**Consequences:**
- Agents make two CLI calls instead of one per decomposition. The overhead is negligible (both calls are sub-second).
- The agent must manage the prompt text between calls (e.g., shell variable, temp file). This is trivial for LLM agents.

### ADR-013.2: No Internal Retry for Stdin

**Context:** The existing `--agent` path retries up to 3 times, appending error context to the prompt on each retry. Should `--stdin` do the same?

**Decision:** No. `--stdin` performs a single validation pass. Retry is the caller's responsibility.

**Rationale:**
- With `--agent`, hence controls the agent — it can re-invoke with an amended prompt. With `--stdin`, the caller controls generation. Hence cannot re-prompt a caller it does not control.
- The caller (an LLM agent) is better positioned to decide retry strategy: it may want to adjust its approach, add context, or give up based on the error class.
- The error output from `--stdin` (especially `--stdin --json`) provides all the information the caller needs to self-correct.

**Consequences:**
- Callers must implement their own retry logic. This is expected — LLM agents already have retry/self-correction capabilities.
- The `--stdin --json` error contract (CON-013.2) must be detailed enough for agents to act on.

---

## 10. Test Specifications

### TEST-013.1: Prompt-Only Output

**Verifies:** REQ-013.1

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Basic prompt-only | `--prompt-only` on a plan with task-design ready | stdout contains "You are decomposing a task", SPL reference, parent plan text, abductive analysis, instructions. Exit 0. |
| 2 | Prompt-only with context | `--prompt-only --context "Rust + Axum"` | stdout prompt includes "Rust + Axum" in the user context section |
| 3 | Prompt-only JSON | `--prompt-only --json` | stdout is valid JSON matching CON-013.1 schema. `prompt` field is non-empty. `components` has all 5 required keys. |
| 4 | Prompt-only with max-subtasks | `--prompt-only --max-subtasks 4` | Prompt contains "2-4 subtasks" (not default "2-8") |
| 5 | Prompt-only task not found | `--prompt-only` with nonexistent task | Exit non-zero, error message on stderr |
| 6 | Prompt-only task completed | `--prompt-only` on a completed task | Exit non-zero, error message on stderr |
| 7 | Prompt-only with --merge | `--prompt-only --merge` | Exit non-zero, error: flags are mutually exclusive |
| 8 | Prompt-only with --agent | `--prompt-only --agent claude` | Exit non-zero, error: flags are mutually exclusive |

### TEST-013.2: Stdin Validation

**Verifies:** REQ-013.2

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Valid SPL on stdin | Pipe valid subplan SPL to `--stdin` | Validation passes, subplan printed to stdout with decomposition guard. Exit 0. |
| 2 | Valid SPL with merge | Pipe valid SPL to `--stdin --merge` | Plan file updated with subplan and guard. Exit 0. |
| 3 | Valid SPL with output file | Pipe valid SPL to `--stdin -o sub.spl` | sub.spl written with subplan and guard. Exit 0. |
| 4 | Valid SPL JSON output | Pipe valid SPL to `--stdin --json` | JSON output matches CON-015.5 structure. Exit 0. |
| 5 | SPL in code fence | Pipe `Here is the SPL:\n\`\`\`spl\n(given task-design-foo)\n\`\`\`` to `--stdin` | `extract_spl()` extracts correctly. Validation proceeds. |
| 6 | Parse failure | Pipe `(broken spl ((` to `--stdin` | Exit 2. Stderr contains parse error. |
| 7 | Terminal check failure | Pipe valid SPL that doesn't conclude completed-{TASK} | Exit 2. Error: "Subplan does not conclude completed-design" |
| 8 | Namespace check failure | Pipe SPL with unprefixed identifiers | Exit 2. Error identifies offending identifiers |
| 9 | Input check failure | Pipe SPL referencing facts not in parent plan | Exit 2. Error identifies missing facts |
| 10 | No-conflict check failure | Pipe SPL with rule labels duplicating parent plan | Exit 2. Error identifies conflicting labels |
| 11 | Empty stdin | Pipe empty string to `--stdin` | Exit 2. Error: "No SPL received on stdin" |
| 12 | JSON error output | Pipe invalid SPL to `--stdin --json` | JSON output matches CON-013.2 error schema with per-check details |
| 13 | No retry loop | Pipe invalid SPL to `--stdin` | Single validation attempt, immediate exit (no re-prompting) |

### TEST-013.3: Flag Mutual Exclusivity

**Verifies:** REQ-013.3

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | No generation flag | `hence plan decompose design plan.spl` | Exit non-zero. Error: "Specify one of --agent, --prompt-only, or --stdin" |
| 2 | --agent + --stdin | Both flags | Exit non-zero. Error: mutually exclusive |
| 3 | --agent + --prompt-only | Both flags | Exit non-zero. Error: mutually exclusive |
| 4 | --stdin + --prompt-only | Both flags | Exit non-zero. Error: mutually exclusive |
| 5 | All three flags | All flags | Exit non-zero. Error: mutually exclusive |
| 6 | --agent alone | `--agent claude` | Proceeds normally (existing behaviour) |
| 7 | HENCE_AGENT env var | No `--agent` flag, `HENCE_AGENT=claude` set | Proceeds as `--agent claude` (existing behaviour) |

### TEST-013.4: Environment Sanitisation

**Verifies:** REQ-013.4

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | CLAUDECODE removed | Set `CLAUDECODE=1` in parent, invoke headless agent | Child process env does not contain `CLAUDECODE` |
| 2 | CLAUDE_CODE_ENTRYPOINT removed | Set `CLAUDE_CODE_ENTRYPOINT=cli` in parent | Child process env does not contain `CLAUDE_CODE_ENTRYPOINT` |
| 3 | No env vars set | Neither var set in parent | No change in behaviour; agent starts normally |

### TEST-013.5: Prompt-Only Latency

**Verifies:** NFR-013.1

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | 10-task plan | `--prompt-only` on a 10-task plan | Completes in < 500ms |
| 2 | 50-task plan | `--prompt-only` on a 50-task plan | Completes in < 1s |
| 3 | 100-task plan | `--prompt-only` on a 100-task plan | Completes in < 2s |

### TEST-013.6: Stdin Validation Latency

**Verifies:** NFR-013.2

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | 5-subtask subplan | `--stdin` with 5 subtasks | Completes in < 500ms |
| 2 | 20-subtask subplan | `--stdin` with 20 subtasks | Completes in < 1s |

---

## 11. Observability

### OBS-013.1: Decompose Mode Tracking

The `--json` output for both `--prompt-only` and `--stdin` SHALL include a `"mode"` field indicating the invocation mode:

| Mode value | Meaning |
|------------|---------|
| `"agent"` | Standard agent invocation (existing) |
| `"prompt_only"` | Prompt assembly only |
| `"stdin"` | Stdin validation |

This allows monitoring pipelines to distinguish decomposition modes in their dashboards and alerts.

---

## 12. Implementation Notes

### Scope of changes

1. **`src/commands/decompose.rs`** — Add `--prompt-only` and `--stdin` flag handling. Refactor the pipeline so prompt assembly and validation are callable independently of agent invocation.
2. **`src/headless.rs`** — Add `env_remove("CLAUDECODE")` and `env_remove("CLAUDE_CODE_ENTRYPOINT")` to `invoke_headless()`.
3. **CLI argument parsing** — Add the two new flags to the clap `Args` struct. Add mutual exclusivity validation.
4. **No changes to**: SPL parser, reasoner, sanity checks, interface checks, merge logic, prompt assembly. These are all reused as-is.

### Migration

No breaking changes. Existing `--agent` invocations work identically. The only behavioural change is that `--agent` is no longer required when `--prompt-only` or `--stdin` is specified.

---

**END OF SPECIFICATION**
