# Hence CLI - Issues Found

This document lists issues encountered while testing the `hence` CLI tool as an LLM agent.

## Issues

### 1. ~~`block` command doesn't actually prevent task assignment~~ FIXED

**Status**: Fixed in commit `70d9801`

The `block` command now adds both:
- A `blocked_<task>` fact
- An annotated defeater rule: `blocked_<task> ~> ¬ready_<task>`

The annotation includes description and justification (the reason provided).
The `why-not` command also now shows active defeaters with their annotations.

---

### 2. `complete` command doesn't validate task exists

**Severity**: Medium

**Steps to reproduce**:
```bash
hence complete examples/api-project.dfl typo_task_name
```

**Expected behavior**: Error message like "Task 'typo_task_name' not found in plan" or at least a warning.

**Actual behavior**: Silently adds `f_completed_typo_task_name: >> completed_typo_task_name` to the file, which has no effect.

**Impact**: Typos in task names cause silent failures - the task won't actually be marked complete and dependent tasks won't become ready. An LLM agent might not realize its completion command failed.

**Suggestion**: Check if `task_<name>` exists in the plan before adding the completion fact.

---

### 3. Missing file argument shows misleading error

**Severity**: Low

**Steps to reproduce**:
```bash
hence next
```

**Expected behavior**: Error like "Missing file argument. Usage: hence next <file>"

**Actual behavior**: "Unknown command. Use 'hence help' for usage."

**Suggestion**: Add proper argument validation with helpful error messages.

---

### 4. Help examples use predicate syntax not supported by DFL

**Severity**: Low

**Steps to reproduce**:
```bash
hence help
```

The help output shows:
```
  hence explain project.dfl "assignTo(auth, security)"
  hence why-not project.dfl "ready(tests)"
```

**Issue**: The DFL format is propositional-only and doesn't support predicates. The actual format is:
```
  hence explain project.dfl assignTo_auth_security
  hence why-not project.dfl ready_tests
```

**Suggestion**: Update help examples to match actual DFL syntax conventions.

---

## Working Well

The following features worked correctly:

- `hence validate` - Correctly validates DFL syntax
- `hence next` - Shows available actions based on current state
- `hence status` - Shows all conclusions
- `hence assign` - Shows agent assignments
- `hence complete` - Adds completion facts and re-reasons (when task name is correct)
- `hence block` - Adds blocking fact and defeater rule with semantic annotations
- `hence explain` - Shows clear derivation chains with semantic annotations
- `hence why-not` - Explains missing prerequisites and shows active defeaters with annotations
- `hence require` - Abductive reasoning works correctly
- `hence trace` - Full reasoning trace is comprehensive
- `hence llm` - Reference documentation is helpful
- `@import` - Modular composition works well
- Semantic annotations appear correctly in `explain` output

## Testing Environment

- Hence version: 0.1.0
- Platform: macOS (Darwin 24.5.0)
- Test date: 2026-01-15
