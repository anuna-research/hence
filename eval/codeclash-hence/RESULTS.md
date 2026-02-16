# Hence vs TODO Planning Evaluation Results

**Date:** 2026-01-16
**Tournament:** BattleSnake, 10 rounds, 100 simulations per round

## Executive Summary

This evaluation compared two planning strategies for LLM agents in a competitive coding game:
- **HencePlayer**: Uses defeasible logic (hence) for task planning
- **TodoPlayer**: Uses simple sequential TODO-list planning

**Result: TodoPlayer won 9-2 in round wins.**

However, this evaluation did not adequately test hence's capabilities due to fundamental limitations in the experimental design.

## Results

| Round | Hence Score | Todo Score | Winner |
|-------|-------------|------------|--------|
| 0 | 54 | 40 | hence-planner |
| 1 | 99 | 1 | hence-planner |
| 2 | 37 | 62 | todo-planner |
| 3 | 12 | 86 | todo-planner |
| 4 | 16 | 84 | todo-planner |
| 5 | 16 | 84 | todo-planner |
| 6 | 21 | 78 | todo-planner |
| 7 | 24 | 75 | todo-planner |
| 8 | 23 | 76 | todo-planner |
| 9 | 17 | 81 | todo-planner |
| 10 | 19 | 79 | todo-planner |

**Final Totals:**
- Hence: 338 game wins, 2 round wins
- Todo: 746 game wins, 9 round wins

## Critical Limitations

### 1. Task Exhaustion After Round 5

Both agents were initialized with only 5 tasks:

**HencePlayer tasks:**
- analyze_opponent
- improve_offense
- improve_defense
- fix_bugs
- optimize

**TodoPlayer tasks:**
- Analyze opponent strategy
- Improve offensive capabilities
- Improve defensive capabilities
- Fix any bugs
- Optimize performance

From Round 6 onwards, both agents logged:
```
WARN [todo-planner] No pending TODOs
WARN [hence-planner] No actions available from hence plan
```

This means **Rounds 6-10 had no code changes** - the agents just replayed their Round 5 code.

### 2. Hence's Core Features Were Not Tested

The hence planning system's key advantages include:
- **Dependency reasoning**: Tasks can depend on other tasks
- **Discovery assertions**: Agents can record findings that affect future planning
- **Defeaters**: Discovered blockers can defeat previously-valid conclusions
- **Adaptive replanning**: New facts change which tasks are ready

**None of these were meaningfully exercised because:**
1. All 5 tasks had no blocking dependencies in practice
2. The discovery assertions (`discovered_critical_bug`, etc.) didn't affect task availability
3. No tasks were blocked by discoveries
4. The static 5-task list didn't allow for adaptive expansion

### 3. Task Order May Have Hurt Hence

HencePlayer executed tasks in this order:
1. improve_offense (Round 1)
2. fix_bugs (Round 2)
3. optimize (Round 3)
4. analyze_opponent (Round 4)
5. improve_defense (Round 5)

TodoPlayer executed sequentially:
1. Analyze opponent strategy (Round 1)
2. Improve offensive capabilities (Round 2)
3. Improve defensive capabilities (Round 3)
4. Fix any bugs (Round 4)
5. Optimize performance (Round 5)

TodoPlayer's "analyze first" approach may have produced better-informed changes.

## What This Evaluation Actually Tested

This evaluation compared:
- **Task execution order** (hence's parallel-ready selection vs todo's sequential)
- **Static 5-task completion** in a competitive game
- **Code quality of initial changes** (Rounds 1-5)

This evaluation did **NOT** test:
- Adaptive replanning based on discoveries
- Dependency-aware task scheduling
- Recovery from blockers via defeaters
- Long-horizon planning with many interdependent tasks

## Recommendations for Future Evaluation

### 1. Dynamic Task Generation
Agents should generate new tasks based on game state, not use a fixed list.

### 2. Interdependent Tasks
Design scenarios where tasks genuinely depend on each other:
```dfl
r_defense_needs_analysis: completed_analyze_opponent -> ready_improve_defense_deps
```

### 3. Discoverable Blockers
Create situations where agents discover issues that block other tasks:
```dfl
# Agent discovers a bug while improving offense
f_bug: >> discovered_critical_bug
d_block_opt: has_blocking_bug ~> ¬ready_optimize
```

### 4. Longer Task Lists
Provide 15-20 tasks so agents have work throughout all 10 rounds.

### 5. Ablation Study
Compare hence with and without:
- Discovery assertions
- Defeater rules
- Dependency chains

## Files

- `codeclash/agents/hence_player.py` - HencePlayer implementation
- `codeclash/agents/todo_player.py` - TodoPlayer implementation
- `configs/eval/BattleSnake__hence__todo__r10__s100.yaml` - Tournament config
- `scripts/run_hence_eval.py` - Evaluation runner
- `logs/eval/hence_vs_todo/BattleSnake/` - Full tournament logs

## Conclusion

**TodoPlayer won this tournament, but this does not demonstrate that TODO planning is superior to defeasible logic planning.**

The evaluation failed to test hence's core value proposition: adaptive replanning based on discoveries and dependencies. A proper evaluation requires scenarios where:
1. Tasks have real dependencies
2. Discoveries affect what's possible
3. Agents need to recover from blockers
4. The task space is large enough for planning to matter

This evaluation serves as a baseline and infrastructure for future, more rigorous comparisons.
