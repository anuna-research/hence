# SPEC-016: Riff — TRIZ-Structured Socratic Brainstorming Plugin

## Information Table

| Field | Value |
|-------|-------|
| **Document ID** | SPEC-016 |
| **Title** | Riff — TRIZ-Structured Socratic Brainstorming Plugin |
| **Version** | 2.0.0 |
| **Status** | Draft |
| **Created** | 2026-03-13 |
| **Author** | agent:claude |
| **Repository** | `hence` (CLI) — `plugins/riff/` |
| **Depends on** | SPEC-014 (discovery plans, journal/findings commands) |

---

## 1. Overview

Specifications begin with understanding. Before tasks, dependencies, and assignments, someone must explore a problem space — identify tensions, surface assumptions, and generate candidate approaches. Today this happens outside hence: in notebooks, whiteboards, or unstructured conversations. The insights produced are disconnected from the plan that eventually results.

`hence riff` is a plugin command for interactive brainstorming that uses the 40 TRIZ Inventive Principles as structured thinking lenses, delivered through Socratic questioning. It sits upstream of specification and planning — it is the tool for the moment when you know the problem but not the shape of the solution.

The command randomly selects TRIZ principles, presents them as open-ended questions contextualised to the user's problem, and captures responses in a literate-programming-style markdown document with embedded SPL blocks. The prose is primary — readable, shareable, renderable anywhere — while the SPL blocks are extractable for machine processing. Each session builds a trail of explored ideas queryable via `hence plan findings`.

As a plugin, `riff` lives in `plugins/riff/` in the hence repository and is distributed as a standalone `hence-riff` binary. It follows the git-style external command convention defined in SPEC-008: when a user runs `hence riff`, hence discovers the `hence-riff` executable on PATH and dispatches to it via Clap's `external_subcommand` mechanism. The plugin has no imports from hence core — it writes standard markdown with embedded SPL. The integration surface is: (1) `hence-riff --batch` shells out to `hence llm prompt` for LLM-generated responses, and (2) `hence plan findings` accepts `.md` files by extracting their SPL blocks (a small enhancement to core).

### 1.1 Why Literate Markdown

Brainstorming output is fundamentally prose. The insight is in the response, not in a fact name like `discovery-riff-3`. A pure SPL file buries the content in comments while the machine-readable facts carry no semantic meaning.

A markdown file with fenced SPL blocks inverts this: the narrative is first-class (headings, questions, responses in plain text), and the structured plan data is embedded but extractable. This follows the literate programming tradition (Knuth, Org-mode, Jupyter): the document is written for humans, with machine-processable fragments woven in.

Practically, this means:
1. **Readable by default** — open the `.md` file in any editor, viewer, or GitHub
2. **Shareable** — paste into a PR description, send to a teammate, no tooling required
3. **Machine-processable** — `hence` extracts the ` ```spl ` blocks for plan queries and deprioritisation
4. **One file** — no sync problem between a prose artifact and a plan artifact

### 1.2 Why TRIZ

Genrich Altshuller's Theory of Inventive Problem Solving (TRIZ) distils 40 principles from the analysis of thousands of patents. Each principle is a generalised strategy for resolving contradictions — situations where improving one aspect of a system worsens another. The principles are domain-independent: they work as well for software architecture as for mechanical engineering, because they operate on the structure of problems, not their subject matter.

TRIZ is not a creativity technique that asks "what if anything were possible?" It asks "what specific structural move resolves this tension?" This makes it well-suited to structured brainstorming: the principles constrain the search space without constraining the answers.

### 1.3 Why Socratic Dialogue

Telling someone "apply Segmentation" is unhelpful. Asking "what are the independent parts of this problem — can any be solved separately?" forces the respondent to map the abstraction onto their specific situation. The question format:

1. Forces engagement with the principle rather than passive acknowledgment
2. Produces concrete, problem-specific responses rather than generic agreement
3. Creates a natural capture point — the response *is* the discovery
4. Prevents premature convergence — questions open the space, they don't close it

### 1.4 Why Random Selection

Brainstorming suffers from two failure modes: exhaustive enumeration (40 principles in sequence is tedious and loses energy) and cherry-picking (choosing "relevant" principles reinforces existing mental models). Random selection avoids both: it presents unexpected lenses that force lateral thinking, and it limits session length to a manageable number of rounds.

Principles already explored in the plan file are deprioritised, so repeated sessions cover new ground without repetition.

---

## 2. User Profiles

### 2.1 Problem Owner

```
# User: Problem Owner
Role: Engineer, architect, or product person exploring a problem space before writing a spec
Goals:
  - Systematically explore a problem from multiple angles
  - Surface assumptions and tensions they haven't considered
  - Capture insights in a form that feeds into specification work
  - Avoid both blank-page paralysis and premature convergence
Constraints:
  - Does not need to know TRIZ — the command presents principles as plain questions
  - May not know SPL — responses are captured automatically
  - Wants short, focused sessions (3-7 rounds), not exhaustive enumeration
  - May run multiple sessions on the same problem over days
Daily workflow:
  1. Has a problem or opportunity in mind, not yet formalised
  2. Runs hence riff to explore the space
  3. Responds to Socratic questions with concrete thinking
  4. Reviews captured discoveries
  5. Eventually uses the accumulated insights to write a specification
```

### 2.2 Facilitator Agent

```
# User: Facilitator Agent
Role: LLM agent using riff as part of an automated exploration workflow
Goals:
  - Apply structured brainstorming to a problem described in a plan
  - Generate diverse candidate approaches before committing to one
  - Record the exploration trail for human review
Constraints:
  - Needs non-interactive mode (--batch) for automated pipelines
  - Responses should be assertable as SPL discoveries
  - Must work with existing plan files that have a problem statement in (meta plan ...)
Daily workflow:
  1. Read problem statement from plan metadata
  2. Run hence riff --batch to generate TRIZ-prompted responses
  3. Human reviews captured discoveries before spec work begins
```

---

## 3. Happy Paths

### 3.1 Happy Path: Interactive Brainstorming Session

```
Preconditions:
  - User has a problem to explore
  - No existing ideation file required (riff can create one)

Steps:
  1. User runs: hence riff "How should we handle auth for multi-tenant APIs?"
     → hence creates handle-auth-ideation.md
     → Displays: "Created handle-auth-ideation.md"
     → Displays: "Starting ideation session. 5 rounds. Press Ctrl-C to stop early."
     → Writes initial markdown header to file:

        # Ideation: How should we handle auth for multi-tenant APIs?

        **Date:** 2026-03-13 | **Rounds:** 5 | **Pool:** curated

        ```spl
        (meta plan
          (id "handle-auth-ideation")
          (title "Ideation: How should we handle auth for multi-tenant APIs?")
          (status "exploring"))
        ```

  2. Round 1 — hence randomly selects TRIZ #13 (The Other Way Round)
     → Calls hence llm prompt to generate a contextualised question
     → Displays:
        "== Round 1/5 — The Other Way Round (#13) ==
         Your design assumes the platform owns the auth flow for every
         tenant. What if tenants brought their own identity provider
         and your platform only validated externally-issued tokens?

         Your thinking: "
     → User types: "Tenants could bring their own IdP. We just validate
        tokens. That pushes the complexity to them but simplifies our surface."

  3. hence appends a round section to handle-auth-ideation.md:

        ## Round 1 — The Other Way Round (#13)

        **Q:** Your design assumes the platform owns the auth flow for
        every tenant. What if tenants brought their own identity provider
        and your platform only validated externally-issued tokens?

        Tenants could bring their own IdP. We just validate tokens. That
        pushes the complexity to them but simplifies our surface.

        ```spl
        (claims agent:riff
          :at "2026-03-13T10:15:00"
          discovery-riff-1)
        ```

     → Displays: "Captured: discovery-riff-1"

  4. Rounds 2-5 proceed similarly with different randomly selected principles

  5. After round 5:
     → Displays summary:
        "Session complete. 5 discoveries captured in handle-auth-ideation.md

         Discoveries:
           discovery-riff-1 (TRIZ #13 — The Other Way Round)
           discovery-riff-2 (TRIZ #1 — Segmentation)
           discovery-riff-3 (TRIZ #24 — Intermediary)
           discovery-riff-4 (TRIZ #22 — Blessing in Disguise)
           discovery-riff-5 (TRIZ #25 — Self-Service)

         Next steps:
           hence plan findings handle-auth-ideation.md    — review all discoveries
           hence riff handle-auth-ideation.md            — continue exploring"

Postconditions:
  - handle-auth-ideation.md contains readable prose with 5 embedded SPL claims blocks
  - SPL blocks are extractable for machine processing
  - Discoveries are queryable via hence plan findings
  - Principles used are recorded, deprioritised in future sessions
```

### 3.2 Happy Path: Continue Exploring an Existing Ideation

```
Preconditions:
  - handle-auth-ideation.md exists from a prior session with 5 discoveries
  - TRIZ principles #1, #13, #22, #24, #25 have been used

Steps:
  1. User runs: hence riff handle-auth-ideation.md
     → hence extracts SPL blocks from the markdown, identifies 5 previously used principles
     → Selects from the remaining pool, deprioritising used principles
     → Displays: "Continuing ideation. 5 prior discoveries found. 5 new rounds."

  2. Rounds proceed with principles not yet used in this plan
     → New round sections are appended to the existing markdown file
     → Discovery numbering continues from 6 (discovery-riff-6 through discovery-riff-10)

  3. Session ends with 10 total round sections in the file

Postconditions:
  - No duplicate principles across sessions (unless pool is exhausted)
  - All 10 discoveries visible via hence plan findings
```

### 3.3 Happy Path: Scoped Ideation Within an Existing Plan

```
Preconditions:
  - project.spl exists with tasks, one of which is task-auth
  - User wants to brainstorm specifically about the auth approach

Steps:
  1. User runs: hence riff project.spl --task auth
     → hence reads (meta task-auth ...) for context
     → Problem statement derived from task description and acceptance criteria
     → Creates project-handle-auth-ideation.md with the task context
     → SPL blocks in the markdown include :task auth

  2. Rounds proceed, with each question contextualised to the task

  3. Discoveries appear in hence plan findings project-handle-auth-ideation.md

Postconditions:
  - Ideation output is a separate markdown file, not inline in the .spl plan
  - SPL blocks reference the task for traceability
  - Original project.spl is unmodified
```

### 3.4 Happy Path: Non-Interactive Batch Mode

```
Preconditions:
  - problem-ideation.md exists (or a problem string is provided)
  - hence llm prompt is available on PATH

Steps:
  1. User/agent runs: hence riff "How should we handle caching?" --batch --rounds 3
     → hence-riff creates handle-caching-ideation.md with header
     → Selects 3 random TRIZ principles

  2. For each round, hence-riff:
     → Formats a prompt: problem context + TRIZ question
     → Pipes prompt to: echo "Given this problem: [description].
       [TRIZ question]. Respond with your concrete thinking." | hence llm prompt
     → Captures the agent's response
     → Appends a round section (prose + SPL block) to the markdown file

  3. Session completes with 3 round sections in handle-caching-ideation.md

Postconditions:
  - Markdown file contains 3 rounds with LLM-generated responses
  - Each round has an embedded SPL discovery claim
  - Human can review the file and run hence riff to continue interactively
```

---

## 4. Requirements

### 4.1 Functional Requirements

#### REQ-001: Interactive Ideation Loop

The system SHALL provide `hence riff <problem-or-file>` that enters an interactive loop where each round: (1) randomly selects an unused TRIZ principle from the pool, (2) presents the principle as a Socratic question, (3) reads the user's response via stdin, and (4) appends a markdown round section with the question, response as prose, and an embedded SPL discovery claim to the ideation file FOR problem owners WITH the loop running for a configurable number of rounds (default 5) or until the user sends EOF/Ctrl-C.

Trace:
- TEST-001
- CON-001

#### REQ-002: TRIZ Principle Pool

The system SHALL maintain a curated pool of TRIZ Inventive Principles, each containing: (1) a numeric identifier (1-40), (2) a canonical name, (3) one or more Socratic question templates suitable for abstract problem exploration FOR all users WITH the full pool of 40 principles available and a curated subset of ~14 high-applicability principles used by default.

Trace:
- TEST-002
- CON-002

#### REQ-003: Random Principle Selection with Deprioritisation

The system SHALL randomly select principles for each round, deprioritising principles already used in prior sessions on the same ideation file — detected by extracting SPL blocks from the markdown and scanning for TRIZ principle annotations in round headings — and SHALL accept an optional `--seed N` flag for reproducible selection FOR problem owners WITH the selection using a uniform random distribution over the available pool, falling back to the full pool (including previously used principles) only when the unused pool is exhausted.

Trace:
- TEST-003
- CON-001

#### REQ-004: Discovery Capture as SPL Claims

The system SHALL capture each brainstorming response as a markdown round section containing: (1) a heading with the round number, TRIZ principle name, and principle number, (2) the Socratic question in bold, (3) the user's response as plain prose, and (4) a fenced SPL code block with a `(claims agent:riff ...)` block containing an ISO 8601 timestamp and a `discovery-riff-N` fact FOR all users WITH N being the global sequence number across all sessions in the file (continuing from the highest existing discovery number).

Trace:
- TEST-004
- CON-001
- CON-003

#### REQ-005: Plan File Creation from Problem Statement

The system SHALL create a new `.md` ideation file when invoked with a quoted problem string rather than an existing file path, generating the filename from the problem statement (kebab-cased, truncated to 60 characters, suffixed with `-ideation.md`), and populating the file with a markdown header containing the problem statement and a fenced SPL `(meta plan ...)` block with the plan's status set to `"exploring"` FOR problem owners WITH the generated filename displayed to the user.

Trace:
- TEST-005
- CON-001

#### REQ-006: Session Summary

The system SHALL display a summary after the final round listing: (1) total discoveries captured, (2) each discovery's slug and associated TRIZ principle, and (3) suggested next commands (`hence plan findings` to review, `hence riff` to continue) FOR problem owners WITH the summary written to stdout after the last round completes or after early termination via Ctrl-C.

Trace:
- TEST-006
- CON-001

#### REQ-007: Task-Scoped Ideation

The system SHALL accept `--task TASK` to scope ideation to a specific task within an existing `.spl` plan, reading the task's `(meta task-TASK ...)` for context to inform question presentation, creating a separate ideation markdown file (named `PLAN-TASK-ideation.md`), and including `:task TASK` in the embedded SPL claims blocks FOR problem owners WITH the task's description and acceptance criteria used to contextualise the Socratic questions.

Trace:
- TEST-007
- CON-001

#### REQ-008: Batch Mode with Agent Delegation

The system SHALL accept `--batch` to run the ideation loop non-interactively, shelling out to `hence llm prompt "..."` for each round to generate LLM responses, and capturing the responses into the ideation markdown file with the same round format as interactive mode FOR facilitator agents WITH each prompt containing the problem context and TRIZ question, and the agent's response captured as the discovery prose.

Trace:
- TEST-008
- CON-004

#### REQ-009: Round Configuration

The system SHALL accept `--rounds N` to configure the number of brainstorming rounds per session FOR all users WITH the default being 5 rounds and a maximum of 40 (the total number of TRIZ principles).

Trace:
- TEST-009
- CON-001

#### REQ-010: Compatibility with Existing Discovery Commands

The system SHALL produce embedded SPL discovery claims compatible with `hence plan findings` and `hence plan journal` (SPEC-014), using the same naming conventions (`discovery-*`) and claims block structure FOR all users WITH `hence plan findings` extended to accept `.md` files by extracting fenced SPL blocks before processing.

Trace:
- TEST-010
- CON-003

#### REQ-011: Full Principle Pool

The system SHALL accept `--pool full` to use all 40 TRIZ principles instead of the default curated subset of 14 FOR all users WITH the curated pool used when `--pool` is omitted.

Trace:
- TEST-002
- CON-002

#### REQ-012: SPL Block Extraction from Markdown

The system SHALL extract fenced SPL code blocks (` ```spl ` ... ` ``` `) from `.md` ideation files and concatenate them into a valid SPL fragment for processing by plan commands FOR all users WITH extraction preserving block order and handling nested markdown correctly.

Trace:
- TEST-010
- CON-005

#### REQ-013: LLM-Contextualised Question Generation

The system SHALL, by default, generate problem-specific Socratic questions by sending the TRIZ principle definition and the problem statement to `hence llm prompt`, producing a question tailored to the user's specific problem domain FOR all users WITH the system falling back to static question templates from CON-002 when `--offline` is passed or when `hence llm prompt` is unavailable.

Trace:
- TEST-016
- CON-006

### 4.2 Non-Functional Requirements

#### NFR-001: Session Responsiveness

Principle selection and question display SHALL complete in ≤ 100ms per round UNDER normal operation WITH 95th percentile, excluding time spent waiting for user input.

Trace:
- TEST-011

#### NFR-002: Offline Fallback

The riff loop SHALL operate without network access when invoked with `--offline`, falling back to static question templates FOR all users WITH no degradation in the capture or output format — only question quality differs between LLM-contextualised and static modes.

Trace:
- TEST-012

#### NFR-003: Graceful Interruption

The system SHALL handle Ctrl-C (SIGINT) gracefully, completing the write of any in-progress discovery claim before exiting and displaying the session summary FOR problem owners WITH no partial or corrupted writes to the plan file.

Trace:
- TEST-013

---

## 5. Architecture Decision Records

### ADR-001: LLM-Contextualised Questions with Static Fallback

**Context:** Each TRIZ principle could be presented as a static question template or dynamically generated by an LLM that contextualises the question to the user's specific problem.

**Options considered:**

1. **Static templates only** — Each principle has 1-3 pre-written Socratic questions. The question is the same regardless of the problem domain.
2. **LLM-contextualised only** — An LLM call takes the problem statement + TRIZ principle and generates a tailored question.
3. **LLM-contextualised with static fallback** — Default behaviour uses `hence llm prompt` to generate a problem-specific Socratic question from the TRIZ principle. Falls back to static templates when `--offline` is passed or `hence llm prompt` is unavailable.

**Decision:** Option 3 — LLM-contextualised with static fallback.

**Rationale:**
- A static question like "what if you inverted your core assumption?" requires the user to do the mapping from abstraction to their specific problem. This is valuable but also a barrier — many users will stare at the generic question and not know how to start.
- An LLM-contextualised question like "your design assumes the platform owns the auth flow — what if tenants brought their own IdP and you only validated tokens?" does the mapping work, which surfaces more specific and actionable thinking from the respondent.
- The TRIZ principle still structures the exploration — the LLM doesn't invent the lens, it only contextualises it. The principle constrains the search space; the LLM makes the question land.
- Static templates remain available as a fallback for offline use (`--offline` flag), ensuring the command works without network access.
- Since `riff` is already a plugin that shells out to `hence llm prompt` for batch mode, using the same mechanism for question generation in interactive mode adds no new dependencies.

Trace:
- REQ-002
- REQ-013

### ADR-002: Interactive Read-Line vs Ask Primitive

**Context:** SPEC-011 defines the ask primitive for plan-level human-in-the-loop fact elicitation. Should `riff` use the ask primitive for its interactive input?

**Options considered:**

1. **Ask primitive** — Each round creates an `ask-*` declaration, derives `pending-question-*`, and uses `hence inbox answer` for responses.
2. **Direct read-line** — The command reads stdin directly in a loop, like the REPL.

**Decision:** Option 2 — direct read-line.

**Rationale:**
- The ask primitive is designed for *asynchronous, multi-agent, plan-level* fact elicitation — questions that may be answered hours later by a different person via a web UI. Ideation is a *synchronous, single-user, local* activity.
- The ask primitive requires transformer infrastructure (NL-to-SPL via LLM). Ideation captures free-text responses directly — no transformation needed.
- The ask primitive creates plan-level `pending-question-*` conclusions that affect task status and board display. Ideation questions are ephemeral prompts, not plan state.
- The REPL already demonstrates the read-line pattern in the hence codebase. Ideation follows the same precedent.
- If a future use case requires asynchronous ideation (e.g., a facilitator sends TRIZ questions to a team via hence.run), the ask primitive could be used at that point as a separate feature.

Trace:
- REQ-001
- SPEC-011

### ADR-003: Discovery Naming — Auto-Slug vs User-Provided

**Context:** Each discovery needs a slug for its SPL fact name (`discovery-SLUG`). Should the slug be auto-generated from the response text or provided by the user?

**Options considered:**

1. **Auto-slug** — Extract significant words from the first sentence of the response, kebab-case them, truncate.
2. **User-prompted** — After each response, ask "Name this discovery:" and use their input.
3. **Sequential** — `discovery-riff-1`, `discovery-riff-2`, etc.

**Decision:** Option 3 — sequential naming with globally scoped numbering.

**Rationale:**
- Auto-slugging from free text is fragile and produces unpredictable names. "Tenants could bring their own IdP" might become `discovery-tenants-could-bring` which is meaningless.
- User-prompted naming adds friction to every round, breaking the brainstorming flow. Naming is a convergent activity; brainstorming is divergent.
- Sequential naming (`discovery-riff-1`, `discovery-riff-2`) is predictable, collision-free, and unambiguous. The semantic content lives in the surrounding markdown prose — the TRIZ principle, question, and response are all readable in the document without querying the fact name.
- The sequence number is globally scoped within the file: when continuing an existing ideation, numbering resumes from the highest existing `discovery-riff-N` plus one. This avoids duplicate fact names across sessions.

Trace:
- REQ-004

### ADR-004: Literate Markdown vs Pure SPL vs Dual Output

**Context:** Ideation output is primarily prose (questions, responses, exploratory thinking) with a thin layer of structured data (discovery facts, timestamps). What file format best serves both human readability and machine processability?

**Options considered:**

1. **Pure SPL** — All content in a `.spl` file. Prose lives in comments (`;;`). Machine-readable but human-hostile for a brainstorming artifact.
2. **Dual output** — A `.md` file for prose and a `.spl` file for structure. Two files, sync risk.
3. **SPL with enhanced comments** — Pure SPL but with `hence plan findings` rendering comments as prose. One file, but the format fights its purpose.
4. **Literate markdown** — A `.md` file with fenced ` ```spl ` blocks. Prose is first-class, SPL is extractable.

**Decision:** Option 4 — literate markdown with embedded SPL blocks.

**Rationale:**
- Brainstorming output is fundamentally prose. The user's thinking, not a fact label, is the artifact. Markdown is the natural format for human-readable exploration notes.
- Fenced SPL blocks are trivially extractable (scan for ` ```spl ` ... ` ``` `, concatenate). No custom parser needed beyond what already exists for SPL.
- One file, one source of truth. No sync between prose and structured data.
- Renderable everywhere: editors, GitHub, VS Code preview, browser. No tooling required to read it.
- Follows the literate programming tradition (Knuth's WEB, Org-mode, Jupyter notebooks): the narrative is primary, the executable fragments are embedded.
- `hence plan findings` needs a small extension to accept `.md` files (extract SPL blocks first), but the plan processing logic is unchanged.
- If the pattern proves useful, other hence commands could adopt literate markdown as an input format — but that generalisation is deferred.

Trace:
- REQ-004
- REQ-005
- REQ-012

### ADR-005: Plugin vs Core Command

**Context:** Should `riff` be a built-in command in `main.rkt` / `src/main.rs`, or a plugin distributed as a separate `hence-riff` binary?

**Options considered:**

1. **Core command** — Add `riff` to the main command dispatch alongside `plan`, `task`, `agent`, etc.
2. **Plugin (hence-riff)** — Distribute as a standalone binary discovered via SPEC-008's git-style external command mechanism.

**Decision:** Option 2 — plugin.

**Rationale:**
- `riff` has no dependency on hence core internals. It does not import the plan engine, spindle, DFL reasoning, task state, or assignment logic. Its only dependencies are: static TRIZ data, a read-line loop, markdown file I/O, and optionally `hence llm prompt` for batch mode.
- `main.rkt` is already ~5900+ lines. Adding 40 TRIZ principle definitions with question templates would add hundreds of lines of static data to an already monolithic file.
- The hence plugin system (SPEC-008) is fully implemented: `hence-riff` on PATH is automatically discovered by Clap's `external_subcommand` and dispatched. No registration or configuration needed.
- Process isolation means `riff` cannot corrupt plan state or interfere with core hence operations.
- The plugin can be developed, tested, and released on its own cadence.
- Source lives in `plugins/riff/` within the hence repository — co-located for discoverability and CI, but architecturally independent.

**Integration surface:**
- `hence-riff --batch` shells out to `hence llm prompt "..."` for LLM responses. The plugin delegates all LLM plumbing (provider, API key, model selection) to core hence.
- `hence plan findings` needs a small enhancement (REQ-012) to accept `.md` files by extracting fenced SPL blocks. This change lives in core hence, not in the plugin.

Trace:
- SPEC-008 (plugin extensibility)
- REQ-012

### ADR-006: LLM Access via `hence llm prompt`

**Context:** `riff` needs LLM access for two purposes: (1) generating contextualised Socratic questions from TRIZ principles, and (2) generating responses in batch mode. Should the plugin call LLM APIs directly or delegate to hence core?

**Options considered:**

1. **Direct API calls** — `riff` imports an HTTP client and calls the LLM API directly, reading provider/key from hence config.
2. **Shell out to `hence agent spawn`** — Create a lightweight plan file per question and use the existing spawn mechanism.
3. **Shell out to `hence llm prompt`** — A new minimal subcommand in hence core that accepts a prompt on stdin and returns the LLM response on stdout, reusing hence's existing provider/key/model configuration.

**Decision:** Option 3 — `hence llm prompt`.

**Rationale:**
- `hence agent spawn` is task-oriented (requires a plan file, task assignment, worktree). It's overengineered for "send this text to an LLM and return the response."
- Direct API calls would force the plugin to duplicate hence's LLM plumbing (provider selection, API keys, model config, rate limiting, error handling) and break plugin isolation.
- `hence llm prompt` is a thin wrapper: read stdin, send to configured LLM, write response to stdout. It reuses all existing LLM infrastructure in hence core. It's useful beyond `riff` — any plugin or script that needs LLM access gets it for free.
- Process isolation is maintained — the plugin shells out, doesn't import.

**Dependency:** This requires adding `hence llm prompt` to hence core. This is a small addition to the existing `llm` command namespace.

Trace:
- REQ-008
- REQ-013

---

## 6. Contract Specifications

### CON-001: Interactive Ideation Session Contract

**Command interface:**

```
hence riff <problem-string>              # Create new .md file, start interactive session
hence riff <file.md>                      # Continue session on existing ideation
hence riff <file.spl> --task <TASK>       # Scope to a task (creates PLAN-TASK-ideation.md)
hence riff <file.md> --rounds <N>         # Configure round count (default: 5)
hence riff <file.md> --seed <N>           # Reproducible random selection
hence riff <file.md> --pool full          # Use all 40 principles (default: curated)
hence riff <problem-or-file> --batch      # Non-interactive: delegate responses to hence llm prompt
hence riff <problem-or-file> --offline    # Use static question templates (no LLM)
hence riff --help                         # Show usage
```

**Binary:** `hence-riff` (discovered on PATH via SPEC-008 external command mechanism)

**Invocation:** Users run `hence riff ...` which dispatches to `hence-riff ...` transparently.

**Pre-conditions:**
- If a `.md` file path is given, it must be a valid ideation markdown file (or will be created)
- If a `.spl` file is given with `--task TASK`, the plan must contain `(given task-TASK)` and `(meta task-TASK ...)`

**Post-conditions:**
- Ideation markdown file exists with one round section per completed round
- Each round section contains prose and an embedded SPL claims block per CON-003
- Discovery numbering is globally sequential within the file
- Previously used TRIZ principles are deprioritised in the random selection

**Error model:**
- File not writable → exit with error, no partial writes
- `--task TASK` not found in plan → exit with error listing available tasks
- `--rounds N` where N < 1 or N > 40 → exit with error
- Ctrl-C during response → discard incomplete round, write summary of completed rounds

**Implements:**
- REQ-001, REQ-003, REQ-005, REQ-006, REQ-007, REQ-009

**Verified by:**
- TEST-001, TEST-003, TEST-005, TEST-006, TEST-007, TEST-009

### CON-002: TRIZ Principle Data Structure

**Internal representation:**

Each principle is a struct containing:

```
(struct triz-principle (number name questions) #:transparent)
```

Where:
- `number` : exact-integer?, 1-40
- `name` : string?, the canonical TRIZ principle name
- `questions` : (listof string?), 1-3 Socratic question templates

**Curated pool (default):**

The default pool contains the following 14 principles selected for applicability to abstract problem-solving. The `--pool full` flag includes all 40.

| # | Name | Socratic Questions |
|---|------|--------------------|
| 1 | Segmentation | "What are the independent parts of this problem? Can any be separated and solved alone?" |
| 2 | Taking Out | "What is the one essential thing here? What is interfering that could be removed?" |
| 3 | Local Quality | "Where does a uniform approach break down? What parts need different treatment?" |
| 5 | Merging | "What could be combined? Are there parallel efforts that should be unified?" |
| 6 | Universality | "Can one mechanism serve multiple purposes here? What would a universal solution look like?" |
| 10 | Preliminary Action | "What could be prepared or decided in advance to simplify the hard part?" |
| 13 | The Other Way Round | "What if you inverted your core assumption? What if the dependency ran in the opposite direction?" |
| 15 | Dynamics | "What is currently fixed that should be adaptive? What would change if this could flex?" |
| 16 | Partial or Excessive Action | "What if you did slightly more or slightly less than seems right? Where is 'good enough' better than 'complete'?" |
| 22 | Blessing in Disguise | "What constraint or limitation is actually an advantage in disguise? What problem, if embraced, becomes a feature?" |
| 23 | Feedback | "What signal is missing? What should self-correct but currently doesn't?" |
| 24 | Intermediary | "What is the right middle layer or broker? What would an intermediary simplify?" |
| 25 | Self-Service | "What could manage, heal, or configure itself? Where is human intervention unnecessary?" |
| 35 | Parameter Changes | "What if you changed the type, format, medium, or interface? What if the representation were different?" |

**Full pool (--pool full):**

All 40 TRIZ principles, with Socratic questions adapted for abstract/software domains. Physical-world principles (#8 Anti-Weight, #14 Spheroidality, #18 Mechanical Vibration, #29 Pneumatics, #30 Flexible Shells, #31 Porous Materials, #36 Phase Transitions, #37 Thermal Expansion, #38 Strong Oxidants, #39 Inert Atmosphere) are reframed metaphorically:

| # | Name | Reframed Question |
|---|------|--------------------|
| 4 | Asymmetry | "Where does symmetry hide a better solution? What if the two sides were deliberately different?" |
| 7 | Nested Doll | "What could be embedded inside something else? Can layers be nested to save space or complexity?" |
| 8 | Anti-Weight | "What counterbalancing force could offset a known cost or risk?" |
| 9 | Preliminary Anti-Action | "What opposing measure could you apply now to prevent a foreseeable problem?" |
| 11 | Beforehand Cushioning | "What safety net should exist before it's needed? What is your fallback if the primary approach fails?" |
| 12 | Equipotentiality | "Can you eliminate the need for a transition or elevation change entirely?" |
| 14 | Spheroidality | "What if straight-line thinking is wrong? What if the path is curved, cyclic, or iterative?" |
| 17 | Another Dimension | "What if you added a dimension — time, context, role, or layer — that doesn't exist yet?" |
| 18 | Mechanical Vibration | "What if you introduced periodic variation instead of a constant? What oscillates?" |
| 19 | Periodic Action | "Should this be continuous or periodic? What if it pulsed instead of streamed?" |
| 20 | Continuity of Useful Action | "What useful work is being interrupted? What if it never stopped?" |
| 21 | Skipping | "What if you went fast enough that the problem doesn't have time to manifest?" |
| 26 | Copying | "Can you use a model, simulation, or copy instead of the real thing?" |
| 27 | Cheap Short-Living Objects | "What if the solution were disposable and cheap instead of durable and expensive?" |
| 28 | Mechanics Substitution | "What if you replaced the mechanism entirely? What alternative approach achieves the same end?" |
| 29 | Pneumatics and Hydraulics | "What if the rigid structure became fluid? What if boundaries were soft?" |
| 30 | Flexible Shells and Thin Films | "What thin wrapper or adapter would let existing things work together?" |
| 31 | Porous Materials | "Where should things leak through on purpose? What permeability would help?" |
| 32 | Color Changes | "What if you changed the appearance or representation without changing the substance?" |
| 33 | Homogeneity | "What if everything were made of the same material? What if heterogeneity is the problem?" |
| 34 | Discarding and Recovering | "What can be thrown away after use? What needs to be restored during operation?" |
| 36 | Phase Transitions | "What changes state? What emerges at the boundary between two states?" |
| 37 | Thermal Expansion | "What grows or shrinks under pressure? How can differential change be exploited?" |
| 38 | Strong Oxidants | "What catalyst or accelerant would transform the situation rapidly?" |
| 39 | Inert Atmosphere | "What needs to be isolated or protected from its environment?" |
| 40 | Composite Materials | "What if you combined different materials or approaches into a composite?" |

**Implements:**
- REQ-002

**Verified by:**
- TEST-002

### CON-003: Literate Markdown Round Format

Each round produces a markdown section appended to the ideation file. The section contains prose (readable) and an embedded SPL block (extractable):

~~~markdown
## Round N — Principle Name (#P)

**Q:** The Socratic question presented to the user.

The user's response as plain prose, preserving their original line breaks
and formatting.

```spl
(claims agent:riff
  :at "YYYY-MM-DDTHH:MM:SS"
  discovery-riff-N)
```
~~~

Where:
- The heading contains the round number, principle name, and principle number for human scanning
- The question appears as bold text — readable without tooling
- The response appears as plain prose — the primary artifact of the brainstorming
- The fenced SPL block contains only the structured claim: agent, timestamp, and fact name
- `discovery-riff-N` uses globally scoped numbering within the file
- If `--task TASK` is specified, an additional line `:task TASK` appears after `:at` in the SPL block

**Example (task-scoped):**

~~~markdown
## Round 1 — The Other Way Round (#13)

**Q:** What if you inverted your core assumption? What if the dependency
ran in the opposite direction?

Tenants could bring their own IdP. We just validate tokens. That pushes
the complexity to them but simplifies our attack surface dramatically.

```spl
(claims agent:riff
  :at "2026-03-13T10:15:00"
  :task auth
  discovery-riff-1)
```
~~~

**Naming convention compatibility (SPEC-014):**
- `discovery-riff-N` follows the `discovery-*` naming convention
- Queryable via `hence plan findings` which filters for `discovery-*`, `approach-*`, `insight-*` prefixes
- The `riff` infix distinguishes ideation discoveries from manual journal entries

**Implements:**
- REQ-004, REQ-010

**Verified by:**
- TEST-004, TEST-010

### CON-004: Batch Mode Agent Delegation Contract

**Invocation:**

```
hence riff <problem-or-file> --batch --rounds <N>
```

**Agent call per round (prompt piped via stdin):**

```
echo "Problem: [problem description from meta or CLI arg]

TRIZ Principle #N — [Name]:
[Socratic question]

Respond with your concrete thinking about how this principle applies to the problem. Be specific and actionable." | hence llm prompt
```

**Pre-conditions:**
- `--batch` flag is present
- `hence llm prompt` is available on PATH
- Ideation file exists or problem string is provided

**Post-conditions:**
- Ideation markdown file contains one round section per completed round (same format as interactive mode)
- Each round's prose is the agent's response (captured from `hence llm prompt` stdout)
- Each round has an embedded SPL claims block with `discovery-riff-N`
- Progress is displayed to stderr: `"Round 1/3 — The Other Way Round (#13)... done"`

**Error model:**
- `hence llm prompt` not found → exit with error: `"hence llm prompt not found on PATH. Batch mode requires hence core."`
- `hence llm prompt` returns non-zero → skip round, log warning, continue with next round
- Invalid file → exit with error

**Implements:**
- REQ-008

**Verified by:**
- TEST-008

### CON-005: SPL Block Extraction from Markdown

**Algorithm:**

```
extract-spl-blocks(markdown-string) → string?
  1. Scan for lines matching "```spl" (case-insensitive, optional leading whitespace)
  2. Collect all lines until the next "```" closing fence
  3. Concatenate all collected blocks with newlines between them
  4. Return the concatenated SPL text
```

**Pre-conditions:**
- Input is a valid UTF-8 string (the markdown file contents)

**Post-conditions:**
- Output is a valid SPL fragment (concatenation of all fenced SPL blocks)
- Block order is preserved (first block in the file is first in the output)
- Non-SPL fenced blocks (` ```json `, ` ```python `, etc.) are ignored

**Edge cases:**
- No SPL blocks found → return empty string
- Unclosed SPL fence → ignore (do not extract partial block)
- SPL block inside a markdown comment → extract (markdown comments are not common in ideation files)

**Implements:**
- REQ-012

**Verified by:**
- TEST-010, TEST-014

### CON-006: Question Generation Prompt Contract

**Purpose:** Generate a problem-specific Socratic question from a TRIZ principle.

**Prompt (piped to `hence llm prompt` via stdin):**

```
echo "You are a Socratic brainstorming facilitator.

Given a problem and a TRIZ inventive principle, generate a single probing
question that applies the principle to this specific problem. The question
should:
- Be concrete and specific to the problem domain
- Force the respondent to think from an unexpected angle
- Not be answerable with yes/no
- Be 1-3 sentences

Problem: [problem description]

TRIZ Principle #N — [Name]: [principle description from CON-002]

Generate one Socratic question:" | hence llm prompt
```

**Pre-conditions:**
- Problem description is available (from CLI arg or `(meta plan (description ...))`)
- TRIZ principle has been selected for this round

**Post-conditions:**
- Agent returns a single question string on stdout
- Question is contextualised to the problem domain
- Question applies the TRIZ principle's structural lens

**Fallback:**
- If `--offline` or agent unavailable → use static question template from CON-002

**Implements:**
- REQ-013

**Verified by:**
- TEST-016

---

## 7. Test Specifications

### TEST-001: Interactive Loop Runs Configured Rounds

**Scenario:** User starts an ideation session with `--rounds 3` and provides responses to all 3 rounds.

**Steps:**
1. Run `hence riff "test problem" --rounds 3 --seed 42`
2. Provide a response to each of 3 prompts
3. Verify 3 round sections and 3 embedded SPL blocks in the created `.md` file
4. Verify session summary lists 3 discoveries

**Acceptance:** The `.md` file contains 3 `## Round` headings, 3 prose responses, and 3 fenced SPL blocks with sequential `discovery-riff-1` through `discovery-riff-3`.

**Verifies:** REQ-001

### TEST-002: Curated Pool Contains Expected Principles

**Scenario:** Verify the default curated pool.

**Steps:**
1. Run `hence riff --batch "test" --rounds 14 --seed 1`
2. Verify all 14 curated principles appear exactly once

**Acceptance:** Output contains principles #1, #2, #3, #5, #6, #10, #13, #15, #16, #22, #23, #24, #25, #35.

**Verifies:** REQ-002

### TEST-003: Deprioritisation of Used Principles

**Scenario:** Run two sessions on the same plan and verify no principle repetition.

**Steps:**
1. Run `hence riff "test" --rounds 5 --seed 42`, provide responses
2. Run `hence riff <created-file.md> --rounds 5 --seed 7`, provide responses
3. Extract TRIZ principle numbers from all 10 round headings

**Acceptance:** All 10 principle numbers are distinct (no repeats across sessions).

**Verifies:** REQ-003

### TEST-004: Discovery Claims Format

**Scenario:** Verify the literate markdown output format of a single round.

**Steps:**
1. Run `hence riff "test" --rounds 1 --seed 42`
2. Respond with "This is my test response about the problem"
3. Read the output `.md` file

**Acceptance:** File contains a `## Round 1` heading with principle name and number, a bold question line, the response as prose, and a fenced SPL block matching CON-003 format with `agent:riff`, ISO 8601 timestamp, and `discovery-riff-1` fact.

**Verifies:** REQ-004

### TEST-005: Plan File Creation from Problem String

**Scenario:** Invoke with a problem string, not a file.

**Steps:**
1. Run `hence riff "How should we handle caching?"`
2. Verify a `.md` file is created with kebab-cased name ending in `-ideation.md`
3. Verify it contains a markdown header and a fenced SPL `(meta plan ...)` block with the problem as description

**Acceptance:** File created (e.g., `how-should-we-handle-caching-ideation.md`), contains markdown header with problem statement and embedded SPL meta block with status `"exploring"`.

**Verifies:** REQ-005

### TEST-006: Session Summary After Completion

**Scenario:** Verify summary output after a session.

**Steps:**
1. Run `hence riff "test" --rounds 2 --seed 42`, provide responses
2. Capture stdout after final round

**Acceptance:** Summary includes discovery count, each discovery slug with TRIZ principle number, and `hence plan findings` / `hence riff` as suggested next commands.

**Verifies:** REQ-006

### TEST-007: Task-Scoped Ideation

**Scenario:** Run ideation scoped to a specific task.

**Steps:**
1. Create plan.spl with `(given task-auth)` and `(meta task-auth (description "Handle authentication"))`
2. Run `hence riff plan.spl --task auth --rounds 1 --seed 42`
3. Provide a response

**Acceptance:** A separate `project-handle-auth-ideation.md` file is created. Its SPL block includes `:task auth` line. `hence plan findings project-handle-auth-ideation.md` shows the discovery.

**Verifies:** REQ-007

### TEST-008: Batch Mode with Agent Delegation

**Scenario:** Verify non-interactive batch mode delegates to `hence llm prompt`.

**Steps:**
1. Run `hence riff "test problem" --batch --rounds 3 --seed 42`
2. Verify `hence llm prompt "..."` is called 3 times
3. Verify the created `.md` file contains 3 round sections with agent-generated responses

**Acceptance:** 3 rounds completed. Markdown file contains 3 `## Round` headings with prose from agent responses and 3 fenced SPL blocks. No interactive stdin prompts.

**Verifies:** REQ-008

### TEST-009: Round Limit Enforcement

**Scenario:** Verify bounds on `--rounds`.

**Steps:**
1. Run `hence riff "test" --rounds 0` → expect error
2. Run `hence riff "test" --rounds 41` → expect error
3. Run `hence riff "test" --rounds 40` → expect success (all principles)

**Acceptance:** Rounds 0 and 41 produce error messages. Round 40 succeeds.

**Verifies:** REQ-009

### TEST-010: Compatibility with hence plan findings

**Scenario:** Verify ideation discoveries appear in findings output.

**Steps:**
1. Run `hence riff "test" --rounds 2 --seed 42`, provide responses
2. Run `hence plan findings <created-file.md>`

**Acceptance:** `plan findings` accepts the `.md` file, extracts SPL blocks, and both discoveries appear in findings output.

**Verifies:** REQ-010

### TEST-011: Selection Performance

**Scenario:** Verify principle selection completes within latency budget.

**Steps:**
1. Time the interval between user pressing Enter and next question appearing, across 10 rounds

**Acceptance:** 95th percentile ≤ 100ms.

**Verifies:** NFR-001

### TEST-012: Offline Operation

**Scenario:** Verify the command works without network access.

**Steps:**
1. Disable network (e.g., flight mode or firewall)
2. Run `hence riff "test" --rounds 3 --seed 42`, provide responses

**Acceptance:** All 3 rounds complete successfully. No network errors.

**Verifies:** NFR-002

### TEST-013: Graceful Ctrl-C Handling

**Scenario:** Verify interruption produces valid output.

**Steps:**
1. Run `hence riff "test" --rounds 5 --seed 42`
2. Complete 2 rounds with responses
3. Send SIGINT during round 3 prompt

**Acceptance:** Ideation `.md` file contains exactly 2 complete round sections with valid SPL blocks. Session summary for 2 discoveries is displayed. No partial/corrupt writes.

**Verifies:** NFR-003

### TEST-014: SPL Block Extraction from Markdown

**Scenario:** Verify that SPL blocks are correctly extracted from a literate markdown file.

**Steps:**
1. Create a markdown file with 3 fenced SPL blocks, 1 fenced JSON block, and prose
2. Run `extract-spl-blocks` on the file content
3. Parse the result as SPL

**Acceptance:** Exactly 3 SPL blocks extracted in order. JSON block is ignored. Concatenated output is valid SPL.

**Verifies:** REQ-012

### TEST-015: Global Discovery Numbering Across Sessions

**Scenario:** Verify that discovery numbering continues across sessions.

**Steps:**
1. Run `hence riff "test" --rounds 3 --seed 42`, provide responses
2. Run `hence riff <created-file.md> --rounds 2 --seed 7`, provide responses
3. Extract all discovery fact names from the file

**Acceptance:** Discoveries are numbered `discovery-riff-1` through `discovery-riff-5` with no gaps or duplicates.

**Verifies:** REQ-004

### TEST-016: LLM-Contextualised Question Generation

**Scenario:** Verify that questions are contextualised to the problem when agent is available.

**Steps:**
1. Run `hence riff "How should we handle auth for multi-tenant APIs?" --rounds 1 --seed 42`
2. Capture the displayed question

**Acceptance:** The question references auth, tenants, or APIs specifically — not a generic static template. The TRIZ principle structures the question but the content is problem-specific.

**Verifies:** REQ-013

### TEST-017: Offline Fallback to Static Templates

**Scenario:** Verify static templates are used when `--offline` is specified.

**Steps:**
1. Run `hence riff "test" --rounds 1 --seed 42 --offline`
2. Capture the displayed question

**Acceptance:** The question matches the static template from CON-002 for the selected principle. No `hence llm prompt` call is made.

**Verifies:** REQ-013, NFR-002

---

## 8. Purity Boundary Map

### Pure Core (no I/O, no shared state, deterministic)

- `select-principles(pool, used, n, seed)` → `(listof triz-principle?)` — select n principles from pool, deprioritising used, with deterministic PRNG seeded by seed
- `format-round-section(response, principle, round-number, timestamp, task)` → `string?` — format a round as a markdown section with embedded SPL block
- `format-ideation-header(problem, date, rounds, pool-name)` → `string?` — format the markdown file header with embedded SPL meta block
- `extract-spl-blocks(markdown)` → `string?` — extract and concatenate fenced SPL blocks from markdown
- `extract-used-principles(markdown)` → `(listof exact-integer?)` — scan round headings for previously used TRIZ principle numbers
- `next-discovery-number(markdown)` → `exact-integer?` — find highest existing `discovery-riff-N` and return N+1
- `slug-from-round(round-number)` → `string?` — generate `discovery-riff-N`
- `format-session-summary(discoveries, filename)` → `string?` — render the end-of-session summary

### Effectful Shell (orchestrates I/O, calls pure core)

- `cmd-riff` — entry point; parses args, loads/creates markdown file, runs interactive or batch loop, appends round sections
- `read-response()` — reads a line from stdin (interactive mode)
- `agent-question(problem, principle)` — shells out to `hence llm prompt` per CON-006 to generate a contextualised question (default mode)
- `agent-response(prompt)` — shells out to `hence llm prompt "..."` and captures stdout (batch mode)
- `append-round(file, round-section)` — appends markdown round section to ideation file
- `display-question(principle)` — writes question to stdout
- `display-summary(summary)` — writes summary to stdout

### Boundary Contracts (data types crossing the boundary)

- `triz-principle` struct flows from pure core to effectful shell (for display)
- `string?` (user response) flows from effectful shell to pure core (for round formatting)
- `string?` (formatted round section) flows from pure core to effectful shell (for file append)

### Dependency Rule

Dependencies point inward: shell → core. Core MUST NOT import from shell.

### Plugin Boundary

`hence-riff` MUST NOT import from `main.rkt` or any hence core module. All interaction with hence core is via subprocess calls (`hence llm prompt`). The plugin is a standalone Racket script with no shared libraries.

```
plugins/riff/
  riff.rkt              # entry point (compiles to hence-riff binary)
  triz.rkt              # TRIZ principle definitions + question templates
  literate.rkt          # markdown generation + SPL block extraction
  tests/
    test-riff.rkt       # unit tests for pure core
    test-integration.sh # integration tests with stdin/stdout
```

### Enforcement

The pure core functions are unit-testable with no I/O mocking. The effectful shell is tested via integration tests with stdin/stdout redirection. The plugin boundary is enforced by the absence of any `require` to hence core modules — CI can verify this with a simple grep.

---

## 9. Observability

### OBS-001: Ideation Session Metrics

The following are observable after each session via the ideation markdown file itself (no external telemetry required):

- **Rounds completed:** Count of `## Round` headings in the markdown
- **Principles used:** TRIZ numbers extracted from round headings (e.g., `## Round 3 — Segmentation (#1)`)
- **Session timestamps:** `:at` values in embedded SPL claims blocks
- **Coverage:** Ratio of used principles to total pool size
- **Content:** Readable directly in the markdown — no tooling required to review the brainstorming trail

These are queryable via `hence plan findings` (which extracts SPL blocks) — no additional observability infrastructure is required for a local CLI tool.

---

## 10. Open Questions

### OQ-001: Multi-User Facilitated Sessions

Should `riff` support a facilitated mode where one person runs the session and multiple people respond (e.g., via hence.run)? This would require the ask primitive infrastructure (SPEC-011). Deferred — the current design is single-user, single-session.

### OQ-002: Approach Promotion

When an ideation discovery suggests a concrete approach, should `riff` offer to promote it to an `approach-*` fact (per SPEC-014 conventions)? This blurs the line between divergent brainstorming and convergent synthesis. Current design defers promotion to manual `hence plan journal` usage after reviewing discoveries.

### OQ-003: Generalising Literate Markdown as a Plan Format

Should `hence` broadly support `.md` files with embedded SPL blocks as a plan format beyond `riff`? The extraction logic (`extract-spl-blocks`) is generic and could allow any plan to be authored as literate markdown. Currently scoped to `riff` only — generalisation is deferred until the pattern proves useful in practice.
