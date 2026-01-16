# Hence vs TODO Planning Evaluation

This directory contains the files used to evaluate hence-based planning against
simple TODO-list planning using the CodeClash competitive benchmark.

## Overview

- **HencePlayer**: Agent using `hence` CLI for defeasible logic planning
- **TodoPlayer**: Baseline agent using sequential TODO-list planning
- **Arena**: BattleSnake (competitive snake game)
- **Tournament**: 10 rounds, 100 simulations per round

## Results

TodoPlayer won 9-2 in round wins. However, this evaluation did not adequately
test hence's core capabilities. See `RESULTS.md` for full analysis.

## Reproducing the Evaluation

### Prerequisites

1. Clone CodeClash:
   ```bash
   git clone https://github.com/codeclash-ai/codeclash.git
   cd codeclash
   pip install -e .
   ```

2. Install hence:
   ```bash
   pip install hence
   ```

3. Set up Docker (CodeClash requires Docker for agent isolation)

### Setup

1. Copy agent files:
   ```bash
   cp agents/hence_player.py <codeclash>/codeclash/agents/
   cp agents/todo_player.py <codeclash>/codeclash/agents/
   ```

2. Register agents in `<codeclash>/codeclash/agents/__init__.py`:
   ```python
   from codeclash.agents.hence_player import HencePlayer
   from codeclash.agents.todo_player import TodoPlayer

   # In get_agent():
   agents = {
       "dummy": Dummy,
       "mini": MiniSWEAgent,
       "hence": HencePlayer,
       "todo": TodoPlayer,
   }.get(config["agent"])
   ```

3. Copy config:
   ```bash
   mkdir -p <codeclash>/configs/eval/
   cp configs/BattleSnake__hence__todo__r10__s100.yaml <codeclash>/configs/eval/
   ```

### Running

```bash
export ANTHROPIC_API_KEY=your_key_here
export DOCKER_HOST=unix://$HOME/.docker/run/docker.sock  # if needed

cd <codeclash>
python -m codeclash.main configs/eval/BattleSnake__hence__todo__r10__s100.yaml
```

## Files

- `agents/hence_player.py` - HencePlayer implementation
- `agents/todo_player.py` - TodoPlayer baseline
- `configs/BattleSnake__hence__todo__r10__s100.yaml` - Tournament configuration
- `RESULTS.md` - Full results and analysis

## Limitations

This evaluation did not test hence's key features:
- Dependency reasoning between tasks
- Discovery assertions affecting planning
- Defeaters blocking invalid conclusions
- Adaptive replanning

See `RESULTS.md` for recommendations on improved evaluation design.
