# SPEC-015: Workflow Loop Templates — Repeatable Task Patterns for Hence Plans

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-015 |
| **Title** | Workflow Loop Templates — Repeatable Task Patterns for Hence Plans |
| **Version** | 2.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-10 |
| **Updated** | 2026-03-19 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) |
| **Depends on** | REQ-005 (spawn lifecycle), REQ-006 (supervision — leases, liveness, failure propagation), SPEC-014 (discovery plans — exploration workflow patterns) |

---

## 1. Overview

Hence coordinates agents around task graphs with defeasible logic. SPEC-014 introduced the exploration workflow — iterative investigation where an agent claims, records findings, unclaims, and repeats. But exploration is agent-directed: the agent decides what to try and when to stop.

There are three additional workflow shapes, proven by production agent orchestrators, where the **loop structure itself** drives agent behaviour. All three share a single new primitive — `(repeatable "true")` — combined with Hence's existing evaluate-checks, defeater rules, and watch loop:

1. **Experiment loop** — Metric-driven hill-climbing. An agent modifies code, runs an experiment with a fixed time budget, measures a quantitative metric, and keeps the change only if the metric improved. The agent loops indefinitely until externally stopped.
2. **Refinement** — Quality-gated iterative improvement. An agent drafts, a quality check gates, the agent iterates until passing. The loop terminates via a defeater fact when quality criteria are met.
3. **Race** — Parallel approaches with judge selection. N agents work independently on the same problem, a judge agent picks the winner, and only the winning branch merges.

These templates are scaffolded via `hence plan init --template <name>` and compose existing primitives. The only new primitive beyond `(repeatable "true")` is `(auto-merge "false")` for the race template.

### 1.1 Design Lineage

The workflow loop patterns are drawn from:

- **Autoresearch** (Karpathy, 2025): Single-agent autonomous ML research loop. Agent modifies `train.py`, runs 5-minute experiments, keeps changes that improve validation bits-per-byte (BPB), discards the rest. Simple hill-climbing over a fixed metric. → experiment-loop template.
- **Cook** (2026): Agent workflow orchestrator providing composable loop operators. Cook's `review` operator (work → review → gate → iterate) maps to the refinement template. Cook's `v3 pick` operator (N parallel worktrees → judge picks winner) maps to the race template. Cook demonstrated that these three shapes — plus simple repetition — cover the majority of agent workflow needs.
- **AlphaCode / FunSearch** (DeepMind): Automated code search with evaluation-driven selection. Population-based strategies, but the core loop is: generate → evaluate → select.
- **Bayesian Optimisation**: The general framework for sequential experiment design under a metric. The experiment-loop template captures greedy hill-climbing; more sophisticated strategies (UCB, Thompson sampling) can be layered via defeasible rules.

---

## 2. Motivation

### 2.1 Why loops need first-class template support

An agent can already use `task assert`, evaluate-checks, and defeasible rules to build any of these loop patterns manually. But without templates and repeatable tasks, the agent must:

- Manage its own loop (claim → modify → run → parse → decide → unclaim/complete → claim again)
- Write the gating logic in a lifecycle script or inline
- Handle the "discard" or "iterate" case by reverting its own changes
- Track results in an ad-hoc format
- Decide how to name and organise N tasks upfront, or create them dynamically

This is friction. These three patterns are common enough — metric optimisation, quality improvement, parallel exploration — that they deserve templates that wire the plumbing together.

### 2.2 Repeatable tasks are the missing primitive

Hence's task lifecycle is linear: Backlog → Ready → InProgress → Done. Once completed, a task stays done. For the experiment and refinement loops, the iterating task must cycle:

```
Ready → InProgress → (evaluate) → Ready → InProgress → (evaluate) → ...
```

This is not a new lifecycle — it is the existing lifecycle with an automatic reset. When a task has `(repeatable "true")` in its metadata and is completed (or failed), the watch loop treats it as ready again for the next spawn cycle.

The alternative — creating N numbered tasks upfront — is arbitrary (how many?) and loses the semantic clarity of "this task repeats." Repeatable tasks are the minimal addition that enables indefinite loops within Hence's existing architecture.

### 2.3 Evaluate-checks are the keep/discard gate

REQ-005 defined evaluate-checks: named shell commands run in the worktree after agent execution, producing pass/fail results that feed into the evaluator's confidence score. If confidence falls below threshold, the evaluator recommends "failed" and the merge is skipped.

This mechanism serves as:

- **Experiment loop**: metric comparison gate (keep/discard)
- **Refinement**: quality gate (iterate/done)
- **Race**: not applicable (judge selects post-completion)

No new evaluation primitives are needed. Templates scaffold evaluate-check scripts appropriate to each pattern.

### 2.4 Domain generality

All three templates are domain-agnostic. The domain-specific knowledge lives in the agent's context prompt and the scaffolded scripts, not in hence.

---

## 3. Shared Primitives

These primitives are used across multiple templates and are specified here to avoid duplication.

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

### REQ-015.11: Auto-Merge Control Metadata

The system SHALL support an `(auto-merge "false")` metadata field on task definitions.

When a task with `(auto-merge "false")` completes successfully:
- The evaluator SHALL skip the branch merge to the integration branch.
- The task's worktree branch SHALL be preserved (not deleted).
- Downstream tasks can inspect the preserved branch.

When a task does not have `(auto-merge "false")`, behaviour is unchanged — successful completions merge to the integration branch as specified by REQ-005.

This primitive is used by the race template to preserve approach branches for the judge to inspect.

Trace:
- TEST-015.12
- ADR-015.6

---

## 4. Template: experiment-loop

Metric-driven hill-climbing. Agent modifies code, runs experiment, metric gate keeps/discards. Indefinite loop.

### 4.1 User Profiles

#### 4.1.1 ML Researcher (Primary)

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

#### 4.1.2 Performance Engineer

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

### 4.2 Happy Paths

#### 4.2.1 Happy Path: Single-Agent Experiment Loop (ML Training)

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
     -> hence agent spawn experiment.spl --agent claude --task baseline
     -> Agent runs train.py unmodified
     -> Evaluate-check parse-metric: grep '^val_bpb:' run.log -> exits 0
     -> Evaluator confidence >= threshold -> "completed"
     -> Merge: baseline branch merged to integration
     -> Results: "baseline  0.997900  44.0  keep  unmodified baseline" appended to results.tsv
     -> baseline task completed; experiment task becomes Ready

  2. First experiment iteration
     -> hence agent watch experiment.spl --spawn --agent claude
     -> Watch detects experiment task is Ready -> spawns
     -> Agent claims experiment-v1
     -> Agent modifies train.py (e.g., increases learning rate)
     -> Agent runs: uv run train.py > run.log 2>&1
     -> Evaluate-check parse-metric: exits 0 (metric line present)
     -> Evaluate-check metric-improved: ./check-metric.sh compares 0.993200 < 0.997900 -> exits 0
     -> Evaluator confidence >= threshold -> "completed"
     -> Merge: experiment branch merged to integration
     -> Results: "b2c3d4e  0.993200  44.2  keep  increase LR to 0.04" appended
     -> experiment task completed -> (repeatable) -> experiment task re-readied

  3. Second experiment iteration (regression)
     -> Watch detects experiment task is Ready again -> spawns
     -> Agent claims experiment-v2
     -> Agent modifies train.py (e.g., switches to GeLU activation)
     -> Agent runs training
     -> Evaluate-check metric-improved: ./check-metric.sh compares 1.005000 > 0.993200 -> exits 1
     -> Evaluator confidence < threshold -> "failed"
     -> No merge: worktree discarded
     -> Results: "c3d4e5f  1.005000  44.0  discard  switch to GeLU activation" appended
     -> experiment task failed -> (repeatable) -> experiment task re-readied
     -> Integration branch still at previous best

  4. Third experiment iteration (crash)
     -> Watch detects experiment task is Ready -> spawns
     -> Agent claims experiment-v3
     -> Agent modifies train.py (e.g., doubles model width)
     -> Agent runs training -> OOM crash, exit code != 0
     -> Evaluate-check parse-metric: grep finds no metric line -> exits 1
     -> Evaluator confidence = 0 -> "failed"
     -> No merge: worktree discarded
     -> Results: "d4e5f6g  0.000000  0.0  crash  double model width (OOM)" appended
     -> experiment task failed -> (repeatable) -> experiment task re-readied

  5. Loop continues indefinitely until user stops watch (Ctrl+C)

Postconditions:
  - results.tsv contains a complete experiment log (baseline + N experiments)
  - Integration branch contains cumulative kept changes (monotonically improving)
  - Git history shows each experiment as a separate commit on its experiment branch
  - Plan contains completion/failure facts for each version

Failure modes:
  - check-metric.sh itself crashes (e.g., results.tsv missing)
    -> Evaluate-check fails -> experiment treated as failed -> no merge -> loop continues
  - Agent produces invalid train.py (syntax error)
    -> Training script crashes -> same as crash path above
  - Supervisor detects agent stalled (idle timeout)
    -> Stale assertion defeats claim -> task re-readied -> next iteration proceeds
  - Agent exhausts max-retries
    -> Task permanently failed -> watch stops spawning for this task
    -> For experiment loops, set max-retries high (e.g., 1000) or use 0 for unlimited
```

#### 4.2.2 Happy Path: Baseline Establishment

```
Preconditions:
  - Fresh experiment-loop plan, no prior runs
  - Training script and data are ready

Steps:
  1. Agent spawns on baseline task
     -> hence agent spawn experiment.spl --task baseline
     -> Agent reads modifiable file, runs it unmodified
     -> Metric is parsed and recorded as the initial best value
     -> Baseline task completed

  2. Baseline completion gates experiment readiness
     -> (normally r-ready-experiment completed-baseline ready-experiment)
     -> Experiment task transitions from Backlog to Ready

Postconditions:
  - results.tsv exists with header and baseline row
  - best-metric.txt contains the baseline metric value
  - Experiment task is Ready for the loop to begin

Failure modes:
  - Training script fails on baseline run
    -> No metric recorded -> baseline task failed
    -> Experiment task stays in Backlog (dependency not met)
    -> User must fix setup before retrying
  - Metric not found in output (wrong grep pattern)
    -> parse-metric check fails -> baseline task failed
    -> User must fix evaluate-check configuration
```

### 4.3 Requirements

#### REQ-015.2: Experiment-Loop Plan Template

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

#### REQ-015.5: Integration Branch as Cumulative Best

For experiment-loop plans, the integration branch SHALL represent the cumulative best state.

- When an experiment is kept (evaluate-checks pass), the worktree is merged to the integration branch.
- When an experiment is discarded (evaluate-checks fail), the worktree is not merged and the integration branch is unchanged.
- Each subsequent experiment spawns from the current integration branch HEAD, which contains all previously kept changes.

This is not a new mechanism — it is the existing merge behaviour from REQ-005. This requirement documents the invariant that the integration branch is monotonically improving for experiment-loop plans.

Trace:
- TEST-015.5

#### REQ-015.6: Template Plan Metadata Fields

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

#### REQ-015.7: Context Prompt for Experiment Agents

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

## 5. Template: refinement

Quality-gated iterative improvement. Agent drafts, quality check gates, iterate until passing. The loop terminates via a defeater fact when quality criteria are met.

This template maps to Cook's `review` operator: work → review → gate → iterate, where the gate verdict determines whether to continue iterating.

### 5.1 User Profiles

#### 5.1.1 Developer (Primary)

```
# User: Developer
Role: A developer who wants an agent to iteratively improve code until it meets quality standards
Goals:
  - Agent produces a first draft, then iterates based on quality feedback
  - Quality check enforces standards (tests pass, lint clean, review criteria met)
  - Loop stops automatically when quality is achieved
  - Each iteration builds on the previous one (not starting from scratch)
Constraints:
  - Quality criteria defined in a check script (composable, editable)
  - Iteration count bounded by max-retries (default 5)
  - Agent context includes previous quality feedback for targeted improvement
Daily workflow:
  1. hence plan init --template refinement refine.spl
  2. Edit refine.spl: set task description, quality criteria in check-quality.sh
  3. hence agent watch refine.spl --spawn --agent claude
  4. Agent drafts, iterates, achieves quality -> loop stops
  5. Review final result on integration branch
```

#### 5.1.2 Technical Writer

```
# User: Technical Writer
Role: A writer using an agent to iteratively refine documentation
Goals:
  - Agent drafts documentation, quality check validates coverage and accuracy
  - Loop iterates until documentation meets acceptance criteria
  - Refinement feedback guides each iteration
Constraints:
  - check-quality.sh validates: all sections present, no TODO markers, examples compile
  - Max 5 iterations (diminishing returns beyond that)
Daily workflow:
  1. hence plan init --template refinement docs.spl
  2. Configure quality criteria and target files
  3. hence agent watch docs.spl --spawn --agent claude
  4. Review final documentation
```

### 5.2 Happy Path: Refinement Loop

```
Preconditions:
  - Agent has created plan: hence plan init --template refinement refine.spl
  - Agent has edited refine.spl meta to set task description and quality criteria
  - check-quality.sh is configured for the domain

Steps:
  1. Draft (one-shot)
     -> hence agent watch refine.spl --spawn --agent claude
     -> Watch detects task-draft is Ready -> spawns
     -> Agent claims task-draft
     -> Agent produces initial draft
     -> task-draft completed -> merge to integration
     -> task-refine becomes Ready (gated on completed-draft)

  2. First refinement iteration
     -> Watch detects task-refine is Ready -> spawns
     -> Agent claims refine-v1
     -> Agent reads integration branch (contains draft), makes improvements
     -> Evaluate-check quality-gate: ./check-quality.sh -> exits 1 (issues found)
     -> Quality feedback written to quality-feedback.txt
     -> Evaluator confidence < threshold -> "failed"
     -> No merge (draft preserved, refinement not merged)
     -> task-refine failed -> (repeatable) -> task-refine re-readied

  3. Second refinement iteration
     -> Watch detects task-refine is Ready -> spawns
     -> Agent claims refine-v2
     -> Context includes: iteration 2, quality feedback from v1
     -> Agent addresses feedback, makes targeted improvements
     -> Evaluate-check quality-gate: ./check-quality.sh -> exits 0 (quality achieved)
     -> Evaluator confidence >= threshold -> "completed"
     -> Merge: refinement merged to integration
     -> Post-evaluate: record-refinement.sh asserts (given quality-passed)
     -> Defeater d-quality-achieved fires: quality-passed defeats ready-refine
     -> task-refine no longer Ready -> loop stops

  4. Watch detects no ready tasks -> idles

Postconditions:
  - Integration branch contains draft + quality-approved refinements
  - Plan contains (given quality-passed) fact
  - refinement-log.tsv records each iteration's quality feedback and status

Failure modes:
  - check-quality.sh itself crashes
    -> Evaluate-check fails -> treated as quality not achieved -> iterate again
  - Agent exhausts max-retries (5 consecutive quality failures)
    -> Task permanently failed -> watch stops
    -> User reviews and either adjusts criteria or manually intervenes
  - Quality criteria are impossible to satisfy
    -> Same as max-retries exhaustion
```

### 5.3 Requirements

#### REQ-015.8: Refinement Plan Template

The system SHALL provide a `refinement` template via `hence plan init --template refinement <file>`.

The generated plan SHALL include:

1. **Task definitions**:
   - `task-draft`: one-shot task that produces the initial draft. Not repeatable.
   - `task-refine`: repeatable task with `(repeatable "true")` and quality-gate evaluate-check. Gated on `completed-draft`.

2. **Task metadata**:
   - `task-draft`: description, acceptance criteria, timeout.
   - `task-refine`: description, acceptance criteria, `(evaluate-check "quality-gate" "./check-quality.sh" 1.0)`, `(repeatable "true")`, `(max-retries "5")`, timeout.

3. **Termination mechanism**: A defeater rule that stops the refinement loop when quality is achieved:
   ```spl
   (except d-quality-achieved quality-passed ready-refine)
   (prefer d-quality-achieved r-ready-refine)
   ```
   The fact `(given quality-passed)` is asserted by the `record-refinement.sh` post-evaluate script when the quality check passes.

4. **Readiness rules**: draft always ready; refine ready after draft completed (unless defeated by quality-passed).

5. **Assignment rules**: both tasks assigned to a default agent.

6. **Scaffolded files**:
   - `check-quality.sh`: Quality gate script. Exits 0 if quality criteria met, exits 1 with feedback on stdout if not. Template version checks for TODO markers and runs tests.
   - `record-refinement.sh`: Post-evaluate lifecycle script. Records iteration result to `refinement-log.tsv`. On quality pass, asserts `(given quality-passed)` into the plan.

Trace:
- TEST-015.8
- CON-015.3
- ADR-015.5

#### REQ-015.9: Refinement Context Prompt

The context constructor SHALL include refinement context when assembling the prompt for `task-refine`:

- The current iteration number
- The quality feedback from the previous iteration (from `quality-feedback.txt`)
- The quality criteria (from plan metadata or check-quality.sh comments)
- Guidance: "Address the quality feedback from the previous iteration. Focus on the specific issues identified. The quality check will run again after your changes."

Trace:
- TEST-015.9

---

## 6. Template: race

Parallel approaches with judge selection. N agents work independently on the same problem, a judge agent inspects all approaches and picks the winner. Only the winning branch merges.

This template maps to Cook's `v3 pick` operator: N parallel worktrees → judge picks winner → merge winner.

### 6.1 User Profiles

#### 6.1.1 Tech Lead (Primary)

```
# User: Tech Lead
Role: A tech lead who wants to explore multiple implementation approaches in parallel
Goals:
  - Three agents independently tackle the same problem
  - A judge agent compares all approaches and selects the best
  - Only the winning approach merges to the integration branch
  - All approach branches are preserved for reference
Constraints:
  - Each approach runs in its own worktree (no interference)
  - Judge has read access to all approach branches
  - Hardcoded 3 approaches (edit SPL to add/remove)
Daily workflow:
  1. hence plan init --template race race.spl
  2. Edit race.spl: set task description, judge criteria
  3. hence agent watch race.spl --spawn --agent claude
  4. Three agents work in parallel
  5. All complete -> judge spawns, picks winner -> winner merges
  6. Review winning approach on integration branch
```

### 6.2 Happy Path: Race with Judge

```
Preconditions:
  - Agent has created plan: hence plan init --template race race.spl
  - Agent has edited race.spl meta to set task description and judge criteria

Steps:
  1. Parallel approach execution
     -> hence agent watch race.spl --spawn --agent claude
     -> Watch detects task-approach-a, task-approach-b, task-approach-c are Ready
     -> Spawns three agents (one per approach)
     -> Each agent works in its own worktree branch
     -> Each approach task has (auto-merge "false") -> branches preserved, not merged

  2. Approaches complete
     -> Agent A completes task-approach-a -> branch approach-a preserved
     -> Agent B completes task-approach-b -> branch approach-b preserved
     -> Agent C completes task-approach-c -> branch approach-c preserved
     -> All three completed -> task-judge becomes Ready
       (gated on completed-approach-a AND completed-approach-b AND completed-approach-c)

  3. Judge evaluation
     -> Watch detects task-judge is Ready -> spawns
     -> Agent claims task-judge
     -> Context includes: branches for all three approaches, judge criteria
     -> Agent reads each approach branch, compares implementations
     -> Agent writes verdict to judge-verdict.txt (e.g., "PICK approach-b")
     -> Post-evaluate: merge-winner.sh reads verdict, merges winning branch
     -> task-judge completed

  4. Winner merged
     -> merge-winner.sh merges approach-b to integration branch
     -> Other approach branches preserved for reference

Postconditions:
  - Integration branch contains the judge-selected winning approach
  - All approach branches preserved in git
  - judge-verdict.txt contains the reasoning and selection
  - Plan contains completion facts for all approaches and the judge

Failure modes:
  - One approach fails (agent crash, timeout)
    -> That approach branch is empty/partial
    -> Judge still spawns after all approaches resolve (completed or failed)
    -> Judge evaluates only completed approaches
    -> If no approaches completed, judge task has no viable candidates -> fails
  - Judge cannot decide (e.g., all approaches are equally bad)
    -> Judge should still PICK one; criteria guide the decision
    -> If judge fails to produce a valid PICK verdict, merge-winner.sh exits 1
    -> task-judge fails, user must intervene
  - merge-winner.sh merge conflict
    -> Script exits 1 -> task-judge fails
    -> User resolves conflict manually
```

### 6.3 Requirements

#### REQ-015.10: Race Plan Template

The system SHALL provide a `race` template via `hence plan init --template race <file>`.

The generated plan SHALL include:

1. **Task definitions**:
   - `task-approach-a`, `task-approach-b`, `task-approach-c`: three parallel approach tasks. Each has `(auto-merge "false")`. Not repeatable. No dependencies on each other.
   - `task-judge`: judge task, gated on all three approach tasks completing. Merges the winning branch.

2. **Task metadata**:
   - `task-approach-{a,b,c}`: description, acceptance criteria, `(auto-merge "false")`, timeout.
   - `task-judge`: description, acceptance criteria, evaluate-check for verdict validation, timeout.

3. **Readiness rules**: all approach tasks always ready (parallel); judge ready after all approaches completed.

4. **Assignment rules**: approach tasks assigned to agent pool; judge assigned to a designated judge agent (may be the same agent).

5. **Scaffolded files**:
   - `judge.sh`: Evaluate-check that validates the judge produced a valid `PICK approach-{a,b,c}` verdict in `judge-verdict.txt`.
   - `merge-winner.sh`: Post-evaluate lifecycle script. Reads `judge-verdict.txt`, merges the winning branch to integration.

6. **Hardcoded 3 approaches**: The template generates exactly 3 approach tasks. Users edit the SPL to add or remove approaches. Template parameterisation (variable N) is out of scope for v1.

Trace:
- TEST-015.12
- CON-015.4
- ADR-015.7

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

### CON-015.3: Refinement Template Output

The `hence plan init --template refinement <file>` command produces the following artifacts:

**Plan file** (`<file>`):

```spl
; =============================================================================
; Refinement Loop
; =============================================================================

(meta plan
  (title "Refinement Loop")
  (status "active")
  (created "<today>"))

; --- AGENTS ---
(given agent-refiner-available)

; --- TASKS ---
(given task-draft)
(given task-refine)

; --- TASK METADATA ---
(meta task-draft
  (description "Produce the initial draft")
  (acceptance "Draft complete and ready for quality review")
  (timeout "PT15M"))

(meta task-refine
  (description "Refine the draft based on quality feedback until quality criteria are met")
  (acceptance "Quality gate passes: check-quality.sh exits 0")
  (evaluate-check "quality-gate" "./check-quality.sh" 1.0)
  (repeatable "true")
  (max-retries "5")
  (timeout "PT10M"))

; --- DEPENDENCIES ---
(given no-deps-draft)

; --- READINESS RULES ---
(normally r-ready-draft
  (and task-draft no-deps-draft)
  ready-draft)

(normally r-ready-refine
  (and task-refine completed-draft)
  ready-refine)

; --- TERMINATION ---
; Quality achieved -> defeater stops the refinement loop
(except d-quality-achieved quality-passed ready-refine)
(prefer d-quality-achieved r-ready-refine)

; --- ASSIGNMENT RULES ---
(normally r-assign-draft
  (and ready-draft agent-refiner-available)
  assign-to-draft-refiner)

(normally r-assign-refine
  (and ready-refine agent-refiner-available)
  assign-to-refine-refiner)
```

**check-quality.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Quality gate for refinement loop.
# Exit 0 = quality criteria met (loop stops).
# Exit 1 = quality issues found (loop continues).
# Write feedback to quality-feedback.txt for the next iteration's context.

set -euo pipefail

FEEDBACK_FILE="quality-feedback.txt"
ISSUES=0

# --- Customize quality checks below ---

# Example: no TODO markers remaining
if grep -rn 'TODO\|FIXME\|HACK\|XXX' . --include='*.py' --include='*.rs' --include='*.ts' 2>/dev/null; then
  echo "ISSUE: TODO/FIXME markers found" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# Example: tests pass
if ! make test 2>/dev/null; then
  echo "ISSUE: Tests failed" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# Example: linter passes
if ! make lint 2>/dev/null; then
  echo "ISSUE: Linter failed" >> "$FEEDBACK_FILE"
  ISSUES=$((ISSUES + 1))
fi

# --- End customizable checks ---

if [ "$ISSUES" -gt 0 ]; then
  echo "Quality check failed: $ISSUES issue(s) found. See quality-feedback.txt"
  exit 1
else
  echo "Quality check passed"
  rm -f "$FEEDBACK_FILE"
  exit 0
fi
```

**record-refinement.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Post-evaluate lifecycle script for refinement loop.
# Records iteration result. On quality pass, asserts (given quality-passed)
# to trigger the defeater rule that stops the loop.

set -euo pipefail

LOG_FILE="refinement-log.tsv"
PLAN_FILE="${HENCE_PLAN:?HENCE_PLAN not set}"

# Initialise log if it doesn't exist
if [ ! -f "$LOG_FILE" ]; then
  echo -e "version\tstatus\tfeedback_summary" > "$LOG_FILE"
fi

VERSION="${HENCE_TASK_VERSION:-unknown}"
STATUS="${HENCE_EVAL_STATUS:-unknown}"

# Summarize feedback (first line, truncated)
FEEDBACK=""
if [ -f "quality-feedback.txt" ]; then
  FEEDBACK=$(head -1 quality-feedback.txt 2>/dev/null || echo "")
fi

echo -e "${VERSION}\t${STATUS}\t${FEEDBACK}" >> "$LOG_FILE"

# If quality passed, assert the termination fact
if [ "$STATUS" = "completed" ]; then
  hence task assert '(given quality-passed)' "$PLAN_FILE"
  echo "Quality achieved at iteration ${VERSION}. Loop will terminate."
fi
```

**Pre-conditions**: Plan file does not already exist.
**Post-conditions**: Plan file, `check-quality.sh` (executable), and `record-refinement.sh` (executable) are created.
**Error model**: If plan file already exists, exit with validation error.

Implements:
- REQ-015.8

Verified by:
- TEST-015.8

### CON-015.4: Race Template Output

The `hence plan init --template race <file>` command produces the following artifacts:

**Plan file** (`<file>`):

```spl
; =============================================================================
; Race: Parallel Approaches with Judge Selection
; =============================================================================

(meta plan
  (title "Race")
  (status "active")
  (created "<today>")
  (judge-criteria "Select the approach with the best balance of correctness, completeness, and code quality"))

; --- AGENTS ---
(given agent-racer-available)
(given agent-judge-available)

; --- TASKS ---
(given task-approach-a)
(given task-approach-b)
(given task-approach-c)
(given task-judge)

; --- TASK METADATA ---
(meta task-approach-a
  (description "Approach A: implement the solution independently")
  (acceptance "Working implementation committed to branch")
  (auto-merge "false")
  (timeout "PT30M"))

(meta task-approach-b
  (description "Approach B: implement the solution independently")
  (acceptance "Working implementation committed to branch")
  (auto-merge "false")
  (timeout "PT30M"))

(meta task-approach-c
  (description "Approach C: implement the solution independently")
  (acceptance "Working implementation committed to branch")
  (auto-merge "false")
  (timeout "PT30M"))

(meta task-judge
  (description "Compare all approach branches and select the best implementation")
  (acceptance "Valid PICK verdict in judge-verdict.txt; winning branch merged")
  (evaluate-check "verdict-valid" "./judge.sh" 1.0)
  (timeout "PT15M"))

; --- DEPENDENCIES ---
(given no-deps-approach-a)
(given no-deps-approach-b)
(given no-deps-approach-c)

; --- READINESS RULES ---
(normally r-ready-approach-a
  (and task-approach-a no-deps-approach-a)
  ready-approach-a)

(normally r-ready-approach-b
  (and task-approach-b no-deps-approach-b)
  ready-approach-b)

(normally r-ready-approach-c
  (and task-approach-c no-deps-approach-c)
  ready-approach-c)

; Judge is ready only after all approaches complete
(normally r-ready-judge
  (and task-judge completed-approach-a completed-approach-b completed-approach-c)
  ready-judge)

; --- ASSIGNMENT RULES ---
(normally r-assign-approach-a
  (and ready-approach-a agent-racer-available)
  assign-to-approach-a-racer)

(normally r-assign-approach-b
  (and ready-approach-b agent-racer-available)
  assign-to-approach-b-racer)

(normally r-assign-approach-c
  (and ready-approach-c agent-racer-available)
  assign-to-approach-c-racer)

(normally r-assign-judge
  (and ready-judge agent-judge-available)
  assign-to-judge-judge)
```

**judge.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Evaluate-check: validate that the judge produced a valid PICK verdict.
# Exit 0 = valid verdict, exit 1 = invalid or missing.

set -euo pipefail

VERDICT_FILE="judge-verdict.txt"

if [ ! -f "$VERDICT_FILE" ]; then
  echo "ERROR: $VERDICT_FILE not found. Judge must write its selection to this file." >&2
  exit 1
fi

# Extract PICK line
PICK_LINE=$(grep -i '^PICK ' "$VERDICT_FILE" | head -1)
if [ -z "$PICK_LINE" ]; then
  echo "ERROR: No 'PICK approach-{a,b,c}' line found in $VERDICT_FILE" >&2
  exit 1
fi

# Validate approach name
APPROACH=$(echo "$PICK_LINE" | awk '{print tolower($2)}')
case "$APPROACH" in
  approach-a|approach-b|approach-c)
    echo "Valid verdict: PICK $APPROACH"
    exit 0
    ;;
  *)
    echo "ERROR: Invalid approach '$APPROACH'. Must be approach-a, approach-b, or approach-c." >&2
    exit 1
    ;;
esac
```

**merge-winner.sh** (created alongside plan file):

```bash
#!/usr/bin/env bash
# Post-evaluate lifecycle script: merge the winning approach branch to integration.
# Reads the judge verdict and performs the merge.

set -euo pipefail

VERDICT_FILE="judge-verdict.txt"

if [ ! -f "$VERDICT_FILE" ]; then
  echo "ERROR: $VERDICT_FILE not found" >&2
  exit 1
fi

# Extract winning approach
APPROACH=$(grep -i '^PICK ' "$VERDICT_FILE" | head -1 | awk '{print tolower($2)}')
if [ -z "$APPROACH" ]; then
  echo "ERROR: No PICK verdict found in $VERDICT_FILE" >&2
  exit 1
fi

# Find the branch for the winning approach
# Branch naming convention: <plan-name>/<approach-name>
PLAN_NAME="${HENCE_PLAN_NAME:-race}"
WINNER_BRANCH="${PLAN_NAME}/${APPROACH}"

echo "Merging winner: $WINNER_BRANCH"

# Merge to integration branch
INTEGRATION_BRANCH="${HENCE_INTEGRATION_BRANCH:-integration}"
git checkout "$INTEGRATION_BRANCH"
git merge "$WINNER_BRANCH" -m "Merge winning approach: ${APPROACH} (judge selection)"

echo "Successfully merged $WINNER_BRANCH to $INTEGRATION_BRANCH"
```

**Pre-conditions**: Plan file does not already exist.
**Post-conditions**: Plan file, `judge.sh` (executable), and `merge-winner.sh` (executable) are created.
**Error model**: If plan file already exists, exit with validation error.

Implements:
- REQ-015.10

Verified by:
- TEST-015.12

---

## 8. Architecture Decisions

### ADR-015.1: Repeatable Tasks via Metadata, Not New Task State

**Context**: The experiment and refinement loops require tasks that cycle back to Ready after completion. Two approaches:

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

### ADR-015.5: Refinement Terminates via Defeater Fact, Not Metadata Mutation

**Context**: The refinement loop must stop when quality criteria are met. Two approaches:

1. **Metadata mutation**: When quality passes, a lifecycle script modifies the task's `(repeatable "true")` to `(repeatable "false")`, stopping the loop.
2. **Defeater fact**: When quality passes, a lifecycle script asserts `(given quality-passed)`. A defeater rule `(except d-quality-achieved quality-passed ready-refine)` defeats the readiness rule, stopping the loop.

**Decision**: Defeater fact (option 2).

**Rationale**:
- Defeasible logic is Hence's native control mechanism. The plan declares what conditions stop the loop; the reasoner enforces it. This is the same pattern used for blocking experiments when baseline fails.
- Dynamically editing task metadata would break plan immutability — a core invariant. Plans are append-only (facts are asserted, never retracted). Metadata mutation introduces a fundamentally different model.
- The defeater approach is transparent: `hence plan explain` shows why `ready-refine` is defeated, and the user can see `quality-passed` as a plan fact.
- The pattern generalises: any stopping condition can be expressed as a fact + defeater, without touching the loop primitive.

**Trade-offs**:
- Pro: Uses existing defeasible logic machinery. No new concepts.
- Pro: Transparent — explain shows the reasoning chain.
- Pro: Composable — additional stopping conditions are additional defeater rules.
- Con: Requires a lifecycle script to assert the fact, adding a step. Mitigation: the template scaffolds `record-refinement.sh` which handles this automatically.
- Con: The fact is irrevocable (append-only). Once `quality-passed` is asserted, the loop cannot be restarted without a new plan. Mitigation: this is the desired behaviour. Restarting refinement is a new task, not the same task.

### ADR-015.6: Race Uses auto-merge Metadata, Not New Task State

**Context**: Race approach tasks must complete without merging to the integration branch (branches preserved for judge). Two approaches:

1. **New task state**: Add a `CompletedUnmerged` state to the lifecycle.
2. **Metadata flag**: Add `(auto-merge "false")` to task metadata; the evaluator skips the merge step.

**Decision**: Metadata flag (option 2).

**Rationale**: Same reasoning as ADR-015.1 — scheduling/merge concerns belong in metadata, not in the task state machine. The evaluator already has the merge step; checking for `(auto-merge "false")` before merging is a one-line change to `evaluator.rs`.

**Trade-offs**:
- Pro: No lifecycle state machine changes. Localised to evaluator merge logic.
- Pro: Composable — any task in any plan can opt out of auto-merge.
- Con: "Completed but unmerged" is implicit. Mitigation: board can show `[no-merge]` annotation.

### ADR-015.7: Race Hardcodes 3 Branches

**Context**: The race template must generate N approach tasks. Should N be parameterised?

**Decision**: Hardcode 3 branches. Users edit SPL to customise.

**Rationale**:
- Template parameterisation (variable N, conditional generation) adds complexity to the template engine that is not justified for v1.
- SPL is human-readable and editable. Adding or removing an approach task is straightforward: copy/paste a task definition, readiness rule, and assignment rule.
- 3 is a reasonable default: enough diversity for meaningful comparison, not so many as to waste compute.
- Cook's `v3` operator defaults to 3 for the same reason.

**Trade-offs**:
- Pro: Simple template implementation. No parameterisation logic.
- Pro: Users learn SPL structure by editing the template output.
- Con: Users who want 5 or 7 approaches must manually edit. Mitigation: the pattern is repetitive and easy to extend.

---

## 9. Test Specifications

### TEST-015.1: Repeatable Task Metadata Recognition

**Scenario**: A plan contains a task with `(repeatable "true")` in its metadata.

**Steps**:
1. Create a plan with `(meta task-experiment (repeatable "true"))`
2. Query task metadata via `hence plan board`
3. Verify the task shows a `[repeatable]` annotation

**Expected**: Board output includes `[repeatable]` for the task. Task metadata is queryable.

**Verifies**: REQ-015.1

### TEST-015.2: Experiment-Loop Template Scaffold Correctness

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

### TEST-015.8: Refinement Template Scaffold Correctness

**Scenario**: User creates a plan from the refinement template.

**Steps**:
1. Run `hence plan init --template refinement test.spl`
2. Verify `test.spl` exists and passes `hence plan validate test.spl`
3. Verify `check-quality.sh` exists and is executable
4. Verify `record-refinement.sh` exists and is executable
5. Verify plan contains `task-draft`, `task-refine`, readiness rules, defeater rule
6. Verify `task-refine` has `(repeatable "true")` in metadata
7. Verify defeater rule `d-quality-achieved` exists and defeats `ready-refine`

**Expected**: All artifacts created, plan validates, correct structure including defeater.

**Verifies**: REQ-015.8

### TEST-015.9: Refinement Context Includes Quality Feedback

**Scenario**: Agent context prompt includes iteration number and quality feedback.

**Steps**:
1. Set up refinement plan with draft completed and quality-feedback.txt containing "ISSUE: Tests failed"
2. Spawn refine-v2 with `--show-prompt`
3. Verify prompt includes: iteration number (2), quality feedback content, guidance

**Expected**: Context prompt contains refinement-specific information including previous feedback.

**Verifies**: REQ-015.9

### TEST-015.10: Refinement Loop Terminates on Quality Pass

**Scenario**: Quality check passes, defeater fact asserted, loop stops.

**Steps**:
1. Set up refinement plan with draft completed
2. Spawn refine-v1, quality check fails → re-readied
3. Spawn refine-v2, quality check passes → completed
4. Post-evaluate: `record-refinement.sh` asserts `(given quality-passed)`
5. Verify `hence plan board` shows `task-refine` is no longer Ready
6. Verify watch loop does not spawn again

**Expected**: `(given quality-passed)` defeats `ready-refine`, loop terminates.

**Verifies**: REQ-015.8

### TEST-015.11: Refinement Max-Retries Exhaustion

**Scenario**: Quality never passes, max-retries reached.

**Steps**:
1. Set up refinement plan with `(max-retries "3")` and draft completed
2. Spawn refine-v1: quality fails
3. Spawn refine-v2: quality fails
4. Spawn refine-v3: quality fails (consecutive failure count = 3)
5. Verify task is permanently failed
6. Verify watch loop does not spawn again

**Expected**: After 3 consecutive quality failures, task is permanently failed.

**Verifies**: REQ-015.8

### TEST-015.12: Race Template Scaffold Correctness

**Scenario**: User creates a plan from the race template.

**Steps**:
1. Run `hence plan init --template race test.spl`
2. Verify `test.spl` exists and passes `hence plan validate test.spl`
3. Verify `judge.sh` exists and is executable
4. Verify `merge-winner.sh` exists and is executable
5. Verify plan contains `task-approach-a`, `task-approach-b`, `task-approach-c`, `task-judge`
6. Verify approach tasks have `(auto-merge "false")` in metadata
7. Verify judge task is gated on all three approaches completing

**Expected**: All artifacts created, plan validates, correct structure.

**Verifies**: REQ-015.10, REQ-015.11

### TEST-015.13: Race Auto-Merge Suppression

**Scenario**: Approach tasks complete without merging to integration branch.

**Steps**:
1. Set up race plan
2. Spawn and complete task-approach-a
3. Verify approach-a branch exists
4. Verify integration branch HEAD is unchanged (no merge occurred)

**Expected**: `(auto-merge "false")` prevents branch merge. Branch preserved.

**Verifies**: REQ-015.11

### TEST-015.14: Race Judge Selects Winner

**Scenario**: Judge evaluates approaches and selects a winner.

**Steps**:
1. Set up race plan, all three approaches completed
2. Spawn judge
3. Judge writes `PICK approach-b` to `judge-verdict.txt`
4. `judge.sh` evaluate-check validates verdict → exits 0
5. `merge-winner.sh` merges approach-b branch to integration
6. Verify integration branch contains approach-b changes

**Expected**: Judge verdict is validated, winning branch merged.

**Verifies**: REQ-015.10

### TEST-015.15: Race Judge Invalid Verdict

**Scenario**: Judge produces an invalid verdict.

**Steps**:
1. Set up race plan, all three approaches completed
2. Spawn judge
3. Judge writes `PICK approach-d` (invalid) to `judge-verdict.txt`
4. `judge.sh` evaluate-check → exits 1 (invalid approach name)
5. task-judge fails
6. Integration branch unchanged

**Expected**: Invalid verdict caught by evaluate-check. No merge. Judge task fails.

**Verifies**: REQ-015.10

---

## 10. Observability

### OBS-015.1: Experiment Iteration Events

Each experiment iteration SHALL emit NDJSON events (per REQ-005 event protocol):

| Event | Fields | When |
|-------|--------|------|
| `experiment_start` | `task`, `version`, `agent`, `best_metric` | Experiment spawned |
| `experiment_metric` | `task`, `version`, `metric_name`, `metric_value` | Metric parsed from run.log |
| `experiment_result` | `task`, `version`, `status` (`keep`/`discard`/`crash`), `metric_value`, `best_metric` | Evaluation complete |
| `experiment_best_updated` | `task`, `version`, `old_best`, `new_best` | Best metric improved |

### OBS-015.2: Results and Logs as Audit Trails

| Template | Audit file | Columns |
|----------|-----------|---------|
| experiment-loop | `results.tsv` | commit, metric, status, description |
| refinement | `refinement-log.tsv` | version, status, feedback_summary |
| race | `judge-verdict.txt` | Free-form reasoning + PICK line |

These files serve as human-readable audit logs for post-workflow analysis.

---

## 11. Non-Functional Requirements

### NFR-015.1: Template Initialisation Time

Template initialisation (`hence plan init --template <name>`) SHALL complete in <= 100ms on commodity hardware for all three templates.

Trace:
- TEST-015.2, TEST-015.8, TEST-015.12 (implicitly — test will fail if init is excessively slow)

### NFR-015.2: Watch Loop Overhead

The watch loop's repeatable task detection SHALL add <= 10ms per re-evaluation cycle. The dominant cost of each cycle is plan loading and reasoning, not repeatable task detection.

### NFR-015.3: Audit File Append Performance

Appending a row to results/log TSV files SHALL complete in <= 50ms. File locking (if added for multi-agent in future) SHALL not increase this beyond 200ms under contention.

---

## 12. Out of Scope

The following are explicitly out of scope for SPEC-015 v1:

1. **Multi-agent concurrent experiment loops** — multiple agents writing to the same results.tsv. Requires file locking or per-agent result files. Deferred to future work.
2. **Sophisticated search strategies** — UCB, Thompson sampling, evolutionary selection. The experiment-loop template provides greedy hill-climbing. More advanced strategies can be layered via plan rules and agent context.
3. **Metric visualisation** — plotting results over time. The TSV format is compatible with standard tools (pandas, matplotlib). Hence does not need a built-in visualiser.
4. **Automatic stopping conditions for experiment-loop** — "stop when metric reaches X" or "stop after N iterations with no improvement." These can be implemented via lifecycle scripts that assert facts (as demonstrated by the refinement template's quality-passed pattern).
5. **Multi-metric Pareto optimisation** — optimising multiple metrics simultaneously. The template supports a single primary metric. Multi-metric comparison can be implemented in `check-metric.sh`.
6. **Template parameterisation** — variable number of race branches, configurable max-iterations at init time. Users edit the generated SPL. Parameterisation deferred to future template engine work.
7. **Distributed coordination** — splitting work across machines. Requires hence.run or P2P sync.

---

## 13. Future Work

### 13.1 Defeasible Experiment Strategy

Plan rules could guide the agent's choice of what to try next, based on accumulated findings:

```spl
; Default: try architecture changes
(normally r-try-arch ready-experiment try-architecture)

; If last 3 arch changes failed, try optimizer changes instead
(except d-arch-exhausted arch-fail-streak try-architecture)
(normally r-try-optim arch-fail-streak try-optimizer)
```

This bridges the experiment loop (SPEC-015) with the exploration workflow (SPEC-014): experiment results generate defeasible facts that reshape the search strategy.

### 13.2 Process Mining on Experiment History

Hence's `learn extract-log` and `learn rules` commands (REQ-001) could mine `results.tsv` to discover patterns:

- "Increasing learning rate after reducing depth usually improves BPB"
- "Architecture changes crash 40% of the time but yield 2x improvement when they work"

Learned rules feed back into the plan as defeasible heuristics for future runs.

### 13.3 Automatic Stopping Conditions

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

### 13.4 Multi-Agent Parallel Search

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

### 13.5 Refinement with Multiple Quality Dimensions

Multiple independent quality checks with separate defeaters:

```spl
(except d-tests-pass tests-passed ready-refine-tests)
(except d-lint-pass lint-passed ready-refine-lint)
```

Each quality dimension has its own repeatable task and defeater, converging when all dimensions pass.

### 13.6 Race with Tournament Brackets

For large search spaces, a tournament bracket structure:

```
Round 1: 8 approaches → 4 winners
Round 2: 4 winners → 2 winners
Final:   2 winners → 1 champion
```

Each round is a race template with the judge selecting winners for the next round.
