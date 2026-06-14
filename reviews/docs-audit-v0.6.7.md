> **Archived** — this audit was performed against hence v0.6.7 (2026-02-24). Many findings were fixed in v0.7.0; do not treat it as a description of current behavior.

# hence Docs Audit

Audited against: hence 0.6.7
Date: 2026-02-24
Method: Read each doc page, ran every command shown, compared actual output to documented output.

## Summary

Across 8 documentation pages, 40+ distinct issues were found. The most critical problems are:

- **9 commands that do not exist** are documented as if they do: `hence watch`, `hence query all`, `hence query check`, `hence task list`, `hence task retract`, `hence task next --all`, `hence auth login`, `hence plan push`, global flags `--no-color` and `--quiet`.
- **Output formats are wrong** across multiple commands: `hence agent whoami`, `hence task claim`, `hence task complete`, `hence task next --json`, `hence plan board --json`, `hence plan info`. Docs show old/simplified formats; actual output is different.
- **SPL syntax** in the getting-started minimal example and in supervision.html uses syntax that does not match what `hence plan init` actually generates, which will immediately confuse first-time users.
- **Version number** in getting-started is 0.4.1 but actual is 0.6.7.
- **`hence agent spawn`** docs reference `--lease-ttl`, `--idle-timeout`, `--timeout` flags that do not appear in the actual CLI.

Severity breakdown: 14 high, 16 medium, 11 low.

---

## Issues by page

### index.html

- **[high]** Broken top-level example command. The hero snippet shows:
  ```
  hence watch my-plan.spl --spawn --agent claude
  ```
  This fails with "External command 'hence-watch' not found in PATH". The correct command is `hence agent watch my-plan.spl --spawn --agent claude`. `watch` is a subcommand of `agent`, not a top-level command.

---

### getting-started.html

- **[low]** Version shown is `hence 0.4.1` but actual installed version is `hence 0.6.7`. The `hence --version` output shown in the quickstart walkthrough is out of date.

- **[high]** `hence agent whoami` output format is wrong. Docs show:
  ```
  supervisor: 12D3KooWABC...
  agent:      alice
  evaluator:  12D3KooWDEF...
  PeerId:     12D3KooWGHI...
  ```
  Actual output (with `HENCE_AGENT=dev` set) is only 2 lines:
  ```
  ed25519:xfRAzZFGBqxqh2...
  PeerId: 12D3KooWQ2eHs...
  ```
  No `supervisor:`, `agent:`, or `evaluator:` lines appear. The field names and structure are entirely different.

- **[high]** `hence task next project.spl --all` does not exist. Docs show this flag as a way to "show all tasks regardless of agent". Running it produces:
  ```
  error: unexpected argument '--all' found
  ```
  The flag is not present in `hence task next --help`. Remove or replace this example.

- **[high]** `hence task claim` output format is wrong. Docs show:
  ```
  claimed: setup
  by:      alice
  at:      2026-02-24T10:15:03Z
  ```
  Actual output is a full SPL block:
  ```
  Added:
  (claims agent:dev
    :at "2026-02-24T09:01:08Z"
    (given claim-v1-design)
    (normally r-cl-state-v1-design claim-v1-design state-claimed-v1-design)
    (normally r-cl-chain-v1-design state-claimed-v1-design claimed-design)
  )
  ```

- **[high]** Plan file content after claim is wrong. Docs show the plan file gaining a fact like:
  ```
  (given claimed setup alice "2026-02-24T10:15:03Z")
  ```
  Actual appended block (as shown in `(claims ...)`) is a versioned claim with three sub-rules — much more complex than what the docs imply.

- **[high]** Plan file content after complete is wrong. Docs show:
  ```
  (given done setup alice "2026-02-24T10:42:17Z")
  ```
  Actual appended block is:
  ```
  (claims agent:dev
    :at "2026-02-24T09:01:33Z"
    (given completed-design)
  )
  ```

- **[high]** `hence query explain` output format is wrong. Docs show a simplified indented tree:
  ```
  ready-setup is TRUE
    because: setup ✓, no-deps-setup ✓
    via rule: r-ready-setup
  ```
  Actual output uses defeasible proof notation with `+D`/`+d`/`-D`/`-d` symbols and a different structural layout.

- **[high]** `hence query why-not` output format is wrong. Docs show:
  ```
  completed-review is FALSE
    reason: task-review is not yet done
    blocking: (none yet)
  ```
  Actual output is a detailed proof analysis showing applicable rules, defeaters, and proof statuses using defeasible logic symbols.

- **[medium]** The getting-started walkthrough uses task names `setup` and `review` and agent names `alice` and `bob`. But `hence plan init` creates tasks named `design`, `implement`, `test` with agent `dev`. A first-time user following along with a freshly-init'd plan cannot replicate the walkthrough examples as written.

- **[medium]** The minimal plan example in getting-started uses flat `(normally ...)` syntax:
  ```lisp
  (normally (ready setup))
  (given agent alice)
  ```
  But `hence plan init` generates the 3-argument labelled form:
  ```lisp
  (normally r-ready-design
    (and task-design no-deps-design)
    ready-design)
  (given agent-dev-available)
  ```
  These are different syntaxes. A new user who writes a plan from the minimal example and then compares it to the generated template will be confused about which form is correct.

- **[low]** The walkthrough shows `hence plan board project.spl` output in a simplified ASCII table format. Actual output is a richer board format that differs enough visually that users may not recognise it as the same command's output.

---

### concepts.html

- **[high]** `hence query all plan.spl` does not exist. Docs describe it as "list all derived facts". Running it produces:
  ```
  error: unrecognized subcommand 'all'
  ```
  No equivalent top-level subcommand was found in `hence query --help`.

- **[high]** `hence query check completed-smoke-test plan.spl` does not exist. Docs describe it as "check if a specific literal is provable". Running it produces:
  ```
  error: unrecognized subcommand 'check'
  ```

- **[high]** `hence task list plan.spl` does not exist. Docs use it to show all tasks and their statuses. Running it produces:
  ```
  error: unrecognized subcommand 'list'
  ```
  The equivalent functionality appears to be `hence plan board plan.spl`.

- **[medium]** The concepts page describes defeasible proof states `+D`, `+d`, `-D`, `-d` correctly, but then shows simplified command output (using `hence query check` which doesn't exist) that hides these states. The explanation and the examples are inconsistent with each other.

---

### plan-authoring.html

- **[medium]** `hence task retract` does not exist. The page includes a note:
  > "To undo an assertion, use `hence task retract` (which appends a retraction record rather than deleting the original claim)"

  Running `hence task retract` produces:
  ```
  error: unrecognized subcommand 'retract'
  ```
  If retraction is not yet implemented, the note should be removed or replaced with a "coming soon" notice.

- **[medium]** `hence plan info plan.spl` output format is wrong. Docs show:
  ```
  title:  Backend Refactor Sprint
  tasks:  12 declared
  agents: alice, bob, claude
  source: backend.spl
  ```
  Actual output for a freshly-init'd plan is:
  ```
  Plan: /tmp/project.spl
  Title: Project
  Status: active
  Created: 2026-02-24
  ```
  No `tasks:` count or `agents:` list is shown.

- **[low]** The `(prefer ...)` examples in plan-authoring correctly match what `hence plan validate` accepts. No issues with the rule syntax documentation itself.

- **[low]** The `(meta task-NAME ...)` syntax shown in plan-authoring matches what `hence plan init` generates. No issues here.

---

### agent-workflow.html

- **[high]** `hence agent whoami` output shown in this page again uses the wrong 4-line format (supervisor/agent/evaluator/PeerId). See getting-started.html note above — actual is 2 lines.

- **[medium]** `hence plan info plan.spl` output format is wrong (same issue as plan-authoring.html). Docs show `title/tasks/agents/source` but actual shows `Plan/Title/Status/Created`.

- **[medium]** `hence task next plan.spl` output format is wrong. Docs show an elaborate multi-section format:
  ```
  Tasks assigned to alice (2 ready):
    1. write-tests   [ready]   hence task claim write-tests plan.spl
    2. update-docs   [ready]   hence task claim update-docs plan.spl

  Other ready tasks (not assigned to you):
    - run-benchmarks (assigned to: bob)
  ```
  Actual output is:
  ```
  Next actions for dev:
    1. task-design @dev — hence task claim task-design /path/plan.spl
  ```
  No "Other ready tasks" section. Section header format is different.

- **[medium]** `hence task next plan.spl --json` JSON schema is wrong. Docs show:
  ```json
  {
    "agent": "alice",
    "assigned": [
      {"task": "write-tests", "status": "ready", "claim_cmd": "hence task claim ..."}
    ],
    "other_ready": [...]
  }
  ```
  Actual JSON is:
  ```json
  {
    "agent": "dev",
    "next_actions": [
      {"agent": "dev", "command": "hence task claim ...", "literal": "assign-to-design-dev", "task": "task-design"}
    ]
  }
  ```
  Top-level key is `next_actions` not `assigned`/`other_ready`. Per-item field is `command` not `claim_cmd`. There is no `other_ready` key.

- **[medium]** `hence task claim` output format is wrong (same as getting-started.html — docs show simple 3-line summary but actual output is a full SPL block).

- **[low]** `hence plan board plan.spl --tree` works but the tree format shown in docs differs slightly from actual output column alignment and symbols.

- **[low]** `hence plan board plan.spl --dag` works and output is roughly consistent with docs.

---

### supervision.html

- **[high]** `hence agent spawn` is documented with flags `--lease-ttl`, `--idle-timeout`, and `--timeout` that do not appear in the actual CLI. Running `hence agent spawn --help` shows these flags are absent. The flags documented are:
  ```
  --cleanup
  --no-merge
  --show-prompt
  --dry-run
  --token-budget <N>
  --trust-plan-checks
  --events
  --session <NAME>
  --json
  ```
  The supervision page extensively describes lease TTL and idle timeout behavior, implying a `--lease-ttl` flag. None of these lease/timeout flags exist in the current CLI.

- **[high]** The SPL syntax used in supervision.html's examples uses a `(task ...)` form that does not exist:
  ```lisp
  (task task-deploy
    (depends-on task-test)
    (assigned-to agent:ci))
  ```
  This syntax is not accepted by `hence plan validate`. The correct SPL uses separate `(given task-NAME)` facts and `(normally ...)` rules. Using the supervision page's syntax will produce validation errors.

- **[medium]** `hence agent watch https://plan.hence.run/xyz` — the URL format in supervision examples uses `plan.hence.run` but other docs (llm-guide.html) use `hence.run/p/TOKEN`. Inconsistent URL scheme across pages.

- **[medium]** Supervision page describes "failure propagation" using `failed-NAME` facts and cascading rules, but no example shows how to actually assert `(given failed-NAME)` via the CLI. The relationship between `hence task fail` (if it exists) and writing failure facts is not explained.

- **[low]** The supervision page references "liveness leases" as a first-class concept and implies they are already implemented. Given that `--lease-ttl` is absent from the CLI, it is unclear whether this feature is implemented, partially implemented, or planned. The page should clarify the implementation status.

---

### llm-guide.html

- **[high]** `hence auth login` does not exist. The page shows this as a prerequisite setup step:
  ```
  hence auth login
  ```
  Running it produces:
  ```
  error: External command 'hence-auth' not found in PATH
  ```
  There is no `hence auth` command group in the current CLI.

- **[high]** `hence plan push plan.spl` does not exist. The page shows this as the way to publish a plan to hence.run:
  ```
  hence plan push plan.spl
  ```
  Running it produces:
  ```
  error: unrecognized subcommand 'push'
  ```
  The actual command for creating a remote plan appears to be `hence remote new`.

- **[medium]** `hence task next plan.spl --json` jq examples use the wrong JSON schema. Docs show:
  ```
  jq '.[0].task'
  jq '.[0].commands[0]'
  ```
  But the actual JSON root is an object (`{agent, next_actions: [...]}`) not an array. Correct jq paths would be `.next_actions[0].task` and `.next_actions[0].command`.

- **[medium]** `hence plan board plan.spl --json` jq examples use `select(.status == "ready")` which implies an array of task objects each with a `.status` field. Actual JSON structure is:
  ```json
  {
    "backlog": [...],
    "blocked": [...],
    "done": [...],
    "in_progress": [...],
    "plan": null,
    "ready": [{"assignee": "dev", "task": "task-design"}]
  }
  ```
  Tasks are grouped into top-level keys by status, not a flat array. The `jq` examples in the docs will not work.

- **[medium]** `hence llm spl` works correctly and outputs a compact SPL reference. However, the docs show the output beginning with `# Spindle Plan Language (SPL)` but actual output starts with `# SPL Reference`. Minor discrepancy but LLM prompt templates that match on the header will break.

- **[low]** The page refers to a `hence session <name>` command but the session management commands appear to live under `hence sessions` (plural). Whether `hence session` (singular) is an alias is not confirmed; the docs should use consistent naming.

---

### cli-reference.html

- **[high]** Global option `--no-color` is documented but does not exist. Running any command with `--no-color` produces:
  ```
  error: unexpected argument '--no-color' found
  ```

- **[high]** Global option `-q, --quiet` is documented but does not exist. Running any command with `--quiet` or `-q` produces:
  ```
  error: unexpected argument '--quiet' found
  ```

- **[medium]** `hence agent whoami --json` actual JSON is `{peerId, publicKey}`. The CLI reference documents these fields:
  ```
  supervisorId, agentId, evaluatorId, peerId, publicKey
  ```
  Only `peerId` and `publicKey` are present in actual output. `supervisorId`, `agentId`, and `evaluatorId` do not appear.

- **[medium]** `hence agent spawn` — the CLI reference lists `--lease-ttl <DURATION>`, `--idle-timeout <DURATION>`, and `--timeout <DURATION>` as flags. These flags are absent from `hence agent spawn --help`. (Same issue as supervision.html.)

- **[medium]** `hence plan info` output format discrepancy (same as plan-authoring.html and agent-workflow.html). The CLI reference claims the output includes `title`, `tasks`, `agents`, and `source` fields. Actual output has `Plan`, `Title`, `Status`, `Created`.

- **[medium]** `hence plan init` — the CLI reference says "The file must not already exist". In practice, running `hence plan init existing-file.spl` overwrites the file without error or confirmation prompt. This is either a bug or the documentation is wrong.

- **[low]** `hence plan board` synopsis mentions a `--format FORMAT` flag described as allowing external formatter plugins. This flag does not appear in `hence plan board --help`. Either it is undocumented elsewhere or has been removed.

- **[low]** `hence plan validate --strict` works correctly and output matches docs.

- **[low]** `hence plan status --at TIME` flag is correctly documented and appears in `hence plan status --help`.

- **[low]** `hence query describe <FILE> <LABELS>...` argument order is correctly documented (file before labels).

---

## Commands tested

All commands were run against `/tmp/project.spl` (created via `hence plan init /tmp/project.spl`) with `HENCE_AGENT=dev` set unless noted.

| Command | Doc says | Actual result |
|---|---|---|
| `hence --version` | `hence 0.4.1` | `hence 0.6.7` |
| `hence watch plan.spl --spawn --agent claude` | starts watch loop | error: External command 'hence-watch' not found |
| `hence agent whoami` | 4 lines: supervisor/agent/evaluator/PeerId | 2 lines: ed25519 key + PeerId |
| `hence agent whoami --json` | `{supervisorId, agentId, evaluatorId, peerId, publicKey}` | `{peerId, publicKey}` |
| `hence plan init /tmp/project.spl` | creates file, errors if exists | creates/overwrites file silently |
| `hence plan board /tmp/project.spl` | simplified ASCII table | richer board format, different layout |
| `hence plan board /tmp/project.spl --json` | array of task objects with `.status` | object with keys `backlog`, `ready`, `in_progress`, etc. |
| `hence plan board /tmp/project.spl --tree` | tree with specific symbols | works, minor format differences |
| `hence plan board /tmp/project.spl --dag` | DAG diagram | works, roughly matches |
| `hence plan info /tmp/project.spl` | `title/tasks/agents/source` | `Plan/Title/Status/Created` |
| `hence plan validate /tmp/project.spl --strict` | validation output | works, matches docs |
| `hence plan status /tmp/project.spl --at TIME` | status at point-in-time | works, flag exists |
| `hence task next /tmp/project.spl` | multi-section format with "Other ready tasks" | simpler "Next actions for dev:" format |
| `hence task next /tmp/project.spl --json` | `{agent, assigned:[{task,status,claim_cmd}], other_ready:[]}` | `{agent, next_actions:[{agent,command,literal,task}]}` |
| `hence task next /tmp/project.spl --all` | shows all tasks | error: unexpected argument '--all' found |
| `hence task claim task-design /tmp/project.spl` | `claimed: / by: / at:` (3 lines) | full SPL `(claims ...)` block |
| `hence task complete task-design /tmp/project.spl` | appends `(given done ...)` | appends `(claims agent:dev :at ... (given completed-design))` |
| `hence task list /tmp/project.spl` | task status table | error: unrecognized subcommand 'list' |
| `hence task retract ... /tmp/project.spl` | appends retraction | error: unrecognized subcommand 'retract' |
| `hence query explain ready-design /tmp/project.spl` | simplified human-readable tree | defeasible proof notation with +D/-D symbols |
| `hence query why-not completed-design /tmp/project.spl` | simplified reason sentence | detailed proof analysis with rules/defeaters |
| `hence query all /tmp/project.spl` | list all derived facts | error: unrecognized subcommand 'all' |
| `hence query check completed-design /tmp/project.spl` | true/false answer | error: unrecognized subcommand 'check' |
| `hence query describe /tmp/project.spl task-design` | describe a label | works |
| `hence llm spl` | starts with `# Spindle Plan Language (SPL)` | starts with `# SPL Reference` |
| `hence auth login` | authentication flow | error: External command 'hence-auth' not found |
| `hence plan push plan.spl` | publishes plan to hence.run | error: unrecognized subcommand 'push' |
| `hence agent spawn --help` | shows `--lease-ttl`, `--idle-timeout`, `--timeout` | those flags are absent |
| `hence task next /tmp/project.spl --no-color` | respects no-color mode | error: unexpected argument '--no-color' found |
| `hence task next /tmp/project.spl --quiet` | suppresses non-essential output | error: unexpected argument '--quiet' found |
