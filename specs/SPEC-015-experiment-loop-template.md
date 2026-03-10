# SPEC-015: Experiment Loop Template — Autonomous Metric-Driven Research Within Hence Plans

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-015 |
| **Title** | Experiment Loop Template — Autonomous Metric-Driven Research Within Hence Plans |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-10 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) |
| **Depends on** | REQ-005 (spawn lifecycle), REQ-006 (supervision — leases, liveness, failure propagation), SPEC-014 (discovery plans — exploration workflow patterns) |

---

## 1. Overview

Hence coordinates agents around task graphs with defeasible logic. SPEC-014 introduced the exploration workflow — iterative investigation where an agent claims, records findings, unclaims, and repeats. But exploration is agent-directed: the agent decides what to try and when to stop.

There is a second pattern, proven by projects like [autoresearch](https://github.com/karpathy/autoresearch), where the loop is **metric-directed**: an agent modifies code, runs an experiment with a fixed time budget, measures a quantitative metric, and keeps the change only if the metric improved. The agent loops indefinitely. A human stops it when satisfied. The result is a log of experiments with monotonically improving performance.

This pattern differs from exploration in three ways:

1. **The keep/discard decision is automated** — metric comparison replaces human judgement about when to synthesise.
2. **The loop is indefinite** — there is no natural termination. The agent repeats until externally stopped or a metric target is reached.
3. **Each iteration produces a measurable outcome** — not a qualitative finding, but a number that can be compared, plotted, and mined.

Hence's existing primitives — spawn, evaluate-checks, supervision, defeasible rules — support this pattern with two additions:

1. **Repeatable tasks** — a `(repeatable "true")` meta field that causes a completed task to cycle back to Ready, enabling `watch --spawn` to drive an indefinite loop.
2. **An experiment-loop template** — `hence plan init --template experiment-loop` scaffolds a plan with a baseline task, a repeatable experiment task, metric-checking evaluate-checks, and a results log.

These additions are minimal and composable. Repeatable tasks work in any plan. The template is a convenience that wires together existing capabilities into a proven research loop. The evaluate-check mechanism (REQ-005) already provides the keep/discard gate — no new evaluation primitives are needed.

### 1.1 Design Lineage

The experiment loop pattern is drawn from:

- **Autoresearch** (Karpathy, 2025): Single-agent autonomous ML research loop. Agent modifies `train.py`, runs 5-minute experiments, keeps changes that improve validation bits-per-byte (BPB), discards the rest. Simple hill-climbing over a fixed metric.
- **AlphaCode / FunSearch** (DeepMind): Automated code search with evaluation-driven selection. Broader search strategies (population-based, evolutionary), but the core loop is identical: generate → evaluate → select.
- **Bayesian Optimisation**: The general framework for sequential experiment design under a metric. Autoresearch uses greedy selection; more sophisticated strategies (UCB, Thompson sampling) could be layered on via defeasible rules that guide the agent's choice of what to try next.

The template captures the simplest viable version of this pattern — greedy hill-climbing with a single metric — while leaving room for more sophisticated strategies via plan rules.

---

## 2. Motivation

### 2.1 Why metric-driven loops need first-class support

An agent can already use `task assert` and evaluate-checks to build an experiment loop manually. But without a template and repeatable tasks, the agent must:

- Manage its own loop (claim → modify → run → parse → decide → unclaim/complete → claim again)
- Write the metric comparison logic in a lifecycle script or inline
- Handle the "discard" case by reverting its own changes
- Track results in an ad-hoc format
- Decide how to name and organise N experiment tasks upfront, or create them dynamically

This is friction. The pattern is common enough — ML training, hyperparameter search, performance tuning, compiler optimisation, A/B testing — that it deserves a template that wires the plumbing together.

### 2.2 Repeatable tasks are the missing primitive

Hence's task lifecycle is linear: Backlog → Ready → InProgress → Done. Once completed, a task stays done. For the experiment loop, the experiment task must cycle:

```
Ready → InProgress → (evaluate) → Ready → InProgress → (evaluate) → ...
```

This is not a new lifecycle — it is the existing lifecycle with an automatic reset. When a task has `(repeatable "true")` in its metadata and is completed (or failed), the watch loop treats it as ready again for the next spawn cycle.

The alternative — creating N numbered experiment tasks upfront — is arbitrary (how many?) and loses the semantic clarity of "this task repeats indefinitely." Repeatable tasks are the minimal addition that enables indefinite loops within hence's existing architecture.

### 2.3 Evaluate-checks are the keep/discard gate

REQ-005 defined evaluate-checks: named shell commands run in the worktree after agent execution, producing pass/fail results that feed into the evaluator's confidence score. If confidence falls below threshold, the evaluator recommends "failed" and the merge is skipped.

This is exactly the keep/discard mechanism:

- **Keep**: metric check passes → evaluator confidence ≥ threshold → merge to integration branch → results recorded
- **Discard**: metric check fails → evaluator confidence < threshold → no merge → worktree discarded

No new evaluation primitives are needed. The template scaffolds an evaluate-check script that compares the new metric against the current best.

### 2.4 Domain generality

The template is not ML-specific. Any domain where:

- A script can be modified to try a different approach
- A fixed-budget run produces a quantitative metric
- "Better" has a clear direction (lower loss, higher accuracy, faster runtime)

... fits the pattern. Examples: compiler optimisation (metric: benchmark runtime), database tuning (metric: queries/second), game AI (metric: win rate), energy optimisation (metric: watts), image compression (metric: quality at fixed size).

The template parameterises the metric name, direction, time budget, and modifiable file. The domain-specific knowledge lives in the agent's context prompt, not in hence.

---

## 3. User Profiles

### 3.1 ML Researcher (Primary)

```
# User: ML Researcher
Role: A researcher who wants to run overnight autonomous experiments on a training setup
Goals:
  - Set up an experiment loop with minimal configuration
  - Let the agent iterate autonomously while they sleep
  - Wake up to a results log with monotonically improving metrics
  - Review the git history to understand what the agent tried
Constraints:
  - Single GPU, limited VRAM
  - Each experiment must complete within a fixed time budget
  - Cannot install new packages (fixed environment)
  - Wants human-readable results.tsv and git log as primary artifacts
Daily workflow:
  1. hence plan init --template experiment-loop experiment.spl
  2. Edit experiment.spl to set metric, time budget, modifiable file, agent context
  3. uv run prepare.py (or domain-specific setup)
  4. Run baseline: hence agent spawn experiment.spl --agent claude --task baseline
  5. Start loop: hence agent watch experiment.spl --spawn --agent claude
  6. Sleep
  7. Stop the watch (Ctrl+C)
  8. Review: cat results.tsv && git log --oneline autoresearch/experiment
  9. Analyse: open analysis notebook
```

### 3.2 Performance Engineer

```
# User: Performance Engineer
Role: An engineer optimising a system's performance metric (latency, throughput, memory)
Goals:
  - Automatically explore code changes that improve a benchmark metric
  - Discard changes that regress performance
  - Accumulate a log of what worked and what didn't
Constraints:
  - Benchmark must complete within a time budget (repeatability)
  - Changes must not break correctness (evaluate-check: test suite passes)
  - Agent can only modify designated files
Daily workflow:
  1. hence plan init --template experiment-loop perf.spl
  2. Configure: metric=p99_latency_ms, direction=minimize, budget=PT2M,
     modifiable_files=["src/engine.rs"]
  3. Add evaluate-check for correctness: "cargo test --release"
  4. hence agent watch perf.spl --spawn --agent claude
  5. Review results when done
```

### 3.3 Multi-Agent Parallel Search (Future)

```
# User: Multi-Agent Parallel Search Team
Role: Multiple agents exploring different axes of a search space simultaneously
Goals:
  - Agent A explores architecture changes while Agent B explores hyperparameters
  - Results from both agents accumulate in the same results log
  - Discoveries propagate: if A finds "ReLU² beats GELU", B can use this as context
Constraints:
  - Agents operate on separate repeatable tasks (experiment-arch, experiment-hyper)
  - Shared plan via hence.run or P2P sync
  - Metric comparison must handle concurrent appends to results log
Note:
  - Multi-agent concurrent experiment loops on the same plan are a natural extension
    of single-agent loops but introduce concurrent metric comparison. This profile
    documents the aspiration; concurrent results.tsv semantics are out of scope
    for SPEC-015 v1.
```

---

## 4. Happy Paths

### 4.1 Happy Path: Single-Agent Experiment Loop (ML Training)

```
Preconditions:
  - Agent has created plan: hence plan init --template experiment-loop experiment.spl
  - Agent has edited experiment.spl meta to set:
    (meta plan (experiment-metric "val_bpb") (metric-direction "minimize")
              (time-budget "PT5M") (modifiable-file "train.py"))
  - prepare.py has been run (data downloaded, tokenizer trained)
  - HENCE_AGENT=claude is set

Steps:
  1. Baseline run
     → hence agent spawn experiment.spl --agent claude --task baseline
     → Agent runs train.py unmodified
     → Evaluate-check parse-metric: grep '^val_bpb:' run.log → exits 0
     → Evaluator confidence ≥ threshold → "completed"
     → Merge: baseline branch merged to integration
     → Results: "baseline  0.997900  44.0  keep  unmodified baseline" appended to results.tsv
     → baseline task completed; experiment task becomes Ready

  2. First experiment iteration
     → hence agent watch experiment.spl --spawn --agent claude
     → Watch detects experiment task is Ready → spawns
     → Agent claims experiment-v1
     → Agent modifies train.py (e.g., increases learning rate)
     → Agent runs: uv run train.py > run.log 2>&1
     → Evaluate-check parse-metric: exits 0 (metric line present)
     → Evaluate-check metric-improved: ./check-metric.sh compares 0.993200 < 0.997900 → exits 0
     → Evaluator confidence ≥ threshold → "completed"
     → Merge: experiment branch merged to integration
     → Results: "b2c3d4e  0.993200  44.2  keep  increase LR to 0.04" appended
     → experiment task completed → (repeatable) → experiment task re-readied

  3. Second experiment iteration (regression)
     → Watch detects experiment task is Ready again → spawns
     → Agent claims experiment-v2
     → Agent modifies train.py (e.g., switches to GeLU activation)
     → Agent runs training
     → Evaluate-check metric-improved: ./check-metric.sh compares 1.005000 > 0.993200 → exits 1
     → Evaluator confidence < threshold → "failed"
     → No merge: worktree discarded
     → Results: "c3d4e5f  1.005000  44.0  discard  switch to GeLU activation" appended
     → experiment task failed → (repeatable) → experiment task re-readied
     → Integration branch still at previous best

  4. Third experiment iteration (crash)
     → Watch detects experiment task is Ready → spawns
     → Agent claims experiment-v3
     → Agent modifies train.py (e.g., doubles model width)
     → Agent runs training → OOM crash, exit code != 0
     → Evaluate-check parse-metric: grep finds no metric line → exits 1
     → Evaluator confidence = 0 → "failed"
     → No merge: worktree discarded
     → Results: "d4e5f6g  0.000000  0.0  crash  double model width (OOM)" appended
     → experiment task failed → (repeatable) → experiment task re-readied

  5. Loop continues indefinitely until user stops watch (Ctrl+C)

Postconditions:
  - results.tsv contains a complete experiment log (baseline + N experiments)
  - Integration branch contains cumulative kept changes (monotonically improving)
  - Git history shows each experiment as a separate commit on its experiment branch
  - Plan contains completion/failure facts for each version

Failure modes:
  - check-metric.sh itself crashes (e.g., results.tsv missing)
    → Evaluate-check fails → experiment treated as failed → no merge → loop continues
  - Agent produces invalid train.py (syntax error)
    → Training script crashes → same as crash path above
  - Supervisor detects agent stalled (idle timeout)
    → Stale assertion defeats claim → task re-readied → next iteration proceeds
  - Agent exhausts max-retries
    → Task permanently failed → watch stops spawning for this task
    → For experiment loops, set max-retries high (e.g., 1000) or use 0 for unlimited
```

### 4.2 Happy Path: Baseline Establishment

```
Preconditions:
  - Fresh experiment-loop plan, no prior runs
  - Training script and data are ready

Steps:
  1. Agent spawns on baseline task
     → hence agent spawn experiment.spl --task baseline
     → Agent reads modifiable file, runs it unmodified
     → Metric is parsed and recorded as the initial best value
     → Baseline task completed

  2. Baseline completion gates experiment readiness
     → (normally r-ready-experiment completed-baseline ready-experiment)
     → Experiment task transitions from Backlog to Ready

Postconditions:
  - results.tsv exists with header and baseline row
  - best-metric.txt contains the baseline metric value
  - Experiment task is Ready for the loop to begin

Failure modes:
  - Training script fails on baseline run
    → No metric recorded → baseline task failed
    → Experiment task stays in Backlog (dependency not met)
    → User must fix setup before retrying
  - Metric not found in output (wrong grep pattern)
    → parse-metric check fails → baseline task failed
    → User must fix evaluate-check configuration
```

### 4.3 Happy Path: Custom Domain (Compiler Optimisation)

```
Preconditions:
  - User has a compiler pass in src/optimizer.rs and a benchmark suite
  - hence plan init --template experiment-loop compiler-opt.spl
  - User has edited meta:
    (meta plan (experiment-metric "p99_latency_ms") (metric-direction "minimize")
              (time-budget "PT2M") (modifiable-file "src/optimizer.rs"))
  - User has added an extra evaluate-check to ensure correctness:
    (meta task-experiment
      (evaluate-check "tests-pass" "cargo test --release" 1.0))

Steps:
  1-5. Same loop as 4.1, but:
     → Agent modifies src/optimizer.rs instead of train.py
     → Run command is the benchmark suite instead of training
     → Metric is p99_latency_ms (lower is better)
     → Additional check: cargo test must pass (correctness gate)

  6. Agent proposes a change that improves latency but breaks a test
     → Evaluate-check tests-pass: cargo test → exits 1
     → Even if metric-improved passes, overall confidence drops
     → Evaluator recommends "failed" → no merge

Postconditions:
  - Only changes that improve latency AND pass tests are kept

Failure modes:
  - Test suite is flaky → intermittent false failures
    → Mitigation: user can adjust evaluate-threshold or add retries in the check script
```

---

## 5. Requirements

### REQ-015.1: Repeatable Task Metadata

The system SHALL support a `(repeatable "true")` metadata field on task definitions.

When a task with `(repeatable "true")` is completed or failed:
- The `watch` loop SHALL treat it as eligible for re-spawning.
- Each spawn iteration SHALL use the existing versioned claim mechanism (experiment-v1, experiment-v2, ...).
- The task's max-retries metadata (REQ-006) SHALL apply to consecutive failures only, not to the total number of iterations. A successful completion resets the failure counter.

When a task does not have `(repeatable "true")`, behaviour is unchanged from current hence.

Trace:
- TEST-015.1
- ADR-015.1

### REQ-015.2: Experiment-Loop Plan Template

The system SHALL provide an `experiment-loop` template via `hence plan init --template experiment-loop <file>`.

The generated plan SHALL include:

1. **Plan metadata** with placeholder fields:
   - `experiment-metric` (string, e.g., `"val_bpb"`)
   - `metric-direction` (`"minimize"` or `"maximize"`)
   - `time-budget` (ISO 8601 duration, e.g., `"PT5M"`)
   - `modifiable-file` (string, e.g., `"train.py"`)

2. **Task definitions**:
   - `task-baseline`: runs the unmodified script to establish the initial metric. No dependencies. Not repeatable.
   - `task-experiment`: the repeatable experiment task, gated on `completed-baseline`. Has `(repeatable "true")`.

3. **Task metadata**:
   - `task-baseline`: description, acceptance criteria, evaluate-check for metric parsing, timeout derived from time-budget.
   - `task-experiment`: description, acceptance criteria, evaluate-checks for metric parsing and metric improvement, timeout derived from time-budget, `(repeatable "true")`, `(max-retries "1000")`.

4. **Readiness rules**: baseline always ready; experiment ready after baseline completed.

5. **Assignment rules**: both tasks assigned to a default agent.

6. **Scaffolded files**: The template SHALL create a `check-metric.sh` script alongside the plan file that:
   - Reads the metric from `run.log` (grep for the configured metric name)
   - Reads the current best metric from `best-metric.txt`
   - Compares according to `metric-direction`
   - Exits 0 if improved, 1 if not
   - Updates `best-metric.txt` on improvement

7. **Results tracking**: The template SHALL include a `record-result.sh` lifecycle script (post-evaluate) that appends a row to `results.tsv` with columns: `commit`, `metric_value`, `status`, `description`.

Trace:
- TEST-015.2
- CON-015.1

### REQ-015.3: Repeatable Task Version Counter Reset

The system SHALL reset the consecutive failure counter for a repeatable task when the task completes successfully.

Specifically: if experiment-v5 succeeds after experiment-v3 and experiment-v4 failed, the failure counter resets to 0. The next failure (experiment-v6) counts as failure 1, not failure 3.

This ensures that a repeatable task with `(max-retries "3")` allows 3 consecutive failures before permanent failure, not 3 total failures across the entire experiment history.

Trace:
- TEST-015.3
- REQ-015.1

### REQ-015.4: Watch Loop Repeatable Task Detection

The `hence agent watch --spawn` command SHALL detect repeatable tasks and re-spawn them after completion or failure.

When a task has `(repeatable "true")` in its metadata:
- After the spawned agent completes or fails, the watch loop SHALL re-evaluate the plan.
- If the task is repeatable and has not exceeded its consecutive failure limit, the watch loop SHALL treat it as a candidate for the next spawn cycle.
- The watch loop SHALL NOT require the plan to contain explicit re-readying rules for repeatable tasks — the repeat mechanism is implicit from the metadata.

Trace:
- TEST-015.4
- REQ-015.1

### REQ-015.5: Integration Branch as Cumulative Best

For experiment-loop plans, the integration branch SHALL represent the cumulative best state.

- When an experiment is kept (evaluate-checks pass), the worktree is merged to the integration branch.
- When an experiment is discarded (evaluate-checks fail), the worktree is not merged and the integration branch is unchanged.
- Each subsequent experiment spawns from the current integration branch HEAD, which contains all previously kept changes.

This is not a new mechanism — it is the existing merge behaviour from REQ-005. This requirement documents the invariant that the integration branch is monotonically improving for experiment-loop plans.

Trace:
- TEST-015.5

### REQ-015.6: Template Plan Metadata Fields

The plan metadata fields `experiment-metric`, `metric-direction`, `time-budget`, and `modifiable-file` SHALL be available to evaluate-check scripts and lifecycle scripts via environment variables:

| Meta field | Environment variable |
|-----------|---------------------|
| `experiment-metric` | `HENCE_EXPERIMENT_METRIC` |
| `metric-direction` | `HENCE_METRIC_DIRECTION` |
| `time-budget` | `HENCE_TIME_BUDGET` |
| `modifiable-file` | `HENCE_MODIFIABLE_FILE` |

These variables SHALL be set in the worktree environment during agent execution and evaluate-check execution.

Trace:
- TEST-015.6
- CON-015.1

### REQ-015.7: Context Prompt for Experiment Agents

The context constructor (REQ-005) SHALL include experiment-loop context when assembling the prompt for a task in an experiment-loop plan.

The context SHALL include:
- The current best metric value (from `best-metric.txt`)
- The last N results from `results.tsv` (configurable, default 10)
- The list of modifiable files
- The metric name and direction
- Guidance: "Your goal is to modify [modifiable-file] to improve [metric]. The evaluate-check will compare your result against the current best. Only improvements are kept."

This context enables the agent to make informed experiment choices without reading the full results history.

Trace:
- TEST-015.7

---

## 6. Architecture Decisions

### ADR-015.1: Repeatable Tasks via Metadata, Not New Task State

**Context**: The experiment loop requires tasks that cycle back to Ready after completion. Two approaches:

1. **New task state**: Add a `Repeating` state to the task lifecycle state machine.
2. **Metadata flag**: Add `(repeatable "true")` to task metadata; the watch loop handles recycling.

**Decision**: Metadata flag (option 2).

**Rationale**:
- The task lifecycle state machine (Backlog → Ready → InProgress → Done) is a core invariant of hence. Adding a new state requires changes to every command that reads task state (board, next, status, explain, etc.).
- Repeatable is a scheduling concern, not a state concern. The task genuinely completes (or fails) — it just becomes eligible for a new iteration.
- The watch loop already re-evaluates the plan after each spawn cycle. Detecting `(repeatable "true")` and treating the task as a spawn candidate is a localised change to `watch.rs`.
- Versioned claims (experiment-v1, v2, v3...) already handle the "same task, multiple executions" pattern from REQ-006's retry mechanism.

**Trade-offs**:
- Pro: Minimal change to core task model. No new states to handle across 38 commands.
- Pro: Composable — any task in any plan can be made repeatable.
- Con: The "completed but will run again" state is implicit, which may confuse board output. Mitigation: board can show `[repeatable]` annotation on completed repeatable tasks.
- Con: The watch loop gains complexity. Mitigation: the logic is ~20 lines — check metadata, check failure counter, treat as ready.

### ADR-015.2: Keep/Discard via Evaluate-Checks, Not New Evaluation Primitive

**Context**: The experiment loop needs a keep/discard decision based on metric comparison. Two approaches:

1. **New evaluation mode**: Add a `metric-compare` evaluator that reads the metric, compares to best, and decides.
2. **Evaluate-check script**: Use the existing evaluate-check mechanism with a shell script that does the comparison.

**Decision**: Evaluate-check script (option 2).

**Rationale**:
- The evaluate-check mechanism (REQ-005) already runs arbitrary commands and feeds pass/fail into the confidence score. A metric comparison is just another check command.
- Embedding metric comparison logic in Rust couples hence to specific metric formats. A shell script is domain-agnostic and user-editable.
- The template scaffolds `check-metric.sh` so the user doesn't have to write it from scratch, but they can customise it (e.g., add tolerance bands, require improvement by at least N%, compare multiple metrics).

**Trade-offs**:
- Pro: No new Rust code for evaluation. The template does all the work.
- Pro: Users can swap in any comparison logic (statistical tests, multi-metric Pareto, etc.).
- Con: Shell scripts are less portable and harder to test than Rust code. Mitigation: the scaffolded script is simple (< 20 lines) and POSIX-compatible.
- Con: The metric comparison is "outside" hence's reasoning — it doesn't produce defeasible facts. Mitigation: the post-evaluate lifecycle script can assert metric facts into the plan if needed for downstream reasoning.

### ADR-015.3: Results Log as TSV File, Not Plan Facts

**Context**: Experiment results need to be tracked. Two approaches:

1. **Plan facts**: Each result is asserted as a fact: `(given metric-v1-0.997900)`, queryable via hence's reasoning.
2. **TSV file**: Results are appended to a `results.tsv` file, queryable via standard tools (grep, pandas, notebooks).

**Decision**: TSV file (option 2), with optional plan fact assertion.

**Rationale**:
- A results log with 500+ rows would bloat the plan file and slow reasoning. Plan files are for coordination, not data storage.
- TSV is the natural format for time-series experiment data. It works with pandas, matplotlib, Excel, and every analysis tool.
- The autoresearch precedent uses TSV and it works well in practice.
- If specific results need to feed back into the plan (e.g., "best metric is below target, stop experimenting"), a lifecycle script can assert a plan fact.

**Trade-offs**:
- Pro: Plan stays lean. Results are queryable with standard tools.
- Pro: Easy to visualise (plot metric over time, compare approaches).
- Con: Results are not visible to hence's reasoner by default. Mitigation: lifecycle scripts can bridge TSV → plan facts for specific conditions.
- Con: Concurrent appends to TSV from multiple agents could conflict. Mitigation: out of scope for v1 (single-agent). Multi-agent would need file locking or per-agent result files merged periodically.

### ADR-015.4: Consecutive vs Total Failure Counting for Repeatable Tasks

**Context**: REQ-006 defines max-retries for tasks. For repeatable tasks, should failures count cumulatively or reset on success?

**Decision**: Consecutive failure counting. A successful completion resets the counter.

**Rationale**:
- An experiment loop may run 500 iterations. If 3 total failures (out of 500) cause permanent failure, the loop is too fragile.
- The purpose of max-retries is to detect a persistently broken state (e.g., the agent keeps producing invalid code). A success proves the state is recoverable.
- Consecutive failure counting matches the BEAM/OTP restart intensity model: "N failures within window M trigger escalation."

**Trade-offs**:
- Pro: Experiment loops are robust to occasional failures.
- Pro: Matches operator intuition: "stop if it keeps failing, not if it sometimes fails."
- Con: A periodic failure pattern (succeed, fail, succeed, fail) never triggers permanent failure. Mitigation: users can add plan rules that defeat the experiment task based on cumulative failure rate from the results log.

---

## 7. Contract Specifications

### CON-015.1: Experiment-Loop Template Output

The `hence plan init --template experiment-loop <file>` command produces the following artifacts:

**Plan file** (`<file>`):

```spl
; =============================================================================
; Experiment Loop
; =============================================================================

(meta plan
  (title "Experiment Loop")
  (status "active")
  (created "<today>")
  (experiment-metric "val_bpb")
  (metric-direction "minimize")
  (time-budget "PT5M")
  (modifiable-file "train.py"))

; --- AGENTS ---
(given agent-experimenter-available)

; --- TASKS ---
(given task-baseline)
(given task-experiment)

; --- TASK METADATA ---
(meta task-baseline
  (description "Run the unmodified script to establish baseline metric")
  (acceptance "Metric recorded in results.tsv and best-metric.txt")
  (evaluate-check "parse-metric" "grep -q '^${HENCE_EXPERIMENT_METRIC}:' run.log" 1.0)
  (timeout "PT10M"))

(meta task-experiment
  (description "Modify the target file, run the experiment, evaluate metric improvement")
  (acceptance "Metric improved over current best, or change discarded")
  (evaluate-check "parse-metric" "grep -q '^${HENCE_EXPERIMENT_METRIC}:' run.log" 1.0)
  (evaluate-check "metric-improved" "./check-metric.sh" 1.0)
  (repeatable "true")
  (max-retries "1000")
  (timeout "PT10M"))

; --- DEPENDENCIES ---
(given no-deps-baseline)

; --- READINESS RULES ---
(normally r-ready-baseline
  (and task-baseline no-deps-baseline)
  ready-baseline)

(normally r-ready-experiment
  completed-baseline
  ready-experiment)

; --- ASSIGNMENT RULES ---
(normally r-assign-baseline
  (and ready-baseline agent-experimenter-available)
  assign-to-baseline-experimenter)

(normally r-assign-experiment
  (and ready-experiment agent-experimenter-available)
  assign-to-experiment-experimenter)
```

**check-metric.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Check whether the experiment metric improved over the current best.
# Called as an evaluate-check by hence after agent execution.
# Exit 0 = improved (keep), exit 1 = not improved (discard).

set -euo pipefail

METRIC_NAME="${HENCE_EXPERIMENT_METRIC:?HENCE_EXPERIMENT_METRIC not set}"
DIRECTION="${HENCE_METRIC_DIRECTION:?HENCE_METRIC_DIRECTION not set}"
BEST_FILE="best-metric.txt"

# Parse metric from run.log
CURRENT=$(grep "^${METRIC_NAME}:" run.log | head -1 | awk '{print $2}')
if [ -z "$CURRENT" ]; then
  echo "ERROR: metric '${METRIC_NAME}' not found in run.log" >&2
  exit 1
fi

# If no best exists yet (baseline run), accept and record
if [ ! -f "$BEST_FILE" ]; then
  echo "$CURRENT" > "$BEST_FILE"
  exit 0
fi

BEST=$(cat "$BEST_FILE")

# Compare based on direction
if [ "$DIRECTION" = "minimize" ]; then
  IMPROVED=$(awk "BEGIN { print ($CURRENT < $BEST) ? 1 : 0 }")
elif [ "$DIRECTION" = "maximize" ]; then
  IMPROVED=$(awk "BEGIN { print ($CURRENT > $BEST) ? 1 : 0 }")
else
  echo "ERROR: unknown metric-direction '${DIRECTION}'" >&2
  exit 1
fi

if [ "$IMPROVED" = "1" ]; then
  echo "$CURRENT" > "$BEST_FILE"
  echo "IMPROVED: $METRIC_NAME $BEST -> $CURRENT"
  exit 0
else
  echo "NOT IMPROVED: $METRIC_NAME $CURRENT (best: $BEST)"
  exit 1
fi
```

**record-result.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Post-evaluate lifecycle script: append experiment result to results.tsv.
# Called after evaluation completes, regardless of keep/discard decision.

set -euo pipefail

METRIC_NAME="${HENCE_EXPERIMENT_METRIC:?HENCE_EXPERIMENT_METRIC not set}"
RESULTS_FILE="results.tsv"

# Initialise results file if it doesn't exist
if [ ! -f "$RESULTS_FILE" ]; then
  echo -e "commit\tmetric\tstatus\tdescription" > "$RESULTS_FILE"
fi

# Parse metric (may be absent if crash)
METRIC=$(grep "^${METRIC_NAME}:" run.log 2>/dev/null | head -1 | awk '{print $2}' || echo "0.000000")

# Get commit hash
COMMIT=$(git rev-parse --short HEAD 2>/dev/null || echo "unknown")

# Determine status from eval result
if [ "${HENCE_EVAL_STATUS:-}" = "completed" ]; then
  STATUS="keep"
elif [ "${HENCE_EVAL_EXIT_CODE:-1}" != "0" ]; then
  STATUS="crash"
else
  STATUS="discard"
fi

# Get description from commit message
DESCRIPTION=$(git log -1 --format=%s 2>/dev/null || echo "no description")

echo -e "${COMMIT}\t${METRIC}\t${STATUS}\t${DESCRIPTION}" >> "$RESULTS_FILE"
```

**Pre-conditions**: Plan file does not already exist.
**Post-conditions**: Plan file, `check-metric.sh` (executable), and `record-result.sh` (executable) are created.
**Error model**: If plan file already exists, exit with validation error (existing init behaviour).

Implements:
- REQ-015.2

Verified by:
- TEST-015.2

### CON-015.2: Environment Variables for Evaluate-Checks

The following environment variables SHALL be available during evaluate-check and lifecycle script execution:

| Variable | Source | Example |
|----------|--------|---------|
| `HENCE_EXPERIMENT_METRIC` | `(meta plan (experiment-metric ...))` | `val_bpb` |
| `HENCE_METRIC_DIRECTION` | `(meta plan (metric-direction ...))` | `minimize` |
| `HENCE_TIME_BUDGET` | `(meta plan (time-budget ...))` | `PT5M` |
| `HENCE_MODIFIABLE_FILE` | `(meta plan (modifiable-file ...))` | `train.py` |
| `HENCE_EVAL_STATUS` | Evaluator result | `completed` or `failed` |
| `HENCE_EVAL_EXIT_CODE` | Agent process exit code | `0` |
| `HENCE_TASK_VERSION` | Current task version | `3` |

Pre-conditions: These meta fields exist in the plan's `(meta plan ...)` block.
Post-conditions: Variables are set in the subprocess environment for evaluate-checks and lifecycle scripts.
Error model: If a meta field is missing, the corresponding variable is unset. Scripts that require it should use `${VAR:?message}` to fail explicitly.

Implements:
- REQ-015.6

Verified by:
- TEST-015.6

---

## 8. Test Specifications

### TEST-015.1: Repeatable Task Metadata Recognition

**Scenario**: A plan contains a task with `(repeatable "true")` in its metadata.

**Steps**:
1. Create a plan with `(meta task-experiment (repeatable "true"))`
2. Query task metadata via `hence plan board`
3. Verify the task shows a `[repeatable]` annotation

**Expected**: Board output includes `[repeatable]` for the task. Task metadata is queryable.

**Verifies**: REQ-015.1

### TEST-015.2: Template Scaffold Correctness

**Scenario**: User creates a plan from the experiment-loop template.

**Steps**:
1. Run `hence plan init --template experiment-loop test.spl`
2. Verify `test.spl` exists and passes `hence plan validate test.spl`
3. Verify `check-metric.sh` exists and is executable
4. Verify `record-result.sh` exists and is executable
5. Verify plan contains `task-baseline`, `task-experiment`, readiness rules, assignment rules
6. Verify `task-experiment` has `(repeatable "true")` in metadata

**Expected**: All artifacts created, plan validates, correct structure.

**Verifies**: REQ-015.2

### TEST-015.3: Consecutive Failure Counter Reset

**Scenario**: A repeatable task succeeds after two failures.

**Steps**:
1. Create plan with repeatable task, `(max-retries "3")`
2. Simulate: experiment-v1 fails, experiment-v2 fails (failure count = 2)
3. Simulate: experiment-v3 succeeds (failure count resets to 0)
4. Simulate: experiment-v4 fails, experiment-v5 fails (failure count = 2)
5. Verify task is still eligible for spawn (count < 3)
6. Simulate: experiment-v6 fails (failure count = 3)
7. Verify task is permanently failed

**Expected**: Failure counter resets on success. Permanent failure only after 3 *consecutive* failures.

**Verifies**: REQ-015.3

### TEST-015.4: Watch Loop Re-Spawns Repeatable Task

**Scenario**: Watch loop detects completed repeatable task and re-spawns.

**Steps**:
1. Create plan with repeatable experiment task, baseline already completed
2. Start `hence agent watch --spawn`
3. First spawn completes successfully
4. Verify watch loop re-evaluates and spawns again
5. Second spawn fails (metric not improved)
6. Verify watch loop re-evaluates and spawns again

**Expected**: Watch loop continuously re-spawns the repeatable task after each completion or failure.

**Verifies**: REQ-015.4

### TEST-015.5: Integration Branch Monotonic Improvement

**Scenario**: Over multiple experiment iterations, the integration branch only accumulates kept changes.

**Steps**:
1. Run baseline → integration branch has baseline
2. Run experiment-v1 (kept) → integration branch has baseline + v1 changes
3. Run experiment-v2 (discarded) → integration branch unchanged (still baseline + v1)
4. Run experiment-v3 (kept) → integration branch has baseline + v1 + v3 changes
5. Verify: integration branch HEAD after step 4 does NOT contain v2 changes

**Expected**: Integration branch is a monotonically improving accumulation of kept experiments only.

**Verifies**: REQ-015.5

### TEST-015.6: Environment Variables Passed to Evaluate-Checks

**Scenario**: Evaluate-check scripts receive plan metadata as environment variables.

**Steps**:
1. Create experiment-loop plan with `(experiment-metric "test_score")`
2. Add evaluate-check: `echo $HENCE_EXPERIMENT_METRIC > /tmp/test-env.txt`
3. Spawn and run
4. Verify `/tmp/test-env.txt` contains `test_score`

**Expected**: All `HENCE_*` variables from CON-015.2 are set in the evaluate-check environment.

**Verifies**: REQ-015.6

### TEST-015.7: Context Includes Experiment History

**Scenario**: Agent context prompt includes recent results and current best metric.

**Steps**:
1. Set up experiment-loop plan with baseline completed and 5 experiments in results.tsv
2. Spawn a new experiment with `--show-prompt`
3. Verify prompt includes: current best metric, last N results, metric name and direction, modifiable file

**Expected**: Context prompt contains experiment-specific information.

**Verifies**: REQ-015.7

---

## 9. Observability

### OBS-015.1: Experiment Iteration Events

Each experiment iteration SHALL emit NDJSON events (per REQ-005 event protocol):

| Event | Fields | When |
|-------|--------|------|
| `experiment_start` | `task`, `version`, `agent`, `best_metric` | Experiment spawned |
| `experiment_metric` | `task`, `version`, `metric_name`, `metric_value` | Metric parsed from run.log |
| `experiment_result` | `task`, `version`, `status` (`keep`/`discard`/`crash`), `metric_value`, `best_metric` | Evaluation complete |
| `experiment_best_updated` | `task`, `version`, `old_best`, `new_best` | Best metric improved |

These events enable external dashboards and monitors to track experiment progress in real time.

### OBS-015.2: Results TSV as Audit Log

The `results.tsv` file serves as the human-readable audit log. Each row records: commit hash, metric value, status (keep/discard/crash), and description. This file is the primary artifact for post-experiment analysis.

---

## 10. Non-Functional Requirements

### NFR-015.1: Template Initialisation Time

Template initialisation (`hence plan init --template experiment-loop`) SHALL complete in ≤ 100ms on commodity hardware.

Trace:
- TEST-015.2 (implicitly — test will fail if init is excessively slow)

### NFR-015.2: Watch Loop Overhead

The watch loop's repeatable task detection SHALL add ≤ 10ms per re-evaluation cycle. The dominant cost of each cycle is plan loading and reasoning, not repeatable task detection.

### NFR-015.3: Results TSV Append Performance

Appending a row to `results.tsv` SHALL complete in ≤ 50ms. File locking (if added for multi-agent in future) SHALL not increase this beyond 200ms under contention.

---

## 11. Out of Scope

The following are explicitly out of scope for SPEC-015 v1:

1. **Multi-agent concurrent experiment loops** — multiple agents writing to the same results.tsv. Requires file locking or per-agent result files. Deferred to future work.
2. **Sophisticated search strategies** — UCB, Thompson sampling, evolutionary selection. The template provides greedy hill-climbing. More advanced strategies can be layered via plan rules and agent context.
3. **Metric visualisation** — plotting results over time. The TSV format is compatible with standard tools (pandas, matplotlib). Hence does not need a built-in visualiser.
4. **Automatic stopping conditions** — "stop when metric reaches X" or "stop after N iterations with no improvement." These can be implemented via lifecycle scripts that assert facts into the plan (e.g., `(given target-reached)` that defeats `ready-experiment`), but are not part of the template.
5. **Multi-metric Pareto optimisation** — optimising multiple metrics simultaneously. The template supports a single primary metric. Multi-metric comparison can be implemented in `check-metric.sh`.
6. **Distributed experiment coordination** — splitting a search space across machines. Requires hence.run or P2P sync for plan coordination, plus result aggregation. Natural extension but out of scope.

---

## 12. Future Work

### 12.1 Defeasible Experiment Strategy

Plan rules could guide the agent's choice of what to try next, based on accumulated findings:

```spl
; Default: try architecture changes
(normally r-try-arch ready-experiment try-architecture)

; If last 3 arch changes failed, try optimizer changes instead
(except d-arch-exhausted arch-fail-streak try-architecture)
(normally r-try-optim arch-fail-streak try-optimizer)
```

This bridges the experiment loop (SPEC-015) with the exploration workflow (SPEC-014): experiment results generate defeasible facts that reshape the search strategy.

### 12.2 Process Mining on Experiment History

Hence's `learn extract-log` and `learn rules` commands (REQ-001) could mine `results.tsv` to discover patterns:

- "Increasing learning rate after reducing depth usually improves BPB"
- "Architecture changes crash 40% of the time but yield 2x improvement when they work"

Learned rules feed back into the plan as defeasible heuristics for future runs.

### 12.3 Automatic Stopping Conditions

A lifecycle script could assert stopping facts based on results analysis:

```bash
# After 20 iterations with no improvement, assert diminishing returns
NO_IMPROVE_COUNT=$(tail -20 results.tsv | grep -c "discard")
if [ "$NO_IMPROVE_COUNT" -ge 20 ]; then
  hence task assert '(given diminishing-returns)' "$HENCE_PLAN"
fi
```

With a plan rule:

```spl
(except d-stop-diminishing diminishing-returns ready-experiment)
```

### 12.4 Multi-Agent Parallel Search

Multiple repeatable tasks targeting different aspects of the search space:

```spl
(given task-experiment-arch)
(meta task-experiment-arch (repeatable "true") (modifiable-file "train.py")
  (description "Explore architecture changes"))

(given task-experiment-optim)
(meta task-experiment-optim (repeatable "true") (modifiable-file "train.py")
  (description "Explore optimizer changes"))
```

Each agent works on its own repeatable task. Results accumulate in a shared log. Discoveries propagate as plan facts.
