# SPEC-017: Autonomous Learning Architecture — Takeaways for Hence

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-017 |
| **Title** | Autonomous Learning Architecture — Takeaways for Hence |
| **Version** | 1.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-18 |
| **Author** | agent:claude |
| **Source paper** | Dupoux, LeCun & Malik (2026). "Why AI Systems Don't Learn and What to Do About It: Lessons on Autonomous Learning from Cognitive Science." arXiv:2603.15381 |
| **Crawled via** | `ar-crawl crawl https://arxiv.org/html/2603.15381` |
| **Repository** | `hence` (CLI) |

---

## 1. Paper Summary

The paper proposes a three-system architecture for autonomous learning in AI, inspired by cognitive science:

| System | Role | AI Analogue |
|--------|------|-------------|
| **System A** | Learning from observation — builds statistical/predictive world models from passive sensory input | Self-supervised learning, world models (Dreamer, V-JEPA, MuZero) |
| **System B** | Learning from action — adjusts behaviour against feedback to achieve goals | Reinforcement learning, policy optimisation |
| **System M** | Meta-control — coordinates A and B by routing data, modulating objectives, switching modes | No unified analogue exists today; fragments scattered across active learning, curriculum learning, intrinsic motivation, meta-learning |

**Core thesis**: Current AI systems outsource learning to human experts (data curation, training recipes, fine-tuning pipelines). Autonomous learning requires internalising that control loop via System M — a control plane that monitors low-dimensional telemetry (prediction error, uncertainty, novelty) and dynamically assembles learning/inference pipelines without touching high-bandwidth data directly.

**Bootstrapping**: The authors propose bilevel optimisation inspired by evolution/development — an outer loop optimises the genetic code (architecture + System M + initial weights) while an inner loop runs a full "life cycle" where the agent learns autonomously. Only the fitness function and environments are handcrafted.

**Key limitation acknowledged**: Fully autonomous broad-scope learning is likely decades away. The value is in the unified conceptual framework.

---

## 2. Relevance to Hence

Hence is a **meta-control system for multi-agent task coordination**. It does not process high-bandwidth data. It routes tasks, monitors status, switches agents between modes, and assembles workflows from logical rules. This maps directly onto the paper's System M architecture.

The table below maps the paper's System M capabilities to Hence's existing and potential features:

| System M Capability | Paper Description | Hence Mapping |
|---------------------|-------------------|---------------|
| **Input selection** | Route specific data streams to specific learners based on epistemic signals | `assign-to-TASK-AGENT` rules route tasks to agents based on defeasible logic conditions |
| **Mode switching** | Toggle between observation, action, imagination, communication modes | Task lifecycle states (`ready → claimed → blocked → complete`) + `what-if` hypothetical reasoning |
| **Loss/reward modulation** | Adjust objectives dynamically based on meta-signals | Rule superiority (`sup(r1, r2)`) dynamically defeats lower-priority objectives; `task assert` injects new facts that change the reasoning landscape |
| **Epistemic monitoring** | Track prediction error, confidence, learning gain, novelty | `explain`, `why-not`, `require` — agents can query their own epistemic state about the plan |
| **Imagination/planning** | Learn from internally generated scenarios without execution | `what-if` queries: hypothetical fact injection to explore consequences without committing |
| **Communication routing** | Route communicative signals with epistemic vigilance | Agent identity (Ed25519 keys) + trust via defeasible rules — assertions carry provenance |
| **Pipeline assembly** | Dynamically connect/disconnect processing stages | Plan rules dynamically unlock/block task pipelines; `task assert` restructures the active plan |

---

## 3. Concrete Takeaways

### OBS-017-A: Hence Already Is a System M

**Observation**: The paper describes System M as a control plane that (1) monitors low-dimensional telemetry, (2) outputs meta-actions that open/close data pathways, (3) dynamically assembles pipelines, and (4) never touches high-bandwidth data directly. Hence's architecture matches this description precisely — it reasons over task state and agent availability using defeasible logic, producing routing decisions that orchestrate agent work without processing the work's content.

**Implication**: Hence's positioning should explicitly reference the System M framing. It validates the architectural choice of separating coordination logic from execution. The paper provides academic grounding for the claim that a dedicated meta-control plane is necessary and that current AI lacks one.

### OBS-017-B: Epistemic Signals as First-Class Plan Inputs

**Observation**: System M relies on epistemic meta-signals — prediction error, uncertainty, learning gain, novelty — to make routing decisions. Currently, Hence agents report binary state transitions (claimed, blocked, complete) and free-form assertions. There is no structured vocabulary for epistemic signals.

**Implication**: Hence could benefit from a standard vocabulary for agents to report confidence, uncertainty, surprise, and learning gain as structured assertions. This would enable plans to write rules like:

```spl
;; If agent reports high uncertainty, escalate to senior agent
(rule r-escalate
  (confidence agent-junior low)
  (task-REVIEW ready)
  =>
  (assign-to-REVIEW-senior))

(sup r-escalate r-default-assign)
```

**Candidate requirement**: REQ-017-A — Structured epistemic assertion vocabulary.

### OBS-017-C: Imagination Mode via What-If Composition

**Observation**: The paper describes "learning from imagination" — using internal simulation (memory replay, counterfactual reasoning) to learn without acting. Hence already has `what-if` queries, but they are single-shot: one hypothetical fact set, one result. The paper's imagination mode involves *iterative* internal simulation — chains of hypotheticals where each step's output feeds the next.

**Implication**: A compositional `what-if` — where agents can chain hypothetical reasoning steps — would give Hence a lightweight imagination mode. An agent could explore multi-step futures ("if I complete task A, what unlocks? If I then assert finding X, what changes?") without modifying the plan.

**Candidate requirement**: REQ-017-B — Compositional what-if queries (multi-step hypothetical reasoning).

### OBS-017-D: Curriculum and Progressive Disclosure in Plans

**Observation**: The paper emphasises developmental curricula — organisms don't face full environment complexity at birth. Critical periods, progressive sensory acuity, and staged motor freedom create a learning curriculum. Current Hence plans are flat: all tasks and rules are visible from the start.

**Implication**: Plans could support **staged disclosure** — rules that activate only after certain milestones, gradually increasing plan complexity. This is already partially possible via defeasible rules (a rule only fires when its preconditions hold), but an explicit `(meta phase ...)` construct would make curricula a first-class concept.

**Candidate requirement**: REQ-017-C — Plan phases / staged disclosure for progressive task complexity.

### OBS-017-E: Active Learning — Agent-Driven Task Discovery

**Observation**: System B helps System A through "active self-supervised learning" — the agent explicitly optimises what data to collect next, rather than passively consuming a fixed dataset. In Hence, tasks are defined upfront in the plan. Agents execute but don't propose new tasks.

**Implication**: `plan decompose` (SPEC-012) already moves toward agent-generated subtasks. The paper validates extending this: agents should be able to propose new tasks, new rules, and new assignments based on what they discover — the plan becomes a living document that the agents actively shape, not just consume.

**Existing coverage**: SPEC-012 (plan decompose), SPEC-014 (discovery plans). These should be understood as Hence's active learning primitives.

### OBS-017-F: Bilevel Optimisation — Plan Templates as Genetic Code

**Observation**: The paper's evolutionary outer loop optimises the "genetic code" (architecture + initial parameters + System M) while the developmental inner loop runs autonomous learning. In Hence terms: **plan templates** are the genetic code, and **plan execution** is the developmental inner loop.

**Implication**: A feedback loop where completed plan executions inform template refinement maps directly onto the bilevel framework. Hence could track which plan structures lead to successful outcomes (tasks completed, few blocks, low agent uncertainty) and use that signal to improve templates. This is a long-horizon feature but architecturally aligned.

**Candidate requirement**: REQ-017-D — Plan execution telemetry for template refinement (outer-loop learning).

### OBS-017-G: Trust and Epistemic Vigilance

**Observation**: The paper notes that biological meta-control modulates learning strength by perceived teacher trustworthiness ("epistemic vigilance"). In multi-agent coordination, not all agents are equally reliable. An agent that frequently produces blocked tasks or low-confidence assertions should have its inputs weighted differently.

**Implication**: Hence's defeasible logic already supports this — you can write superiority rules that prefer one agent's conclusions over another's. But there is no mechanism for *automatically* adjusting trust based on track record. Agent reputation derived from plan execution history would close this gap.

**Candidate requirement**: REQ-017-E — Agent reputation signals derived from execution history.

---

## 4. Candidate Requirements Summary

| ID | Title | Priority | Complexity | Depends On |
|----|-------|----------|------------|------------|
| REQ-017-A | Structured epistemic assertion vocabulary | Medium | Low | — |
| REQ-017-B | Compositional what-if queries | Medium | Medium | — |
| REQ-017-C | Plan phases / staged disclosure | Low | Medium | — |
| REQ-017-D | Plan execution telemetry for template refinement | Low | High | REQ-017-A |
| REQ-017-E | Agent reputation signals from execution history | Low | High | REQ-017-A |

**Note**: REQ-017-A (epistemic vocabulary) is the enabling primitive — it unlocks the value of C, D, and E. It is also the lowest-complexity item. If any work proceeds from this spec, it should start there.

---

## 5. Architecture Decision Context

### ADR-017-A: Hence as an Explicit System M Implementation

**Context**: The paper identifies a gap in AI — no unified meta-control plane exists. Hence already fills this role for task coordination but does not frame itself in these terms.

**Decision**: Adopt the System M framing in Hence's positioning and documentation. This does not require code changes but provides a rigorous theoretical foundation for the tool's design rationale.

**Consequences**:
- Validates the separation of coordination logic from execution — a core Hence principle
- Provides vocabulary (epistemic signals, mode switching, pipeline assembly) for discussing future features
- Connects Hence to active research in autonomous learning, cognitive science, and meta-learning
- Risk: over-claiming. Hence is a System M for *task coordination*, not for the full sensorimotor learning loop the paper describes. Framing should be precise about scope.

### ADR-017-B: Epistemic Signals Before Automation

**Context**: Multiple candidate requirements (REQ-017-A through E) form a dependency chain. The temptation is to build the full stack. The paper itself acknowledges the integrated system is decades away.

**Decision**: Prioritise structured epistemic assertions (REQ-017-A) as a standalone, immediately useful primitive. Defer automation (reputation, template refinement) until there is execution data to learn from.

**Rationale**: Follows the paper's own developmental curriculum principle — start simple, increase complexity as the system matures and data accumulates. Also follows USDD's anti-slop bias: don't build automation before the manual process is understood.

---

## 6. Open Questions

1. **Vocabulary design**: What epistemic signals should be standardised? Candidates from the paper: `confidence` (high/medium/low), `uncertainty` (quantified or categorical), `novelty` (boolean or graded), `learning-gain` (delta metric). Should these be free-form assertions or a constrained schema?

2. **Compositional what-if scope**: Should multi-step what-if be a single command with a sequence of fact-sets, or an interactive REPL mode? The REPL already exists — perhaps it just needs explicit "hypothetical session" semantics.

3. **Phase construct**: Is `(meta phase ...)` the right encoding, or should phases emerge naturally from rule preconditions (as they largely do today)? Adding explicit phases risks over-structuring plans.

4. **Evaluation**: The paper proposes "unit tests" (component) and "integration tests" (end-to-end learning speed). How should Hence evaluate whether epistemic signals actually improve coordination outcomes? This needs experiment design before implementation.

---

## 7. Relationship to Existing Specs

| Spec | Relationship |
|------|-------------|
| SPEC-012 (plan decompose) | Agent-driven task discovery — the paper's "active learning" maps here |
| SPEC-014 (discovery plans) | Plans that evolve during execution — aligns with System M's dynamic pipeline assembly |
| SPEC-015 (experiment loop) | Bilevel optimisation's inner loop — experiment execution with feedback |
| SPEC-016 (riff) | Structured brainstorming using TRIZ — the paper's "imagination mode" has conceptual overlap |
| REQ-002 (abductive planning) | `require` queries perform abduction — the paper frames this as "what facts are needed" epistemic signalling |

---

**END OF SPEC**
