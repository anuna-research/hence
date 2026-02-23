# REQ-005: Hence Spawn — Agent Execution, Container, and Context Engineering

## Overview

The `hence spawn` subsystem closes the execution gap in hence. The plan log coordinates *what* to do (tasks, dependencies, readiness, assignments). Spawn handles *doing it*: selecting a ready task, provisioning an isolated execution environment, assembling context for the agent, launching the agent CLI, and reporting results back to the plan log.

**Repository:** `hence` (CLI), `hence-run` (coordination backend, optional)
**Depends on:** spindle-rust (reasoning engine), REQ-004 (hence.run integration — remote plans only)
**Extended by:** [REQ-006](REQ-006-supervision-b.md) (supervision — leases, liveness monitoring, failure propagation)

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| Provider Registry | PENDING | `src/providers/` |
| Agent Detection | PENDING | `src/providers/detect.rs` |
| Container Lifecycle | PENDING | `src/container/` |
| Git Worktree Isolation | PENDING | `src/container/worktree.rs` |
| Worktree Pool | PENDING | `src/container/pool.rs` |
| PTY Management | PENDING | `src/container/pty.rs` |
| Activity Monitor (REQ-006) | PENDING | `src/container/activity.rs` |
| Supervisor Loop (REQ-006) | PENDING | `src/container/supervisor.rs` |
| Prompt Delivery | PENDING | `src/container/prompt.rs` |
| Lifecycle Scripts | PENDING | `src/container/lifecycle.rs` |
| AFS Namespace | PENDING | `src/afs/` |
| Plan Meta Resolver | PENDING | `src/afs/meta.rs` |
| Agent Memory | PENDING | `src/afs/memory.rs` |
| Context Constructor | PENDING | `src/context/constructor.rs` |
| Context Updater | PENDING | `src/context/updater.rs` |
| Context Evaluator | PENDING | `src/context/evaluator.rs` |
| Merge Coordinator | PENDING | `src/context/merge.rs` |
| `hence spawn` command | PENDING | `src/commands/spawn.rs` |
| `hence watch` command | PENDING | `src/commands/watch.rs` |

---

## New Dependencies

The following crates are required in addition to hence's existing `Cargo.toml`:

```toml
# PTY management (REQ-005.6, RD-1)
portable-pty = "0.8"

# Agent memory persistence (REQ-005.11, ADR-005.3)
rusqlite = { version = "0.32", features = ["bundled"] }

# Git worktree operations (REQ-005.4)
git2 = "0.19"

# WebSocket for Context Updater (REQ-005.14)
tungstenite = "0.24"

# File watching for local plan Updater (RD-3)
notify = "7"
```

---

## Architecture

The subsystem comprises four layers:

1. **`hence spawn` command** — CLI entry point for task selection, claiming, and orchestration
2. **Agent Container** — isolated execution environment (Git worktree, PTY, lifecycle hooks)
3. **Provider Registry** — declarative metadata for 22+ CLI coding agents
4. **Context Pipeline** — structured context assembly from a 4-layer context model, delivery, and evaluation inspired by the "Everything is Context" file system abstraction (Xu et al., arXiv:2512.05470)

```
          ┌──────────────────┐    ┌──────────────────┐
          │  hence watch     │───▶│  hence spawn     │
          │  --spawn claude  │    │  --agent claude   │
          │  (continuous)    │    │  (single task)   │
          └────────┬─────────┘    └────────┬─────────┘
                   │                       │
                   └───────────┬───────────┘
                             │
        ┌────────────────────┼────────────────────┐
        │                    │                    │
        ▼                    ▼                    ▼
  ┌───────────┐     ┌─────────────┐      ┌─────────────┐
  │Plan Load  │     │  Provider   │      │   Agent     │
  │ + Meta    │     │  Registry   │      │   Memory    │
  │ (file or  │     │  (22+ CLIs) │      │ (~/.hence/  │
  │  remote)  │     └──────┬──────┘      │  memory.db) │
  └─────┬─────┘            │             └──────┬──────┘
        │                  │                    │
        │     ┌────────────┴────────────────────┘
        │     │
        ▼     ▼
  ┌──────────────────────────────────────────────┐
  │         Context Constructor                  │
  │                                              │
  │  Layer 1: Plan Meta    (meta task-X ...)     │
  │  Layer 2: Agent Memory (rusqlite)            │
  │  Layer 3: Repo Context (CLAUDE.md, etc.)     │
  │  Layer 4: Live Events  (plan log stream)     │
  │                                              │
  │  AFS namespace → token budget → manifest     │
  └───────────────────┬──────────────────────────┘
                      │
                      ▼
  ┌──────────────────────────────────────────────┐
  │           Agent Container                    │
  │  ┌──────────┐ ┌─────┐ ┌───────────────────┐ │
  │  │ Worktree  │ │ PTY │ │  Lifecycle        │ │
  │  │ ../wt/    │ │     │ │  .hence.json or   │ │
  │  │           │ │     │ │  (meta ... eval)  │ │
  │  └──────────┘ └─────┘ └───────────────────┘ │
  └───────────────────┬──────────────────────────┘
                      │
                      ▼
  ┌──────────────────────────────────────────────┐
  │         Context Evaluator                    │
  │  git diff → confidence → memory → report     │
  │  (does NOT merge — reports result + branch)  │
  └───────────────────┬──────────────────────────┘
                      │
                      ▼
  ┌──────────────────────────────────────────────┐
  │         Merge Coordinator                    │
  │  Single-threaded queue (in watch or spawn)   │
  │  Sequentially merges completed task branches │
  │  into hence/plan-{id}                        │
  │  Ensures dependencies merged before spawn    │
  └──────────────────────────────────────────────┘
```

### Branching Model

```
main ─── hence/plan-{id}  (integration branch, created once per plan)
              │
              ├── hence/auth-v1        (task worktree, branched from integration)
              │     ↓ completes → evaluator reports result + branch
              │     ↓ merge coordinator merges into hence/plan-{id}
              │
              ├── hence/storage-v1     (branched from integration — has auth's work)
              │     ↓ completes → evaluator reports result + branch
              │     ↓ merge coordinator merges into hence/plan-{id}
              │
              ├── hence/api-v1         (branched from integration — has auth + storage)
              │     ↓ fails → evaluator reports failure
              │   (no merge — branch preserved for debugging)
              │
              ├── hence/api-v2         (retry, branched from current integration)
              │     ↓ completes → merge coordinator merges
              │
              └── done → PR hence/plan-{id} to main
```

**Key properties:**
- **Agents never merge.** The evaluator reports results; a single-threaded merge coordinator handles all merges into the integration branch sequentially, eliminating contention.
- Each task sees all previously completed work (via the integration branch)
- Failed tasks are not merged — their branches are preserved for comparison
- Retries branch from the current integration state, getting a fresh start with all prior successes
- The integration branch is the single artifact to review/merge at plan completion
- Merge to `main` is external (PR, human review, CI) — not spawn's concern
- **Merge coordinator ownership:**
  - `hence spawn` (standalone): spawn process acts as coordinator (single-threaded, no contention)
  - `hence watch --spawn`: watch process owns the coordinator; merges happen between spawns

### Context Model

Context for agent execution comes from four layers with distinct lifetimes:

| Layer | Source | Lifetime | Mechanism | Priority |
|-------|--------|----------|-----------|----------|
| **Plan Meta** | `(meta task-X ...)` in the plan | Static — travels with plan | `theory.get_meta()` | Highest |
| **Agent Memory** | `~/.hence/memory.db` (rusqlite) | Persists across sessions | Per-fingerprint queries | High |
| **Repo Context** | Worktree files (CLAUDE.md, etc.) | Read at spawn time | File system glob | Medium |
| **Live Events** | Plan log stream | Runtime ephemeral | WebSocket / file watch | Low (additive) |

**Why four layers?** Each covers what the others cannot:

- **Plan Meta** carries task-level context authored at plan time: description, relevant files, token budgets, provider preferences, evaluate checks. It travels with the plan — local file or remote URL — so context never drifts from the plan. This is the primary, authoritative context source.
- **Agent Memory** captures runtime learnings from previous tasks: "auth module uses JWT not sessions." Accumulated during execution — cannot be known when the plan is written.
- **Repo Context** includes project-level instructions (CLAUDE.md, .cursorrules) that live in the repository, not the plan. The plan shouldn't duplicate them because they change independently.
- **Live Events** deliver real-time updates during execution: dependency completions, human annotations, new defeaters. These happen after the plan is written and after the agent starts.

**Plan Meta syntax** (already supported by Spindle):

```lisp
;; Task definition with rich metadata
(given task-auth)
(meta task-auth
  (description "Implement JWT authentication with refresh tokens")
  (context-files ("src/auth.rs" "src/middleware.rs" "src/models/user.rs"))
  (token-budget "12000")
  (provider "claude")
  (evaluate-checks ("cargo test" "cargo clippy")))

;; Dependencies carry their own context
(given task-api)
(meta task-api
  (description "REST API endpoints for user management")
  (depends-context "task-auth completed JWT implementation — use same token format")
  (context-files ("src/routes/" "src/handlers/")))
```

The Context Constructor reads plan meta first, then fills remaining token budget from the other three layers.

### Spawn Lifecycle (single task)

```
hence spawn <plan> --agent claude [--task <id>]   # <plan> is a file path or hence.run URL
    │
    ├── 1. Load plan (read file or sync remote log)
    ├── 2. Run Spindle locally → find ready tasks
    ├── 3. Select + claim task → append (given claim-vN-{task}-by-{agent}) via chain cancellation
    │
    ├── 4. Ensure integration branch
    │   └── Create hence/plan-{id} from base ref if it doesn't exist
    │
    ├── 5. Provision container
    │   ├── Create Git worktree branched from integration branch
    │   │     ../worktrees/{repo}/{plan}-{task}-v{N}/  on  hence/{task}-v{N}
    │   ├── Copy environment files (.env, .env.local)
    │   └── Run lifecycle setup scripts
    │
    ├── 6. Assemble context
    │   ├── Read plan meta: (meta task-X ...) → description, files, budget
    │   ├── Query remaining layers: memory, repo context, live events
    │   ├── Prioritize by layer (meta > memory > repo > events)
    │   ├── Compress to token budget (meta-specified or default)
    │   └── Write manifest to .hence/context-manifest.json
    │
    ├── 7. Execute agent (REQ-006: supervisor loop)
    │   ├── Spawn via PTY (returns non-blocking PtyHandle)
    │   ├── Write initial lease claim with (during ...) temporal bounds
    │   ├── Deliver initial prompt (CLI flag or keystroke injection)
    │   ├── Supervisor loop: poll PTY status, activity, timers (1s interval)
    │   │   ├── Monitor PTY output + worktree mtime → update last_activity_at
    │   │   ├── Renew lease when remaining TTL < 50% and activity observed
    │   │   ├── Assert stale + kill PTY on idle timeout (default 5 min)
    │   │   └── Assert timeout + kill PTY on wall-clock timeout (default 60 min)
    │   ├── Stream output to operator terminal
    │   └── Context Updater streams relevant plan events
    │
    ├── 8. Evaluate results
    │   ├── Analyze git diff (files changed, insertions, deletions)
    │   ├── Compute confidence score
    │   ├── Extract learnings → write to agent memory
    │   ├── Write EvaluatorResult to .hence/eval-result.json
    │   └── Generate structured result summary (does NOT merge)
    │
    ├── 9. [unless --no-merge] Merge + Report (coordinator)
    │   ├── If completed: merge hence/{task}-v{N} into hence/plan-{id}
    │   ├── If merge conflict: mark as needs-review (branch preserved)
    │   ├── Failed tasks: no merge attempted
    │   ├── Append (given completed-{task}) or (given failed-{task})
    │   └── Include diff summary, confidence, and merge status as :note
    │
    │   Note: --no-merge skips steps 9-10. Used by `watch --spawn`
    │         so that watch owns merge+report instead.
    │
    └── 10. Exit (0 = success/no tasks, 1 = agent failure, 2 = config error, 130 = SIGINT)
```

### Watch Lifecycle (continuous)

```
hence watch <plan> [--spawn --agent claude] [--cleanup]   # <plan> is a file path or hence.run URL
    │
    ├── 1. Sync plan log (WebSocket or file watch)
    ├── 2. Run Spindle locally → compute ready/claimed state
    ├── 3. Display ready tasks (streaming updates)
    │
    ├──── When a task becomes ready:
    │     ├── Verify dependencies are merged into integration branch
    │     ├── Print: "Task ready: do-storage"
    │     │
    │     └── [--spawn] Auto-execute:
    │           ├── Fork `hence spawn <plan> --agent <agent> --task <id> --no-merge`
    │           ├── Wait for spawn to complete (evaluates but does not merge/report)
    │           ├── Read .hence/eval-result.json from worktree
    │           ├── Merge coordinator: merge task branch into hence/plan-{id}
    │           │     (sequential — no concurrent merges, file-locked)
    │           ├── Append plan log entry (completed/failed/needs-review)
    │           ├── [--cleanup] Remove worktree
    │           ├── [--pool] Pre-allocate reserve worktree for next task
    │           └── Return to watching
    │
    ├──── When a plan event arrives:
    │     └── Re-run Spindle, update display
    │
    └──── SIGINT → exit immediately (if between tasks)
                 → set "draining" flag, wait for current spawn to finish
                   (spawn runs in separate process group — does not see SIGINT)
```

---

## User Profiles

### User: Spawn Operator

**Role:** Agent Executor / Task Runner
**Technical Proficiency:** High (CLI user, Git proficient, agent CLI familiarity)
**Authentication:** Ed25519 keypair (inherited from hence CLI identity)
**Connectivity:** Network required only for remote plans (hence.run URLs); local plans (`.spl` files) work fully offline
**Interface:** `hence spawn` and `hence watch` CLI commands
**Environment:** Local machine with Git, and at least one agent CLI installed

#### Operator Subtypes

##### Interactive Operator
- **Primary Goals:** Run a single agent on a specific task, review output, iterate
- **Constraints:** Wants to see terminal output, may interrupt or redirect the agent
- **Typical Session:** `hence spawn <plan> --agent claude --task do-storage`

##### Autonomous Runner
- **Primary Goals:** Continuously execute ready tasks from a plan without human intervention
- **Constraints:** Must handle failures gracefully, report results to the plan log, clean up containers
- **Typical Session:** `hence watch <plan> --spawn --agent claude --cleanup`

##### Multi-Agent Fleet
- **Primary Goals:** Run multiple watch instances on the same plan with different agent CLIs to parallelize work
- **Constraints:** Must not double-claim tasks; concurrent instances must coordinate via plan log. **Local plans require append serialization** (file lock) to prevent corruption from concurrent writes — see REQ-005.18.
- **Typical Session:** Three terminals running `hence watch <plan> --spawn --agent claude`, `hence watch <plan> --spawn --agent codex`, `hence watch <plan> --spawn --agent qwen`

#### Daily Workflow

1. **Configure:** Ensure agent CLIs are installed; identity exists at `~/.config/hence/identity.json`
2. **Connect:** Provide plan file path or hence.run capability URL to `hence spawn`
3. **Select:** Spawn loads the plan (reads file or syncs remote log), runs Spindle locally to find ready tasks
4. **Claim:** Spawn appends agent-scoped versioned claim `(given claim-vN-{task}-by-{agent-short})` to the plan log (Spindle derives `claimed-{task}` via chain cancellation)
5. **Provision:** Container creates Git worktree, runs lifecycle setup scripts
6. **Assemble:** Context Constructor builds initial prompt from plan facts, memory, and repo instructions
7. **Execute:** Agent CLI is spawned in the worktree with the assembled prompt
8. **Monitor:** Terminal output is displayed; plan events streamed via WebSocket (remote) or file watch (local)
9. **Complete:** On agent exit (or stale/timeout — see REQ-006), Evaluator verifies output; merge step merges and appends `(given completed-{task})` or `(given failed-{task})`
10. **Learn:** Evaluator writes durable learnings to agent memory for future tasks
11. **Propagate:** REQ-006 failure propagation rules conclude `upstream-blocked-{task}` for downstream dependents of failed tasks
12. **Repeat:** In `hence watch --spawn` mode, watch detects next ready task and auto-spawns

#### Constraints

- **Agent Availability:** At least one supported agent CLI must be installed and on PATH
- **Git Repository:** The plan must be associated with a Git repository accessible from the operator's machine
- **Disk Space:** Each worktree consumes disk space; operator is responsible for monitoring
- **Network:** Required for remote plans (hence.run URLs) only; local plans work fully offline
- **Credentials:** Agent CLIs may require their own API keys (e.g., `ANTHROPIC_API_KEY` for Claude Code)

#### Failure Modes

| Mode | Impact | Mitigation |
|------|--------|------------|
| Agent CLI not installed | Cannot execute task | Detection + clear error message with install instructions |
| Agent exits with non-zero code | Task may be incomplete | Evaluator marks as failed; does not append completion |
| Network loss during execution (remote plans) | Cannot append results | Queue results locally; sync on reconnect |
| Double-claim (concurrent spawns) | Two agents work on same task | Spindle reasoning detects claimed status; second spawn skips |
| Worktree creation fails | Cannot provision container | Error message with diagnostic; task claim retracted |
| Disk full | Cannot create worktree or write files | Pre-flight check before worktree creation |
| Agent goes idle (REQ-006) | Task stuck in claimed state | Supervisor asserts stale after idle timeout; task becomes available for retry |
| Agent exceeds wall-clock (REQ-006) | Task consumes excessive time | Supervisor asserts timeout and kills PTY; retry policy controls re-attempts |
| Supervisor crashes (REQ-006) | Lease not renewed | Lease expires naturally via temporal bounds; task becomes available after TTL |
| Task exhausts retries (REQ-006) | Task permanently failed | `permanently-failed-{task}` asserted; failure propagates to downstream dependents |

---

## Happy Paths

### Happy Path 1: Single Task Execution (Interactive)

**Preconditions:**
- Plan exists (local `.spl` file or remote hence.run URL) with at least one task in Ready state
- `claude` CLI is installed and authenticated
- Plan is associated with a Git repository the operator can access

**Steps:**
1. Operator runs `hence spawn <plan> --agent claude`
   → CLI loads plan (reads file or syncs remote log), runs Spindle, displays ready tasks
2. CLI auto-selects first ready task matching agent capabilities
   → Appends agent-scoped claim `(given claim-v1-{task}-by-{agent-short})` to plan log
3. CLI ensures integration branch `hence/plan-{id}` exists (creates from `main` if first spawn)
   → Creates worktree in `../worktrees/{repo-name}/{plan-id}-{task-id}-v1/` branched from the integration branch
   → Runs lifecycle setup scripts if `.hence.json` exists
4. Context Constructor reads `(meta task-do-storage ...)` for description and relevant files, then fills from memory + CLAUDE.md
   → Displays "Spawning claude in worktree for task-do-storage..."
5. Claude Code starts in the worktree with the assembled prompt
   → Terminal output streams to operator's terminal
6. Claude Code completes and exits with code 0
   → Evaluator analyzes git diff, computes confidence score, extracts learnings
7. Merge coordinator (within standalone spawn) merges task branch `hence/do-storage-v1` into integration branch `hence/plan-{id}`
8. CLI appends `(given completed-{task})` and diff summary to plan log
   → Other agents see the update (immediately via WebSocket for remote plans, on next file read for local plans)

**Postconditions:**
- Task is marked complete in the plan log
- Code changes merged into the integration branch (`hence/plan-{id}`)
- Task branch preserved for review (or cleaned up with `--cleanup`)
- Agent memory updated with learnings from this task

**Failure Modes:**
- Claude Code exits with non-zero code → evaluator recommends "failed" → coordinator appends `(given failed-{task} "exit code 1")`, no merge
- Merge conflict → coordinator aborts merge, appends `(given needs-review-{task})`, preserves branch
- No ready tasks available → CLI displays "No ready tasks" and exits (use `hence watch` for continuous monitoring)
- Task already claimed by another agent → CLI skips, selects next ready task

---

### Happy Path 2: Autonomous Watch+Spawn (Multi-Task)

**Preconditions:**
- Plan has 5+ tasks with various readiness states
- Operator wants unattended execution

**Steps:**
1. Operator runs `hence watch <plan> --spawn --agent claude --cleanup`
2. Watch detects task A is ready → spawns `hence spawn ... --task A`
3. Spawn completes task A, evaluator reports result + branch name
4. Watch's merge coordinator merges A's branch into integration branch, then cleans up task worktree
5. Watch detects task B is now ready (unblocked by A's completion)
6. Watch ensures A is merged into integration branch → spawns task B
   → Worktree branches from integration branch (which now contains A's work)
   → Executes, evaluates, coordinator merges, reports
7. No more tasks ready → Watch continues monitoring (displays "Watching for ready tasks...")
8. Another agent completes task C → change detected (WebSocket or file watch) → task D becomes ready
9. Watch spawns task D
10. Operator presses Ctrl+C → Watch waits for current spawn to finish, then exits

**Postconditions:**
- Multiple tasks completed in sequence
- All completed work accumulated in integration branch (`hence/plan-{id}`)
- Task worktrees cleaned up (integration branch preserved)
- Plan log reflects complete execution history with agent attribution

---

### Happy Path 3: Multi-Agent Fleet (Parallel)

**Preconditions:**
- Plan has 10+ independent tasks
- Operator has claude, codex, and qwen installed

**Steps:**
1. Terminal 1: `hence watch <plan> --spawn --agent claude`
2. Terminal 2: `hence watch <plan> --spawn --agent codex`
3. Terminal 3: `hence watch <plan> --spawn --agent qwen`
4. Each watch instance detects ready tasks and spawns its agent — claims prevent double-execution
5. Claude finishes task A → evaluator reports completion → claude's watch coordinator acquires merge lock, merges A into integration branch
6. Codex finishes task D simultaneously → codex's watch coordinator waits for merge lock, then merges D
7. Codex's watch detects task B is ready but claude already claimed it → skips to task C
8. All three watch instances process the plan in parallel; merge coordinators serialize access to the integration branch via a file lock

**Postconditions:**
- All tasks completed across three agents
- All completed work accumulated in integration branch (`hence/plan-{id}`)
- No merge contention (file lock serializes merges across watch instances)
- No double-execution (claim coordination via plan log)
- Each task attributed to the agent that executed it
- Integration branch ready for PR to `main`

---

## Requirements

### 1. Provider Registry

#### REQ-005.1: Provider Registry

The system SHALL maintain a declarative registry of CLI coding agent providers, where each entry specifies: unique identifier, display name, CLI binary name, install command, documentation URL, version detection arguments, auto-approve flag, initial prompt flag, resume flag, default arguments, prompt delivery mechanism (CLI flag or keystroke injection), and icon FOR spawn operators WITH the registry validated at build time and extensible without code changes to the spawn logic.

**Rationale:** Provider-agnostic execution requires the spawn command to know how to invoke any supported agent without per-provider code paths. The registry captures behavioral differences declaratively.

**Acceptance Criteria:**
- [ ] Registry contains at least 22 provider definitions
- [ ] Adding a new provider requires only a registry entry (no logic changes)
- [ ] Each provider definition includes at minimum: `id`, `name`, `cli`, and `initialPromptFlag`
- [ ] Registry is importable by both spawn CLI and any future web-based spawn UI

**Trace:**
- TEST-005.1
- CON-005.1

---

#### REQ-005.2: Agent Detection

The system SHALL detect which CLI agents are installed on the operator's machine by executing each provider's CLI binary with its configured version detection arguments, returning installation status, binary path, and version string FOR spawn operators WITH detection results cached locally and refreshable on demand.

**Rationale:** Before spawning an agent, the system must verify it exists. Caching avoids re-detection overhead on every spawn invocation.

**Acceptance Criteria:**
- [ ] Detection executes `which {cli}` or equivalent path lookup
- [ ] Version string extracted from CLI output (e.g., `claude --version`)
- [ ] Results cached in `~/.config/hence/provider-cache.json` with TTL
- [ ] Cache refreshed when `--refresh-providers` flag is passed
- [ ] Uninstalled agents return `{ installed: false }` without error

**Trace:**
- TEST-005.2
- CON-005.1

---

### 2. Agent Container

#### REQ-005.3: Container Lifecycle

The system SHALL manage agent containers through a defined lifecycle of four phases: **provision** (create worktree, run setup), **execute** (spawn agent CLI), **evaluate** (verify outputs), and **teardown** (optional cleanup) FOR spawn operators WITH each phase emitting structured events observable by the spawn command.

**Rationale:** A predictable lifecycle enables both interactive operators (who see each phase) and autonomous runners (who handle phase transitions programmatically).

**Acceptance Criteria:**
- [ ] Container transitions through states: `provisioning` → `ready` → `executing` → `evaluating` → `completed` | `failed`
- [ ] Each state transition emits a timestamped event
- [ ] Failure in any phase transitions to `failed` without proceeding
- [ ] Container state is queryable at any point during execution

**Trace:**
- TEST-005.3
- CON-005.2

---

#### REQ-005.4: Git Worktree Isolation

The system SHALL manage a per-plan **integration branch** (`hence/plan-{id}`) and create isolated Git worktrees for each task execution attempt branched from it, in a sibling `../worktrees/{repo-name}/{plan-id}-{task-id}-v{N}/` directory relative to the project root FOR spawn operators WITH the following branching model:

> **Path namespacing:** `{repo-name}` is the basename of the project root directory (e.g., `my-project` for `/home/user/projects/my-project`). This prevents collisions when multiple repositories share the same parent directory. The full worktree root for a repo is `../worktrees/{repo-name}/`, and the merge lock lives at `../worktrees/{repo-name}/.hence-merge.lock`.

1. **Integration branch** (`hence/plan-{id}`): Created once per plan from the configured base ref (e.g., `main`). All completed task work is merged back here. Each subsequent task worktree branches from this integration branch, giving it access to all previously completed work.
2. **Task branches** (`hence/{task-id}-v{N}`): Created per task execution attempt. Branched from the integration branch, not from `main` directly. Version number N is assigned by a per-task Lamport clock (see REQ-005.17) to support retries and guarantee uniqueness across concurrent agents.
3. **Merge-back**: On successful task completion (confidence ≥ threshold), the merge coordinator merges the task branch into the integration branch. Failed tasks are not merged. See REQ-005.25.

**Rationale:** Dependent tasks need access to upstream work. If task B depends on task A, B's agent must see A's code changes. The integration branch accumulates completed work so each subsequent task starts from the latest successful state. Git worktrees enforce that no two worktrees can have the same branch checked out, so retrying a failed task requires a new versioned branch name.

**Acceptance Criteria:**
- [ ] Integration branch `hence/plan-{id}` is created from the base ref on first spawn for a plan
- [ ] If integration branch already exists, it is reused (idempotent)
- [ ] Each task worktree is branched from the integration branch (not from the base ref directly)
- [ ] Branch name follows pattern `hence/{task-id}-v{N}` where N is assigned by the per-task Lamport clock
- [ ] First attempt uses v1, retries increment: v2, v3, etc.
- [ ] Branch version N equals the claim version, assigned by a **per-task Lamport clock** (see REQ-005.17). N = max(all `claim-vX-{task}-by-*` and `unclaim-vX-{task}-by-*` versions visible in the plan) + 1. Uniqueness is guaranteed by: local plans — plan-file lock covers read+compute+write; remote plans — CAS on `expected_version` rejects stale N and the agent retries with the correct value. Branch names are collision-free because each version is globally unique
- [ ] Worktree path includes the repo name and version: `../worktrees/{repo-name}/{plan-id}-{task-id}-v{N}/`
- [ ] Environment files matching preservation patterns (`.env`, `.env.local`, `docker-compose.override.yml`) are copied from the main repository to the worktree
- [ ] Worktree creation fails gracefully if the base ref does not exist
- [ ] On retry (N > 1), the previous **failed** attempt's worktree/branch is always preserved for comparison — `--cleanup` does NOT remove failed task worktrees (only completed ones). See REQ-005.23.

**Trace:**
- TEST-005.4
- CON-005.2
- ADR-005.1

---

#### REQ-005.5: Worktree Pool Pre-Allocation

The system SHALL optionally maintain a pool of pre-created Git worktrees per plan, enabling container provisioning to claim a pre-allocated worktree rather than creating one on demand FOR spawn operators using `hence watch --spawn` WITH the pool ensuring at least one reserve worktree is available when the previous task completes.

**Rationale:** Worktree creation involves Git operations that take 1-5 seconds. Pre-allocation eliminates this latency in continuous execution mode.

**Acceptance Criteria:**
- [ ] Pool is **owned by the watch process** (long-lived), not by individual spawn subprocesses (short-lived per task). Watch creates and manages reserve worktrees between spawns.
- [ ] Pool creates a reserve worktree in the background after each task completes (ready for the next spawn)
- [ ] Claiming a reserve worktree completes in ≤ 500ms
- [ ] Reserve worktrees are cleaned up when the **watch** process exits (not when individual spawn processes exit)
- [ ] Pool is disabled by default; enabled with `--pool` flag on `hence watch`
- [ ] Standalone `hence spawn` does not use the pool (it runs a single task and exits)

**Trace:**
- TEST-005.5
- CON-005.2

---

#### REQ-005.6: PTY Management

The system SHALL spawn CLI agent processes in pseudo-terminal (PTY) sessions, supporting: configurable working directory, environment variable injection, terminal dimensions (cols/rows), input forwarding, output streaming, resize handling, and exit detection FOR spawn operators WITH the PTY connected to the operator's terminal for interactive output.

**Rationale:** CLI coding agents are interactive terminal applications (TUIs). They require PTY sessions for correct behavior (ANSI escape codes, cursor positioning, line editing).

**Acceptance Criteria:**
- [ ] Agent CLI is spawned via PTY with the worktree as CWD
- [ ] PTY output is streamed to the operator's stdout in real-time
- [ ] Terminal resize (SIGWINCH) is forwarded to the PTY
- [ ] Exit code and signal are captured on process termination
- [ ] **Standalone spawn:** PTY is cleaned up (killed) if the spawn process receives SIGINT/SIGTERM
- [ ] **Watch-spawned (`--no-merge`):** Watch places spawn in a **separate process group** (`setsid` / `CREATE_NEW_PROCESS_GROUP`) so that terminal SIGINT is not delivered to the child spawn. Watch manages shutdown: it sets a "draining" flag on SIGINT, lets the current spawn finish naturally, then exits. Spawn itself does not see the signal.

**Trace:**
- TEST-005.6
- CON-005.3

---

#### REQ-005.7: Initial Prompt Delivery

The system SHALL deliver the assembled initial prompt to the agent CLI via one of two mechanisms determined by the provider definition: (a) CLI flag injection — appending the prompt as a command-line argument using the provider's `initialPromptFlag`, or (b) keystroke injection — typing the prompt into the agent's TUI after a configurable startup delay FOR spawn operators WITH the mechanism selected automatically based on the provider's `useKeystrokeInjection` flag.

**Rationale:** Agents differ in how they accept initial prompts. Some support CLI flags (`claude -p "prompt"`); others are purely interactive TUIs that require simulated typing.

**Acceptance Criteria:**
- [ ] CLI flag delivery concatenates the prompt to the provider's `initialPromptFlag`
- [ ] Keystroke injection waits for a configurable delay (default 2 seconds) before typing
- [ ] Keystroke injection types the prompt followed by Enter/Return
- [ ] Agents with no `initialPromptFlag` and no keystroke injection skip prompt delivery

**Trace:**
- TEST-005.7
- CON-005.3

---

#### REQ-005.8: Lifecycle Scripts

The system SHALL execute project-level lifecycle scripts defined in a `.hence.json` configuration file at the project root, supporting three phases: `setup` (before agent execution), `run` (background process during execution), and `teardown` (after agent exit) FOR spawn operators WITH automatic package manager detection (pnpm, yarn, npm, bun) for dependency installation during setup.

**Rationale:** Agents need a working environment (dependencies installed, dev server running) before they can be productive. Lifecycle scripts automate this setup.

**Acceptance Criteria:**
- [ ] `.hence.json` is read from the worktree root
- [ ] `setup` script runs to completion before agent is spawned
- [ ] `run` script starts as a background process; its PID is tracked
- [ ] `teardown` script runs after agent exit regardless of success/failure
- [ ] If no `.hence.json` exists, lifecycle phases are skipped silently
- [ ] Package manager auto-detection checks for: `pnpm-lock.yaml`, `yarn.lock`, `package-lock.json`, `bun.lockb`

**Trace:**
- TEST-005.8
- CON-005.4

---

#### REQ-005.9: Environment Variable Injection

The system SHALL inject environment variables into the agent's PTY session, including: `HENCE_TASK_ID`, `HENCE_TASK_NAME`, `HENCE_PLAN_REF` (file path or redacted URL — see security note), `HENCE_WORKTREE_PATH`, `HENCE_AGENT_ID` (public key fingerprint), and any variables defined in `.hence.json` under an `env` key FOR spawn operators WITH variables available to both the agent CLI and lifecycle scripts.

**Rationale:** Agents and lifecycle scripts need context about the current task and plan for logging, API calls, and conditional behavior.

**Acceptance Criteria:**
- [ ] All `HENCE_*` variables are set before the agent process starts
- [ ] Custom variables from `.hence.json` `env` key are merged
- [ ] Variables do not overwrite existing system PATH or HOME
- [ ] Variables are visible in the agent's process environment
- [ ] **Security:** For remote plans, `HENCE_PLAN_REF` is set to the redacted URL (token replaced with `***`), e.g., `https://hence.run/p/***`. The full capability URL is never exposed to the agent's environment. Agents do not need the token — spawn handles all plan log mutations.

**Trace:**
- TEST-005.9
- CON-005.3

---

### 3. Agentic File System (AFS)

#### REQ-005.10: AFS Namespace

The system SHALL provide a virtual namespace that mounts heterogeneous context sources into a unified hierarchy addressable via standard operations (`list`, `read`, `write`, `search`), organized as:

| Mount Point | Source | Context Layer | Content |
|-------------|--------|---------------|---------|
| `/context/meta/{taskId}/` | `theory.get_meta()` | Plan Meta | Task description, relevant files, token budget, provider, evaluate checks |
| `/context/memory/{agentId}/` | Local SQLite database | Agent Memory | Persistent agent memory (fact, episodic, procedural) |
| `/context/pad/{taskId}/` | Git worktree filesystem | Repo Context | Working directory files (CLAUDE.md, source code) |
| `/context/history/` | Plan log (file or WebSocket) | Live Events | Immutable log entries with Spindle forms |
| `/context/human/` | Plan log entries with `:note` metadata | Live Events | Human annotations, defeater rationale |
| `/tool/git/` | Git CLI operations | — | Status, diff, commit, branch operations |
| `/tool/lifecycle/` | `.hence.json` scripts | — | Setup, run, teardown executables |
| `/tool/provider/` | Provider registry | — | Agent CLI definition and flags |

FOR spawn operators WITH each mount point backed by a resolver that translates AFS operations to the underlying system.

**Rationale:** The Context Constructor needs a uniform interface to query diverse sources (plan log, file system, memory database, Git) without coupling to their implementation details. The file system metaphor provides this uniformity (Xu et al., arXiv:2512.05470).

**Acceptance Criteria:**
- [ ] `afs.list("/context/")` returns all top-level mount points
- [ ] `afs.read("/context/meta/{taskId}/description")` returns the task description from `(meta task-X (description ...))`
- [ ] `afs.list("/context/meta/{taskId}/")` returns all metadata keys for the task
- [ ] `afs.read("/context/meta/{taskId}/context-files")` returns the list of relevant file paths
- [ ] `afs.read("/context/history/42")` returns log entry #42
- [ ] `afs.read("/context/pad/{taskId}/src/main.ts")` reads a file from the worktree
- [ ] `afs.read("/context/memory/{agentId}/fact/drizzle-orm")` returns a memory entry
- [ ] `afs.search("/context/pad/{taskId}/", "TODO")` searches file contents in the worktree
- [ ] Mount points are discoverable and self-describing via metadata

**Trace:**
- TEST-005.10
- CON-005.5
- ADR-005.2

---

#### REQ-005.11: Agent Memory Persistence

The system SHALL persist agent memory in a local SQLite database at `~/.hence/memory.db`, organized by agent fingerprint, with each memory entry containing: type (fact | episodic | procedural), key, content, source reference (task ID and plan URL), confidence score (0.0–1.0), creation timestamp, last-accessed timestamp, and access count FOR spawn operators WITH memory surviving across spawn sessions and plan changes.

**Rationale:** Agents that accumulate knowledge from past tasks make better decisions on future tasks. Memory must persist beyond a single spawn session and be queryable by relevance.

**Acceptance Criteria:**
- [ ] Memory database is created on first spawn invocation
- [ ] Each entry is scoped to an agent fingerprint (Ed25519 public key hash)
- [ ] Memory types:
  - `fact`: atomic codebase knowledge (e.g., "uses drizzle ORM", "schema in src/main/db/schema.ts")
  - `episodic`: task summaries (e.g., "task-auth: JWT approach rejected, session tokens accepted")
  - `procedural`: successful patterns (e.g., "always run type-check before marking complete")
- [ ] Entries are queryable by type, recency, and access frequency
- [ ] Memory database size is bounded (configurable max entries, default 10,000)
- [ ] Oldest, lowest-confidence entries are evicted when the bound is reached

**Trace:**
- TEST-005.11
- CON-005.6

---

#### REQ-005.12: Human Context Extraction

The system SHALL extract human-authored context from plan log entries that contain `:note` metadata or entries appended by agents with human-associated fingerprints, making them available under `/context/human/` in the AFS namespace FOR spawn operators WITH entries ordered by recency and filterable by task relevance.

**Rationale:** Human annotations (e.g., "this approach won't work because X") are high-signal context that should influence agent behavior. Surfacing them explicitly ensures they are not buried in a long log.

**Acceptance Criteria:**
- [ ] Plan log entries with `:note` metadata are extracted as human context
- [ ] Entries are tagged with the source agent fingerprint and timestamp
- [ ] Context Constructor can filter human entries relevant to the current task
- [ ] Human entries are prioritized over machine-generated entries of equal recency

**Trace:**
- TEST-005.12
- CON-005.5

---

#### REQ-005.24: Plan Metadata Context

The system SHALL read `(meta task-X ...)` forms from the plan's Spindle theory to extract task-level context, supporting the following metadata keys:

| Key | Type | Purpose |
|-----|------|---------|
| `description` | String | Human-readable task description for the agent prompt |
| `context-files` | List | File paths or glob patterns relevant to this task |
| `token-budget` | String (numeric) | Per-task token budget override (default: 8000) |
| `provider` | String | Preferred agent provider for this task |
| `evaluate-checks` | List | Shell commands to run as evaluator quality gates. Each check is **equally weighted** (`1.0 / N` per check). For weighted checks, use `.hence.json` `evaluate.checks` instead. **Security:** Only executed for local plans or when `--trust-plan-checks` is passed for remote plans (see security note below) |
| `evaluate-threshold` | String (numeric) | Minimum confidence score (default: 0.7 with checks, 0.5 without) |
| `depends-context` | String | Human-readable context about what upstream dependencies produced |
| `note` | String | Human annotation or guidance for the agent |
| `priority` | String | Task priority hint ("high", "medium", "low") |
| `tags` | List | Arbitrary classification tags |

FOR spawn operators WITH plan meta being the primary, highest-priority context source that the Context Constructor reads before any other layer.

**Rationale:** Context that lives in the plan travels with the plan — local file or remote URL. This eliminates config drift between the plan and its execution environment. The `(meta ...)` form already exists in Spindle's SPL parser (`theory.get_meta()`), storing `HashMap<String, MetaValue>` where `MetaValue` is `String` or `List(Vec<String>)`. No parser changes are needed.

**Acceptance Criteria:**
- [ ] Context Constructor reads `theory.get_meta("task-{id}")` before querying other context sources
- [ ] `description` is placed at the top of the assembled prompt
- [ ] `context-files` entries are resolved relative to the worktree and their contents included in the prompt (within token budget)
- [ ] `token-budget` overrides the default or `--token-budget` flag for this task
- [ ] `provider` is used by task selection to prefer matching agents
- [ ] `evaluate-checks` are run by the Evaluator as quality gates, subject to the trust model and precedence rules below:
  - **Trust model (which checks are safe to run):**
    - **Local plans:** Plan meta `evaluate-checks` are always trusted (the operator authored the plan locally)
    - **Remote plans:** Plan meta `evaluate-checks` are **skipped by default** (the plan was authored by a potentially untrusted remote party). Pass `--trust-plan-checks` to opt in. When skipped, the evaluator logs a warning: "Skipping plan-meta evaluate-checks for remote plan (use --trust-plan-checks to enable)"
    - **`.hence.json` checks:** Always trusted regardless of plan source (they live in the operator's repo, not the plan)
  - **Precedence (which checks actually run):** If plan meta defines `evaluate-checks` AND those checks are trusted (local plan, or `--trust-plan-checks`), **only the plan meta checks run** — `.hence.json` checks are skipped. If plan meta checks are absent or untrusted, `.hence.json` checks run as the fallback. The two sources are never combined.
- [ ] `depends-context` is included in the prompt when present, giving the agent knowledge of upstream task results
- [ ] Missing `(meta ...)` for a task is not an error — the Constructor falls back to other context layers
- [ ] Plan meta keys are extensible — unknown keys are preserved in the manifest but do not cause errors

**Trace:**
- TEST-005.23
- CON-005.7

---

#### REQ-005.25: Merge Step

> **Note:** REQ-006.12 renamed "merge coordinator" to "merge step" to accurately reflect that merging is a sequential step in the spawn lifecycle, not a persistent coordinating actor.

The system SHALL provide a single-threaded merge step that sequentially merges completed task branches into the integration branch (`hence/plan-{id}`), consuming `EvaluatorResult` from the Context Evaluator and producing plan log entries FOR spawn operators WITH the following behavior:

1. **Merge decision**: If `EvaluatorResult.recommendedStatus` is `"completed"`, attempt merge. If `"failed"` or confidence < threshold, skip merge.
2. **Sequential execution**: Only one merge into the integration branch may be in progress at a time. In multi-process scenarios (multiple `hence watch` instances), a file lock (`../worktrees/{repo-name}/.hence-merge.lock`) serializes access.
3. **Merge execution**: Standard `git merge --no-ff` of the task branch into the integration branch. No rebase, no squash — preserving the task branch's commit history.
4. **Conflict handling**: If the merge produces conflicts, abort (`git merge --abort`), mark the task as `needs-review`, and preserve the task branch for manual resolution.
5. **Plan log append**: After merge (or skip), append the appropriate plan log entry: `(given completed-{task})`, `(given failed-{task})`, or `(given needs-review-{task})` with `:note` containing diff summary, confidence, and merge status.
6. **Dependency gating**: Before spawning a dependent task, the coordinator verifies that all dependency task branches have been merged into the integration branch.

**Ownership:**
- **`hence spawn` (standalone, without `--no-merge`):** The spawn process itself acts as the coordinator. Since standalone spawn is single-threaded and handles one task, there is no contention. Steps: evaluate → merge → report → exit.
- **`hence watch --spawn`:** The watch process owns the coordinator. It invokes `hence spawn --no-merge` which claims, provisions, executes, and evaluates — but does NOT merge or append completion/failure to the plan log. Spawn writes `EvaluatorResult` to `.hence/eval-result.json` in the worktree and exits. Watch then reads this result, runs the merge coordinator, and appends the plan log entry. This ensures exactly one process (watch) ever merges or reports. Multiple watch instances on the same plan coordinate via the file lock.
- **`hence spawn --no-merge`:** Evaluate-only mode. Claims the task, runs the agent, evaluates, writes result to worktree, exits. Does NOT merge or append completion/failure facts. Used exclusively by `watch --spawn`.

**Rationale:** When parallel agents (multiple `watch --spawn` instances) complete tasks simultaneously, having each agent merge independently creates contention — concurrent Git merges to the same branch corrupt it, and agents resolving their own merge conflicts can clobber each other. A single-threaded coordinator eliminates this class of problems. The file lock extends this safety across OS processes.

**Acceptance Criteria:**
- [ ] Coordinator merges task branches sequentially (never concurrently)
- [ ] File lock at `../worktrees/{repo-name}/.hence-merge.lock` prevents concurrent merges across processes
- [ ] Lock is released on process exit or crash (advisory lock, not sticky)
- [ ] Merge uses `--no-ff` to preserve task branch identity in Git history
- [ ] On merge conflict: `git merge --abort`, status set to `needs-review`, branch preserved
- [ ] Plan log entry appended only after merge attempt completes (success or abort)
- [ ] Dependency tasks verified as merged before spawning dependent task
- [ ] Coordinator handles the case where an earlier watch instance merged a task that this instance also saw complete (idempotent — skip if already merged)

**Trace:**
- TEST-005.25
- CON-005.10

---

### 4. Context Engineering Pipeline

#### REQ-005.13: Context Constructor

The system SHALL assemble an initial prompt for the agent by querying the AFS namespace in context-layer priority order: (1) **Plan Meta** — read `(meta task-X ...)` for description, relevant files, dependency context, and per-task token budget; (2) **Agent Memory** — query relevant fact/episodic/procedural entries from `~/.hence/memory.db`; (3) **Repo Context** — read project instructions (CLAUDE.md or equivalent) from the worktree; (4) **Live Events** — include recent human annotations from `/context/human/`; followed by (5) compression to fit within the token budget (plan meta `token-budget` key, `--token-budget` flag, or default 8,000); and (6) manifest generation recording which elements were selected, excluded, and why FOR spawn operators WITH the assembled prompt and manifest available for inspection via `--show-prompt` flag.

**Rationale:** Plan meta is the primary context source because it is authored alongside the plan and travels with it. The 4-layer priority order ensures the most authoritative context (plan-authored) is never truncated in favor of lower-priority context (runtime events). Systematic construction from multiple sources with budget awareness and traceability produces higher-quality agent inputs.

**Acceptance Criteria:**
- [ ] Constructor queries AFS mount points in priority order: meta, memory, pad, history/human
- [ ] Plan meta `token-budget` key overrides `--token-budget` flag for the current task
- [ ] Plan meta `description` is placed at the top of the assembled prompt
- [ ] Plan meta `context-files` are resolved relative to the worktree and included in the prompt
- [ ] Plan meta `depends-context` is included when present
- [ ] Token budget is configurable via `--token-budget` flag (default: 8000, overridden by plan meta)
- [ ] Prompt includes: task description (from plan meta or plan facts), dependency context, repo instructions (CLAUDE.md or equivalent), relevant agent memory, human annotations
- [ ] Manifest records: items selected with token cost, items excluded with reason, total token budget and usage
- [ ] `--show-prompt` flag prints the assembled prompt to stderr before spawning
- [ ] Prompt assembly completes in ≤ 2 seconds for plans with ≤ 1,000 entries

**Trace:**
- TEST-005.13
- CON-005.7

---

#### REQ-005.14: Context Updater

The system SHALL stream relevant plan events to the executing agent during long-running tasks by monitoring the plan for new entries — via WebSocket for remote plans, via file system watching (`notify` crate) for local plans — and, when a relevant event occurs (e.g., a dependency completes, a human adds an annotation, a defeater is asserted), writing a context marker file to the worktree at `.hence/context-updates/{seq}.md` FOR spawn operators WITH relevance determined by whether the event's Spindle forms reference the current task or its dependencies.

**Rationale:** Long-running agents may operate on stale context. Streaming relevant events during execution allows agents that monitor their filesystem (most coding agents do) to react to changing conditions.

**Acceptance Criteria:**
- [ ] Updater monitors the plan during agent execution (WebSocket for remote, file watch for local)
- [ ] New log entries are evaluated for relevance to the current task
- [ ] Relevant entries are written as markdown files in `.hence/context-updates/`
- [ ] Each file contains: sequence number, timestamp, agent fingerprint, forms, and human-readable summary
- [ ] Updater does not write files for irrelevant entries (avoids noise)
- [ ] Remote plans: Updater handles WebSocket disconnection with automatic reconnect
- [ ] Local plans: Updater uses `notify` crate to watch file modifications and re-parses on change

**Trace:**
- TEST-005.14
- CON-005.7

---

#### REQ-005.15: Context Evaluator

The system SHALL evaluate agent execution results after the agent exits by: (1) analyzing the Git diff between the task branch and the integration branch; (2) computing a confidence score based on exit code, diff non-emptiness, and file count; (3) extracting durable learnings and writing them to agent memory; and (4) generating a structured result summary including the task branch name, confidence score, and recommended status FOR spawn operators WITH the evaluator producing a result that the merge coordinator (REQ-005.25) consumes to decide whether to merge. The evaluator does NOT merge or append plan log entries — those are the coordinator's responsibility.

**Rationale:** Evaluation is purely analytical — it should not have side effects on the integration branch. Separating evaluation from merging eliminates contention when parallel agents complete tasks simultaneously. Multiple evaluators can run concurrently; the coordinator serializes the merge.

**Acceptance Criteria:**
- [ ] Evaluator runs automatically after agent PTY exits
- [ ] Base confidence score: 1.0 if exit code 0 and diff non-empty; 0.5 if exit code 0 and diff empty; 0.0 if exit code non-zero
- [ ] If evaluate checks are defined (see precedence below), each passing check contributes its weight; final score = base × (sum of passing check weights). **Plan meta checks are equally weighted** (`1.0 / N` per check). `.hence.json` checks use explicit `weight` fields. See RD-5, REQ-005.24.
- [ ] **Check precedence:** If plan meta `evaluate-checks` are present AND trusted (local plan, or `--trust-plan-checks` for remote), only those run. Otherwise, `.hence.json` `evaluate.checks` run as fallback. The two sources are never combined.
- [ ] **Trust:** Plan meta `evaluate-checks` from remote plans are skipped unless `--trust-plan-checks` is passed. `.hence.json` checks are always trusted (local to the operator's repo).
- [ ] Evaluator returns `EvaluatorResult` with status, confidence, diff summary, learnings, and task branch name
- [ ] Evaluator writes learnings to agent memory (this is local and does not contend)
- [ ] Evaluator does NOT merge the task branch into the integration branch
- [ ] Evaluator does NOT append plan log entries (completion/failure facts)
- [ ] Evaluator completes in ≤ 5 seconds

**Trace:**
- TEST-005.15
- CON-005.7

---

### 5. `hence spawn` Command

#### REQ-005.16: Task Selection

The system SHALL select a task for execution by: (1) loading the plan to the latest state (reading the local file or syncing the remote log); (2) running the Spindle reasoning engine locally to compute conclusions; (3) identifying tasks with `+d ready-{task}` conclusions that are not yet claimed (`claimed-{task}` absent); and (4) filtering to tasks whose assignment rules match the operator's declared agent type or the `--agent` flag FOR spawn operators WITH the selection displayed to the operator before claiming.

**Rationale:** Automated task selection eliminates manual coordination overhead. Spindle reasoning ensures only tasks with satisfied dependencies are selected.

**Acceptance Criteria:**
- [ ] Plan is loaded to latest state (file read or remote sync)
- [ ] Spindle engine computes all `+d ready-*` and `claimed-*` conclusions
- [ ] Tasks that are ready and unclaimed are presented as candidates
- [ ] `--task {id}` flag overrides auto-selection with a specific task
- [ ] `--agent {provider}` flag filters candidates to tasks assignable to that provider type
- [ ] Plan meta `provider` key is used to prefer matching agents during task selection (soft preference, not hard filter)
- [ ] If no ready tasks exist, the command exits with code 0 and message "No ready tasks"

**Trace:**
- TEST-005.16
- CON-005.8

---

#### REQ-005.17: Task Claiming

The system SHALL claim a selected task by appending an **agent-scoped, versioned** claim entry `(given claim-vN-{task}-by-{agent-short})` using a variant of the chain cancellation pattern from `lifecycle.rs` — with the operator's agent fingerprint and timestamp, wrapped in `(claims ...)`. The entry is signed and appended via API for remote plans, or appended to the local file (unsigned) for local plans. The system SHALL verify it won the claim by re-loading the plan and applying the **first-in-log winner rule** (see below) FOR spawn operators WITH the claim retracted via `(given unclaim-vM-{task}-by-{agent-short})` if this agent lost.

**Winner rule — first-in-log:** After appending its claim, the agent re-loads the plan and scans for all active (unretracted) `claim-*-{task}-by-*` entries. If multiple agents have active claims for the same task, the claim that appears **earliest in the plan log** wins. The loser retracts its own claim and selects the next task. Log ordering is guaranteed by:
- **Local plans:** The plan-file lock (REQ-005.18) serializes appends, so file order = append order.
- **Remote plans:** The server assigns monotonic sequence numbers to each appended entry.

This is a **post-hoc verification**, not a pre-append lock. Both agents may append concurrently, but after re-loading, each can deterministically identify the winner by log position. Only the loser retracts — the winner proceeds without any further action.

> **Backend contract (remote plans):** The first-in-log winner rule and Lamport clock versioning require three guarantees from the hence.run backend (REQ-004):
> 1. **Read-after-write visibility:** A `fetch_log()` call that follows a successful `append_forms()` response MUST return the appended entry. The backend must not serve stale reads from a replica that hasn't received the write.
> 2. **Stable monotonic ordering:** Each appended entry receives a sequence number that is strictly monotonic and immutable. The order returned by `fetch_log()` must be identical across all clients and must not change after assignment.
> 3. **Version CAS (compare-and-swap):** When `append_forms()` includes an `expected_version: N` field for task T, the backend verifies that N = max(all `claim-vX-{T}-by-*` and `unclaim-vX-{T}-by-*` versions in the log) + 1. On match: the entry is accepted. On mismatch: the backend rejects the append and returns `{ "error": "version_conflict", "current_max": M }` so the agent can recompute N = M + 1, re-sign, and retry. **Enforcement:** If the submitted forms contain versioned literals (`claim-v*` or `unclaim-v*`) but no `expected_version` field is provided, the backend MUST reject the append with `{ "error": "missing_expected_version" }`. Appends that contain only unversioned forms (e.g., result entries) are accepted without `expected_version`.
>
> If the backend does not provide these guarantees, the winner rule degrades (guarantees 1-2) or version collisions cause branch name conflicts (guarantee 3). These are **hard dependencies** for concurrent remote claims — they must be documented as backend contract requirements in REQ-004.

**Rationale:** Claims must be **agent-scoped** to prevent a losing agent's retraction from cancelling the winner's claim. Task-global `claim-vN-{task}` / `unclaim-vM-{task}` literals are unsafe in concurrent scenarios: Agent B's unclaim defeats the state intermediate of Agent A's claim, reopening the task while A is already executing. By scoping claims to `claim-vN-{task}-by-{agent-short}`, each agent's chain cancellation operates only on its own state intermediates. The derived conclusion `claimed-{task}` still fires if *any* agent has an active (unretracted) claim chain — but the **winner rule** ensures only one agent proceeds to execution.

> **Deviation from `lifecycle.rs`:** The existing `hence claim` / `hence unclaim` commands use task-global literals because they are designed for single-agent use (one operator manually claiming tasks). Spawn's concurrent multi-agent mode requires agent-scoped literals. This is a spawn-specific extension of the chain cancellation pattern — the structure (versioned fact → state intermediate → derived conclusion) remains identical, only the literal names are extended with `-by-{agent-short}`. `{agent-short}` is the first 8 characters of the agent's Ed25519 public key fingerprint.

**Acceptance Criteria:**
- [ ] Claim is appended as `(given claim-vN-{task}-by-{agent-short})` with agent-scoped chain cancellation rules
- [ ] Chain: `claim-vN-{task}-by-{agent-short}` → `state-claimed-vN-{task}-by-{agent-short}` → `claimed-{task}`
- [ ] Version numbers are assigned by a **per-task Lamport clock**: N = max(all `claim-vX-{task}-by-*` and `unclaim-vX-{task}-by-*` versions visible in the current plan snapshot) + 1. First claim is v1. This is a logical clock where each plan mutation is an event — the formula matches `lifecycle.rs`'s `find_versions()` scan, but enforcement differs by plan type:
  - **Local plans:** The plan-file lock critical section covers **read + compute N + write** (not just write). This serializes version assignment, guaranteeing globally unique N values. See REQ-005.18.
  - **Remote plans:** The agent uses **optimistic concurrency (CAS)** to assign the version. The agent fetches the log, computes N locally, constructs and **signs** the SPL forms (which embed N in literal names), then submits via `append_forms()` with an `expected_version: N` field. The backend verifies that N = max(all versions for task T in log) + 1. On success: the signed entry is stored. On conflict (another agent already used N): the backend rejects with `{ "error": "version_conflict", "current_max": M }` and the agent recomputes N = M + 1, re-signs, and retries. CAS conflicts are retried with exponential backoff (100ms base, 2x multiplier) up to **2 retries** (3 total attempts including the initial submission). If all 3 attempts fail, the claim is abandoned and the agent selects the next ready task. This preserves the existing sign-then-send transport (the signature covers the final form including N). See backend contract below.
  - The branch version equals the claim version (not the unclaim version).
- [ ] The derived `claimed-{task}` is shared across agents — any agent's active claim chain produces it
- [ ] Claim entry is wrapped in `(claims agent:{fingerprint} :at "{timestamp}" ...)`
- [ ] Remote plans: entry signed with Ed25519 key (signature covers the full SPL forms including version N) and appended via `append_forms()` with `expected_version: N`. On version conflict, the agent recomputes N from the backend's `current_max`, re-constructs and re-signs the entry, and retries.
- [ ] Local plans: entry appended to file under plan-file lock (read+compute+write critical section — see REQ-005.18). Unsigned — `(claims ...)` wrapper provides attribution without cryptographic signature.
- [ ] **Winner verification (first-in-log):** After appending, spawn re-loads the plan and scans for all active `claim-*-{task}-by-*` entries. If this agent's claim is the earliest in the log, it wins — proceed to execution. If another agent's claim appears earlier, this agent lost.
- [ ] **Loser retraction:** The losing agent retracts **only its own** claim via `(given unclaim-vM-{task}-by-{agent-short})` with superiority over its own state intermediate, leaving the winner's chain intact, and selects the next ready task. The winner takes no additional action.
- [ ] Claim-to-execution latency is ≤ 1 second (excluding worktree creation)

**Trace:**
- TEST-005.17
- CON-005.8

---

#### REQ-005.18: Result Reporting

The system SHALL append execution results to the plan after the merge coordinator completes its merge attempt (or skip), including: completion or failure status, confidence score, diff summary (files changed, insertions, deletions), merge status, agent provider type, and execution duration FOR spawn operators WITH the appended entry wrapped in `(claims ...)` with `:at` timestamp and `:note` metadata, and signed by the operator's Ed25519 key when appending to remote plans.

**Rationale:** The plan log must record what happened for coordination (downstream tasks depend on completion facts) and for traceability (auditing which agent did what and how well).

**Acceptance Criteria:**
- [ ] Completion fact: `(given completed-{task})` with `:note` containing diff summary
- [ ] Failure fact: `(given failed-{task} "{reason}")` with `:note` containing exit code and stderr excerpt
- [ ] Review fact: `(given needs-review-{task})` when confidence is marginal or merge conflicts occur. Note: `needs-review` is emitted **without** `(given completed-{task})` — it does not unblock downstream dependencies
- [ ] Remote plans: appended entries are signed with the operator's Ed25519 key
- [ ] Local plans: entries are appended under a **plan-file lock** at `{plan-path}.lock` (e.g., `plan.spl.lock`) using the following write protocol:
  1. **Acquire** OS-level advisory lock (`flock`/`LockFileEx`)
  2. **Recover:** Read the file and attempt to parse. If a trailing partial S-expression is detected (parse error only in the final form), **truncate** the file to the last complete form boundary. This handles partial writes left by a previously crashed process.
  3. **[Versioned mutations only]** Scan the parsed plan for version numbers (Lamport clock — see REQ-005.17) and compute the next version N. This step applies to **claim/unclaim appends only** — result entries (`completed-{task}`, `failed-{task}`, `needs-review-{task}`) are unversioned and skip this step.
  4. **Append** the new entry to the file
  5. **Fsync** the file descriptor to ensure durability
  6. **Release** the lock
  - For versioned mutations (claim/unclaim): the critical section covers read+compute+write to serialize version assignment. For unversioned mutations (results): the critical section covers recover+write to serialize the physical append and provide crash recovery.
  - Lock is held only during the plan mutation (not during evaluation or merge)
  - Lock is automatically released on process crash (advisory lock semantics)
- [ ] Remote plans: append is retried up to 3 times on network failure with exponential backoff
- [ ] Remote plans: if append fails after retries, result is queued to `~/.config/hence/pending/` for later sync

**Trace:**
- TEST-005.18
- CON-005.8

---

#### REQ-005.19: Watch Command

The system SHALL provide a `hence watch` command that continuously monitors a plan for state changes by: (1) syncing the plan log (WebSocket for remote plans, file watching for local plans); (2) re-running Spindle reasoning on each change to recompute task readiness; and (3) displaying ready, claimed, completed, and failed tasks as a live-updating stream FOR spawn operators WITH the command supporting three modes of operation:

- **Watch-only** (default): Display task state changes as they occur. Useful for monitoring a plan without executing anything.
- **Auto-spawn** (`--spawn --agent <provider>`): When a ready, unclaimed task is detected, automatically invoke `hence spawn <plan> --agent <provider> --task <id> --no-merge` (evaluate only), then the watch process runs the merge coordinator and appends the plan log entry before resuming monitoring. Watch owns merge+report to prevent contention.
- **Bounded auto-spawn** (`--spawn --agent <provider> --max-tasks N`): Auto-spawn up to N tasks, then exit.

**Rationale:** Separating watch from spawn makes each command simpler and more composable. `spawn` always does exactly one task — no loop state machine, no SIGINT ambiguity, no `--delay` flag. `watch` owns the plan connection and orchestrates sequential task execution when `--spawn` is used. Watch is also useful standalone: operators can monitor a fleet of agents without executing anything.

**Acceptance Criteria:**
- [ ] `hence watch <plan>` displays task state changes as a streaming log
- [ ] `hence watch <plan> --json` outputs state changes as newline-delimited JSON
- [ ] `--spawn --agent <provider>` auto-invokes `hence spawn` for each ready task
- [ ] After each spawned task completes, watch waits `--delay` seconds (default 5) before checking for the next ready task
- [ ] If no ready tasks are available, watch continues monitoring (does not exit)
- [ ] `--max-tasks N` limits total auto-spawned tasks per session, then exits
- [ ] `--cleanup` flag is forwarded to auto-spawned `hence spawn` invocations
- [ ] SIGINT during auto-spawn execution: watch sets "draining" flag, waits for the current spawn subprocess to exit naturally, then exits. Spawn runs in a **separate process group** so it does not receive the terminal SIGINT directly — watch manages the lifecycle.
- [ ] SIGINT during idle monitoring exits immediately
- [ ] Watch handles WebSocket disconnection with automatic reconnect (remote plans)
- [ ] Watch handles file system changes via `notify` crate (local plans)

**Trace:**
- TEST-005.19
- CON-005.9

---

#### REQ-005.20: Capability Declaration

The system SHALL append an agent capability declaration to the plan log when a spawn session begins, containing: agent fingerprint, provider type, detected agent version, and provider capabilities (auto-approve support, resume support, keystroke injection) as Spindle facts FOR spawn operators WITH the declaration enabling Spindle assignment rules to match tasks to capable agents.

**Rationale:** The plan's Spindle rules assign tasks based on agent capabilities. Declaring capabilities as plan facts enables the reasoning engine to make informed assignments without hardcoded agent knowledge.

**Acceptance Criteria:**
- [ ] On first spawn invocation for a plan, appends capability facts:
  - `(given agent-active {fingerprint})`
  - `(given agent-provider {fingerprint} {provider-id})`
  - `(given agent-version {fingerprint} {version})`
- [ ] Capabilities from agent memory are also declared:
  - `(given agent-memory-knows {fingerprint} {topic})` for each high-confidence fact memory entry
- [ ] Declarations are appended once per session (not repeated per task in `watch --spawn` mode)
- [ ] Declarations enable Spindle `prefer` rules to match experienced agents to relevant tasks

**Trace:**
- TEST-005.20
- CON-005.8

---

### 6. Memory Integration and Cleanup

#### REQ-005.21: Memory-Informed Assignment

The system SHALL make agent memory available to Spindle reasoning by appending memory-derived capability facts to the plan log during capability declaration, enabling assignment rules that prefer agents with relevant experience FOR spawn operators WITH memory-derived facts clearly tagged as `agent-memory-knows` to distinguish them from declared capabilities.

**Rationale:** An agent that has successfully completed similar tasks before is more likely to succeed again. Defeasible reasoning naturally handles this: prefer the experienced agent, but fall back to any available agent if the experienced one is busy.

**Acceptance Criteria:**
- [ ] High-confidence (≥ 0.8) fact memory entries are converted to Spindle facts
- [ ] Facts are scoped to the declaring agent's fingerprint
- [ ] Plan authors can write `prefer` rules referencing memory-derived facts
- [ ] Memory-derived facts do not override explicit plan declarations

**Trace:**
- TEST-005.21
- CON-005.6

---

#### REQ-005.22: Context Manifest Traceability

The system SHALL persist the Context Constructor's manifest as a JSON file in the worktree at `.hence/context-manifest.json` and append a reference to it in the plan log entry for task claiming FOR spawn operators WITH the manifest containing: each context element selected (source path, token cost, priority score), elements excluded (source path, exclusion reason), total token budget and usage, and construction timestamp.

**Rationale:** Traceability of what context was provided to an agent is essential for debugging poor agent performance, auditing agent behavior, and improving the Constructor's prioritization algorithm.

**Acceptance Criteria:**
- [ ] Manifest file is written before agent execution begins
- [ ] Manifest is valid JSON with a documented schema
- [ ] Claim entry includes `:manifest` metadata referencing the file
- [ ] Manifest includes token cost per element (estimated via tokenizer or character count / 4)
- [ ] `--show-manifest` flag prints the manifest to stderr

**Trace:**
- TEST-005.22
- CON-005.7

---

#### REQ-005.23: Container Cleanup

The system SHALL support worktree cleanup after task completion via a `--cleanup` flag that removes the Git worktree directory and deletes the local task branch after results have been reported to the plan log FOR spawn operators WITH cleanup skipped by default to allow post-execution review, and WITH the integration branch always preserved.

**Rationale:** Worktrees consume disk space. Operators running `watch --spawn` on many tasks need automatic cleanup. Interactive operators want to inspect results before cleanup. The integration branch must survive cleanup because it accumulates all completed work and is the artifact that gets PR'd to `main`.

**Acceptance Criteria:**
- [ ] `--cleanup` flag removes the task worktree directory after result reporting (completed tasks only — failed and needs-review tasks are always preserved)
- [ ] `--cleanup` also deletes the local task branch for completed tasks (e.g., `hence/do-storage-v1`)
- [ ] `--cleanup` does NOT delete the integration branch (`hence/plan-{id}`) — this is always preserved
- [ ] Cleanup is skipped if result reporting failed (preserves evidence)
- [ ] Cleanup is skipped for failed tasks (branches preserved for debugging)
- [ ] Without `--cleanup`, worktrees persist until manually removed
- [ ] In `watch --spawn` mode, `--cleanup` is forwarded and applies to each completed task

**Trace:**
- TEST-005.3 (lifecycle phases include cleanup)
- TEST-005.4 (worktree preservation vs. cleanup behavior)

---

## Non-Functional Requirements

### NFR-005.1: Container Provisioning Latency

Container provisioning (worktree creation + lifecycle setup) SHALL complete in ≤ 10 seconds UNDER repositories with ≤ 1GB Git object database WITH 95th percentile.

**Rationale:** Operators expect near-instant task start. Worktree creation is a Git plumbing operation and should be fast. Lifecycle setup (dependency installation) is the main variable.

**Measurement:**
- Metric: `spawn.provision.duration_ms`
- Conditions: Repository ≤ 1GB, SSD storage, lifecycle setup ≤ `pnpm install` equivalent
- Target: p95 ≤ 10,000ms (excluding first-run cold cache)

**Trace:**
- TEST-005.4
- OBS-005.1

---

### NFR-005.2: Prompt Assembly Latency

Context Constructor prompt assembly SHALL complete in ≤ 2 seconds UNDER plans with ≤ 1,000 log entries WITH 95th percentile.

**Rationale:** Prompt assembly happens after claim and before agent spawn. Delays here add to the operator's perceived latency between "claimed" and "agent running."

**Measurement:**
- Metric: `spawn.construct.duration_ms`
- Conditions: Plan ≤ 1,000 entries, memory database ≤ 10,000 entries
- Target: p95 ≤ 2,000ms

**Trace:**
- TEST-005.13
- OBS-005.2

---

### NFR-005.3: Evaluator Latency

Context Evaluator (git diff analysis + confidence scoring + memory write — excluding merge) SHALL complete in ≤ 5 seconds UNDER worktrees with ≤ 1,000 changed lines WITH 95th percentile.

**Rationale:** Fast evaluation enables quick transition to the merge coordinator. The evaluator no longer merges — it only produces analytical results. Memory writes are local and fast.

**Measurement:**
- Metric: `spawn.evaluate.duration_ms`
- Conditions: ≤ 1,000 lines changed, ≤ 50 files modified
- Target: p95 ≤ 5,000ms

**Trace:**
- TEST-005.15
- OBS-005.3

### NFR-005.8: Merge Coordinator Latency

Merge coordinator (lock acquisition + git merge + plan log append) SHALL complete in ≤ 3 seconds UNDER normal conditions WITH 95th percentile.

**Rationale:** The merge step sits between task completion and the next task's spawn. Fast merges minimize inter-task overhead in `watch --spawn` mode.

**Measurement:**
- Metric: `coordinator.merge.duration_ms`
- Conditions: No merge conflicts, lock not contended, ≤ 1,000 lines changed
- Target: p95 ≤ 3,000ms

**Trace:**
- TEST-005.25
- OBS-005.3

---

### NFR-005.4: Memory Query Performance

Agent memory queries (type, recency, relevance filtering) SHALL complete in ≤ 50ms UNDER databases with ≤ 10,000 entries WITH 95th percentile.

**Rationale:** Memory queries are on the critical path for prompt assembly. Slow queries degrade NFR-005.2 (prompt assembly latency).

**Measurement:**
- Metric: `spawn.memory.query_ms`
- Conditions: SQLite database with 10,000 entries, indexed by type and agent
- Target: p95 ≤ 50ms

**Trace:**
- TEST-005.11
- OBS-005.4

---

### NFR-005.5: Watch Auto-Spawn Throughput

In `watch --spawn` mode, inter-task overhead (evaluation + merge + reporting + watch detection + claiming + provisioning + prompt assembly) SHALL be ≤ 30 seconds UNDER normal conditions WITH 95th percentile.

**Rationale:** The time between one agent exiting and the next agent starting determines throughput. This combines all non-execution overhead.

**Measurement:**
- Metric: `watch.spawn.overhead_ms`
- Conditions: Normal plan, existing worktree pool, network latency ≤ 100ms
- Target: p95 ≤ 30,000ms

**Trace:**
- TEST-005.19
- OBS-005.5

---

### NFR-005.6: Claim Latency

Task claim (append to plan + re-load verification) SHALL complete in ≤ 1 second for remote plans UNDER normal network conditions and ≤ 100ms for local plans WITH 99th percentile.

**Rationale:** Claim speed determines whether race conditions are likely. Faster claims reduce the window for double-claiming. Local plans benefit from filesystem speed; remote plans are bounded by network latency.

**Measurement:**
- Metric: `spawn.claim.duration_ms`
- Conditions (remote): Network latency ≤ 100ms to hence.run edge
- Conditions (local): SSD storage
- Target (remote): p99 ≤ 1,000ms
- Target (local): p99 ≤ 100ms

**Trace:**
- TEST-005.17
- OBS-005.6

---

### NFR-005.7: Disk Usage Per Worktree

Each worktree SHALL consume ≤ 1.1x the working tree size of the main repository UNDER normal conditions WITH Git object database shared.

**Rationale:** Worktrees share the Git object database. The only additional disk cost should be the working tree files plus a small Git metadata overhead.

**Measurement:**
- Metric: `du -sh` of worktree directory / `du -sh` of main working tree
- Target: Ratio ≤ 1.1

**Trace:**
- TEST-005.4
- ADR-005.1

---

### Observability Points

The following observability points are referenced by NFR trace blocks. Each maps to a metric emitted during execution.

| ID | Metric | Source | NFR |
|----|--------|--------|-----|
| OBS-005.1 | `spawn.provision.duration_ms` | Container provisioner | NFR-005.1 |
| OBS-005.2 | `spawn.construct.duration_ms` | Context Constructor | NFR-005.2 |
| OBS-005.3 | `spawn.evaluate.duration_ms` | Context Evaluator | NFR-005.3 |
| OBS-005.4 | `spawn.memory.query_ms` | Memory store | NFR-005.4 |
| OBS-005.5 | `watch.spawn.overhead_ms` | Watch auto-spawn loop | NFR-005.5 |
| OBS-005.6 | `spawn.claim.duration_ms` | Task claiming | NFR-005.6 |
| OBS-005.8 | `coordinator.merge.duration_ms` | Merge Coordinator | NFR-005.8 |

---

## Architecture Decisions

### ADR-005.1: Git Worktrees with Integration Branch Model

**Status:** Accepted
**Date:** 2026-02-17

#### Context

Concurrent agents working on the same repository need isolated filesystems. Additionally, tasks that depend on upstream work must see that work's code changes — not just the plan-level completion fact.

**Isolation options:**

1. Git worktrees (shared object database, lightweight)
2. Full clones (independent copies, heavy)
3. Docker containers with bind mounts (isolated, complex)
4. Copy-on-write filesystem (OS-dependent, btrfs/APFS subvolumes)

**Branch accumulation options:**

1. Each task branches from `main` — no upstream visibility
2. Each task branches from the previous task's branch — linear, blocks parallelism
3. Integration branch accumulates completed work; tasks branch from it — flexible, merge-based

#### Decision

Use Git worktrees for agent isolation, with a per-plan **integration branch** (`hence/plan-{id}`) that accumulates completed task work. Each task worktree branches from the integration branch, not from `main`.

#### Rationale

**Isolation:**

| Option | Disk Cost | Creation Time | Git Integration | Complexity |
|--------|-----------|---------------|-----------------|------------|
| **Git worktrees** | ~1x working tree | 1-3s | Native branching, shared objects | Low |
| Full clones | 2-10x (full .git) | 10-60s | Independent, needs remote setup | Medium |
| Docker containers | 1x + image layers | 5-30s (image pull) | Bind mount or clone inside | High |
| CoW filesystem | ~0x (until diverge) | <1s | Requires special FS setup | Medium |

**Branch accumulation:**

| Option | Upstream Visibility | Parallelism | Merge Complexity |
|--------|-------------------|-------------|------------------|
| Branch from `main` | None — each task starts from scratch | Full | N merges to main |
| Linear chaining | Full — but serialized | None | 1 fast-forward |
| **Integration branch** | Full — each task sees prior completions | Partial — parallel tasks merge independently | N merges to integration, 1 PR to main |

The integration branch model provides:
- **Upstream visibility:** Task B's worktree starts from the integration branch, which already contains task A's merged work
- **Failure isolation:** Failed tasks are never merged — their branches are preserved for debugging
- **Single review artifact:** The integration branch is the one thing to review/PR at plan completion
- **No platform dependency** — standard Git operations on macOS, Linux, and Windows

#### Consequences

- **Positive:** Dependent tasks see upstream code changes automatically
- **Positive:** Lightweight — each worktree costs only the working tree files
- **Positive:** Single integration branch per plan simplifies review (one PR to main)
- **Positive:** Failed tasks don't pollute the integration branch
- **Positive:** Merge coordinator (REQ-005.25) serializes all merges, eliminating contention when parallel agents complete simultaneously
- **Negative:** Merge conflicts can occur when merging a task branch into the integration branch. The coordinator handles this (marks as `needs-review`, aborts merge, preserves branch).
- **Negative:** All worktrees share one `.git` directory — corrupting it affects all worktrees
- **Negative:** File lock for cross-process merge coordination adds a small serialization point (mitigated: merges are fast)

#### Branch Versioning for Retries

Git worktrees enforce that no two worktrees can have the same branch checked out simultaneously. This means retrying a failed task cannot reuse the same branch name. The solution aligns with hence's existing chain cancellation versioning:

```
First attempt:  claim-v1-storage-by-abc12345 → branch hence/storage-v1 → worktree ../worktrees/{repo}/{plan}-storage-v1/
Task fails:     failed-storage appended to plan
Retry:          claim-v2-storage-by-abc12345 → branch hence/storage-v2 → worktree ../worktrees/{repo}/{plan}-storage-v2/
```

The branch version number equals the claim version, assigned by a **per-task Lamport clock**: N = max(all visible versions for this task) + 1. Uniqueness is guaranteed by lock-serialized read+compute+write (local) or CAS with `expected_version` conflict retry (remote). This provides:
- **No branch conflicts:** Each attempt gets a unique branch
- **Diff comparison:** `git diff hence/storage-v1..hence/storage-v2` shows what the retry changed
- **Audit trail:** Failed/needs-review attempt branches are always preserved for debugging. `--cleanup` only removes completed (successfully merged) task branches.
- **Natural alignment:** The same version number appears in the plan facts, branch name, and worktree path

#### Environment File Preservation

Worktrees start as bare checkouts. Files not tracked by Git (`.env`, `.env.local`, `docker-compose.override.yml`) must be explicitly copied from the main repo. The container provisioner maintains a configurable list of preservation patterns:

```json
{
  "preserveFiles": [
    ".env",
    ".env.local",
    ".env.*.local",
    "docker-compose.override.yml"
  ]
}
```

**Trace:**
- REQ-005.4: Git Worktree Isolation
- NFR-005.7: Disk Usage Per Worktree

---

### ADR-005.2: AFS Namespace Design

**Status:** Accepted
**Date:** 2026-02-17

#### Context

The Context Constructor needs to query multiple heterogeneous sources (plan log, memory database, filesystem, Git, provider registry) to assemble a prompt. Options:

1. Direct integration (Constructor knows each source's API)
2. Adapter pattern (each source exposes a common interface)
3. Virtual file system (all sources mounted in a unified namespace)

#### Decision

Implement an Agentic File System (AFS) namespace with mount-point resolvers, inspired by the "Everything is Context" paper (Xu et al., arXiv:2512.05470).

#### Rationale

| Option | Extensibility | Testability | Separation of Concerns |
|--------|---------------|-------------|------------------------|
| Direct integration | Low — Constructor changes for each source | Low — must mock each API | Low — Constructor coupled to all sources |
| **Adapter pattern** | Medium — new adapter per source | Medium — mock adapters | Medium — adapters isolate sources |
| **Virtual FS (AFS)** | High — new mount = new resolver | High — mock resolvers | High — Constructor only knows paths |

The virtual FS approach (AFS) provides the highest separation of concerns:
- The Constructor only understands paths and operations (`list`, `read`, `search`)
- Each resolver translates AFS operations to the underlying system
- Adding a new context source means adding a new mount point, not modifying the Constructor
- Testing the Constructor only requires mock resolvers

The AFS is not a real filesystem (no FUSE, no kernel module). It is an in-process abstraction — a router that dispatches path-based queries to resolver functions.

#### Namespace Structure

```
/context/
  meta/{taskId}/     → Plan Meta resolver (theory.get_meta() → description, files, budget)
  memory/{agentId}/  → SQLite resolver (~/.hence/memory.db)
  pad/{taskId}/      → Filesystem resolver (worktree directory)
  history/           → Plan log resolver (file read or WebSocket → log entries)
  human/             → Plan log filter (entries with :note metadata)
/tool/
  git/               → Git CLI wrapper (status, diff, branch)
  lifecycle/         → .hence.json reader
  provider/          → Provider registry lookup
```

#### Consequences

- **Positive:** Constructor is decoupled from all data sources
- **Positive:** New context sources (e.g., issue tracker, CI results) are trivially addable
- **Positive:** Each resolver is independently testable
- **Positive:** Path-based queries are human-readable and debuggable
- **Negative:** Indirection adds modest complexity
- **Negative:** Performance depends on resolver efficiency (mitigated by caching)

**Trace:**
- REQ-005.10: AFS Namespace
- REQ-005.13: Context Constructor

---

### ADR-005.3: Agent Memory Storage

**Status:** Accepted
**Date:** 2026-02-17

#### Context

Agent memory (learnings from past tasks) needs persistent, queryable storage. Options:

1. Flat files (JSON in `~/.hence/memory/`)
2. SQLite database (`~/.hence/memory.db`)
3. In-memory with periodic flush
4. Plan log itself (append memory entries as Spindle facts)

#### Decision

Use SQLite for agent memory storage.

#### Rationale

| Option | Query Speed | Schema | Portability | Concurrency |
|--------|-------------|--------|-------------|-------------|
| Flat files | O(n) scan | None | High | File locking |
| **SQLite** | Indexed queries | Enforced | High (single file) | WAL mode |
| In-memory | Instant | None | Lost on exit | N/A |
| Plan log | Append-only | Spindle forms | Already portable | Via DO |

SQLite provides:
- Indexed queries by type, agent, recency, confidence (critical for NFR-005.4)
- Schema enforcement prevents memory corruption
- WAL mode supports concurrent reads from multiple spawn processes
- Single file is easy to backup, transfer, and inspect

#### Schema

```sql
CREATE TABLE memory (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  agent_fingerprint TEXT NOT NULL,
  type TEXT NOT NULL CHECK(type IN ('fact', 'episodic', 'procedural')),
  key TEXT NOT NULL,
  content TEXT NOT NULL,
  source_task TEXT,
  source_plan TEXT,                -- Redacted for remote plans: stores "hence.run/{plan-id}" without token
  confidence REAL NOT NULL DEFAULT 0.5 CHECK(confidence >= 0.0 AND confidence <= 1.0),
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  last_accessed TEXT NOT NULL DEFAULT (datetime('now')),
  access_count INTEGER NOT NULL DEFAULT 0,
  UNIQUE(agent_fingerprint, type, key)
);

CREATE INDEX idx_memory_agent ON memory(agent_fingerprint);
CREATE INDEX idx_memory_type ON memory(agent_fingerprint, type);
CREATE INDEX idx_memory_confidence ON memory(agent_fingerprint, confidence DESC);
CREATE INDEX idx_memory_recency ON memory(last_accessed DESC);
```

#### Consequences

- **Positive:** Fast indexed queries (p95 ≤ 50ms for 10K entries)
- **Positive:** Upsert on `(agent_fingerprint, type, key)` prevents duplicates
- **Positive:** Eviction query: `DELETE FROM memory WHERE id IN (SELECT id FROM memory WHERE agent_fingerprint = ? ORDER BY confidence ASC, last_accessed ASC LIMIT ?)`
- **Negative:** Requires SQLite dependency (`rusqlite` with `bundled` feature compiles SQLite from source — adds ~3s to build, zero runtime dependency)
- **Negative:** Schema migrations need care (use versioned schema with `PRAGMA user_version`)

**Trace:**
- REQ-005.11: Agent Memory Persistence
- NFR-005.4: Memory Query Performance

---

### ADR-005.4: Prompt Delivery Strategy

**Status:** Accepted
**Date:** 2026-02-17

#### Context

Different CLI coding agents accept initial prompts differently. We need a strategy that works across 22+ providers.

#### Decision

Support two prompt delivery mechanisms, selected per-provider via the registry:

1. **CLI flag injection** — append prompt as a command-line argument (e.g., `claude -p "prompt"`)
2. **Keystroke injection** — type the prompt into the agent's TUI after startup

#### Rationale

| Mechanism | Reliability | Latency | Compatibility |
|-----------|-------------|---------|---------------|
| **CLI flag** | High — deterministic | Low — immediate | Requires `initialPromptFlag` support |
| **Keystroke injection** | Medium — timing-dependent | Higher — startup delay | Works with any TUI |

Most mature agents support CLI flags (claude, codex, gemini). Newer or less mature agents may only support interactive TUI input. The provider registry's `useKeystrokeInjection` flag determines which mechanism is used.

#### Consequences

- **Positive:** Works with all known CLI coding agents
- **Positive:** Provider-specific behavior encapsulated in registry (no spawn logic changes)
- **Negative:** Keystroke injection is timing-sensitive (configurable delay mitigates)
- **Negative:** Very long prompts may exceed terminal buffer in keystroke mode (truncation needed)

**Trace:**
- REQ-005.7: Initial Prompt Delivery
- CON-005.3: PTY Management Contract

---

## Contracts

### CON-005.1: Provider Registry Interface

```typescript
interface ProviderDefinition {
  id: string;                     // Unique identifier (e.g., "claude", "codex", "qwen")
  name: string;                   // Display name (e.g., "Claude Code")
  cli: string;                    // Binary name on PATH (e.g., "claude")
  installCommand?: string;        // Install instructions (e.g., "npm i -g @anthropic-ai/claude-code")
  docUrl?: string;                // Documentation URL
  versionArgs?: string[];         // Args for version detection (e.g., ["--version"])
  autoApproveFlag?: string;       // Flag to skip confirmation prompts (e.g., "--dangerously-skip-permissions")
  initialPromptFlag?: string;     // Flag for initial prompt (e.g., "-p")
  resumeFlag?: string;            // Flag to resume session (e.g., "--resume")
  defaultArgs?: string[];         // Default arguments always passed
  useKeystrokeInjection?: boolean; // True if prompt must be typed into TUI
  keystrokeDelay?: number;        // Milliseconds to wait before typing (default: 2000)
  icon?: string;                  // Display icon
}

interface DetectionResult {
  provider: string;               // Provider ID
  installed: boolean;             // Whether CLI is on PATH
  path?: string;                  // Absolute path to binary
  version?: string;               // Detected version string
  detectedAt: string;             // ISO 8601 timestamp
}
```

**Pre-conditions:**
1. Each provider ID is unique within the registry
2. Each definition includes at minimum `id`, `name`, and `cli`

**Post-conditions:**
1. Registry is queryable by provider ID
2. Detection populates all available fields

**Implements:** REQ-005.1, REQ-005.2
**Verified by:** TEST-005.1, TEST-005.2

---

### CON-005.2: Container Lifecycle Interface

```typescript
interface ContainerConfig {
  planId: string;                 // Plan identifier
  taskId: string;                 // Task identifier
  attempt: number;                // Claim version (1 = first, 2+ = retry)
  baseRef: string;                // Original base ref (e.g., "main") — used to create integration branch
  integrationBranch: string;      // Integration branch name: hence/plan-{planId}
  projectRoot: string;            // Absolute path to project root
  provider: ProviderDefinition;   // Agent provider
  preserveFiles: string[];        // Glob patterns for env file preservation
}

interface ContainerState {
  status: "provisioning" | "ready" | "executing" | "evaluating" | "completed" | "failed";
  worktreePath: string;           // Absolute path to worktree
  branchName: string;             // Git branch name (hence/{task-id}-v{attempt})
  attempt: number;                // Claim version number
  startedAt: string;              // ISO 8601
  events: ContainerEvent[];       // Ordered lifecycle events
}

interface ContainerEvent {
  phase: string;                  // e.g., "provision", "execute", "evaluate"
  status: "started" | "completed" | "failed";
  timestamp: string;              // ISO 8601
  detail?: string;                // Error message or diagnostic
  durationMs?: number;            // Phase duration
}
```

**Pre-conditions:**
1. Project root is a valid Git repository
2. Base ref exists in the repository
3. Parent directory for worktrees is writable

**Post-conditions:**
1. Integration branch `hence/plan-{planId}` exists (created from `baseRef` if not already present)
2. Worktree created at `../worktrees/{repoName}/{planId}-{taskId}-v{attempt}/`
3. Branch `hence/{taskId}-v{attempt}` created from the integration branch (not from baseRef directly)
4. Preservation files copied
5. Events emitted for each phase transition

**Implements:** REQ-005.3, REQ-005.4, REQ-005.5
**Verified by:** TEST-005.3, TEST-005.4, TEST-005.5

---

### CON-005.3: PTY Management Interface

```typescript
interface PtyConfig {
  command: string;                // CLI binary (e.g., "claude")
  args: string[];                 // Command arguments
  cwd: string;                    // Working directory (worktree path)
  env: Record<string, string>;    // Environment variables
  cols: number;                   // Terminal columns (default: process.stdout.columns)
  rows: number;                   // Terminal rows (default: process.stdout.rows)
}

interface PtyHandle {
  pid: number;                    // Process ID
  write(data: string): void;      // Send input to PTY
  resize(cols: number, rows: number): void; // Resize terminal
  kill(signal?: string): void;    // Terminate process
  onData(callback: (data: string) => void): void; // Output handler
  onExit(callback: (code: number, signal?: string) => void): void; // Exit handler
}

interface PromptDelivery {
  mechanism: "cli-flag" | "keystroke-injection";
  prompt: string;                 // Assembled prompt content
  flag?: string;                  // CLI flag (for cli-flag mechanism)
  delay?: number;                 // Startup delay ms (for keystroke-injection)
}
```

**Pre-conditions:**
1. CLI binary is installed and on PATH
2. Working directory exists and is readable
3. Terminal dimensions are positive integers

**Post-conditions:**
1. Process spawned in PTY with specified environment
2. Output streamed to registered handlers
3. Exit code captured on termination
4. PTY cleaned up on SIGINT/SIGTERM

**Note:** REQ-006.8 refactors `pty::spawn_agent()` to return a non-blocking `PtyHandle` instead of blocking until the agent exits. This enables the supervisor loop to interleave liveness monitoring, lease renewal, and timeout enforcement with PTY execution. See `src/container/pty.rs` and `src/container/supervisor.rs`.

**Implements:** REQ-005.6, REQ-005.7, REQ-005.9
**Verified by:** TEST-005.6, TEST-005.7, TEST-005.9

---

### CON-005.4: Lifecycle Scripts Interface

```json
{
  "$schema": "hence-lifecycle-v1",
  "setup": "pnpm install && pnpm run build",
  "run": "pnpm run dev",
  "teardown": "docker-compose down",
  "env": {
    "NODE_ENV": "development",
    "DATABASE_URL": "sqlite:./dev.db"
  },
  "evaluate": {
    "checks": [
      { "name": "type-check", "command": "pnpm run type-check", "weight": 0.3 },
      { "name": "lint", "command": "pnpm run lint", "weight": 0.2 },
      { "name": "test", "command": "pnpm exec vitest run", "weight": 0.5 }
    ],
    "threshold": 0.7
  }
}
```

```typescript
interface LifecycleConfig {
  setup?: string;                 // Command to run before agent (blocking)
  run?: string;                   // Background command during agent (non-blocking)
  teardown?: string;              // Command to run after agent (blocking)
  env?: Record<string, string>;   // Additional environment variables
  evaluate?: EvaluateConfig;      // Optional quality gate checks (see RD-5)
}

interface EvaluateConfig {
  checks: EvaluateCheck[];        // Commands to run after agent exit
  threshold?: number;             // Minimum score to mark completed (default: 0.7)
}

interface EvaluateCheck {
  name: string;                   // Human-readable check name
  command: string;                // Shell command to run in worktree
  weight: number;                 // Score contribution (0.0–1.0, should sum to ~1.0)
}

interface LifecycleResult {
  setupExitCode?: number;         // 0 = success
  runPid?: number;                // Background process PID
  teardownExitCode?: number;      // 0 = success
  packageManager?: string;        // Detected: "pnpm" | "yarn" | "npm" | "bun"
  evaluateResults?: EvaluateCheckResult[]; // Quality gate results
}

interface EvaluateCheckResult {
  name: string;                   // Check name
  passed: boolean;                // Exit code 0 = passed
  durationMs: number;             // Execution time
}
```

**Pre-conditions:**
1. `.hence.json` exists in worktree root (optional — silently skip if absent)
2. Commands are valid shell expressions

**Post-conditions:**
1. Setup completes before agent spawn
2. Run process tracked by PID
3. Teardown runs after agent exit (regardless of success/failure)
4. Run process killed during teardown if still alive

**Implements:** REQ-005.8
**Verified by:** TEST-005.8

---

### CON-005.5: AFS Namespace Interface

```typescript
interface AfsNode {
  path: string;                   // Full AFS path (e.g., "/context/history/42")
  type: "file" | "directory" | "mount";
  size?: number;                  // Content size in bytes
  metadata?: Record<string, unknown>; // Source-specific metadata
}

interface AfsResolver {
  list(path: string): Promise<AfsNode[]>;
  read(path: string): Promise<string>;
  write?(path: string, content: string): Promise<void>;
  search?(path: string, query: string): Promise<AfsNode[]>;
  describe(): AfsMount;
}

interface AfsMount {
  mountPoint: string;             // e.g., "/context/history/"
  source: string;                 // Human description (e.g., "Plan log via file/WebSocket")
  operations: ("list" | "read" | "write" | "search")[];
  readOnly: boolean;
}

// AFS router dispatches to resolvers
interface Afs {
  mount(mountPoint: string, resolver: AfsResolver): void;
  list(path: string): Promise<AfsNode[]>;
  read(path: string): Promise<string>;
  write(path: string, content: string): Promise<void>;
  search(path: string, query: string): Promise<AfsNode[]>;
  mounts(): AfsMount[];
}
```

**Pre-conditions:**
1. At least the five core context resolvers are mounted (meta, memory, pad, history, human) plus the three tool resolvers (git, lifecycle, provider) — 8 total per REQ-005.10

**Post-conditions:**
1. Path-based routing dispatches to correct resolver
2. Unknown paths return clear error (not silent failure)
3. Read-only resolvers reject write operations with error

**Implements:** REQ-005.10, REQ-005.12
**Verified by:** TEST-005.10, TEST-005.12

---

### CON-005.6: Memory Persistence Interface

```typescript
interface MemoryEntry {
  id?: number;                    // Auto-assigned
  agentFingerprint: string;       // Ed25519 public key hash
  type: "fact" | "episodic" | "procedural";
  key: string;                    // Unique within (agent, type)
  content: string;                // Human-readable description
  sourceTask?: string;            // Task ID that generated this entry
  sourcePlan?: string;            // Plan identifier (redacted for remote: "hence.run/{plan-id}" without token)
  confidence: number;             // 0.0–1.0
  createdAt: string;              // ISO 8601
  lastAccessed: string;           // ISO 8601
  accessCount: number;            // Times read
}

interface MemoryStore {
  upsert(entry: MemoryEntry): Promise<void>;
  query(filter: MemoryFilter): Promise<MemoryEntry[]>;
  evict(agentFingerprint: string, count: number): Promise<number>;
  count(agentFingerprint: string): Promise<number>;
}

interface MemoryFilter {
  agentFingerprint: string;
  type?: "fact" | "episodic" | "procedural";
  minConfidence?: number;         // Default: 0.0
  limit?: number;                 // Default: 100
  orderBy?: "recency" | "confidence" | "frequency"; // Default: "recency"
}
```

**Pre-conditions:**
1. SQLite database at `~/.hence/memory.db` exists or can be created
2. Agent fingerprint is a valid Ed25519 public key hash

**Post-conditions:**
1. Upsert creates or updates entry (keyed on agent + type + key)
2. Query returns entries matching filter, ordered as specified
3. Evict removes lowest-value entries (lowest confidence, oldest access)

**Implements:** REQ-005.11, REQ-005.21
**Verified by:** TEST-005.11, TEST-005.21

---

### CON-005.7: Context Pipeline Interface

```typescript
// Context Constructor
interface ConstructorConfig {
  tokenBudget: number;            // Default: 8000 (overridden by plan meta token-budget)
  planRef: string;                // Plan file path or hence.run capability URL
  taskId: string;                 // Current task
  agentFingerprint: string;       // Agent identity
  afs: Afs;                      // AFS namespace instance
  planMeta?: PlanMeta;            // Pre-extracted plan meta (from theory.get_meta())
}

// Plan metadata extracted from (meta task-X ...) forms
interface PlanMeta {
  description?: string;           // Task description
  contextFiles?: string[];        // Relevant file paths/globs
  tokenBudget?: number;           // Per-task token budget override
  provider?: string;              // Preferred agent provider
  evaluateChecks?: string[];      // Quality gate commands
  evaluateThreshold?: number;     // Minimum confidence score
  dependsContext?: string;        // Context from upstream dependencies
  note?: string;                  // Human annotation/guidance
  priority?: string;              // "high" | "medium" | "low"
  tags?: string[];                // Classification tags
  extra: Record<string, string | string[]>; // Unknown keys preserved
}

interface ConstructorResult {
  prompt: string;                 // Assembled prompt text
  manifest: ContextManifest;      // Traceability manifest
  tokenCount: number;             // Estimated token count
}

interface ContextManifest {
  constructedAt: string;          // ISO 8601
  tokenBudget: number;
  tokenUsed: number;
  selected: ManifestEntry[];      // Items included in prompt
  excluded: ManifestEntry[];      // Items excluded
}

interface ManifestEntry {
  source: string;                 // AFS path (e.g., "/context/memory/agent123/fact/drizzle")
  tokens: number;                 // Estimated token cost
  priority: number;               // Priority score (higher = more relevant)
  reason?: string;                // Why excluded (for excluded entries)
}

// Context Updater
interface UpdaterConfig {
  planRef: string;                // Plan file path or hence.run URL
  taskId: string;
  worktreePath: string;
  dependencies: string[];         // Task IDs this task depends on
}

// Context Evaluator — produces analytical result only (no merge, no plan log append)
interface EvaluatorResult {
  taskId: string;                 // Task identifier
  taskBranch: string;             // Branch name (e.g., "hence/do-storage-v1")
  exitCode: number;               // Agent process exit code
  confidence: number;             // 0.0–1.0
  diffSummary: DiffSummary;
  learnings: MemoryEntry[];       // Entries written to local agent memory
  recommendedStatus: "completed" | "failed" | "needs-review"; // Recommendation for coordinator
  reason?: string;                // Failure reason or notes
}

interface DiffSummary {
  filesChanged: number;
  insertions: number;
  deletions: number;
  filePaths: string[];
}
```

**Pre-conditions:**
1. AFS namespace is mounted with all required resolvers
2. Plan is loaded to latest state (file read or remote sync)
3. Agent memory database is accessible

**Post-conditions:**
1. Constructor produces prompt within token budget
2. Manifest is persisted at `.hence/context-manifest.json`
3. Updater writes context files only for relevant events
4. Evaluator produces `EvaluatorResult` with confidence, diff summary, learnings, and recommended status
5. Evaluator writes learnings to local agent memory
6. Evaluator does NOT merge or append plan log entries (those are the merge coordinator's responsibility — see CON-005.10)

**Implements:** REQ-005.13, REQ-005.14, REQ-005.15, REQ-005.22
**Verified by:** TEST-005.13, TEST-005.14, TEST-005.15, TEST-005.22

---

### CON-005.8: Spawn Command Interface

```bash
hence spawn <plan> [options]       # <plan> is a file path or hence.run URL

Options:
  --agent <provider>         Agent CLI to use (e.g., claude, codex, qwen)
  --task <task-id>           Override auto-selection with specific task
  --cleanup                  Remove worktree after completion
  --token-budget <N>         Token budget for prompt assembly (default: 8000)
  --show-prompt              Print assembled prompt to stderr before spawning
  --show-manifest            Print context manifest to stderr
  --no-merge                 Evaluate only; skip merge+report (used by watch --spawn)
  --trust-plan-checks        Execute evaluate-checks from remote plan meta (skipped by default for security)
  --refresh-providers        Re-detect installed agent CLIs
  --auto-approve             Pass auto-approve flag to agent CLI
```

**Example Usage:**

```bash
# Local plan file
hence spawn plan.spl --agent claude

# Remote plan (hence.run URL)
hence spawn https://hence.run/p/abc123 --agent claude

# Specific task
hence spawn plan.spl --agent claude --task do-storage

# Debug: inspect prompt before running
hence spawn plan.spl --agent claude --task do-storage --show-prompt

# Cleanup worktree after completion
hence spawn https://hence.run/p/abc123 --agent claude --cleanup
```

**Plan Log Entries Generated:**

These SPL forms are appended to the plan regardless of whether it is local or remote:
- **Local plan:** Appended to the `.spl` file using the plan-file lock write protocol (acquire → recover → [version compute if claim/unclaim] → append → fsync → release). See REQ-005.18.
- **Remote plan:** Appended via `client::append_forms()` with Ed25519 signature. Versioned mutations (claim/unclaim) include `expected_version: N` for CAS validation; unversioned mutations (results) omit it. See REQ-005.17 for CAS protocol and REQ-005.18 for retry semantics.

```lisp
;; Capability declaration (once per session)
(claims agent:ed25519:abc123
  :at "2026-02-17T10:00:00Z"
  :note "Spawn session started"
  (given agent-active ed25519:abc123)
  (given agent-provider ed25519:abc123 claude)
  (given agent-version ed25519:abc123 "1.0.34"))

;; Task claim (agent-scoped, versioned — chain cancellation variant)
;; Agent-short "abc12345" is first 8 chars of Ed25519 fingerprint
(claims agent:ed25519:abc123
  :at "2026-02-17T10:01:00Z"
  :note "Claimed by claude via hence spawn"
  :manifest "context-manifest.json"
  (given claim-v1-storage-by-abc12345)
  (normally r-cl-state-v1-storage-abc12345 claim-v1-storage-by-abc12345 state-claimed-v1-storage-by-abc12345)
  (normally r-cl-chain-v1-storage-abc12345 state-claimed-v1-storage-by-abc12345 claimed-storage))

;; Task completion
(claims agent:ed25519:abc123
  :at "2026-02-17T10:15:00Z"
  :note "Confidence: 1.0 | 5 files changed (+142/-23) | Duration: 14m"
  (given completed-storage))

;; Task failure
(claims agent:ed25519:abc123
  :at "2026-02-17T10:15:00Z"
  :note "Exit code 1 | stderr: 'type-check failed'"
  (given failed-storage "exit code 1"))

;; Needs review (merge conflict or marginal confidence — NOT completed)
(claims agent:ed25519:abc123
  :at "2026-02-17T10:15:00Z"
  :note "Confidence: 0.5 | Exit 0 but no diff | Duration: 3m"
  (given needs-review-storage))
```

**Exit Codes:**

| Code | Meaning |
|------|---------|
| 0 | All tasks completed successfully (or no tasks available) |
| 1 | Agent execution failed (at least one task) |
| 2 | Configuration error (agent not installed, plan unreachable) |
| 130 | Interrupted by SIGINT |

**Implements:** REQ-005.16, REQ-005.17, REQ-005.18, REQ-005.20
**Verified by:** TEST-005.16, TEST-005.17, TEST-005.18, TEST-005.20

---

### CON-005.9: Watch Command Interface

```bash
hence watch <plan> [options]       # <plan> is a file path or hence.run URL

Options:
  --spawn                    Auto-execute ready tasks (requires --agent)
  --agent <provider>         Agent CLI for auto-spawn (e.g., claude, codex, qwen)
  --delay <seconds>          Delay between auto-spawned tasks (default: 5)
  --max-tasks <N>            Maximum tasks to auto-spawn per session
  --cleanup                  Forward --cleanup to auto-spawned tasks
  --pool                     Pre-allocate worktrees for faster provisioning
  --json                     Output state changes as newline-delimited JSON
```

**Example Usage:**

```bash
# Monitor local plan (no execution)
hence watch plan.spl

# Monitor remote plan
hence watch https://hence.run/p/abc123

# Local plan + auto-spawn with Claude
hence watch plan.spl --spawn --agent claude

# Remote plan + auto-spawn
hence watch https://hence.run/p/abc123 --spawn --agent claude

# Fleet: three terminals with different agents (works with local or remote)
hence watch plan.spl --spawn --agent claude
hence watch plan.spl --spawn --agent codex
hence watch plan.spl --spawn --agent qwen

# Bounded: spawn up to 5 tasks then exit
hence watch plan.spl --spawn --agent claude --max-tasks 5

# Auto-spawn with cleanup
hence watch https://hence.run/p/abc123 --spawn --agent claude --cleanup

# JSON output for scripting
hence watch plan.spl --json
```

**Watch Output Format (human):**

```
Watching plan.spl...
  task-models    ready
  task-auth      ready
  task-crud      blocked (depends: task-models)

[10:01:00] task-models → spawning (claude)
[10:14:30] task-models → evaluated (confidence: 1.0, 5 files, +142/-23)
[10:14:32] task-models → merged into hence/plan-{id}
[10:14:32] task-models → completed
[10:14:37] task-auth   → ready
[10:14:37] task-crud   → ready (unblocked by: task-models)
[10:14:37] task-auth   → spawning (claude)
...
```

**Watch Output Format (JSON, newline-delimited):**

```json
{"event":"state_change","task":"task-models","from":"ready","to":"spawning","agent":"claude","at":"2026-02-17T10:01:00Z"}
{"event":"evaluated","task":"task-models","confidence":1.0,"files":5,"at":"2026-02-17T10:14:30Z"}
{"event":"merged","task":"task-models","branch":"hence/models-v1","into":"hence/plan-abc","at":"2026-02-17T10:14:32Z"}
{"event":"state_change","task":"task-models","from":"spawning","to":"completed","at":"2026-02-17T10:14:32Z"}
{"event":"state_change","task":"task-crud","from":"blocked","to":"ready","unblocked_by":"task-models","at":"2026-02-17T10:14:37Z"}
```

**Exit Codes:**

| Code | Meaning |
|------|---------|
| 0 | All auto-spawned tasks completed (or `--max-tasks` reached, or watch-only mode exited) |
| 1 | At least one auto-spawned task failed |
| 2 | Configuration error (plan unreachable, agent not installed) |
| 130 | Interrupted by SIGINT |

**Pre-conditions:**
1. Plan URL or file path is valid and accessible
2. For `--spawn`: agent CLI is installed and `--agent` is provided

**Post-conditions:**
1. Watch-only: no plan mutations (read-only monitoring)
2. Auto-spawn: task claims appended by spawned `hence spawn --no-merge` processes; merge and completion/failure entries appended by the watch process via the merge coordinator
3. Plan connection (WebSocket or file watch) cleanly closed on exit

**Implements:** REQ-005.19
**Verified by:** TEST-005.19

---

### CON-005.10: Merge Coordinator Interface

```typescript
interface MergeCoordinator {
  /// Attempt to merge a completed task's branch into the integration branch
  /// and append the appropriate plan log entry.
  /// Returns the final status after merge attempt.
  mergeAndReport(
    evalResult: EvaluatorResult,
    integrationBranch: string,
    planRef: string,              // Plan file path or hence.run URL
    agent: string,                // Agent identity for claims wrapper
  ): Promise<MergeResult>;

  /// Verify that all dependency branches have been merged into the
  /// integration branch. Called before spawning a dependent task.
  ensureDependenciesMerged(
    dependencies: string[],       // Task IDs
    integrationBranch: string,
  ): Promise<boolean>;
}

interface MergeResult {
  status: "completed" | "failed" | "needs-review";
  merged: boolean;                // Whether the task branch was merged
  conflictFiles?: string[];       // Files with conflicts (if merge failed)
  planLogEntry: string;           // The SPL form appended to the plan log
}

interface MergeLock {
  /// Acquire exclusive lock for merging into the integration branch.
  /// Blocks until lock is available or timeout.
  acquire(timeout_ms: number): Promise<boolean>;
  release(): void;
}
```

**Merge lock:** File-based advisory lock at `../worktrees/{repo-name}/.hence-merge.lock`. Uses OS-level file locking (`flock` on Unix, `LockFileEx` on Windows) so the lock is automatically released if the process crashes.

**Pre-conditions:**
1. Integration branch exists
2. `EvaluatorResult` has been produced by the evaluator
3. Task branch exists and is not currently checked out in any worktree (already detached after agent exits)

**Post-conditions:**
1. If `recommendedStatus` is `"completed"` and merge succeeds: task branch merged into integration branch, `(given completed-{task})` appended to plan log
2. If `recommendedStatus` is `"completed"` but merge conflicts: merge aborted, `(given needs-review-{task})` appended with conflict details
3. If `recommendedStatus` is `"failed"`: no merge attempted, `(given failed-{task})` appended
4. Merge lock released regardless of outcome
5. At most one merge into the integration branch in progress at any time (across all OS processes for this plan)

**Implements:** REQ-005.25
**Verified by:** TEST-005.25

---

## Test Specifications

### TEST-005.1: Provider Registry

**Requirement:** REQ-005.1
**Type:** Unit

#### Scenario 1: Registry Completeness

**Steps:**
1. Load provider registry
2. Assert ≥ 22 provider definitions
3. Assert each has `id`, `name`, `cli`
4. Assert no duplicate IDs

**Expected:** Registry is complete and valid

#### Scenario 2: Provider Lookup

**Steps:**
1. Query registry for provider "claude"
2. Assert returned definition has `cli: "claude"`, `initialPromptFlag: "-p"`
3. Query for non-existent provider "fakecli"
4. Assert returns null/error

**Expected:** Lookup by ID works correctly

---

### TEST-005.2: Agent Detection

**Requirement:** REQ-005.2
**Type:** Integration

#### Scenario 1: Installed Agent Detected

**Preconditions:** `claude` CLI is installed

**Steps:**
1. Run agent detection for "claude"
2. Assert `installed: true`
3. Assert `path` is a valid absolute path
4. Assert `version` is a non-empty string

**Expected:** Installed agent detected with version

#### Scenario 2: Missing Agent

**Steps:**
1. Run agent detection for "nonexistent-cli"
2. Assert `installed: false`
3. Assert no error thrown

**Expected:** Missing agent returns gracefully

#### Scenario 3: Cache Behavior

**Steps:**
1. Run detection (populates cache)
2. Run detection again
3. Assert second run uses cached result (faster, no subprocess)
4. Run detection with `--refresh-providers`
5. Assert cache refreshed (subprocess executed)

**Expected:** Cache works correctly with refresh

---

### TEST-005.3: Container Lifecycle

**Requirement:** REQ-005.3
**Type:** Integration

#### Scenario 1: Normal Lifecycle

**Steps:**
1. Create container with valid config
2. Assert state transitions: `provisioning` → `ready` → `executing` → `evaluating` → `completed`
3. Assert each transition emits an event with timestamp

**Expected:** Full lifecycle completes

#### Scenario 2: Provision Failure

**Steps:**
1. Create container with invalid base ref
2. Assert state transitions to `failed` during provisioning
3. Assert error detail describes the issue
4. Assert no worktree directory remains

**Expected:** Failure handled gracefully

---

### TEST-005.4: Git Worktree Isolation

**Requirement:** REQ-005.4
**Type:** Integration

#### Scenario 1: Integration Branch Creation (First Spawn)

**Preconditions:** Git repository with `main` branch, no prior spawns for this plan

**Steps:**
1. Create container for plan "my-plan", task "do-storage", attempt 1
2. Assert integration branch `hence/plan-my-plan` was created from `main`
3. Assert directory `../worktrees/{repo-name}/my-plan-do-storage-v1/` exists
4. Assert branch `hence/do-storage-v1` exists
5. Assert branch `hence/do-storage-v1` is based on `hence/plan-my-plan` (not `main` directly)
6. Assert Git objects are shared (`.git` is a file, not directory)

**Expected:** Integration branch created, worktree branched from it

#### Scenario 1b: Integration Branch Reuse (Subsequent Spawn)

**Preconditions:** Integration branch `hence/plan-my-plan` already exists with prior merged work

**Steps:**
1. Create container for plan "my-plan", task "do-api", attempt 1
2. Assert integration branch `hence/plan-my-plan` is NOT recreated (idempotent)
3. Assert branch `hence/do-api-v1` is based on current HEAD of `hence/plan-my-plan`
4. Assert worktree contains files from previously merged tasks

**Expected:** Subsequent tasks branch from the integration branch with all prior work visible

#### Scenario 2: Environment File Preservation

**Preconditions:** Repository has `.env` and `.env.local` files

**Steps:**
1. Create worktree
2. Assert `.env` exists in worktree with same content as main repo
3. Assert `.env.local` exists in worktree with same content as main repo

**Expected:** Environment files preserved

#### Scenario 3: Concurrent Worktrees

**Steps:**
1. Create worktree for task A
2. Create worktree for task B
3. Assert both directories exist
4. Assert different branch names
5. Modify a file in worktree A
6. Assert worktree B is unaffected

**Expected:** Worktrees are isolated

#### Scenario 4: Retry Creates Versioned Branch

**Preconditions:** Task "do-storage" was previously attempted (claim-v1, failed)

**Steps:**
1. Plan contains `(given claim-v1-do-storage-by-abc12345)` and `(given failed-do-storage)`
2. Retry spawns task "do-storage" → scanning all `claim-vN-do-storage-by-*` returns max_ver=1
3. New claim is v2 → `(given claim-v2-do-storage-by-abc12345)` → branch `hence/do-storage-v2`
4. Assert worktree created at `../worktrees/{repo-name}/{planId}-do-storage-v2/`
5. Assert branch `hence/do-storage-v1` still exists (previous attempt preserved)
6. Assert `git diff hence/do-storage-v1..hence/do-storage-v2` is available for comparison

**Expected:** Retry uses incremented version, previous attempt preserved

#### Scenario 5: Merge-Back on Success (via Coordinator)

**Preconditions:** Task "do-storage" completed successfully in worktree on branch `hence/do-storage-v1`

**Steps:**
1. Evaluator produces result: confidence ≥ threshold, recommendedStatus "completed"
2. Merge coordinator acquires lock, merges `hence/do-storage-v1` into integration branch `hence/plan-{planId}`
3. Coordinator appends `(given completed-do-storage)` to plan log
4. Assert integration branch HEAD contains the task's changes
5. Assert subsequent worktree (for next task) includes the merged changes

**Expected:** Coordinator merges completed task work into integration branch

#### Scenario 6: No Merge on Failure

**Preconditions:** Task "do-api" failed (exit code 1) in worktree on branch `hence/do-api-v1`

**Steps:**
1. Evaluator produces result: confidence 0.0, recommendedStatus "failed"
2. Coordinator skips merge, appends `(given failed-do-api)` to plan log
3. Assert integration branch `hence/plan-{planId}` is NOT modified
4. Assert branch `hence/do-api-v1` is preserved (not deleted)
5. Assert subsequent worktree does NOT contain the failed task's changes

**Expected:** Failed task does not pollute integration branch

#### Scenario 7: Merge Conflict Handling (via Coordinator)

**Preconditions:** Two parallel tasks both modify `src/config.rs`, task A completes and coordinator merges first

**Steps:**
1. Task B completes, evaluator recommends "completed"
2. Coordinator acquires lock, attempts `git merge --no-ff` into integration branch
3. Merge conflicts with task A's changes in `src/config.rs`
4. Coordinator runs `git merge --abort`, sets status to `needs-review`
5. Assert task B's branch is preserved for manual resolution
6. Assert plan log contains `(given needs-review-{task})` with `:note` listing conflict files

**Expected:** Merge conflicts trigger review instead of silent data loss

---

### TEST-005.5: Worktree Pool

**Requirement:** REQ-005.5
**Type:** Integration

#### Scenario 1: Pool Pre-Allocation (Watch-Owned)

**Preconditions:** `hence watch --spawn --agent claude --pool` is running

**Steps:**
1. Watch starts and enables pool mode
2. Watch spawns task A → worktree created (cold — no reserve yet)
3. After task A completes, **watch** (not spawn) pre-allocates a reserve worktree in background
4. Watch spawns task B → reserve worktree claimed by spawn
5. Assert task B worktree setup ≤ 500ms (from reserve, not fresh creation)
6. Assert reserve worktree was branched from current integration branch HEAD

**Expected:** Watch-owned pool provides pre-allocated worktrees to spawn subprocesses

#### Scenario 2: Pool Cleanup on Watch Exit

**Steps:**
1. Watch is running with `--pool`, has pre-allocated 1 reserve worktree
2. No tasks are ready — reserve is idle
3. Watch exits (SIGINT or `--max-tasks` reached)
4. Assert reserve worktree directory is removed
5. Assert reserve branch is deleted

**Expected:** Watch cleans up unused reserve worktrees on exit

#### Scenario 3: Pool Not Used by Standalone Spawn

**Steps:**
1. Run `hence spawn plan.spl --agent claude` (standalone, no watch)
2. Assert no reserve worktree is pre-allocated after task completes
3. Assert no pool state file is created

**Expected:** Standalone spawn does not use the pool (it runs once and exits)

---

### TEST-005.6: PTY Management

**Requirement:** REQ-005.6
**Type:** Integration

#### Scenario 1: Agent Spawn

**Steps:**
1. Spawn `echo "hello"` via PTY in worktree
2. Assert output contains "hello"
3. Assert exit code is 0

**Expected:** PTY captures output and exit code

#### Scenario 2: SIGINT Handling (Standalone Spawn)

**Steps:**
1. Spawn long-running process via PTY (standalone `hence spawn`, not via watch)
2. Send SIGINT to spawn process
3. Assert PTY child process is killed
4. Assert cleanup runs

**Expected:** Signal propagation works for standalone spawn

#### Scenario 3: SIGINT Isolation (Watch-Spawned)

**Steps:**
1. Watch spawns `hence spawn --no-merge` in a separate process group
2. Send SIGINT to the terminal (watch's process group)
3. Assert spawn subprocess does NOT receive SIGINT
4. Assert spawn continues executing until natural exit
5. Assert watch waits for spawn to finish, then exits

**Expected:** Process group isolation prevents signal interference between watch and spawn

---

### TEST-005.7: Initial Prompt Delivery

**Requirement:** REQ-005.7
**Type:** Integration

#### Scenario 1: CLI Flag Injection

**Steps:**
1. Configure provider with `initialPromptFlag: "-p"`
2. Spawn agent with prompt "implement authentication"
3. Assert agent receives prompt as `cli -p "implement authentication"`

**Expected:** Prompt delivered via CLI flag

#### Scenario 2: Keystroke Injection

**Steps:**
1. Configure provider with `useKeystrokeInjection: true`
2. Spawn agent (interactive `cat` as proxy)
3. Assert prompt typed after delay
4. Assert Enter key sent after prompt

**Expected:** Prompt delivered via keystroke

---

### TEST-005.8: Lifecycle Scripts

**Requirement:** REQ-005.8
**Type:** Integration

#### Scenario 1: Full Lifecycle

**Given:** `.hence.json`:
```json
{
  "setup": "echo 'setup' > /tmp/hence-test-setup",
  "run": "sleep 60",
  "teardown": "echo 'teardown' > /tmp/hence-test-teardown"
}
```

**Steps:**
1. Provision container
2. Assert setup ran (file exists)
3. Execute (mock) agent
4. Assert run process is active (PID tracked)
5. Agent exits
6. Assert teardown ran (file exists)
7. Assert run process is killed

**Expected:** All phases execute in order

#### Scenario 2: No Config File

**Steps:**
1. Provision container without `.hence.json`
2. Assert no error
3. Assert lifecycle phases skipped silently

**Expected:** Graceful skip

#### Scenario 3: Package Manager Detection

**Given:** Worktree with `pnpm-lock.yaml`

**Steps:**
1. Provision container
2. Assert detected package manager is "pnpm"

**Expected:** Correct detection

---

### TEST-005.9: Environment Variables

**Requirement:** REQ-005.9
**Type:** Integration

#### Scenario: Variable Injection

**Steps:**
1. Spawn agent with task "do-storage" on plan "abc123"
2. Assert `$HENCE_TASK_ID` equals "do-storage"
3. Assert `$HENCE_TASK_NAME` equals "do-storage"
4. Assert `$HENCE_PLAN_REF` contains plan file path (local) or redacted URL (remote — token replaced with `***`)
5. Assert `$HENCE_WORKTREE_PATH` is the worktree directory
6. Assert `$HENCE_AGENT_ID` matches Ed25519 fingerprint
7. Assert `$PATH` is not overwritten

**Expected:** All variables injected correctly

---

### TEST-005.10: AFS Namespace

**Requirement:** REQ-005.10
**Type:** Unit, Integration

#### Scenario 1: Mount Discovery

**Steps:**
1. Create AFS with all resolvers mounted
2. Call `afs.mounts()`
3. Assert 8 mount points returned (5 context: meta, memory, pad, history, human + 3 tool: git, lifecycle, provider)
4. Assert each has `mountPoint`, `source`, `operations`

**Expected:** All mounts discoverable

#### Scenario 2: History Read

**Steps:**
1. Seed plan log with 5 entries
2. Call `afs.read("/context/history/3")`
3. Assert returns log entry #3 content

**Expected:** History resolver works

#### Scenario 3: Pad Read

**Steps:**
1. Create file `src/main.ts` in worktree
2. Call `afs.read("/context/pad/{taskId}/src/main.ts")`
3. Assert returns file content

**Expected:** Filesystem resolver works

#### Scenario 4: Memory Read

**Steps:**
1. Insert memory entry (type: fact, key: "orm", content: "uses drizzle")
2. Call `afs.read("/context/memory/{agentId}/fact/orm")`
3. Assert returns "uses drizzle"

**Expected:** Memory resolver works

---

### TEST-005.11: Agent Memory

**Requirement:** REQ-005.11
**Type:** Unit

#### Scenario 1: Upsert and Query

**Steps:**
1. Upsert memory entry (fact, "orm", "uses drizzle", confidence: 0.9)
2. Query by type "fact" for agent
3. Assert entry returned
4. Upsert same key with different content
5. Query again → assert content updated (not duplicated)

**Expected:** Upsert creates or updates

#### Scenario 2: Eviction

**Steps:**
1. Insert 100 entries with varying confidence
2. Call evict(agent, 10)
3. Assert 10 lowest-confidence entries removed
4. Assert remaining 90 entries are the highest-confidence ones

**Expected:** Eviction targets lowest-value entries

#### Scenario 3: Query Ordering

**Steps:**
1. Insert entries with different timestamps and confidence
2. Query with `orderBy: "recency"` → assert newest first
3. Query with `orderBy: "confidence"` → assert highest first

**Expected:** Query ordering works

---

### TEST-005.12: Human Context Extraction

**Requirement:** REQ-005.12
**Type:** Integration

#### Scenario: Extract Human Notes

**Given:** Plan log with entries:
- seq 1: `(given task-auth)` (no note)
- seq 2: `(given blocked-auth)` with `:note "waiting for API spec from backend"`
- seq 3: `(given completed-models)` (no note)

**Steps:**
1. Call `afs.list("/context/human/")`
2. Assert 1 entry returned (seq 2)
3. Call `afs.read("/context/human/2")`
4. Assert contains "waiting for API spec from backend"
5. Assert tagged with agent fingerprint and timestamp

**Expected:** Only annotated entries extracted

---

### TEST-005.13: Context Constructor

**Requirement:** REQ-005.13
**Type:** Integration

#### Scenario 1: Basic Assembly

**Steps:**
1. Set up AFS with: plan log (5 entries), memory (3 facts), human context (1 note), worktree with CLAUDE.md
2. Run Constructor with token budget 8000
3. Assert prompt contains task description
4. Assert prompt contains relevant memory entries
5. Assert prompt contains human annotation
6. Assert prompt contains CLAUDE.md content
7. Assert manifest records all selected items with token costs

**Expected:** Prompt assembled from multiple sources

#### Scenario 2: Token Budget Enforcement

**Steps:**
1. Set up AFS with large context (20,000 tokens of source material)
2. Run Constructor with token budget 4000
3. Assert prompt token count ≤ 4000
4. Assert manifest shows excluded items with reason "token budget exceeded"
5. Assert highest-priority items were kept

**Expected:** Budget enforced with priority-based truncation

---

### TEST-005.14: Context Updater

**Requirement:** REQ-005.14
**Type:** Integration

#### Scenario: Relevant Event Streaming

**Steps:**
1. Start Updater for task "do-storage" with dependency on "do-models"
2. Broadcast log entry: `(given completed-models)` (relevant — dependency completed)
3. Broadcast log entry: `(given claimed-auth)` (irrelevant — different task)
4. Assert file `.hence/context-updates/{seq1}.md` exists
5. Assert no file for the irrelevant entry

**Expected:** Only relevant events written

---

### TEST-005.15: Context Evaluator

**Requirement:** REQ-005.15
**Type:** Integration

#### Scenario 1: Successful Completion

**Preconditions:** Agent exited with code 0, worktree has 3 modified files

**Steps:**
1. Run Evaluator
2. Assert confidence is 1.0 (exit 0 + non-empty diff)
3. Assert status is "completed"
4. Assert diff summary shows 3 files changed
5. Assert at least 1 fact memory entry created (file paths)
6. Assert 1 episodic memory entry created (task summary)

**Expected:** High confidence, learnings extracted

#### Scenario 2: Exit Zero, No Diff

**Preconditions:** Agent exited with code 0, no files changed

**Steps:**
1. Run Evaluator
2. Assert confidence is 0.5
3. Assert recommendedStatus is "needs-review"
4. Assert evaluator does NOT append any plan log entries (deferred to coordinator)
5. Assert evaluator does NOT merge (deferred to coordinator)

**Expected:** Evaluator recommends review; merge/reporting deferred to coordinator

#### Scenario 3: Non-Zero Exit

**Preconditions:** Agent exited with code 1

**Steps:**
1. Run Evaluator
2. Assert confidence is 0.0
3. Assert recommendedStatus is "failed"
4. Assert reason contains "exit code 1"
5. Assert evaluator does NOT merge or append plan log entries

**Expected:** Evaluator reports failure recommendation; merge/reporting deferred to coordinator

#### Scenario 4: Evaluator Does Not Merge

**Preconditions:** Agent exited with code 0, worktree has 3 modified files

**Steps:**
1. Run Evaluator
2. Assert result contains `taskBranch` (e.g., "hence/do-storage-v1")
3. Assert integration branch is NOT modified by the evaluator
4. Assert no plan log entries appended by the evaluator
5. Assert learnings written to agent memory (local, no contention)

**Expected:** Evaluator is purely analytical — no side effects on integration branch or plan log

---

### TEST-005.25: Merge Coordinator

**Requirement:** REQ-005.25
**Type:** Integration

#### Scenario 1: Successful Merge and Report

**Preconditions:** Evaluator produced result with recommendedStatus "completed", confidence 1.0

**Steps:**
1. Coordinator acquires merge lock
2. Coordinator merges task branch into integration branch (`git merge --no-ff`)
3. Assert merge succeeds (no conflicts)
4. Assert `(given completed-{task})` appended to plan log with `:note` containing diff summary
5. Assert lock released

**Expected:** Completed task merged and reported

#### Scenario 2: Merge Conflict → Needs Review

**Preconditions:** Evaluator recommended "completed", but integration branch diverged (parallel task merged first)

**Steps:**
1. Coordinator acquires lock, attempts merge
2. Merge conflicts → coordinator runs `git merge --abort`
3. Assert integration branch is unchanged (no partial merge)
4. Assert `(given needs-review-{task})` appended with conflict file list in `:note`
5. Assert task branch preserved for manual resolution
6. Assert lock released

**Expected:** Conflict handled safely, task not marked completed

#### Scenario 3: Failed Task — No Merge

**Preconditions:** Evaluator produced result with recommendedStatus "failed"

**Steps:**
1. Coordinator receives failed result
2. Assert no merge attempted (no lock acquired for merge)
3. Assert `(given failed-{task})` appended to plan log
4. Assert integration branch unchanged

**Expected:** Failed tasks skip merge entirely

#### Scenario 4: Cross-Process Lock Serialization

**Preconditions:** Two watch instances (process A and process B) both have completed tasks to merge

**Steps:**
1. Process A acquires merge lock, begins merging task X
2. Process B attempts to acquire lock → blocks
3. Process A completes merge, releases lock
4. Process B acquires lock, merges task Y
5. Assert both merges succeed sequentially
6. Assert integration branch contains work from both tasks

**Expected:** File lock serializes concurrent merge attempts

#### Scenario 5: Dependency Gating

**Preconditions:** Task B depends on task A. Task A completed but not yet merged.

**Steps:**
1. Watch attempts to spawn task B
2. Coordinator calls `ensureDependenciesMerged(["task-A"])` → returns false
3. Coordinator merges task A first
4. Coordinator re-checks → returns true
5. Task B's worktree is created, branching from integration branch (which now includes A)

**Expected:** Dependent task not spawned until dependencies are merged

---

### TEST-005.16: Task Selection

**Requirement:** REQ-005.16
**Type:** Integration

#### Scenario 1: Auto-Selection

**Given:** Plan with:
- task-models: ready (not claimed)
- task-auth: ready (not claimed)
- task-crud: not ready (depends on models)

**Steps:**
1. Run task selection
2. Assert candidates include task-models and task-auth
3. Assert task-crud NOT in candidates

**Expected:** Only ready, unclaimed tasks selected

#### Scenario 2: Agent Filtering

**Given:** Plan with assignment rules preferring security agent for auth

**Steps:**
1. Run selection with `--agent coder`
2. Assert task-auth not in candidates (assigned to security)
3. Assert task-models in candidates

**Expected:** Agent filter applied

#### Scenario 3: No Ready Tasks

**Given:** All tasks claimed or blocked

**Steps:**
1. Run `hence spawn plan.spl --agent claude`
2. Assert exit code 0
3. Assert message "No ready tasks"

**Expected:** Graceful exit (use `hence watch` for continuous monitoring)

---

### TEST-005.17: Task Claiming

**Requirement:** REQ-005.17
**Type:** Integration

#### Scenario 1: Successful Claim

**Steps:**
1. Select task "models", agent fingerprint short = "abc12345"
2. Append agent-scoped claim `(given claim-v1-models-by-abc12345)` with chain cancellation rules
3. Re-load plan, run Spindle
4. Assert Spindle derives `claimed-models` (via chain: claim-v1-by-abc12345 → state-claimed-v1-by-abc12345 → claimed)
5. Assert claim-to-execution latency ≤ 1 second

**Expected:** Claim succeeds, version is v1, scoped to agent abc12345

#### Scenario 2: Race Condition — First-In-Log Winner (Local Plan)

**Preconditions:** Plan is a local `.spl` file.

**Steps:**
1. Agent A (short: "aaaa1111") selects task "models"
2. Agent B (short: "bbbb2222") selects task "models" (concurrent)
3. Agent A acquires plan-file lock, reads plan (no existing versions), computes N=1, appends `(given claim-v1-models-by-aaaa1111)`, releases lock. A's entry is at log position P1.
4. Agent B acquires plan-file lock, reads plan (sees A's v1), computes N=2, appends `(given claim-v2-models-by-bbbb2222)`, releases lock. B's entry is at log position P2, where P2 > P1.
5. Assert versions are unique: A got v1, B got v2 (Lamport clock serialized by lock)
6. Agent A re-loads plan, scans for active claims on "models" → A's claim at P1 is earliest → A wins. A creates branch `hence/models-v1`.
7. Agent B re-loads plan, scans for active claims on "models" → finds A's claim at P1 (earlier) → B is the loser.
8. Agent B retracts **its own** claim: `(given unclaim-v3-models-by-bbbb2222)` with superiority over `r-cl-state-v2-models-bbbb2222`
9. Assert A's claim chain is intact: `claimed-models` still derived from A's chain
10. Assert B's claim chain is defeated: `state-claimed-v2-models-by-bbbb2222` is cancelled
11. Agent B selects next task

**Expected:** Lock-serialized Lamport clock assigns unique versions (v1, v2). First-in-log wins. B's retraction defeats only B's own claim. A proceeds to execution without interference. No double-execution. No branch name collision.

#### Scenario 3: Race Condition — Both Agents Verify Independently

**Steps:**
1. Agent A and B both append claims for task "models" near-simultaneously (local: serialized by lock; remote: serialized by backend)
2. Assert each agent receives a unique version number from the Lamport clock (no duplicate N values)
3. Both re-load the plan independently
4. Assert both agents reach the **same** winner determination (the agent whose claim appears first in the log)
5. Assert the loser retracts within the claim-to-execution window (≤ 1 second)
6. Assert only one agent creates a worktree and begins execution
7. Assert no branch name collision (unique versions → unique branch names)

**Expected:** Lamport clock guarantees unique versions. Deterministic winner rule produces consistent results across agents — exactly one proceeds, no branch collision

#### Scenario 4: Remote CAS Conflict and Re-Sign Retry

**Preconditions:** Plan is a remote hence.run URL. Two agents (A and B) are on separate machines.

**Steps:**
1. Agent A fetches log (empty), computes N=1, constructs `(given claim-v1-models-by-aaaa1111)`, signs the SPL forms, submits via `append_forms()` with `expected_version: 1`
2. Agent B fetches log (empty, before A's append is visible), computes N=1, constructs `(given claim-v1-models-by-bbbb2222)`, signs, submits with `expected_version: 1`
3. Backend accepts A's append (N=1 is correct). A receives success.
4. Backend rejects B's append: `{ "error": "version_conflict", "current_max": 1 }`
5. Agent B recomputes N = 1 + 1 = 2, constructs `(given claim-v2-models-by-bbbb2222)` with new chain cancellation rules, **re-signs** the updated SPL forms, resubmits with `expected_version: 2`
6. Backend accepts B's append (N=2 is correct). B receives success.
7. Both agents run winner verification (first-in-log): A's claim at sequence S1 is earlier than B's at S2 → A wins
8. B retracts its own claim

**Expected:** CAS rejects stale version. Agent re-computes N from `current_max`, re-constructs SPL with new N, re-signs, and successfully retries. No version collision in the log. Winner rule proceeds normally after CAS resolution.

#### Scenario 5: Remote Missing expected_version Rejection

**Preconditions:** Plan is a remote hence.run URL.

**Steps:**
1. Agent constructs a claim entry `(given claim-v1-models-by-aaaa1111)` (versioned literal)
2. Agent submits via `append_forms()` **without** `expected_version` field
3. Assert backend rejects with `{ "error": "missing_expected_version" }` (HTTP 400)
4. Agent corrects the request: resubmits with `expected_version: 1`
5. Assert backend accepts the entry

**Expected:** Backend enforces CAS for versioned forms. Non-compliant clients cannot bypass version validation.

#### Scenario 6: CAS Retry Exhaustion — Claim Abandoned

**Preconditions:** Plan is a remote hence.run URL. High contention — three other agents are rapidly claiming tasks.

**Steps:**
1. Agent fetches log, computes N=1, signs, submits with `expected_version: 1` (attempt 1 of 3)
2. Backend rejects: `{ "error": "version_conflict", "current_max": 1 }` (another agent claimed v1)
3. Agent recomputes N=2, re-signs, resubmits after 100ms backoff (attempt 2 of 3)
4. Backend rejects: `{ "error": "version_conflict", "current_max": 2 }` (another agent claimed v2)
5. Agent recomputes N=3, re-signs, resubmits after 200ms backoff (attempt 3 of 3)
6. Backend rejects: `{ "error": "version_conflict", "current_max": 3 }` (another agent claimed v3)
7. Agent has exhausted all 3 attempts (1 initial + 2 retries)
8. Assert agent abandons the claim for this task (does not retry further)
9. Assert agent selects the next ready task from the plan

**Expected:** After 3 total failed attempts, the agent gives up on claiming this task and moves on. No livelock or infinite retry loop.

#### Scenario 7: Claim Append — Lock Crash Recovery with Truncation

**Preconditions:** Plan is a local `.spl` file with one valid entry. Two agents (A and B) are selecting tasks concurrently.

**Steps:**
1. Agent A acquires the plan-file lock to append `(given claim-v1-models-by-aaaa1111)`
2. Agent A crashes (simulated via SIGKILL) mid-write, leaving a partial S-expression at the end of the file
3. Assert the plan-file lock is available (OS advisory lock auto-released on process exit)
4. Agent B acquires the plan-file lock for its claim
5. Agent B's recovery step detects a trailing partial S-expression (parse error on the last form only)
6. Agent B truncates the file to the last complete form boundary (removing A's partial write)
7. Agent B reads the recovered file, computes version via Lamport clock, appends its claim, fsyncs, releases lock
8. Assert the plan file is valid SPL (parseable by `parse_spl`)
9. Assert all previously completed entries are intact (only A's partial write was lost)
10. Agent B proceeds with winner verification as normal

**Expected:** Advisory lock is released on crash. Truncation recovery removes A's partial write without corrupting earlier entries. B's claim append succeeds. At most one entry (A's incomplete write) is lost.

---

### TEST-005.18: Result Reporting

**Requirement:** REQ-005.18
**Type:** Integration

#### Scenario 1: Completion Report

**Steps:**
1. Evaluator produces: status "completed", confidence 1.0, 5 files changed
2. Report appended to plan (file or remote log)
3. Assert entry contains `(given completed-{task})`
4. Assert `:note` contains "5 files changed"
5. Assert entry is signed (remote plans) or unsigned (local plans)

**Expected:** Completion reported with details

#### Scenario 2: Network Failure Retry (Remote Plans)

**Preconditions:** Plan is a remote hence.run URL

**Steps:**
1. Simulate network failure on first append attempt
2. Assert retry after backoff
3. Assert success on second attempt
4. Assert result not duplicated in log

**Expected:** Retry with deduplication

#### Scenario 3: Local Plan Append

**Preconditions:** Plan is a local `.spl` file

**Steps:**
1. Evaluator produces: status "completed", confidence 1.0
2. Report appended to local plan file via plan-file lock write protocol (base protocol — no version computation)
3. Assert file contains the new `(given completed-{task})` entry
4. Assert file is valid SPL after append

**Expected:** Local file updated correctly

#### Scenario 4: Concurrent Local Result Appends (Lock-Serialized)

**Preconditions:** Plan is a local `.spl` file. Two watch processes (A and B) are running concurrently. Both are appending unversioned result entries.

**Steps:**
1. Process A and Process B both attempt to append result entries (`completed-{task}`) to the same `.spl` file simultaneously
2. Assert `{plan-path}.lock` (e.g., `plan.spl.lock`) is acquired by the first writer
3. Assert the first writer runs the base protocol: recover → append → fsync → release (no version computation — result entries are unversioned)
4. Assert the second writer blocks until the lock is released, then acquires the lock, runs recover → append → fsync → release
5. Assert both entries are written to the file sequentially (not interleaved)
6. Assert the file is valid SPL after both appends (parseable by `parse_spl`)

**Expected:** Lock serializes concurrent result appends. No version computation for unversioned entries.

#### Scenario 5: Lock Released on Crash — Truncation Recovery

**Preconditions:** Plan is a local `.spl` file with at least one valid entry.

**Steps:**
1. Process A acquires plan-file lock and begins writing a result entry
2. Process A crashes (simulated via SIGKILL) mid-write, leaving a partial S-expression
3. Process B attempts to acquire the lock
4. Assert lock is available (OS advisory lock auto-released on process exit)
5. Process B acquires the lock and runs the recovery step: parse the file, detect trailing partial form, truncate to last complete form boundary
6. Assert all previously complete entries are intact after truncation
7. Process B appends its result entry (unversioned — no Lamport clock computation), fsyncs, releases lock
8. Assert the file is valid SPL after B's append

**Expected:** Advisory lock does not become stuck after process crash. Truncation recovery removes partial writes without corrupting earlier entries. At most one entry (from the crashed process) is lost.

---

### TEST-005.19: Watch Command

**Requirement:** REQ-005.19
**Type:** Integration

#### Scenario 1: Watch-Only Mode

**Given:** Plan with 3 tasks (A ready, B ready, C blocked)

**Steps:**
1. Run `hence watch plan.spl`
2. Assert initial state displayed (A ready, B ready, C blocked)
3. Externally complete task A (append `(given completed-A)` to plan file)
4. Assert watch detects change and displays "task-C → ready (unblocked by: task-A)"
5. Send SIGINT → assert clean exit

**Expected:** Watch displays live state changes without executing anything

#### Scenario 2: Auto-Spawn Multi-Task

**Given:** Plan with 3 sequential tasks (A → B → C)

**Steps:**
1. Run `hence watch plan.spl --spawn --agent claude --delay 1`
2. Watch detects task A is ready → spawns `hence spawn ... --task A`
3. Spawn completes task A → watch waits 1 second
4. Watch detects task B is now ready → spawns task B
5. Spawn completes task B → watch waits 1 second
6. Watch detects task C is now ready → spawns task C
7. No more tasks → watch continues monitoring

**Expected:** All three tasks executed sequentially via auto-spawn

#### Scenario 3: SIGINT During Auto-Spawn

**Steps:**
1. Run `hence watch plan.spl --spawn --agent claude`
2. Watch is auto-spawning task A (spawn runs in separate process group, agent is executing)
3. Send SIGINT to watch's terminal
4. Assert watch sets "draining" flag
5. Assert spawn subprocess does NOT receive SIGINT (separate process group)
6. Assert spawn finishes current task naturally, writes eval-result
7. Assert watch reads eval-result, runs merge coordinator, reports result for task A
8. Assert watch exits (does not spawn next task)

**Expected:** Graceful shutdown — current task completes without signal interference

#### Scenario 4: SIGINT During Idle

**Steps:**
1. Run `hence watch plan.spl --spawn --agent claude`
2. No tasks are ready — watch is idle, monitoring
3. Send SIGINT
4. Assert watch exits immediately

**Expected:** Immediate exit when not executing

#### Scenario 5: Max Tasks Limit

**Steps:**
1. Run `hence watch plan.spl --spawn --agent claude --max-tasks 2`
2. Watch auto-spawns tasks A and B
3. Assert watch exits after task B (even if task C is ready)

**Expected:** Task limit enforced

#### Scenario 6: JSON Output

**Steps:**
1. Run `hence watch plan.spl --json`
2. Assert output is newline-delimited JSON
3. Assert each line is valid JSON with `event`, `task`, `at` fields
4. Trigger a state change
5. Assert new JSON line emitted

**Expected:** Machine-readable output for scripting

---

### TEST-005.20: Capability Declaration

**Requirement:** REQ-005.20
**Type:** Integration

#### Scenario: Session Start Declaration

**Steps:**
1. Start spawn session with claude provider
2. Assert plan log contains:
   - `(given agent-active {fingerprint})`
   - `(given agent-provider {fingerprint} claude)`
   - `(given agent-version {fingerprint} "1.0.34")`
3. Run second spawn for same plan (via `watch --spawn` or manual)
4. Assert declarations NOT repeated

**Expected:** One declaration per session

---

### TEST-005.21: Memory-Informed Assignment

**Requirement:** REQ-005.21
**Type:** Integration

#### Scenario: Experience-Based Preference

**Given:**
- Agent A has memory entry: fact "drizzle-orm" (confidence 0.9)
- Agent B has no relevant memory
- Plan has `prefer` rule matching agents with ORM knowledge to database tasks

**Steps:**
1. Agent A declares capabilities (includes `agent-memory-knows` for "drizzle-orm")
2. Spindle evaluates assignment rules
3. Assert task-database is preferred for Agent A (via memory-derived fact)

**Expected:** Memory influences assignment

---

### TEST-005.22: Context Manifest

**Requirement:** REQ-005.22
**Type:** Unit

#### Scenario: Manifest Persistence

**Steps:**
1. Run Context Constructor
2. Assert `.hence/context-manifest.json` exists in worktree
3. Parse JSON → assert valid schema
4. Assert `selected` array has entries with `source`, `tokens`, `priority`
5. Assert `excluded` array has entries with `reason`
6. Assert `tokenUsed ≤ tokenBudget`

**Expected:** Manifest is complete and valid

---

### TEST-005.23: Plan Metadata Context

**Requirement:** REQ-005.24
**Type:** Unit, Integration

#### Scenario 1: Read Task Metadata

**Given:** Plan with:
```lisp
(given task-auth)
(meta task-auth
  (description "Implement JWT authentication")
  (context-files ("src/auth.rs" "src/middleware.rs"))
  (token-budget "12000")
  (provider "claude"))
```

**Steps:**
1. Parse plan and extract theory
2. Call `theory.get_meta("task-auth")`
3. Assert description is "Implement JWT authentication"
4. Assert context-files is ["src/auth.rs", "src/middleware.rs"]
5. Assert token-budget is "12000"
6. Assert provider is "claude"

**Expected:** All metadata keys extracted correctly

#### Scenario 2: Missing Metadata

**Given:** Plan with `(given task-api)` but no `(meta task-api ...)`

**Steps:**
1. Parse plan and extract theory
2. Call `theory.get_meta("task-api")`
3. Assert returns None
4. Run Context Constructor for task-api
5. Assert Constructor falls back to other context layers without error

**Expected:** Missing metadata handled gracefully

#### Scenario 3: Plan Meta in Prompt Assembly

**Given:** Plan with task metadata including description and context-files

**Steps:**
1. Run Context Constructor with plan meta
2. Assert prompt starts with task description from meta
3. Assert files listed in `context-files` are read from worktree and included
4. Assert token budget uses meta's `token-budget` (not default)
5. Assert manifest records plan meta entries with source `/context/meta/{taskId}/`

**Expected:** Plan meta is primary context source

#### Scenario 4: Evaluate Checks from Plan Meta

**Given:** Plan with:
```lisp
(meta task-auth
  (evaluate-checks ("cargo test" "cargo clippy"))
  (evaluate-threshold "0.8"))
```

**Steps:**
1. Run Evaluator for task-auth
2. Assert `cargo test` and `cargo clippy` are executed as quality gates
3. Assert threshold is 0.8 (from meta, not default)
4. Assert results match expected check-weighted confidence formula

**Expected:** Evaluate config read from plan meta

#### Scenario 5: AFS Meta Resolver

**Steps:**
1. Mount meta resolver with parsed theory
2. Call `afs.list("/context/meta/auth/")`
3. Assert returns keys: description, context-files, token-budget, provider
4. Call `afs.read("/context/meta/auth/description")`
5. Assert returns "Implement JWT authentication"

**Expected:** Meta resolver provides AFS access to plan metadata

---

## Implementation Plan

### Phase 1: Foundation

1. [ ] Provider registry data structure and 22+ definitions
2. [ ] Agent detection (PATH lookup, version parsing, caching)
3. [ ] `hence spawn` command skeleton (arg parsing, plan loading, task selection)
4. [ ] Integration branch management (create `hence/plan-{id}` from base ref, idempotent ensure)
5. [ ] Git worktree creation from integration branch (versioned branches, cleanup)

### Phase 2: Container

6. [ ] Container lifecycle state machine (provision → execute → evaluate → teardown)
7. [ ] PTY management (subprocess spawn, output streaming, signal handling)
8. [ ] Prompt delivery (CLI flag + keystroke injection)
9. [ ] Lifecycle scripts (`.hence.json` parsing, setup/run/teardown phases)
10. [ ] Environment variable injection

### Phase 3: Context

11. [ ] AFS namespace router and resolver interface
12. [ ] **Plan Meta resolver** (`theory.get_meta()` → AFS `/context/meta/`)
13. [ ] Memory persistence (SQLite database, schema, CRUD)
14. [ ] Memory resolver (SQLite → AFS)
15. [ ] Pad resolver (worktree filesystem → AFS)
16. [ ] History resolver (plan log → AFS)
17. [ ] Human context resolver (plan log filter → AFS)
18. [ ] Context Constructor (4-layer priority: meta → memory → repo → events, token budgeting, manifest)

### Phase 4: Evaluation, Merge Coordinator, and Watch

19. [ ] Context Evaluator (git diff, confidence scoring, plan-meta evaluate checks, learning extraction — no merge, no plan log append)
20. [ ] Merge Coordinator (sequential merge into integration branch, file lock, conflict detection, plan log append)
21. [ ] Result reporting (plan log entry generation, retry for remote plans)
22. [ ] Context Updater (WebSocket monitoring, relevance filtering, file writing)
23. [ ] `hence watch` command (plan monitoring, state display, WebSocket/file-watch connection)
24. [ ] Watch `--spawn` auto-execution mode (invoke spawn per ready task, graceful shutdown)
25. [ ] Capability declaration (session start, memory-derived facts)

### Phase 5: Optimization

26. [ ] Worktree pool pre-allocation (for `watch --spawn --pool`)
27. [ ] Memory-informed Spindle assignment
28. [ ] `--show-prompt` and `--show-manifest` debug flags
29. [ ] End-to-end integration tests

---

## Traceability

```
REQ-005.1  → TEST-005.1  → CON-005.1
REQ-005.2  → TEST-005.2  → CON-005.1
REQ-005.3  → TEST-005.3  → CON-005.2
REQ-005.4  → TEST-005.4  → CON-005.2  → ADR-005.1
REQ-005.5  → TEST-005.5  → CON-005.2
REQ-005.6  → TEST-005.6  → CON-005.3
REQ-005.7  → TEST-005.7  → CON-005.3  → ADR-005.4
REQ-005.8  → TEST-005.8  → CON-005.4
REQ-005.9  → TEST-005.9  → CON-005.3
REQ-005.10 → TEST-005.10 → CON-005.5  → ADR-005.2
REQ-005.11 → TEST-005.11 → CON-005.6  → ADR-005.3
REQ-005.12 → TEST-005.12 → CON-005.5
REQ-005.13 → TEST-005.13 → CON-005.7
REQ-005.14 → TEST-005.14 → CON-005.7
REQ-005.15 → TEST-005.15 → CON-005.7
REQ-005.16 → TEST-005.16 → CON-005.8
REQ-005.17 → TEST-005.17 → CON-005.8
REQ-005.18 → TEST-005.18 → CON-005.8
REQ-005.19 → TEST-005.19 → CON-005.9
REQ-005.20 → TEST-005.20 → CON-005.8
REQ-005.21 → TEST-005.21 → CON-005.6
REQ-005.22 → TEST-005.22 → CON-005.7
REQ-005.23 → TEST-005.3  → TEST-005.4
REQ-005.24 → TEST-005.23 → CON-005.7
REQ-005.25 → TEST-005.25 → CON-005.10 → ADR-005.1

NFR-005.1 → OBS-005.1
NFR-005.2 → OBS-005.2
NFR-005.3 → TEST-005.15 → OBS-005.3
NFR-005.4 → OBS-005.4
NFR-005.5 → OBS-005.5
NFR-005.6 → OBS-005.6
NFR-005.7 → ADR-005.1
NFR-005.8 → TEST-005.25 → OBS-005.8
```

---

## Resolved Design Decisions

The following questions were raised during specification and have been resolved.

### RD-1: PTY Implementation (Resolved)

**Question:** What PTY library should spawn use for agent process management?

**Decision:** Use the [`portable-pty`](https://crates.io/crates/portable-pty) crate (from the wezterm project).

**Rationale:** The project is Rust. `portable-pty` provides cross-platform PTY support (macOS, Linux, Windows) with a synchronous API matching hence's existing architecture (`ureq` for HTTP, no async runtime). It is battle-tested — it powers the wezterm terminal emulator. It exposes `MasterPty::take_writer()` returning `Box<dyn Write>`, making keystroke injection trivial.

Alternative considered: `pty-process` — lighter-weight but Unix-only and requires `tokio`. Since hence is synchronous, `portable-pty` is the better fit.

**Implementation:**

```toml
# Cargo.toml
portable-pty = "0.8"
```

---

### RD-2: Token Estimation (Resolved)

**Question:** Should we ship a BPE tokenizer for accurate token budgeting, or is chars / 4 sufficient?

**Decision:** Use `bytes.len() / 4` as the token estimate. Do not ship a tokenizer.

**Rationale:**
- The token budget controls prompt assembly, not billing. ±20% accuracy is acceptable for a soft limit.
- BPE tokenizers are model-specific (Claude's differs from GPT-4's, which differs from Qwen's). Since spawn is provider-agnostic, there is no single correct tokenizer.
- `chars / 4` is the industry standard rough estimate. Claude's actual ratio is ~3.5–4.2 chars/token for English code. The error band is within tolerance.
- Shipping `tiktoken` or HuggingFace `tokenizers` adds a Python/C dependency or a 5MB+ vocabulary file — unacceptable for a CLI that targets fast startup.

The `--token-budget` flag lets operators tune the budget, and the context manifest (REQ-005.22) makes token estimates visible for debugging. If an agent consistently gets truncated prompts, the operator increases the budget.

---

### RD-3: Local Plan Support (Resolved)

**Question:** How should `hence spawn plan.spl --agent claude` work with local files?

**Decision:** Follow the existing `is_remote_url()` dispatch pattern already used by every hence command.

**Rationale:** `plan.rs:load_and_reason()` already dispatches on URL vs file path. Every existing command (next, board, complete, claim, etc.) works with both `plan.spl` and `https://hence.run/p/abc123`. Spawn follows the same pattern:

- **Local plan:** Parse file, reason locally, append mutations via plan-file lock write protocol (REQ-005.18). Versioned mutations (claim/unclaim) include Lamport clock computation; unversioned mutations (results) use the base protocol. Context Updater watches file mtime for changes (or is disabled, since local plans typically have a single agent).
- **Remote plan:** Fetch log via `client::fetch_log()`, reason locally, append via `client::append_forms()`. Context Updater uses the WebSocket connection for real-time event streaming.

The only asymmetry is the Context Updater: WebSocket for remote, file-watching (or no-op) for local. This is a minor implementation branch in the Updater, not an architectural concern.

---

### RD-4: Agent Memory Sharing (Resolved)

**Question:** Should agents be able to read other agents' memory?

**Decision:** Memory is per-agent-fingerprint only. No cross-agent reads.

**Rationale:**
- **Security:** An agent's memory may contain project-specific knowledge from past tasks on other plans. Ambient sharing violates least privilege.
- **Already solved by Spindle:** Memory-informed assignment (REQ-005.21) shares the *effect* of memory without exposing the *content*. When Agent A declares `(given agent-memory-knows ed25519:abc123 drizzle-orm)`, the plan's Spindle rules can prefer A for database tasks — without Agent B ever reading A's memory entries.
- **The plan log is the coordination surface.** Memory stays local; capability facts derived from memory flow through the log as Spindle facts. This is strictly cleaner than direct memory access, which would require access control, conflict resolution, and trust decisions.

If cross-agent learning is genuinely needed later, it can be implemented as an explicit `hence memory export` / `hence memory import` flow with human review — not as ambient shared access.

---

### RD-5: Confidence Scoring Calibration (Resolved)

**Question:** Should we support configurable evaluator plugins for project-specific quality gates?

**Decision:** No plugin system. Extend `.hence.json` with optional evaluator checks.

**Rationale:** A plugin system adds API surface, versioning, and distribution complexity. Declarative configuration in `.hence.json` keeps quality gates project-specific and version-controlled:

```json
{
  "setup": "pnpm install",
  "run": "pnpm run dev",
  "evaluate": {
    "checks": [
      { "name": "type-check", "command": "pnpm run type-check", "weight": 0.3 },
      { "name": "lint", "command": "pnpm run lint", "weight": 0.2 },
      { "name": "test", "command": "pnpm exec vitest run", "weight": 0.5 }
    ],
    "threshold": 0.7
  }
}
```

The evaluator computes confidence as:
1. **Base score:** exit code 0 + non-empty diff → 1.0; exit 0 + empty diff → 0.5; non-zero exit → 0.0
2. **If checks are defined** (from exactly one source — plan meta or `.hence.json`, never both):
   - **Source selection:** If plan meta `evaluate-checks` are present AND trusted (local plan, or remote with `--trust-plan-checks`), use plan meta checks. Otherwise, if `.hence.json` `evaluate.checks` is defined, use those. The two sources are **never combined** — plan meta fully replaces `.hence.json` when present and trusted.
   - **Plan meta checks:** String list. Each check is equally weighted: `weight = 1.0 / N`. Final score = base × (sum of passing check weights).
   - **`.hence.json` checks:** Object list with explicit `weight` per check. Final score = base × (sum of passing check weights).
3. **Threshold:** If final score < threshold (plan meta `evaluate-threshold`, or `.hence.json` `evaluate.threshold`, or default 0.7 if checks defined, 0.5 if not), the task gets `needs-review` instead of `completed`.

A project without `evaluate-checks` in plan meta and without `evaluate` in `.hence.json` gets the base formula only. This requires zero infrastructure beyond JSON/SPL parsing and `std::process::Command`.
