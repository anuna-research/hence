# Hence CLI - LLM Agent Usability Issues

Identified while testing `hence` as an LLM agent attempting to coordinate multi-agent task planning.

## Critical Issues

### 1. `next` command output is too verbose

**Problem**: The `next` command dumps all definite and defeasible conclusions before showing next actions. An LLM agent just wants to know "what should I do next?" - the full reasoning trace is noise that wastes tokens.

**Current output** (truncated):
```
Definite conclusions:
  +D no_deps_models
  +D task_tests
  ... (15+ more lines)

Defeasible conclusions:
  +d ready_auth
  +d assignTo_models_coder
  ... (20+ more lines)

Next actions:
  1. assignTo_models_coder
  2. assignTo_auth_security
```

**Expected output**:
```
Next actions:
  1. assignTo_models_coder
  2. assignTo_auth_security
```

**Severity**: High - wastes LLM context tokens on every query

---

### 2. No JSON output format

**Problem**: LLM agents work best with structured data they can parse programmatically. The tool has no `--json` flag - attempting to use it causes "Unknown command" error.

**Current behavior**:
```bash
$ hence next plan.dfl --json
Unknown command. Use 'hence help' for usage.
```

**Expected behavior**:
```bash
$ hence next plan.dfl --json
{"next_actions": ["assignTo_models_coder", "assignTo_auth_security"]}
```

**Severity**: High - prevents programmatic integration

---

### 3. `complete` doesn't accept task_ prefix

**Problem**: The output shows `task_models` but `complete` expects just `models`. If an LLM copies from output, it fails.

**Current behavior**:
```bash
$ hence assign plan.dfl
  +d assignTo_models_coder    # shows task_models in other output

$ hence complete plan.dfl task_models
Error: Task 'task_models' not found in plan.
Expected fact: task_task_models
```

**Expected behavior**: Accept both `models` and `task_models` as input.

**Severity**: Medium - causes confusion and errors

---

### 4. Completed tasks still show as actionable

**Problem**: After running `hence complete plan.dfl models`, the `assignTo_models_coder` action still appears in next actions. Why assign a completed task?

**Current behavior**:
```bash
$ hence complete plan.dfl models
Added: f_completed_models: >> completed_models

Next actions:
  1. assignTo_models_coder    # <-- why is this still here?
  2. assignTo_crud_coder
```

**Expected behavior**: Completed tasks should not appear in assignment recommendations.

**Severity**: High - confuses agent about what to work on

---

### 5. Superiority relations don't filter conflicting assignments

**Problem**: Both `assignTo_auth_security` and `assignTo_auth_coder` appear in `next` output, even though `r20 > r11` declares security beats coder for auth.

**Current behavior**:
```bash
$ hence next plan.dfl
Next actions:
  1. assignTo_auth_security
  2. assignTo_auth_coder      # <-- should be filtered by superiority
```

**Expected behavior**: Only show the winning assignment when superiority is defined.

**Severity**: High - defeats the purpose of superiority relations

---

## Moderate Issues

### 6. No "claim" or "start" command

**Problem**: An agent should be able to indicate "I'm starting work on this task" before completing it. This prevents other agents from picking up the same task.

**Current workflow**:
1. `hence next` - see available work
2. (no way to claim it)
3. `hence complete` - mark done

**Expected workflow**:
1. `hence next` - see available work
2. `hence claim plan.dfl auth` - mark as in-progress
3. `hence complete plan.dfl auth` - mark done

**Severity**: Medium - prevents proper multi-agent coordination

---

### 7. No agent filtering in assign/next

**Problem**: Can't ask "what tasks are available FOR ME?" An LLM agent knows its capabilities (e.g., "I am the security agent") but can't filter assignments.

**Current behavior**: Shows all assignments for all agents.

**Expected behavior**:
```bash
$ hence next plan.dfl --agent security
Next actions for agent_security:
  1. assignTo_auth_security
```

**Severity**: Medium - forces agents to parse irrelevant assignments

---

### 8. Error message for --json flag is misleading

**Problem**: Using `--json` flag says "Unknown command" instead of "Unknown flag".

**Current behavior**:
```bash
$ hence next plan.dfl --json
Unknown command. Use 'hence help' for usage.
```

**Expected behavior**:
```bash
$ hence next plan.dfl --json
Error: Unknown flag '--json'. Did you mean to use a supported flag?
```

**Severity**: Low - confusing error message

---

## Summary

| Issue | Severity | Type |
|-------|----------|------|
| Verbose `next` output | High | Output |
| No JSON format | High | Feature |
| Completed tasks still actionable | High | Logic bug |
| Superiority not filtering conflicts | High | Logic bug |
| task_ prefix not accepted | Medium | UX |
| No claim command | Medium | Feature |
| No agent filtering | Medium | Feature |
| Misleading --json error | Low | UX |
