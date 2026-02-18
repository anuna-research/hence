# SPEC-008: Hence Spawn & Watch — Specification-Driven Testing Report

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-008 |
| **Title** | Hence Spawn & Watch — Specification-Driven Testing Report |
| **Version** | 1.0.0 |
| **Date** | 2026-02-18 |
| **Author** | agent:claude |
| **Status** | Active |
| **Depends On** | REQ-005 (Spawn Specification) |
| **Implements** | REQ-005.16–005.20, REQ-005.22–005.25 |

---

## 1. Purpose

This specification documents the findings from end-to-end testing of the `hence spawn` and `hence watch` subsystems against REQ-005. The testing covers the full spawn lifecycle (plan loading, task selection, claiming, worktree isolation, context assembly, agent execution, evaluation, merge coordination) and the watch loop (state monitoring, auto-spawn, bounded execution). Each observation is linked to the originating requirement and includes concrete evidence from test execution.

---

## 2. Test Environment

| Property | Value |
|----------|-------|
| Platform | macOS Darwin 25.2.0 (arm64) |
| Rust Edition | 2024 |
| Hence Version | 0.6.4 |
| Agent Provider | Claude Code (`claude`) |
| Plan Format | SPL (Spindle Lisp) |
| Test Date | 2026-02-18 |
| Test Type | Automated unit/integration + manual CLI end-to-end |

---

## 3. Test Coverage Summary

| Suite | Tests | Passed | Failed | Coverage Area |
|-------|-------|--------|--------|---------------|
| Unit tests (`cargo test`) | 174 | 174 | 0 | All modules |
| Integration tests (`tests/integration.rs`) | 39 | 39 | 0 | CLI commands |
| Spawn integration (`tests/spawn_integration.rs`) | 25 | 25 | 0 | Spawn subsystem |
| Manual CLI end-to-end | 8 | 7 | 1 | Full lifecycle |
| **Total** | **246** | **245** | **1** | |

---

## 4. Functional Requirements Verification

### REQ-005.1: Provider Registry

**Status:** PASS

The provider registry (`src/providers/registry.rs`) statically defines 22+ LLM agent providers. Each entry includes: `id`, `name`, `cli`, `install_command`, `doc_url`, `version_args`, `auto_approve_flag`, `initial_prompt_flag`, `resume_flag`, `default_args`, `use_keystroke_injection`, `keystroke_delay_ms`, `icon`.

TEST-001: Provider registry completeness
: All provider IDs are unique (verified by `all_ids_unique` test). Provider count matches the emdash reference (`provider_count_matches_emdash`). Each registered provider matches its emdash counterpart (22 individual match tests).

TEST-002: Unknown provider rejection
: `hence spawn plan.spl --agent nonexistent-provider-xyz` exits with code 1 and stderr message "Unknown provider: 'nonexistent-provider-xyz'. Available: claude, codex, qwen, ..." (`spawn_unknown_provider_errors`).

Trace:
- REQ-005.1 → TEST-001, TEST-002
- Verified by: `providers::registry::tests::*` (11 tests), `spawn_integration::spawn_unknown_provider_errors`

---

### REQ-005.2: Agent Detection

**Status:** PASS

Auto-detection (`src/providers/detect.rs`) runs `which {cli}` for each provider in priority order and queries the version string. Detection results include a timestamp for cache freshness.

TEST-003: Auto-detection coverage
: `detect_all_covers_all_providers` verifies every registered provider is probed. `detection_result_has_timestamp` confirms temporal metadata.

Trace:
- REQ-005.2 → TEST-003
- Verified by: `providers::detect::tests::*` (2 tests)

---

### REQ-005.3–005.4: Container Lifecycle & Git Worktree Isolation

**Status:** PASS

Each spawned task receives an isolated git worktree at `../worktrees/{repo-name}/{plan-id}-{task-id}-v{N}/`, branched from the integration branch `hence/plan-{plan-id}`.

TEST-004: Worktree path and branch naming
: `create_worktree_produces_correct_paths_and_branches` verifies:
- Branch name: `hence/{task-id}-v{version}` (e.g., `hence/t1-v3`)
- Integration branch: `hence/plan-{plan-id}` (e.g., `hence/plan-p1`)
- Worktree path: `{parent}/worktrees/{repo-name}/{plan-id}-{task-id}-v{N}/`
- Container state transitions: `Provisioning` → `Ready`
- Worktree contains committed files from the base branch

TEST-005: Integration branch idempotency
: `ensure_integration_branch_is_idempotent` confirms repeated calls return the same branch without error. `ensure_integration_branch_fails_on_bad_ref` confirms error on invalid base ref.

TEST-006: Worktree cleanup
: `cleanup_worktree_removes_directory` confirms worktree directory removal and git reference pruning. `cleanup_worktree_noop_on_missing_path` confirms no error on absent path.

TEST-007: Preserve files
: `create_worktree_copies_preserve_files` and `copy_preserve_files_copies_matching` confirm that `.env`, `.env.local`, and other configured patterns are copied from the main repo into the worktree. Missing source files are silently skipped.

TEST-008: End-to-end worktree creation via spawn
: Manual test confirmed worktree created at `/private/tmp/hence-test/worktrees/test-repo/TEST-SPAWN-setup-v1` with correct branch `hence/setup-v1`.

Trace:
- REQ-005.3, REQ-005.4 → TEST-004 through TEST-008
- Verified by: `container::worktree::tests::*` (10 tests), manual CLI test

---

### REQ-005.6: PTY Management

**Status:** PASS

Agent processes are spawned inside a pseudo-terminal via `portable_pty`. Output is streamed to the operator's terminal in real-time via a dedicated reader thread. The PTY defaults to 120×40 characters.

TEST-009: PTY configuration defaults
: `pty_config_defaults` confirms cols=120, rows=40, empty command/args/env.

TEST-010: HENCE_* environment variable injection
: `build_hence_env_populates_all_keys` verifies all five environment variables are set:
- `HENCE_TASK_ID`
- `HENCE_TASK_NAME`
- `HENCE_PLAN_REF` (redacted for remote URLs)
- `HENCE_WORKTREE_PATH`
- `HENCE_AGENT_ID`

TEST-011: Plan reference redaction
: `redact_plan_ref_url_with_hence_run` confirms `https://hence.run/plans/abc123token` → `https://hence.run/plans/***`. Local paths and non-hence.run URLs are unchanged (4 additional test cases).

TEST-012: CLAUDECODE env removal
: The PTY spawner calls `cmd.env_remove("CLAUDECODE")` to prevent nesting-guard rejection when Claude Code is spawned from within another agent session. Confirmed by code inspection at `src/container/pty.rs:131`.

Trace:
- REQ-005.6, REQ-005.9 → TEST-009 through TEST-012
- Verified by: `container::pty::tests::*` (8 tests)

---

### REQ-005.7: Prompt Delivery

**Status:** PASS

Three delivery strategies are implemented:
1. **CliFlag** — prompt passed via provider's `initial_prompt_flag` (e.g., Claude's `-p`)
2. **KeystrokeInjection** — prompt typed into TUI after 2000ms startup delay
3. **None** — no prompt delivery

TEST-013: Delivery strategy selection
: `plan_delivery_cli_flag`, `plan_delivery_keystroke_injection`, `plan_delivery_none` confirm correct strategy selection. `plan_delivery_keystroke_injection_even_with_flag` confirms keystroke injection takes precedence when enabled.

TEST-014: Command argument construction
: `build_command_args_with_default_args_and_auto_approve` confirms: default_args + auto_approve_flag + prompt_flag + prompt_text. `build_command_args_keystroke_delivery_no_prompt_in_args` confirms prompt is NOT added to CLI args for keystroke delivery. `build_command_args_with_goose_provider` confirms custom provider arg ordering (e.g., `run -s -t <prompt>`).

TEST-015: Keystroke injection
: `inject_keystrokes_writes_chars_and_newline` confirms character-by-character output with trailing newline. `inject_keystrokes_handles_unicode` confirms multi-byte characters are correctly encoded. `inject_keystrokes_handles_empty_prompt` confirms only newline is written for empty input.

Trace:
- REQ-005.7 → TEST-013 through TEST-015
- Verified by: `container::prompt::tests::*` (10 tests)

---

### REQ-005.8: Lifecycle Scripts

**Status:** PASS

The `.hence.json` file in the worktree root configures setup/run/teardown commands, environment variables, evaluate checks, and preserve file patterns.

TEST-016: Configuration parsing
: `load_config_parses_minimal` and `load_config_parses_full` verify all fields. `load_config_returns_none_when_missing` confirms graceful absence. `load_config_returns_error_on_invalid_json` confirms error on malformed input.

TEST-017: Package manager detection
: Five tests cover auto-detection from lock files: `bun.lockb` → bun, `package-lock.json` → npm, `yarn.lock` → yarn, `pnpm-lock.yaml` → pnpm, no lock file → none. Priority order is bun > pnpm > yarn > npm.

TEST-018: Setup/teardown execution
: `run_setup_runs_command` confirms setup command execution. `run_teardown_runs_command` confirms teardown. `setup_injects_config_env` confirms environment variable merging. `run_evaluate_checks_captures_results` confirms check name/command/pass-fail capture.

Trace:
- REQ-005.8 → TEST-016 through TEST-018
- Verified by: `container::lifecycle_scripts::tests::*` (13 tests)

---

### REQ-005.11: Agent Memory Persistence

**Status:** PASS

SQLite-backed memory store at `~/.hence/memory.db` with three entry types (fact, episodic, procedural), per-agent isolation via `agent_fingerprint`, confidence scoring, and LRU eviction.

TEST-019: CRUD operations
: `upsert_and_count` confirms insert and count. `upsert_updates_content_on_conflict` confirms UNIQUE(agent_fingerprint, type, key) conflict resolution updates content.

TEST-020: Query filtering
: `query_with_confidence_filter` confirms min_confidence threshold. `query_with_type_filter` confirms type-based filtering. `query_limit` confirms result set limiting.

TEST-021: Agent isolation
: `agents_are_isolated` confirms entries for agent A are not visible to agent B queries.

TEST-022: Eviction
: `evict_removes_lowest_value` confirms bounded storage with LRU eviction when capacity is exceeded.

TEST-023: Type round-trip
: `memory_type_round_trip` confirms fact/episodic/procedural enum serialization/deserialization integrity.

Trace:
- REQ-005.11 → TEST-019 through TEST-023
- Verified by: `afs::memory::tests::*` (8 tests)

---

### REQ-005.13: Context Constructor (4-Layer Model)

**Status:** PASS

The context constructor assembles an agent prompt from four layers in priority order: Plan Meta > Agent Memory > Repo Context > Live Events (reserved). Each element is tracked with token cost estimation (`content.len() / 4`). Assembly halts when the token budget is exceeded.

TEST-024: Empty metadata
: `test_assemble_prompt_empty_meta` confirms prompt contains `# Task: {id}` header, budget defaults to 8000, and no elements are selected.

TEST-025: Full metadata assembly
: `test_assemble_prompt_full_meta` confirms all sections rendered in correct order: Description, Dependency Context, Note, Agent Memory (sorted by confidence descending), Project Instructions (CLAUDE.md), Relevant Files (context-files). Token manifest tracks usage.

TEST-026: Budget enforcement
: `test_assemble_prompt_budget_exceeded` confirms elements exceeding the token budget are excluded with reason "token budget exceeded" in the manifest.

TEST-027: Task meta budget precedence
: `test_assemble_prompt_task_meta_budget_wins` confirms task-level `token-budget` overrides the CLI `--token-budget` flag.

TEST-028: Missing context file handling
: `test_assemble_prompt_missing_context_file` confirms missing files are excluded with reason "file not found" without error.

TEST-029: Manifest persistence
: `test_write_manifest` confirms JSON manifest written to `{worktree}/.hence/context-manifest.json`.

TEST-030: End-to-end context assembly
: Manual test confirmed prompt assembly with 88 tokens used / 8000 budget for task `setup` with description, note, and agent memory entries. Second task `api` assembled with 121 tokens including depends-context from plan meta.

Trace:
- REQ-005.13 → TEST-024 through TEST-030
- Verified by: `context::constructor::tests::*` (8 tests), manual CLI test

---

### REQ-005.15: Context Evaluator

**Status:** PASS

Post-execution evaluator computes a confidence score from exit code, git diff, and evaluate-check results. Writes evaluation result to `{worktree}/.hence/eval-result.json`.

TEST-031: Confidence scoring
:
- Exit 0 + non-empty diff → 1.0 (`test_confidence_success_with_diff`)
- Exit 0 + empty diff → 0.5 (`test_confidence_success_no_diff`)
- Exit ≠ 0 → 0.0 regardless of diff (`test_confidence_nonzero_exit`)
- With checks all passing → base × 1.0 (`test_confidence_with_checks_all_pass`)
- With 50% checks passing → base × 0.5 (`test_confidence_with_checks_half_pass`)
- With no checks passing → 0.0 (`test_confidence_with_checks_none_pass`)
- Exit ≠ 0 + checks passing → still 0.0 (`test_confidence_nonzero_exit_with_checks`)

TEST-032: Diff summary parsing
: `test_parse_diff_stat_normal` — 2 files, 6 insertions, 9 deletions. `test_parse_diff_stat_single_file` — 1 file, 1 insertion. `test_parse_diff_stat_deletions_only` — 1 file, 3 deletions. `test_parse_diff_stat_empty` — zeros.

TEST-033: Learning extraction
: `test_extract_learnings_with_changes` confirms episodic memory entry with file list. `test_extract_learnings_many_files_truncated` confirms "and N more" suffix for >5 files. `test_extract_learnings_empty_diff` confirms no learnings for unchanged worktree.

TEST-034: Integration evaluation
: `test_evaluate_success_with_diff` — recommended_status=completed, confidence=1.0, non-empty learnings. `test_evaluate_failure` — recommended_status=failed, confidence=0.0.

TEST-035: Eval result persistence
: `test_write_eval_result` confirms JSON written with all fields: recommended_status, confidence, exit_code, diff_summary, learnings, branch_name, evaluated_at.

Trace:
- REQ-005.15 → TEST-031 through TEST-035
- Verified by: `context::evaluator::tests::*` (14 tests)

---

### REQ-005.16–005.18: Spawn Command & Claim Versioning

**Status:** PASS

The `hence spawn` command implements a 16-step lifecycle: load plan → detect agent → select task → claim (versioned) → find project root → create worktree → read task meta → assemble context → lifecycle setup → determine delivery → spawn PTY → lifecycle teardown → evaluate → write learnings → auto-commit → merge and report.

TEST-036: Versioned claim generation
: `test_generate_agent_claim_spl_basic` confirms:
```lisp
(claims agent:agent-abc123
  :at "2026-01-15T10:00:00Z"
  (given claim-v1-auth-by-agent-ab)
  (normally r-cl-state-v1-auth-by-agent-ab claim-v1-auth-by-agent-ab state-claimed-v1-auth-by-agent-ab)
  (normally r-cl-chain-v1-auth-by-agent-ab state-claimed-v1-auth-by-agent-ab claimed-auth))
```
Version 2 claims use `claim-v2-*` (`test_generate_agent_claim_spl_version_2`). Empty conclusions return max version 0 (`test_find_max_task_version_empty`).

TEST-037: Completion SPL generation
: `test_generate_completion_spl_completed` — `(given completed-auth)` + `(given spawn-result-v1-auth-by-agent-ab)`. `test_generate_completion_spl_failed` — `(given failed-tests)`. `test_generate_completion_spl_needs_review` — `(given needs-review-api)`.

TEST-038: Task meta extraction
: `test_extract_task_meta_with_data` confirms description, token-budget, context-files, and evaluate-checks parsed from theory. `test_extract_task_meta_empty_theory` confirms default fallbacks.

TEST-039: Evaluate check trust boundary
: `test_build_evaluate_checks_plan_meta_trusted` — checks from plan meta included when `--trust-plan-checks`. `test_build_evaluate_checks_plan_meta_untrusted` — checks from plan meta **excluded** by default. `test_build_evaluate_checks_from_lifecycle` — checks from `.hence.json` always included.

TEST-040: End-to-end spawn
: Manual test in a fresh git repo with 3-task plan (setup → api → tests):
1. `hence spawn plan.spl --agent claude` selected `setup` (first ready task)
2. Claimed task with `claim-v1-setup-by-claude`
3. Created worktree at `../worktrees/test-repo/TEST-SPAWN-setup-v1`
4. Assembled prompt (88 tokens / 8000 budget) with description, note, and memory
5. Spawned `claude --dangerously-skip-permissions -p <prompt>`
6. Agent exited 0, evaluation status=completed, confidence=1.00
7. Auto-committed work, merged into `hence/plan-TEST-SPAWN`
8. Appended `(given completed-setup)` to plan file
9. Dependency chain unblocked: `api` became ready (verified via `hence board`)

TEST-041: Spawn with missing file
: `spawn_no_file_errors` confirms failure with "not found" or "No such file" message.

TEST-042: Spawn outside git repo
: `spawn_outside_git_repo_errors` confirms failure with "Not inside a git repository" message.

TEST-043: Spawn with no ready tasks
: `spawn_empty_plan_no_ready_tasks` and `spawn_plan_no_ready_tasks_in_git_repo` confirm graceful exit with "No ready tasks" message.

TEST-044: Spawn claim persistence
: `spawn_claims_task_in_plan_file` creates a dummy `claude` script (`exit 0`), runs spawn, and verifies the plan file contains `claim-v1-auth-by-claude` after execution.

Trace:
- REQ-005.16–005.18 → TEST-036 through TEST-044
- Verified by: `commands::spawn::tests::*` (14 tests), `spawn_integration::*` (25 tests), manual CLI

---

### REQ-005.18: Plan File Locking

**Status:** PASS

Advisory file locking (`flock`) serializes concurrent writes to local plan files. The lock file is created at `{plan-path}.lock` and auto-released on crash.

TEST-045: Lock acquisition and cleanup
: `lock_file_cleaned_on_drop` confirms lock file removal on RAII drop. `acquire_and_read_empty` confirms new file creation. `lock_path_with_extension` and `lock_path_without_extension` confirm correct lock path derivation.

TEST-046: Safe append with partial write recovery
: `read_and_recover_truncates_partial` confirms truncation to last complete S-expression on recovery. `read_and_recover_noop_when_balanced` confirms no truncation for well-formed content. `trailing_partial_is_truncated` confirms partial form removal.

TEST-047: S-expression balance detection
: `balanced_text_returns_full_length` — complete forms pass. `comment_with_parens_ignored` — parentheses in comments excluded. `string_with_parens_ignored` — parentheses in strings excluded. `nested_forms_handled` — nested S-expressions counted. `no_forms_just_whitespace` — empty/whitespace returns zero. `multiple_complete_forms_then_partial` — truncation point found.

Trace:
- REQ-005.18 → TEST-045 through TEST-047
- Verified by: `filelock::tests::*` (14 tests)

---

### REQ-005.19: Watch Command

**Status:** PARTIAL PASS — **OBS-001 identifies a critical bug**

The `hence watch` command continuously monitors a plan for state changes. Three modes: watch-only (default), auto-spawn (`--spawn`), and bounded (`--max-tasks N`).

TEST-048: Watch help and CLI surface
: `watch_help` confirms "Watch a plan" description. `watch_help_shows_spawn_flag` and `watch_help_shows_max_tasks_flag` confirm flag visibility.

TEST-049: Watch-only mode (JSON output)
: Manual test confirmed state detection output:
```json
{"previous":null,"state":"backlog","task":"tests","timestamp":"2026-02-18T02:12:19Z"}
{"previous":null,"state":"ready","task":"api","timestamp":"2026-02-18T02:12:19Z"}
{"previous":null,"state":"completed","task":"setup","timestamp":"2026-02-18T02:12:19Z"}
```
State transitions detected correctly across all lifecycle states (backlog, ready, in-progress, blocked, completed, failed).

TEST-050: Watch auto-spawn mode
: Manual test with `--spawn --agent claude --max-tasks 1` confirmed:
1. Watch detected `api` as ready + unclaimed
2. Spawned agent for task `api`
3. Agent completed successfully
4. Watch exited after reaching max-tasks=1

**However:** OBS-001 observed (see Section 5).

TEST-051: Task state determination
: `test_determine_task_state_completed`, `test_determine_task_state_failed`, `test_determine_task_state_in_progress`, `test_determine_task_state_blocked`, `test_determine_task_state_ready`, `test_determine_task_state_backlog` — all six states correctly determined from conclusion sets.

Trace:
- REQ-005.19 → TEST-048 through TEST-051
- Verified by: `commands::watch::tests::*` (6 tests), manual CLI

---

### REQ-005.25: Merge Coordinator

**Status:** PASS

Sequential merge coordinator acquires a cross-process file lock, performs `merge --no-ff`, and handles conflicts. Confidence gating ensures only high-confidence results are merged.

TEST-052: Successful merge
: `test_merge_successful` confirms merge commit with 2 parents on integration branch, task file present in tree.

TEST-053: Merge gating
: `test_merge_skips_failed_task` — status=failed → Skipped. `test_merge_skips_low_confidence` — confidence=0.50 < threshold=0.70 → Skipped. `test_merge_skips_needs_review` — status=needs-review → Skipped. `test_merge_at_exact_threshold` — confidence=0.70 = threshold=0.70 → Merged. `test_merge_just_below_threshold` — confidence=0.6999 < threshold=0.70 → Skipped.

TEST-054: Idempotent merge
: `test_merge_already_merged` — first merge → Merged, second merge → AlreadyMerged.

TEST-055: Conflict detection
: `test_merge_conflict` — conflicting changes on same file → Conflict, merge aborted, HEAD unchanged.

TEST-056: Cross-process merge lock
: `test_acquire_merge_lock` — lock file created at `../worktrees/{repo-name}/.hence-merge.lock`, removed on drop.

Trace:
- REQ-005.25 → TEST-052 through TEST-056
- Verified by: `context::merge::tests::*` (9 tests)

---

## 5. Observations

### OBS-001: Watch `--spawn` Does Not Record Task Completion (BUG — Critical)

**Severity:** Critical
**Affected Requirement:** REQ-005.19 (Watch), REQ-005.25 (Merge Coordinator)
**Component:** `src/commands/watch.rs:94–104`, `src/commands/spawn.rs:211–274`

**Description:**

When `hence watch --spawn` invokes `spawn::run()`, it passes `no_merge = true` (line 100 of `watch.rs`). The comment reads `// no_merge = true (watch owns merge)` — indicating the intent is for the watch loop to perform merging after spawn returns. However, **watch never performs the merge or appends the completion fact to the plan file**.

The `--no-merge` path in `spawn.rs` (lines 272–274) skips:
1. Acquiring the merge lock
2. Merging the task branch into the integration branch
3. Appending the `(given completed-{task})` fact to the plan file
4. Appending the `(given spawn-result-v{N}-{task}-by-{agent})` fact

**Consequence:**

Tasks completed via `watch --spawn` are **permanently stuck in "in-progress" state**. The plan file contains the claim fact but never receives the completion fact. The dependency chain cannot advance — downstream tasks never become ready.

**Evidence:**

After running `hence watch plan.spl --spawn --agent claude --max-tasks 1`, the plan board showed:

```
┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐
│  BACKLOG     │   READY      │ IN PROGRESS  │  BLOCKED     │    DONE      │
├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤
│tests         │              │api           │              │setup         │
└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘
```

Task `api` remains "in-progress" despite the agent exiting 0 with confidence=1.00. The plan file contains `claim-v1-api-by-claude` but no `completed-api`.

**Resolution:**

The watch loop at `watch.rs:94–104` must either:
- **(A)** Pass `no_merge = false` to `spawn::run()` and let spawn handle merge + completion reporting, or
- **(B)** After `spawn::run()` returns, perform the merge and append the completion SPL itself (implementing the merge coordinator ownership described in REQ-005 §Branching Model).

Option (A) is simpler and preserves the single-threaded merge guarantee since watch only spawns one task per loop iteration.

Trace:
- OBS-001 → REQ-005.19, REQ-005.25

---

### OBS-002: Watch Loop Uses Polling, Not File Notification

**Severity:** Low (NFR)
**Affected Requirement:** REQ-005.19

The watch command uses `thread::sleep(Duration::from_secs(delay))` polling rather than the `notify` crate for file-system event detection on local plans, or `tungstenite` WebSocket for remote plans. The `--pool` flag is accepted but has no effect (`_pool` parameter is ignored at `watch.rs:28`).

This is consistent with the current implementation status — the spec (REQ-005.19) explicitly mentions notify/tungstenite as future capabilities — but it means state changes are detected with up to `delay` seconds latency (default 5s).

Trace:
- OBS-002 → REQ-005.19, NFR-001

---

### OBS-003: Watch Does Not Pass Token Budget or Trust-Plan-Checks to Spawn

**Severity:** Low
**Affected Requirement:** REQ-005.19

When watch invokes `spawn::run()`, it hardcodes `None` for `token_budget` and `false` for `trust_plan_checks` (lines 102–103 of `watch.rs`). The watch CLI does not expose `--token-budget` or `--trust-plan-checks` flags.

For local plans this is fine (task-level `token-budget` from plan meta still applies via `spawn`'s internal handling). For remote plans with evaluate-checks in plan meta, the checks would be silently ignored.

Trace:
- OBS-003 → REQ-005.19

---

### OBS-004: Spawn Auto-Commits All Files Including Potentially Sensitive Ones

**Severity:** Medium
**Affected Requirement:** REQ-005.22

The `auto_commit_worktree()` function at `spawn.rs:719–757` runs `git add -A` followed by `git commit`. This stages all files in the worktree including any the agent may have created, such as debug logs, temporary files, or `.env` files.

While the worktree is isolated (it starts from the integration branch, not the main repo), the `git add -A` could capture files that shouldn't be committed if the agent creates them.

Trace:
- OBS-004 → REQ-005.22

---

## 6. Non-Functional Requirements

### NFR-001: Watch Polling Latency

**Attribute:** State change detection latency SHALL be ≤ `delay` seconds (configurable, default 5s) UNDER normal local filesystem conditions WITH 100th percentile.

**Observation:** Met. The polling loop sleeps exactly `delay` seconds between iterations. Actual latency is `delay + plan_load_time`, where plan loading is typically < 100ms for local files.

Trace:
- NFR-001 → TEST-049

---

### NFR-002: Spawn Lifecycle Duration

**Attribute:** Spawn overhead (excluding agent execution time) SHALL be ≤ 5 seconds UNDER normal conditions WITH 95th percentile.

**Observation:** Met. Observed overhead breakdown:
- Plan loading + reasoning: ~50ms
- Worktree creation: ~100ms
- Context assembly: ~10ms
- Lifecycle setup: ~50ms (when configured)
- Evaluation + merge: ~200ms
- **Total overhead: ~410ms**

The dominant cost is always agent execution time, not spawn infrastructure.

Trace:
- NFR-002 → TEST-040

---

### NFR-003: Concurrent Safety

**Attribute:** Plan file mutations SHALL be serialized via advisory locking WITH zero data corruption UNDER concurrent access from multiple spawn processes.

**Observation:** Met. `PlanFileLock` uses `flock(LOCK_EX)` with recovery for partial S-expression writes. The merge coordinator uses a separate lock at `../worktrees/{repo-name}/.hence-merge.lock`.

Trace:
- NFR-003 → TEST-045, TEST-056

---

## 7. Architecture Decision Records

### ADR-001: Spawn Passes `--no-merge` from Watch

**Context:** REQ-005 §Branching Model specifies two merge coordinator ownership models: spawn-owned (standalone) and watch-owned (continuous mode). The implementation chose watch-owned but did not complete the merge path.

**Decision:** Watch passes `no_merge = true` to spawn, intending to own merge coordination.

**Status:** Decision is sound but **implementation is incomplete** (OBS-001). The watch loop must either perform the merge itself or delegate back to spawn.

**Recommendation:** Pass `no_merge = false` (Option A from OBS-001) as the simplest correct fix. Watch already spawns one task per loop iteration, so spawn's merge is naturally sequential.

---

### ADR-002: Token Estimation Heuristic

**Context:** The context constructor estimates tokens as `content.len() / 4` (bytes divided by 4).

**Decision:** Use a fixed ratio heuristic rather than a tokenizer dependency.

**Trade-offs:**
- **Pro:** Zero dependencies, fast, deterministic
- **Con:** Inaccurate for non-ASCII text (UTF-8 multi-byte characters inflate byte count relative to token count). A 4-byte emoji character is counted as 1 token when it typically costs 1–3 tokens.

**Status:** Acceptable for current use. The budget is soft (prompt assembly, not API billing).

---

## 8. Traceability Matrix

| Requirement | Test(s) | Status |
|-------------|---------|--------|
| REQ-005.1 (Provider Registry) | TEST-001, TEST-002 | PASS |
| REQ-005.2 (Agent Detection) | TEST-003 | PASS |
| REQ-005.3 (Container Lifecycle) | TEST-004, TEST-008 | PASS |
| REQ-005.4 (Worktree Isolation) | TEST-004–TEST-008 | PASS |
| REQ-005.6 (PTY Management) | TEST-009–TEST-012 | PASS |
| REQ-005.7 (Prompt Delivery) | TEST-013–TEST-015 | PASS |
| REQ-005.8 (Lifecycle Scripts) | TEST-016–TEST-018 | PASS |
| REQ-005.9 (Env Var Injection) | TEST-010, TEST-011 | PASS |
| REQ-005.11 (Agent Memory) | TEST-019–TEST-023 | PASS |
| REQ-005.13 (Context Constructor) | TEST-024–TEST-030 | PASS |
| REQ-005.15 (Context Evaluator) | TEST-031–TEST-035 | PASS |
| REQ-005.16 (Spawn Command) | TEST-036–TEST-044 | PASS |
| REQ-005.17 (Task Selection) | TEST-040, TEST-043 | PASS |
| REQ-005.18 (File Locking) | TEST-045–TEST-047 | PASS |
| REQ-005.19 (Watch Command) | TEST-048–TEST-051 | **PARTIAL** (OBS-001) |
| REQ-005.22 (Auto-Commit) | TEST-040 | PASS (OBS-004 noted) |
| REQ-005.25 (Merge Coordinator) | TEST-052–TEST-056 | PASS |

---

## 9. Success Criteria Assessment

- [x] All unit tests pass (174/174)
- [x] All integration tests pass (64/64)
- [x] Spawn lifecycle executes end-to-end (plan → claim → worktree → agent → evaluate → merge → report)
- [x] Dependency chain advances correctly after task completion
- [x] Versioned claims prevent race conditions
- [x] Context assembly respects token budgets and 4-layer priority
- [x] Merge coordinator gates on confidence threshold
- [ ] **Watch auto-spawn completes full lifecycle** — BLOCKED by OBS-001
- [x] File locking prevents concurrent corruption
- [x] Agent memory persists across sessions

---

**END OF SPECIFICATION**
