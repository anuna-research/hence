# REQ-008: Watch Conclusion Hooks (`--on`)

## Overview

The `hence watch` loop already detects task state transitions each cycle. REQ-008 adds `--on PATTERN COMMAND` flags so users can fire shell commands when conclusions matching a glob pattern appear. This enables notifications for `hence ask` questions, agent failures, stale leases, goal gate violations — any derived conclusion.

**Repository:** `hence` (CLI)
**Depends on:** None (uses existing `watch` infrastructure)

---

## Motivation

The watch loop currently reports state changes to stderr (human-readable) or stdout (`--json`). Users who want to react to specific events — Slack notifications on failure, log rotation on completion, pager alerts on stale leases — must parse the output stream externally. This is fragile (format changes break parsers) and verbose (users must write glue scripts for common patterns).

Conclusion hooks provide a declarative, first-class mechanism: "when this pattern appears, run this command." The hook contract is stable (template variables, not output format), composable (multiple `--on` flags), and zero-dependency (no external tooling required beyond a shell).

---

## CLI Interface

```bash
hence watch plan.spl \
  --on "blocked-*" "notify-send 'Blocked: {task}'" \
  --on "completed-*" "echo '{task} done at {timestamp}' >> log.txt" \
  --on "failed-*" "curl -X POST $SLACK_WEBHOOK -d '{\"text\":\"{literal}\"}'"
```

Each `--on` takes exactly two values: a glob pattern and a shell command template.

Multiple `--on` flags are supported. A single conclusion may trigger multiple hooks if it matches multiple patterns.

---

## Data Contract

### CON-008.1: Template Variables

Hook commands receive these template variables, substituted before execution:

| Variable | Type | Description | Example |
|----------|------|-------------|---------|
| `{literal}` | string | The full conclusion literal name that matched | `blocked-deploy` |
| `{pattern}` | string | The glob pattern that triggered this hook | `blocked-*` |
| `{task}` | string | Task name extracted from the literal (strip known prefix) | `deploy` |
| `{state}` | string | Current task state: ready, in-progress, blocked, completed, failed, backlog | `blocked` |
| `{previous}` | string | Previous task state (empty string if first observation) | `ready` |
| `{timestamp}` | string | ISO 8601 UTC timestamp when the match occurred | `2026-02-21T16:00:00Z` |
| `{plan}` | string | Plan file path as passed to `hence watch` | `plan.spl` |
| `{agent}` | string | Agent name from `--agent` or `HENCE_AGENT` (empty string if unset) | `researcher` |

Template expansion is simple `str::replace` for each `{var}`. No regex or escaping logic. Variables that don't appear in the template are ignored. Unknown `{...}` sequences are left as-is (no error).

### CON-008.2: Environment Variables

Additionally exposed as environment variables with `HENCE_` prefix when the hook command executes:

| Environment Variable | Corresponds to |
|---------------------|----------------|
| `HENCE_LITERAL` | `{literal}` |
| `HENCE_PATTERN` | `{pattern}` |
| `HENCE_TASK` | `{task}` |
| `HENCE_STATE` | `{state}` |
| `HENCE_PREVIOUS` | `{previous}` |
| `HENCE_TIMESTAMP` | `{timestamp}` |
| `HENCE_PLAN` | `{plan}` |
| `HENCE_AGENT` | `{agent}` |

Environment variables allow hook commands to be external scripts that read context without relying on template expansion in the command string.

---

## Functional Requirements

### REQ-008.1: CLI Argument Parsing

The system SHALL accept a repeatable `--on` argument on the `watch` subcommand, where each `--on` takes exactly two positional values: a glob pattern (string) and a shell command template (string) FOR all `hence watch` invocations WITH the argument collected as a flat `Vec<String>` of alternating pattern/command pairs.

**Acceptance Criteria:**
- [ ] `--on` is accepted zero or more times on `hence watch`
- [ ] Each `--on` consumes exactly two subsequent values (pattern, command)
- [ ] `hence watch plan.spl` without `--on` continues to work unchanged
- [ ] `hence watch plan.spl --on "blocked-*" "echo hi" --on "failed-*" "echo fail"` parses two hooks
- [ ] `--on` with fewer than two values produces a clap parse error
- [ ] `--on` does not interfere with other watch flags (`--spawn`, `--json`, `--delay`, etc.)

**Trace:**
- TEST-008.1

---

### REQ-008.2: Glob Pattern Matching

The system SHALL match conclusion literal names against hook patterns using simple glob matching where `*` matches any sequence of characters (including empty) FOR each positive conclusion observed during a watch cycle WITH the following matching rules:

1. **Exact match**: pattern `blocked-deploy` matches only `blocked-deploy`
2. **Prefix wildcard**: pattern `blocked-*` matches any literal starting with `blocked-`
3. **Suffix wildcard**: pattern `*-deploy` matches any literal ending with `-deploy`
4. **Middle wildcard**: pattern `blocked-*-v1` matches any literal starting with `blocked-` and ending with `-v1`
5. **Universal wildcard**: pattern `*` matches any literal
6. **No wildcard**: pattern must match exactly

Only the `*` wildcard is supported. No `?`, `[...]`, or `**` patterns. The implementation splits the pattern on the first `*` and checks that the literal starts with the prefix and ends with the suffix (with combined lengths not exceeding the literal length).

**Acceptance Criteria:**
- [ ] `matches_glob("blocked-*", "blocked-deploy")` returns true
- [ ] `matches_glob("completed-*", "blocked-deploy")` returns false
- [ ] `matches_glob("*", "anything")` returns true
- [ ] `matches_glob("exact", "exact")` returns true
- [ ] `matches_glob("exact", "exactplus")` returns false
- [ ] `matches_glob("*-deploy", "blocked-deploy")` returns true
- [ ] `matches_glob("blocked-*-v1", "blocked-deploy-v1")` returns true
- [ ] `matches_glob("blocked-*-v1", "blocked-deploy-v2")` returns false

**Trace:**
- TEST-008.2

---

### REQ-008.3: Conclusion Deduplication

The system SHALL track previously-seen conclusions in a `HashSet<String>` and only fire hooks on the first appearance of each conclusion literal FOR each watch session WITH conclusions being monotonic (append-only) so reset is unnecessary.

**Rationale:** Conclusions in a plan are monotonic — once derived, they persist. Without deduplication, every watch cycle would re-fire hooks for all existing conclusions. The `HashSet` ensures each conclusion triggers hooks exactly once, on its first observation.

**Acceptance Criteria:**
- [ ] A conclusion that appears in cycle N triggers matching hooks in cycle N
- [ ] The same conclusion in cycle N+1 does NOT re-trigger hooks
- [ ] New conclusions appearing in cycle N+1 DO trigger hooks
- [ ] The seen-set persists across the entire watch session (no per-cycle reset)

**Trace:**
- TEST-008.3

---

### REQ-008.4: Template Expansion

The system SHALL expand all template variables defined in CON-008.1 in the hook command string before execution, using simple string replacement (`str::replace`) FOR each hook firing WITH variables that don't appear in the template being silently ignored.

**Task extraction logic for `{task}`:** Strip known lifecycle prefixes from the matched literal. Prefixes to strip (in order): `completed-`, `failed-`, `blocked-`, `ready-`, `claimed-`, `stale-`, `timeout-`, `upstream-blocked-`, `task-`. If no prefix matches, `{task}` equals `{literal}`.

**State detection logic for `{state}`:** Derive from the literal prefix. Map `claimed-` to `in-progress`, all others map directly (e.g., `completed-` to `completed`, `blocked-` to `blocked`). If no recognized prefix, `{state}` is empty string.

**Previous state for `{previous}`:** Look up the task in the existing `known_states` map from the watch loop. If the task has a previous state recorded, use it. If this is the first observation, use empty string.

**Acceptance Criteria:**
- [ ] `{literal}` is replaced with the full conclusion name
- [ ] `{pattern}` is replaced with the glob pattern that matched
- [ ] `{task}` is replaced with the literal after stripping the lifecycle prefix
- [ ] `{state}` is replaced with the current state derived from the prefix
- [ ] `{previous}` is replaced with the previous known state or empty string
- [ ] `{timestamp}` is replaced with the current ISO 8601 UTC timestamp
- [ ] `{plan}` is replaced with the plan file path
- [ ] `{agent}` is replaced with the agent name or empty string
- [ ] Unknown `{foo}` sequences are left as-is in the command string

**Trace:**
- TEST-008.4

---

### REQ-008.5: Hook Execution

The system SHALL execute expanded hook commands by spawning a shell process via `sh -c` with the `HENCE_*` environment variables set FOR each matching conclusion WITH the following execution semantics:

1. **Fire-and-forget**: Use `Command::new("sh").arg("-c").arg(&cmd).spawn()`. Do NOT call `.wait()` — hooks must not block the watch loop.
2. **Environment**: Set all `HENCE_*` environment variables (CON-008.2) on the child process.
3. **Failure logging**: If `spawn()` fails, log the error to stderr. Do not abort the watch loop.
4. **Zombie collection**: At the top of each watch cycle, perform a non-blocking `try_wait()` on previously spawned child processes to collect zombies.
5. **Concurrency**: Multiple hooks may execute concurrently (one per matching pattern per new conclusion). No serialization between hooks.

**Acceptance Criteria:**
- [ ] Hook command is executed via `sh -c`
- [ ] Hook execution does not block the watch loop
- [ ] `HENCE_*` environment variables are set on the child process
- [ ] Failed spawns log to stderr and do not crash the watch loop
- [ ] Zombie processes are collected via `try_wait()` each cycle
- [ ] Multiple hooks for the same conclusion execute concurrently

**Trace:**
- TEST-008.5

---

### REQ-008.6: Integration with Existing Watch Features

The system SHALL fire hooks alongside existing watch functionality (state change display, JSON output, auto-spawn) without modifying their behaviour FOR all watch mode combinations WITH hooks operating as an independent, additive layer.

**Acceptance Criteria:**
- [ ] `--json` output is unchanged when `--on` is present
- [ ] `--spawn` auto-spawn is unchanged when `--on` is present
- [ ] State change stderr output is unchanged when `--on` is present
- [ ] `--on` without `--spawn` works (hooks fire in watch-only mode)
- [ ] `--on` with `--spawn` works (hooks fire alongside auto-spawn)
- [ ] `--on` with `--json` works (hooks fire alongside JSON output)
- [ ] Plan completion detection and exit is unchanged

**Trace:**
- TEST-008.6

---

## Files to Modify

### 1. `src/commands/app.rs`

Add a repeatable `--on` argument to the `Watch` variant:

```rust
/// Hook: run command when conclusion matches pattern (repeatable)
#[arg(long = "on", value_names = ["PATTERN", "COMMAND"], num_args = 2)]
on_hooks: Vec<String>,
```

Collects values into a flat `Vec<String>` of alternating pattern/command pairs.

### 2. `src/commands/watch.rs`

Core hook logic:

- **`WatchHook` struct**: `{ pattern: String, command: String }`
- **`parse_hooks(on_hooks: &[String]) -> Vec<WatchHook>`**: Parse flat pairs into structs
- **`matches_glob(pattern: &str, literal: &str) -> bool`**: Simple `*` glob matching
- **`expand_template(template: &str, vars: &HashMap<&str, &str>) -> String`**: Replace `{var}` placeholders
- **`fire_hooks(...)`**: Match new conclusions against hook patterns, expand templates, spawn shell commands
- **Modify `run()` signature**: Accept `on_hooks: &[WatchHook]`
- **Add `seen_conclusions: HashSet<String>`**: Track which conclusions have already triggered hooks
- **Add `child_processes: Vec<Child>`**: Track spawned hook processes for zombie collection

### 3. `src/main.rs`

Parse the flat `Vec<String>` from clap into `WatchHook` structs via `parse_hooks()` and pass to `watch::run()`.

---

## Implementation Details

### Glob Matching Algorithm

```
fn matches_glob(pattern, literal):
    if pattern contains no '*':
        return pattern == literal
    split pattern on first '*' into (prefix, suffix)
    return literal.starts_with(prefix)
        && literal.ends_with(suffix)
        && literal.len() >= prefix.len() + suffix.len()
```

No external crate required.

### Hook Firing Location

Insert hook firing in the watch loop after state change detection (lines 55-76 of current `watch.rs`) and before the auto-spawn block. The firing scans all positive conclusions from the current `plan_result`, checks each against `seen_conclusions`, and for new ones, tests all hook patterns.

### Zombie Process Collection

At the top of each loop iteration, before `load_and_reason`:

```rust
child_processes.retain_mut(|child| child.try_wait().ok().flatten().is_none());
```

This removes completed processes and leaves running ones in the list.

### Task Extraction from Literal

Ordered prefix stripping. The first matching prefix is removed:

```
PREFIXES = ["upstream-blocked-", "completed-", "failed-", "blocked-",
            "ready-", "claimed-", "stale-", "timeout-", "task-"]

for prefix in PREFIXES:
    if literal.starts_with(prefix):
        return literal[prefix.len()..]
return literal  // no recognized prefix
```

### State Extraction from Literal

Same prefix table, mapping to state names:

| Prefix | State |
|--------|-------|
| `completed-` | `completed` |
| `failed-` | `failed` |
| `blocked-` | `blocked` |
| `upstream-blocked-` | `blocked` |
| `ready-` | `ready` |
| `claimed-` | `in-progress` |
| `stale-` | `failed` |
| `timeout-` | `failed` |
| `task-` | `backlog` |
| (none) | `` (empty) |

---

## Test Specifications

### TEST-008.1: CLI Argument Parsing

Verify `--on` argument is parsed correctly by clap.

**Scenarios:**
1. `hence watch plan.spl` — no hooks, runs normally
2. `hence watch plan.spl --on "blocked-*" "echo hi"` — one hook parsed
3. `hence watch plan.spl --on "a" "b" --on "c" "d"` — two hooks parsed
4. `hence watch plan.spl --on "a"` — clap error (needs two values)
5. `--on` coexists with `--json`, `--spawn`, `--delay`, `--max-tasks`

---

### TEST-008.2: Glob Pattern Matching

Verify `matches_glob` correctness.

**Scenarios:**
1. `matches_glob("blocked-*", "blocked-deploy")` -> true
2. `matches_glob("completed-*", "blocked-deploy")` -> false
3. `matches_glob("*", "anything")` -> true
4. `matches_glob("exact", "exact")` -> true
5. `matches_glob("exact", "exactplus")` -> false
6. `matches_glob("*-deploy", "blocked-deploy")` -> true
7. `matches_glob("blocked-*-v1", "blocked-deploy-v1")` -> true
8. `matches_glob("blocked-*-v1", "blocked-deploy-v2")` -> false
9. `matches_glob("*", "")` -> true (empty literal matches universal wildcard)
10. `matches_glob("", "")` -> true (empty exact match)
11. `matches_glob("", "nonempty")` -> false

---

### TEST-008.3: Conclusion Deduplication

Verify conclusions trigger hooks exactly once.

**Scenarios:**
1. New conclusion `blocked-deploy` appears — hook fires
2. Same conclusion `blocked-deploy` in next cycle — hook does NOT fire
3. New conclusion `completed-deploy` appears in later cycle — hook fires
4. `seen_conclusions` set grows monotonically across cycles

---

### TEST-008.4: Template Expansion

Verify all template variables are correctly substituted.

**Scenarios:**
1. Template `"echo {literal}"` with literal `blocked-deploy` -> `"echo blocked-deploy"`
2. Template `"{task} is {state}"` with literal `completed-auth` -> `"auth is completed"`
3. Template `"{previous}"` with no previous state -> `""`
4. Template `"{unknown}"` -> `"{unknown}"` (left as-is)
5. Template with all eight variables -> all correctly substituted
6. Template with no variables -> unchanged

---

### TEST-008.5: Hook Execution

Verify hooks spawn correctly and don't block.

**Scenarios:**
1. Hook `"echo test"` spawns via `sh -c` and produces output
2. Hook spawn failure (e.g., invalid shell) logs to stderr, watch continues
3. Multiple hooks for same conclusion all fire
4. `HENCE_LITERAL` environment variable set on child process
5. Long-running hook does not block watch loop
6. Zombie processes collected via `try_wait()` each cycle

---

### TEST-008.6: Integration with Existing Features

Verify hooks don't break existing watch behaviour.

**Scenarios:**
1. `--on` with `--json` — JSON output unchanged, hooks fire
2. `--on` with `--spawn` — auto-spawn unchanged, hooks fire
3. `--on` alone (watch-only mode) — state changes displayed, hooks fire
4. Plan completion still causes watch to exit
5. `--max-tasks` limit still respected with hooks present

---

## Architecture Decision Records

### ADR-008.1: Fire-and-Forget vs. Blocking Execution

**Context:** Hook commands could either block the watch loop (wait for completion) or fire-and-forget (spawn and continue).

**Decision:** Fire-and-forget. Hooks are spawned as child processes and the watch loop does not wait for them.

**Rationale:** The watch loop must remain responsive to detect state changes at the configured delay interval. A slow hook (e.g., a curl to a webhook endpoint with a 30-second timeout) would stall all state detection. Users who need synchronous behaviour can implement it in their hook script (e.g., background the slow part and handle sequencing themselves).

**Consequences:**
- **Positive:** Watch loop timing is not affected by hook execution time.
- **Positive:** Multiple hooks execute concurrently.
- **Negative:** Hook execution errors are only logged to stderr, not reported structurally.
- **Negative:** No ordering guarantees between hooks for the same conclusion.

---

### ADR-008.2: Simple Glob vs. Full Regex

**Context:** Pattern matching could use full regex, shell glob (`fnmatch`), or a minimal `*`-only glob.

**Decision:** Minimal `*`-only glob. No external crate.

**Rationale:** Conclusion literal names are simple hyphenated identifiers (`blocked-deploy`, `completed-auth-v1`). The `*` wildcard covers the practical patterns: prefix match (`blocked-*`), suffix match (`*-auth`), and universal (`*`). Full regex adds complexity (escaping, error handling, performance concerns) for patterns that users will rarely need. If demanded, a future `--on-regex` flag can be added without changing the `--on` contract.

**Consequences:**
- **Positive:** Zero dependencies. Trivial implementation. No regex compilation errors to handle.
- **Negative:** Cannot express disjunctions (`blocked-*|failed-*`) — users must use two `--on` flags.
- **Negative:** Cannot express character classes (`[bf]locked-*`) — unlikely to be needed.

---

### ADR-008.3: Deduplication via Seen-Set vs. Diff-Based

**Context:** Two approaches to detect "new" conclusions: (A) track all previously-seen conclusions in a set and fire only on first appearance; (B) diff the current cycle's conclusions against the previous cycle's.

**Decision:** Seen-set (A).

**Rationale:** Conclusions in defeasible logic plans are monotonic — once derived, they persist across cycles (barring plan file edits, which are rare during a watch session). A seen-set is simpler (one `HashSet::insert` check) and correct even if the plan is reloaded from scratch each cycle (which it is). Diff-based would require storing the full previous conclusion set and computing the symmetric difference, which is more code for no benefit given monotonicity.

**Consequences:**
- **Positive:** Simple, O(1) per conclusion check.
- **Positive:** Correct even with full plan reload each cycle.
- **Negative:** If a conclusion disappears (plan edited externally to remove facts) and reappears, it will not re-trigger. This is acceptable — plan edits during an active watch session are an unusual workflow.

---

**END OF SPECIFICATION**
