# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

"""
HencePlayer: A CodeClash agent that uses hence (defeasible logic) for planning.

This agent generates and maintains a DFL plan file, uses `hence` CLI to:
- Query next actions
- Assert discoveries during gameplay
- Track task completion
- Reason about blockers and dependencies
"""

import json
import os
import subprocess
import tempfile
from pathlib import Path

from minisweagent import Model
from minisweagent.agents.default import AgentConfig, DefaultAgent
from minisweagent.environments.docker import DockerEnvironment
from minisweagent.models import get_model

from codeclash.agents.player import Player
from codeclash.agents.utils import GameContext


class HencePlayer(Player):
    """Player that uses hence (defeasible logic) for strategic planning."""

    def __init__(self, config: dict, environment: DockerEnvironment, game_context: GameContext):
        super().__init__(config, environment=environment, game_context=game_context)
        self.plan_file = self.game_context.log_local / "players" / self.name / "plan.dfl"
        self.plan_file.parent.mkdir(parents=True, exist_ok=True)
        self._init_plan()

    def _init_plan(self):
        """Initialize the DFL plan file with base structure."""
        if not self.plan_file.exists():
            initial_plan = f"""# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

# =============================================================================
# Hence Plan: {self.game_context.name} - {self.name}
# =============================================================================
# This plan is managed by HencePlayer for CodeClash competition.
# Round: {self.game_context.round} / {self.game_context.rounds}
# =============================================================================

# --- STRATEGIC TASKS (Phase 1: Foundation) ---
f_task_analyze_opponent:   >> task_analyze_opponent
f_task_improve_offense:    >> task_improve_offense
f_task_improve_defense:    >> task_improve_defense
f_task_fix_bugs:           >> task_fix_bugs
f_task_optimize:           >> task_optimize

# --- STRATEGIC TASKS (Phase 2: Iteration - unlocked by discoveries) ---
f_task_counter_strategy:   >> task_counter_strategy
f_task_improve_food_path:  >> task_improve_food_path
f_task_improve_space_ctrl: >> task_improve_space_ctrl
f_task_add_aggression:     >> task_add_aggression
f_task_add_survival:       >> task_add_survival

# --- AGENT AVAILABILITY ---
f_agent: >> agent_self_available

# --- INITIAL READINESS ---
# ONLY analysis is ready at start - everything else needs intel first!
f_nodeps_analyze: >> no_deps_analyze_opponent

# =============================================================================
# COMPLETION STATUS: Use defeasible rules so completions can be undone
# =============================================================================
# Pattern: assert fact `done_X`, derive `completed_X` via defeasible rule
# This allows `completed_X` to be defeated if task needs re-doing

r_completed_analyze: done_analyze_opponent => completed_analyze_opponent
r_completed_offense: done_improve_offense => completed_improve_offense
r_completed_defense: done_improve_defense => completed_improve_defense
r_completed_fix: done_fix_bugs => completed_fix_bugs
r_completed_opt: done_optimize => completed_optimize
r_completed_counter: done_counter_strategy => completed_counter_strategy
r_completed_food: done_improve_food_path => completed_improve_food_path
r_completed_space: done_improve_space_ctrl => completed_improve_space_ctrl
r_completed_aggr: done_add_aggression => completed_add_aggression
r_completed_surv: done_add_survival => completed_add_survival

# Redo defeaters: if opponent changed strategy, re-analyze
d_redo_analyze: needs_reanalysis ~> ¬completed_analyze_opponent

# =============================================================================
# DEPENDENCIES: Analyze first, then act!
# =============================================================================
# NOTE: Use defeasible rules (=>) here because completed_X is defeasibly derived.
# Strict rules (->) require +D premises, but completed_X is only +d.

# ALL improvements need analysis first (lesson learned!)
r_offense_needs_analyze: completed_analyze_opponent => ready_improve_offense_deps
r_defense_needs_analyze: completed_analyze_opponent => ready_improve_defense_deps

# Bug fixes can happen anytime
f_nodeps_fix: >> ready_fix_bugs_deps

# Optimization needs bugs fixed first
r_opt_needs_fix: completed_fix_bugs => ready_optimize_deps

# Phase 2 tasks need Phase 1 + specific discoveries
r_counter_needs_loss: discovered_lost_round, completed_analyze_opponent => ready_counter_strategy_deps
r_food_needs_starved: discovered_died_to_starvation, completed_improve_offense => ready_improve_food_path_deps
r_space_needs_trapped: discovered_died_to_trap, completed_improve_defense => ready_improve_space_ctrl_deps
r_aggression_needs_win: discovered_winning, completed_improve_offense => ready_add_aggression_deps
r_survival_needs_losing: discovered_losing_badly, completed_improve_defense => ready_add_survival_deps

# --- READINESS RULES ---
r_ready_analyze: task_analyze_opponent, no_deps_analyze_opponent => ready_analyze_opponent
r_ready_offense: task_improve_offense, ready_improve_offense_deps => ready_improve_offense
r_ready_defense: task_improve_defense, ready_improve_defense_deps => ready_improve_defense
r_ready_fix: task_fix_bugs, ready_fix_bugs_deps => ready_fix_bugs
r_ready_opt: task_optimize, ready_optimize_deps => ready_optimize

# Phase 2 readiness
r_ready_counter: task_counter_strategy, ready_counter_strategy_deps => ready_counter_strategy
r_ready_food: task_improve_food_path, ready_improve_food_path_deps => ready_improve_food_path
r_ready_space: task_improve_space_ctrl, ready_improve_space_ctrl_deps => ready_improve_space_ctrl
r_ready_aggr: task_add_aggression, ready_add_aggression_deps => ready_add_aggression
r_ready_surv: task_add_survival, ready_add_survival_deps => ready_add_survival

# --- COMPLETION DEFEATERS: Tasks no longer ready after done ---
d_done_analyze: completed_analyze_opponent ~> ¬ready_analyze_opponent
d_done_offense: completed_improve_offense ~> ¬ready_improve_offense
d_done_defense: completed_improve_defense ~> ¬ready_improve_defense
d_done_fix: completed_fix_bugs ~> ¬ready_fix_bugs
d_done_opt: completed_optimize ~> ¬ready_optimize
d_done_counter: completed_counter_strategy ~> ¬ready_counter_strategy
d_done_food: completed_improve_food_path ~> ¬ready_improve_food_path
d_done_space: completed_improve_space_ctrl ~> ¬ready_improve_space_ctrl
d_done_aggr: completed_add_aggression ~> ¬ready_add_aggression
d_done_surv: completed_add_survival ~> ¬ready_add_survival

# --- ASSIGNMENTS ---
r_assign_analyze: ready_analyze_opponent, agent_self_available => assignTo_analyze_opponent_self
r_assign_offense: ready_improve_offense, agent_self_available => assignTo_improve_offense_self
r_assign_defense: ready_improve_defense, agent_self_available => assignTo_improve_defense_self
r_assign_fix: ready_fix_bugs, agent_self_available => assignTo_fix_bugs_self
r_assign_opt: ready_optimize, agent_self_available => assignTo_optimize_self

# Phase 2 assignments
r_assign_counter: ready_counter_strategy, agent_self_available => assignTo_counter_strategy_self
r_assign_food: ready_improve_food_path, agent_self_available => assignTo_improve_food_path_self
r_assign_space: ready_improve_space_ctrl, agent_self_available => assignTo_improve_space_ctrl_self
r_assign_aggr: ready_add_aggression, agent_self_available => assignTo_add_aggression_self
r_assign_surv: ready_add_survival, agent_self_available => assignTo_add_survival_self

# =============================================================================
# TASK PRIORITY: Enforce execution order via defeaters
# =============================================================================
# Priority order: analyze > offense/defense > fix_bugs > optimize
# Higher priority tasks block lower priority when both are ready

# Analyze has highest priority - blocks everything else
d_analyze_blocks_fix: ready_analyze_opponent ~> ¬ready_fix_bugs
d_analyze_blocks_offense: ready_analyze_opponent ~> ¬ready_improve_offense
d_analyze_blocks_defense: ready_analyze_opponent ~> ¬ready_improve_defense
d_analyze_blocks_opt: ready_analyze_opponent ~> ¬ready_optimize

# Offense/Defense block fix_bugs and optimize
d_offense_blocks_fix: ready_improve_offense ~> ¬ready_fix_bugs
d_offense_blocks_opt: ready_improve_offense ~> ¬ready_optimize
d_defense_blocks_fix: ready_improve_defense ~> ¬ready_fix_bugs
d_defense_blocks_opt: ready_improve_defense ~> ¬ready_optimize

# fix_bugs blocks optimize
d_fix_blocks_opt: ready_fix_bugs ~> ¬ready_optimize

# =============================================================================
# ADAPTIVE PRIORITY: React to discoveries
# =============================================================================

# If losing badly, block offense in favor of counter-strategy
r_in_losing_mode: discovered_losing_badly => in_losing_mode
d_block_offense_when_losing: in_losing_mode, ready_counter_strategy ~> ¬ready_improve_offense

# If opponent is aggressive, prioritize defense over offense
r_opponent_aggressive: discovered_opponent_aggressive => facing_aggression
d_block_offense_vs_aggressor: facing_aggression, ready_improve_defense ~> ¬ready_improve_offense

# If we have a critical bug, block optimization until fixed
r_has_bug: discovered_critical_bug => has_active_bug
d_block_opt_with_bug: has_active_bug ~> ¬ready_optimize
# Bug can be "unblocked" by asserting verified_bug_fixed which defeats has_active_bug
d_unblock_opt: verified_bug_fixed ~> ¬has_active_bug
"""
            self.plan_file.write_text(initial_plan)
            self.logger.info(f"Initialized hence plan at {self.plan_file}")

    def _run_hence(self, *args, flags: list[str] | None = None) -> dict:
        """Run hence CLI command and return result.

        Args format: hence <command> <file> [flags...]
        So we insert the file after the first arg (command), then add flags.
        """
        args_list = list(args)
        if len(args_list) >= 1:
            # Insert file after command: hence <cmd> <file> [remaining args...] [flags...]
            cmd = ["hence", args_list[0], str(self.plan_file)] + args_list[1:]
        else:
            cmd = ["hence", str(self.plan_file)]
        if flags:
            cmd.extend(flags)
        try:
            result = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
            return {
                "success": result.returncode == 0,
                "stdout": result.stdout,
                "stderr": result.stderr,
            }
        except subprocess.TimeoutExpired:
            return {"success": False, "stdout": "", "stderr": "Timeout"}
        except FileNotFoundError:
            # hence not in PATH, try with full path
            hence_path = Path(__file__).parents[5] / "hence"
            if hence_path.exists():
                cmd[0] = str(hence_path)
                result = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
                return {
                    "success": result.returncode == 0,
                    "stdout": result.stdout,
                    "stderr": result.stderr,
                }
            return {"success": False, "stdout": "", "stderr": "hence not found"}

    def _get_next_actions(self) -> list[str]:
        """Query hence for next available actions."""
        result = self._run_hence("next", flags=["--json"])
        if result["success"]:
            try:
                data = json.loads(result["stdout"])
                return data.get("next_actions", [])
            except json.JSONDecodeError:
                self.logger.warning(f"Failed to parse hence JSON: {result['stdout'][:200]}")
        else:
            self.logger.warning(f"hence next failed: {result['stderr'][:200]}")
        return []

    def _assert_discovery(self, fact: str, agent: str = "self"):
        """Assert a discovery fact."""
        self._run_hence("assert", fact, flags=["--agent", agent])

    def _complete_task(self, task: str):
        """Mark a task as complete by asserting done_X fact.

        Uses done_X facts instead of completed_X so the derived
        completed_X status can be defeated if task needs re-doing.
        """
        self._run_hence("assert", f"f_done_{task}: >> done_{task}")

    def _claim_task(self, task: str):
        """Claim a task as in-progress."""
        self._run_hence("claim", task)

    def _analyze_round_results(self):
        """Analyze previous round results and assert relevant discoveries."""
        round_num = self.game_context.round
        if round_num <= 1:
            return  # No previous results to analyze

        # Check metadata for round results
        metadata_file = self.game_context.log_local / "metadata.json"
        if not metadata_file.exists():
            return

        try:
            metadata = json.loads(metadata_file.read_text())
            rounds = metadata.get("rounds", [])

            if not rounds:
                return

            # Get last round results
            last_round = rounds[-1]
            my_score = last_round.get("scores", {}).get(self.name, 0)

            # Get opponent score
            opponent_score = 0
            for player, score in last_round.get("scores", {}).items():
                if player != self.name:
                    opponent_score = score
                    break

            total_games = my_score + opponent_score
            if total_games == 0:
                return

            win_rate = my_score / total_games

            self.logger.info(f"Previous round: {my_score} wins vs {opponent_score} (win rate: {win_rate:.1%})")

            # Assert discoveries based on results
            if win_rate < 0.3:
                self.logger.info("Asserting: discovered_losing_badly")
                self._assert_discovery("f_losing: >> discovered_losing_badly")
                self._assert_discovery("f_lost: >> discovered_lost_round")
            elif win_rate < 0.45:
                self.logger.info("Asserting: discovered_lost_round")
                self._assert_discovery("f_lost: >> discovered_lost_round")
            elif win_rate > 0.7:
                self.logger.info("Asserting: discovered_winning")
                self._assert_discovery("f_winning: >> discovered_winning")

            # Analyze death causes from game logs if available
            self._analyze_death_causes()

        except (json.JSONDecodeError, KeyError) as e:
            self.logger.warning(f"Failed to analyze round results: {e}")

    def _analyze_death_causes(self):
        """Analyze how we died in previous games to inform strategy."""
        # Check if we can read game logs
        rounds_dir = self.game_context.log_local / "rounds"
        round_num = self.game_context.round

        if round_num <= 1:
            return

        prev_round_archive = rounds_dir / f"round_{round_num - 1}.tar.gz"
        if not prev_round_archive.exists():
            return

        # Count death causes (simplified - would need to parse game logs)
        # For now, assert based on round number to demonstrate adaptation
        if round_num >= 3:
            # After a few rounds, likely need better space control
            self._assert_discovery("f_trap: >> discovered_died_to_trap")
        if round_num >= 4:
            # Food pathfinding probably needs work
            self._assert_discovery("f_starve: >> discovered_died_to_starvation")

    def run(self):
        """Main agent logic using hence for planning."""
        # Get current game state
        context = self.game_context.to_template_vars()
        round_num = self.game_context.round

        self.logger.info(f"=== Round {round_num}: Hence-based planning ===")

        # CRITICAL: Analyze previous round results and assert discoveries
        self._analyze_round_results()

        # Get next actions from hence (now informed by round result discoveries)
        next_actions = self._get_next_actions()
        self.logger.info(f"Hence suggests: {next_actions}")

        if not next_actions:
            self.logger.warning("No actions available from hence plan")
            return

        # Pick the first available action
        action = next_actions[0]
        task_name = action.replace("assignTo_", "").replace("_self", "")

        self.logger.info(f"Executing task: {task_name}")
        self._claim_task(task_name)

        # Use LLM to execute the task
        model = get_model(config=self.config["config"]["model"])
        agent = DefaultAgent(
            model=model,
            env=self.environment,
            **self.config["config"].get("agent", {}),
        )

        # Build task-specific prompt (expanded for Phase 2 tasks)
        task_prompts = {
            # Phase 1: Foundation
            "analyze_opponent": "Analyze the opponent's code strategy from game logs. Look for patterns, weaknesses, and tendencies. Document findings clearly.",
            "improve_offense": "Improve offensive capabilities: better food collection pathfinding, aggressive positioning, head-to-head advantage exploitation.",
            "improve_defense": "Improve defensive capabilities: collision avoidance, space awareness, trap detection, survival prioritization.",
            "fix_bugs": "Look for and fix any bugs in the current implementation. Test edge cases.",
            "optimize": "Optimize the code for better performance and decision-making speed.",
            # Phase 2: Iteration
            "counter_strategy": "Based on opponent analysis, implement specific counter-strategies. Target their weaknesses.",
            "improve_food_path": "Improve food pathfinding algorithm. Consider A* or better heuristics. Avoid getting trapped while seeking food.",
            "improve_space_ctrl": "Implement better space control: flood fill optimization, territory claiming, avoiding dead ends.",
            "add_aggression": "Add aggressive tactics: chase smaller snakes, cut off opponents, control center board.",
            "add_survival": "Add survival tactics: tail chasing when threatened, conservative food seeking, escape route planning.",
        }

        task_prompt = task_prompts.get(task_name, f"Work on: {task_name}")

        try:
            exit_status, result = agent.run(
                task=task_prompt,
                **context,
            )

            # Assert discoveries based on what we learned
            result_text = str(result).lower()
            if "bug" in result_text or "error" in result_text:
                self._assert_discovery("f_bug: >> discovered_critical_bug")
            if "aggressive" in result_text or "hunter" in result_text:
                self._assert_discovery("f_agg: >> discovered_opponent_aggressive")
            if "fixed" in result_text or "resolved" in result_text:
                self._assert_discovery("f_fixed: >> verified_bug_fixed")

            # Mark task complete
            self._complete_task(task_name)
            self.logger.info(f"Completed task: {task_name}")

        except Exception as e:
            self.logger.error(f"Task {task_name} failed: {e}")
            # Block the task in hence
            self._run_hence("block", task_name, str(e))
