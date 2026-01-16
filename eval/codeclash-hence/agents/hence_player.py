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

# --- STRATEGIC TASKS ---
f_task_analyze_opponent:   >> task_analyze_opponent
f_task_improve_offense:    >> task_improve_offense
f_task_improve_defense:    >> task_improve_defense
f_task_fix_bugs:           >> task_fix_bugs
f_task_optimize:           >> task_optimize

# --- AGENT AVAILABILITY ---
f_agent: >> agent_self_available

# --- INITIAL READINESS (round 1 baseline) ---
f_nodeps_analyze: >> no_deps_analyze_opponent
f_nodeps_offense: >> no_deps_improve_offense

# --- DEPENDENCIES ---
# Bug fixes should happen before optimization
r_opt_needs_fix: completed_fix_bugs -> ready_optimize_deps

# Defense improvements benefit from opponent analysis
r_def_needs_analyze: completed_analyze_opponent -> ready_improve_defense_deps

# --- READINESS RULES ---
r_ready_analyze: task_analyze_opponent, no_deps_analyze_opponent => ready_analyze_opponent
r_ready_offense: task_improve_offense, no_deps_improve_offense => ready_improve_offense
r_ready_defense: task_improve_defense, ready_improve_defense_deps => ready_improve_defense
r_ready_fix: task_fix_bugs => ready_fix_bugs
r_ready_opt: task_optimize, ready_optimize_deps => ready_optimize

# --- ASSIGNMENTS ---
r_assign_analyze: ready_analyze_opponent, agent_self_available => assignTo_analyze_opponent_self
r_assign_offense: ready_improve_offense, agent_self_available => assignTo_improve_offense_self
r_assign_defense: ready_improve_defense, agent_self_available => assignTo_improve_defense_self
r_assign_fix: ready_fix_bugs, agent_self_available => assignTo_fix_bugs_self
r_assign_opt: ready_optimize, agent_self_available => assignTo_optimize_self

# =============================================================================
# DISCOVERY RULES: React to findings during gameplay
# =============================================================================

# If we discover opponent is aggressive, prioritize defense
r_prioritize_defense: discovered_opponent_aggressive => should_prioritize_defense
r_defense_beats_offense: should_prioritize_defense, ready_improve_defense, ready_improve_offense => prefer_defense
d_defer_offense: prefer_defense ~> ¬ready_improve_offense

# If we discover a critical bug, block optimization until fixed
r_critical_bug: discovered_critical_bug => has_blocking_bug
d_block_opt: has_blocking_bug ~> ¬ready_optimize

# If we verify fix works, unblock optimization
r_fix_verified: verified_bug_fixed => bug_resolved
d_unblock_opt: bug_resolved ~> ¬has_blocking_bug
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
        """Mark a task as complete."""
        self._run_hence("complete", task)

    def _claim_task(self, task: str):
        """Claim a task as in-progress."""
        self._run_hence("claim", task)

    def run(self):
        """Main agent logic using hence for planning."""
        # Get current game state
        context = self.game_context.to_template_vars()
        round_num = self.game_context.round

        self.logger.info(f"=== Round {round_num}: Hence-based planning ===")

        # Get next actions from hence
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

        # Build task-specific prompt
        task_prompts = {
            "analyze_opponent": "Analyze the opponent's code strategy. Look for patterns, weaknesses, and tendencies.",
            "improve_offense": "Improve the offensive capabilities of the snake. Focus on food collection and aggressive moves.",
            "improve_defense": "Improve defensive capabilities. Focus on avoiding collisions and surviving longer.",
            "fix_bugs": "Look for and fix any bugs in the current implementation.",
            "optimize": "Optimize the code for better performance and decision-making.",
        }

        task_prompt = task_prompts.get(task_name, f"Work on: {task_name}")

        try:
            exit_status, result = agent.run(
                task=task_prompt,
                **context,
            )

            # Assert discoveries based on what we learned
            if "bug" in str(result).lower() or "error" in str(result).lower():
                self._assert_discovery("f_bug: >> discovered_critical_bug")
            if "aggressive" in str(result).lower():
                self._assert_discovery("f_agg: >> discovered_opponent_aggressive")
            if "fixed" in str(result).lower():
                self._assert_discovery("f_fixed: >> verified_bug_fixed")

            # Mark task complete
            self._complete_task(task_name)
            self.logger.info(f"Completed task: {task_name}")

        except Exception as e:
            self.logger.error(f"Task {task_name} failed: {e}")
            # Block the task in hence
            self._run_hence("block", task_name, str(e))
