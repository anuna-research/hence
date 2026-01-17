# REQ-002: Abductive Planning with Defeater Analysis

## Overview

Enhance `hence require` to show defeaters that could block each path, enabling goal-directed planning with failure awareness.

**Key Insight:** Multi-path abduction + defeater analysis = goal regression planning with non-monotonic reasoning, without assuming actions always succeed.

**Repository:** `hence`
**Depends on:** `spindle-racket` (defeater detection)

---

## Implementation Status

| Component | Status | Location |
|-----------|--------|----------|
| Multi-path abduction (`abduce`) | DONE | `hence/main.rkt`, `spindle-racket` |
| Display multiple hypothesis sets | DONE | `cmd-require` |
| Defeater analysis per path | PENDING | |
| Rule provenance per path | PENDING | |
| Critical path (common facts) | PENDING | |
| JSON output | PENDING | |

---

## Conceptual Model

### Classical Goal Regression (Monotonic)

```
Goal: deployed
Plan: assert tested → assert approved → deployed achieved
Assumption: Each step succeeds
```

Problem: Real actions can fail. Classical planning ignores this.

### Defeasible Abductive Planning (Non-Monotonic)

```
Goal: deployed

Path 1:
  Assert: tested, approved
  Achieves: deployed (defeasibly)
  Defeated by: security_hold, failed_review

Path 2:
  Assert: emergency_override
  Achieves: deployed (defeasibly)
  Defeated by: no_emergency_declared
```

**Key difference:** We don't promise success. We show what's needed AND what could block it.

---

## Why This Works

| Classical Planning | Defeasible Planning (DFL) |
|-------------------|---------------------------|
| Actions have effects | Facts enable conclusions |
| Effects are guaranteed | Conclusions are defeasible |
| Plan = action sequence | Plan = fact set + defeat conditions |
| Fails silently at runtime | Failure modes explicit upfront |

DFL rules model *intended* effects:
```dfl
deployed => tested, approved   # Intended: tested ∧ approved → deployed
security_hold ~> ¬deployed     # Reality: but security_hold blocks it
```

The planning question becomes:
- **What facts prove my goal?** (abduction - already implemented)
- **What could defeat each path?** (defeater analysis - this spec)

---

## Current Behavior

```bash
$ hence require plan.dfl deployed

To make deployed provable, add one of these fact sets:

  1. Add 2 facts:
       >> tested
       >> approved

  2. Add 1 fact:
       >> emergency_override
```

Shows paths but not risks.

---

## Target Behavior

```bash
$ hence require plan.dfl deployed

To make deployed provable:

  Path 1 (2 facts):
       >> tested
       >> approved
     Via rules: r_standard_deploy
     Defeated by:
       - security_hold (blocks r_standard_deploy)
       - failed_tests (blocks tested)

  Path 2 (1 fact):
       >> emergency_override
     Via rules: r_emergency_deploy
     Defeated by:
       - no_emergency_declared (blocks r_emergency_deploy)
       - audit_pending (blocks emergency_override)

  Common to all paths: (none)
```

---

## Requirements

### REQ-002.1: Defeater Analysis Per Path

The system SHALL show defeaters that could block each abduction path.

**For each path, identify:**
1. Rules used to derive the goal from the hypothesized facts
2. Defeaters that target those rules
3. Defeaters that target intermediate conclusions

**Acceptance Criteria:**
- [ ] Each path shows relevant defeaters
- [ ] Defeaters linked to which rule/conclusion they block
- [ ] Transitive defeaters included (D1 defeats X, X needed for Y)

**Trace:** TEST-002.1

---

### REQ-002.2: Rule Provenance

The system SHALL show which rules enable each path.

**Output:**
```
Path 1:
  >> tested
  >> approved
  Via rules: r_deploy_ready, r_final_deploy
```

**Acceptance Criteria:**
- [ ] Rules listed for each path
- [ ] Rule chain shown (not just final rule)

**Trace:** TEST-002.2

---

### REQ-002.3: Critical Path Analysis

The system SHALL identify facts common to all paths.

**Example:**
```
Path 1: tested, approved
Path 2: tested, emergency_override

Common to all paths: tested
```

**Acceptance Criteria:**
- [ ] Intersection of all paths computed
- [ ] Shown separately from path-specific facts
- [ ] Empty intersection handled gracefully

**Trace:** TEST-002.3

---

### REQ-002.4: JSON Output

The system SHALL support JSON output for LLM consumption.

```bash
$ hence require plan.dfl deployed --format json
```

```json
{
  "goal": "deployed",
  "paths": [
    {
      "facts": ["tested", "approved"],
      "via_rules": ["r_deploy_ready", "r_final_deploy"],
      "defeated_by": [
        {"defeater": "security_hold", "blocks": "r_final_deploy"},
        {"defeater": "failed_tests", "blocks": "tested"}
      ]
    },
    {
      "facts": ["emergency_override"],
      "via_rules": ["r_emergency_deploy"],
      "defeated_by": [
        {"defeater": "no_emergency_declared", "blocks": "r_emergency_deploy"}
      ]
    }
  ],
  "common_facts": [],
  "already_provable": false
}
```

**Acceptance Criteria:**
- [ ] `--format json` flag supported
- [ ] Valid JSON output
- [ ] All paths with defeaters included

**Trace:** TEST-002.4

---

### REQ-002.5: Assume Flag

The system SHALL support hypothetical facts to refine paths.

```bash
# Single fact
$ hence require plan.dfl deployed --assume tested

# Multiple facts (repeated flag)
$ hence require plan.dfl deployed --assume tested --assume approved

# Multiple facts (comma-separated)
$ hence require plan.dfl deployed --assume tested,approved,reviewed

Path 1 (1 fact remaining):
     >> security_ok
   Defeated by: security_hold
```

**Acceptance Criteria:**
- [ ] `--assume` adds facts to current state
- [ ] Abduction accounts for assumed facts
- [ ] Multiple `--assume` flags supported
- [ ] Comma-separated list supported

**Trace:** TEST-002.5

---

### REQ-002.6: Verbose Annotations

The system SHALL support `-v` flag to show all rule annotations.

**Basic output:**
```bash
$ hence require plan.dfl deployed

Path 1 (2 facts):
     >> tested
     >> approved
   Defeated by: security_hold
```

**Verbose output:**
```bash
$ hence require plan.dfl deployed -v

Path 1 (2 facts):
     >> tested
     >> approved
   Via rules:
     r_deploy:
       description: "Standard deployment requires tests and approval"
       author: "security-team"
       created: "2026-01-10"
       policy: "DEPLOY-001"
       confidence: 0.95
   Defeated by:
     d_security:
       description: "Deployment blocked during active security review"
       author: "security-team"
       severity: "high"
       policy: "SECURITY-POLICY-001"
```

**Annotations come from rule frontmatter:**
```dfl
---
description: "Standard deployment requires tests and approval"
author: "security-team"
created: "2026-01-10"
policy: "DEPLOY-001"
---
r_deploy: deployed => tested, approved
```

**Use cases:**
- Understanding rationale (description)
- Tracing provenance (author, created, policy)
- Assessing confidence (mined rules)
- Linking to external documentation (policy references)

**Acceptance Criteria:**
- [ ] `-v` flag recognized
- [ ] All frontmatter annotations displayed
- [ ] Annotations shown for both rules and defeaters
- [ ] Graceful handling of rules without annotations

**Trace:** TEST-002.6

---

## Non-Monotonic Planning Model

### Why Defeaters Replace Delete Effects

Classical STRIPS:
```
Action: deploy
  Preconditions: tested, approved
  Add effects: deployed
  Delete effects: pending_deploy
```

DFL equivalent:
```dfl
# "Deploy" as defeasible conclusion
deployed => tested, approved

# "Pending" defeated when deployed
deployed ~> ¬pending_deploy

# Failure conditions as defeaters
security_hold ~> ¬deployed
rollback ~> ¬deployed
```

The DFL model is **more expressive**:
- Delete effects are just defeaters in reverse
- Multiple independent failure modes
- Priorities between competing conclusions

### Planning Without Monotonic Actions

Classical: "Execute action A, state changes from S to S'"
DFL: "Assert facts F, conclusions C become defeasibly provable"

The "action" (asserting facts) is monotonic - you only add facts.
But the "effect" (conclusions) is non-monotonic - defeaters can block.

This matches reality:
- You can always *try* to deploy (assert the facts)
- But success depends on whether defeaters are active

---

## Implementation

### Algorithm

```racket
(define (require-with-defeaters theory goal)
  ;; 1. Get existing abduction paths
  (define paths (abduce theory goal))

  ;; 2. For each path, find defeaters
  (for/list ([path paths])
    (define facts (hypothesis-set->literals path))
    (define rules (trace-rules-used theory goal facts))
    (define defeaters (find-defeaters-for-rules theory rules))
    (list facts rules defeaters))

  ;; 3. Compute common facts
  (define common (apply set-intersect (map first paths)))

  ;; 4. Format output
  ...)
```

### Integration Points

```racket
;; From spindle-racket
(require spindle-racket/src/spindle)

;; Need to add/expose:
;; - trace-rules-used: theory goal facts -> (listof rule)
;; - find-defeaters-for-rules: theory rules -> (listof defeater-info)
```

---

## Test Specifications

### TEST-002.1: Defeater Detection

**Given:**
```dfl
r1: deployed => tested, approved
d1: security_hold ~> ¬deployed
```

**When:** `hence require test.dfl deployed`

**Then:**
```
Path 1:
     >> tested
     >> approved
   Defeated by: security_hold
```

---

### TEST-002.2: Multiple Paths Different Defeaters

**Given:**
```dfl
r1: deployed => tested, approved
r2: deployed => emergency_override
d1: security_hold ~> ¬deployed
d2: no_emergency ~> ¬emergency_override
```

**When:** `hence require test.dfl deployed`

**Then:**
```
Path 1 (via r1):
     >> tested, approved
   Defeated by: security_hold

Path 2 (via r2):
     >> emergency_override
   Defeated by: no_emergency
```

---

### TEST-002.3: Common Facts

**Given:**
```dfl
r1: deployed => tested, approved
r2: deployed => tested, emergency_override
```

**When:** `hence require test.dfl deployed`

**Then:**
```
Common to all paths: tested
```

---

### TEST-002.4: Assume Flag

**Given:**
```dfl
r1: deployed => tested, approved
```

**When:** `hence require test.dfl deployed --assume tested`

**Then:**
```
Path 1 (1 fact):
     >> approved
```

---

### TEST-002.5: Verbose Annotations

**Given:**
```dfl
---
description: "Deploy when ready"
author: "ops-team"
---
r1: deployed => tested, approved

---
description: "Security review blocks deploy"
severity: "high"
---
d1: security_hold ~> ¬deployed
```

**When:** `hence require test.dfl deployed -v`

**Then:**
```
Path 1 (2 facts):
     >> tested
     >> approved
   Via rules:
     r1:
       description: "Deploy when ready"
       author: "ops-team"
   Defeated by:
     d1:
       description: "Security review blocks deploy"
       severity: "high"
```

---

## Implementation Plan

### Phase 1: Defeater Analysis

1. [ ] Add `find-defeaters-for-conclusion` to spindle-racket
2. [ ] Integrate defeater lookup into `cmd-require`
3. [ ] Display defeaters per path

### Phase 2: Rule Provenance

1. [ ] Add `trace-derivation-rules` to spindle-racket
2. [ ] Show "via rules" for each path

### Phase 3: Enhanced Output

1. [ ] Compute and display common facts
2. [ ] Add `--format json` flag
3. [ ] Add `--assume` flag
4. [ ] Add `-v` flag for verbose annotations
5. [ ] Fetch annotations via `get-rule-annotations`

---

## Traceability

```
REQ-002.1 -> TEST-002.1
REQ-002.2 -> TEST-002.2
REQ-002.3 -> TEST-002.3
REQ-002.4 -> TEST-002.4
REQ-002.5 -> TEST-002.4
REQ-002.6 -> TEST-002.5
```

---

## Summary

**What we're building:** Enhanced `hence require` that shows not just what facts are needed, but what could go wrong.

**Why it matters:** This is goal regression planning with honest failure analysis - more useful than classical planning that assumes success.

**Key insight:** Multi-path abduction + defeater analysis = defeasible planning without inventing new action semantics.
