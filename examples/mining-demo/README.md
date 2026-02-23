# Process Mining Demo

This demo shows how to use Hence's process mining commands to discover workflow patterns from execution traces.

## Scenario

A software development team has 5 completed feature implementations captured as DFL traces:
- **trace-001**: Login feature - happy path
- **trace-002**: Signup feature - review rejection, then approved
- **trace-003**: Dashboard feature - happy path
- **trace-004**: Search feature - tests failed, hotfix applied
- **trace-005**: API feature - happy path

## Commands

### 1. Extract Event Log

Extract and view the event log from all traces:

```bash
hence learn extract-log traces/*.dfl --format summary
```

Output:
```
Event Log Summary
=================
Cases: 5
Total events: 48

Case: trace-001.dfl (8 events)
  task -> claimed -> done -> ready -> claimed -> approved -> done -> deployed

Case: trace-002.dfl (13 events)
  task -> claimed -> done -> ready -> claimed -> rejected -> claimed -> done -> ready -> claimed -> approved -> done -> deployed
  (includes rejection/fix cycle)

...
```

### 2. Mine Rules from Traces

Discover workflow patterns automatically:

```bash
hence learn rules traces/*.dfl --format summary
```

Output:
```
Mining Results
==============
Traces: 5
Rules learned: 5
Conflicts detected: 1
Choice points: 1

Learned Rules:
  [r_mined_1] claimed => done (support: 7, confidence: 0.58)
  [r_mined_2] claimed => approved (support: 5, confidence: 1.00)
  [r_mined_3] approved => failed (support: 1, confidence: 1.00)
  [r_mined_4] done => deployed (support: 5, confidence: 1.00)
  [r_mined_5] done => ready (support: 6, confidence: 1.00)

Conflicts:
  choice: (task ready failed)

Choice Points:
  After claimed: (failed ready task)
```

**Interpretation:**
- Rule 2 & 4 have 100% confidence - these are consistent patterns
- Rule 1 has 58% confidence - "claimed => done" happens but not always
- A choice point after "claimed" shows alternative paths (normal flow vs failure)

### 3. Output as DFL

Get mined rules in DFL format to add to your workflow:

```bash
hence learn rules traces/*.dfl --format dfl
```

Output:
```dfl
# Mined rules (5 traces, 48 events)
# Generated: 2026-01-17

[r_mined_1] claimed => done
# support: 7, confidence: 0.58

[r_mined_2] claimed => approved
# support: 5, confidence: 1.00

[r_mined_4] done => deployed
# support: 5, confidence: 1.00
```

### 4. Validate Against Existing Workflow

Compare discovered patterns against documented workflow:

```bash
hence learn validate-rules traces/*.dfl --against workflow.dfl
```

Output:
```
Validation Report
=================
Traces analyzed: 5
Rules learned: 9
Existing rules: 12

Coverage:
  Already covered: 0 rules
  New patterns: 9 rules

Confidence:
  High confidence (≥0.70): 4 rules
  Low confidence (<0.70): 5 rules (review recommended)

Conflicts: None detected

New Rules (not in existing DFL):
  [r_mined_2] claimed => approved
    support: 5, confidence: 1.00
  [r_mined_4] done => deployed
    support: 5, confidence: 1.00
  ...

Low Confidence Rules (review recommended):
  [r_mined_1] claimed => done
    support: 7, confidence: 0.58
  ...
```

**Interpretation:**
- 9 new patterns discovered not in the documented workflow
- 4 high-confidence rules could be added to the workflow
- 5 low-confidence rules need human review

### 5. JSON Output for LLM Consumption

Get structured output for LLM agents:

```bash
hence learn rules traces/*.dfl --format json
```

This produces a JSON object with:
- `rules`: Discovered rules with support/confidence
- `conflicts`: Detected mutually exclusive patterns
- `choice_points`: Alternative paths with frequencies
- `footprint`: Activity relationship matrix
- `petri_net`: Full Petri net representation

## Files

- `workflow.dfl` - Documented feature development workflow
- `traces/trace-*.dfl` - Completed execution traces with timestamps

## Use Cases

1. **Process Discovery**: Mine unknown processes from execution logs
2. **Conformance Checking**: Compare actual behavior vs documented workflow
3. **Process Enhancement**: Identify missing rules to add to workflow
4. **Quality Assurance**: Flag low-confidence patterns for review
