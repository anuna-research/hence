# Evaluation Design: hence vs TODO Planning in CodeClash

## Hypothesis

Defeasible logic planning (hence) provides advantages over simple TODO-list planning in LLM agents for:
1. **Adaptive re-planning** - When blocked, hence can reason about alternatives
2. **Dependency awareness** - Explicit dependency graphs prevent premature actions
3. **Multi-agent coordination** - Multiple agents can query the same plan
4. **Transparent reasoning** - `explain` and `why-not` provide interpretable decisions
5. **Recovery from failures** - Defeaters allow graceful handling of discovered issues

## Experimental Design

### Control Variables
- **Same LLM**: Both agents use identical model (e.g., Claude Sonnet)
- **Same arena**: Both compete in identical game environment
- **Same prompts**: Strategy prompts are identical; only planning mechanism differs
- **Same rounds**: Equal number of rounds for adaptation

### Independent Variable
- **Planning mechanism**:
  - **hence-agent**: Uses DFL plans, queries `hence next`, asserts discoveries
  - **todo-agent**: Uses TodoWrite-style list, checks off items sequentially

### Dependent Variables (Metrics)

| Metric | What it measures | How to collect |
|--------|------------------|----------------|
| **Win rate** | Overall performance | Tournament results |
| **Adaptation rate** | Improvement per round | Win rate delta across rounds |
| **Recovery rate** | Bounce-back from losses | Win rate after a loss |
| **Plan coherence** | Logical consistency | Manual inspection of plans |
| **Blocking frequency** | How often agent gets stuck | Count of blocked states |
| **Re-plan count** | Adaptation frequency | Count of plan modifications |

### Arena Selection

**Recommended: BattleSnake**
- Well-understood game mechanics
- Multi-round adaptation opportunity
- Clear win/loss outcomes
- Existing infrastructure in CodeClash

**Alternative: Custom "Planning Arena"**
If BattleSnake doesn't stress planning enough, create an arena that:
- Requires multi-step strategies (not just reactive)
- Has recoverable failure states (can adapt after setbacks)
- Benefits from dependency tracking (ordering matters)

## Agent Architectures

### hence-agent

```
┌─────────────────────────────────────────────────────┐
│                  hence-agent                         │
├─────────────────────────────────────────────────────┤
│  1. Read game state (from arena)                    │
│  2. Assert discoveries: hence assert plan.dfl ...   │
│  3. Query next action: hence next plan.dfl --json   │
│  4. If blocked: hence why-not ... → re-plan         │
│  5. Execute action (modify code)                    │
│  6. Mark complete: hence complete plan.dfl <task>   │
└─────────────────────────────────────────────────────┘

Plan structure:
- Tasks: improve_offense, improve_defense, fix_bug, optimize_path
- Dependencies: fix_bug -> optimize_path (can't optimize broken code)
- Discoveries: discovered_opponent_aggressive => prioritize_defense
- Defeaters: discovered_timeout_issue ~> ¬ready_optimize (skip if slow)
```

### todo-agent

```
┌─────────────────────────────────────────────────────┐
│                  todo-agent                          │
├─────────────────────────────────────────────────────┤
│  1. Read game state (from arena)                    │
│  2. Update TODO list based on observations          │
│  3. Pick next TODO item (first incomplete)          │
│  4. Execute action (modify code)                    │
│  5. Mark TODO complete                              │
└─────────────────────────────────────────────────────┘

TODO structure:
- [ ] Improve offense
- [ ] Improve defense
- [x] Fix bug (completed)
- [ ] Optimize path
```

### Key Differences

| Aspect | hence-agent | todo-agent |
|--------|-------------|------------|
| **Dependencies** | Explicit in DFL rules | Implicit in ordering |
| **Blocking** | Detected via defeaters | Manual checking |
| **Re-planning** | Assert new rules/facts | Reorder/add TODOs |
| **Reasoning** | `hence explain` | None (opaque) |
| **Multi-agent** | Shared plan file | Separate lists |

## Tournament Configuration

```yaml
rounds: 10
game: BattleSnake
sims_per_round: 500
players:
  - name: hence-agent
    agent: HencePlayer
  - name: todo-agent
    agent: TodoPlayer
game_config:
  board_size: 11
```

## Success Criteria

1. **Primary**: hence-agent win rate > todo-agent win rate (p < 0.05)
2. **Secondary**: hence-agent shows faster adaptation (steeper improvement curve)
3. **Tertiary**: hence-agent recovers better from losses

## Threats to Validity

| Threat | Mitigation |
|--------|------------|
| Planning overhead slows hence-agent | Measure wall-clock time, factor out |
| TODO ordering mimics dependencies | Randomize TODO order in some trials |
| Arena doesn't require planning | Choose/design arena that stresses planning |
| Small sample size | Run 500+ simulations per round |

## Data Collection

1. **Tournament logs**: Win/loss per simulation
2. **Plan snapshots**: State of plan after each round
3. **Discovery logs**: What each agent discovered
4. **Timing data**: How long each agent takes per round
5. **Code diffs**: What changes each agent made

## Analysis Plan

1. **Aggregate win rates**: Binomial test for significance
2. **Per-round win rates**: Trend analysis for adaptation
3. **Matrix evaluation**: Compare all versions cross-round
4. **Qualitative review**: Inspect interesting games manually
