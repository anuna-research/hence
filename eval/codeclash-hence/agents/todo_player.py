# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Anuna Research

"""
TodoPlayer: A CodeClash agent that uses simple TODO-list planning.

This agent maintains a JSON todo list, similar to Claude Code's TodoWrite:
- Sequential task execution
- Simple completion tracking
- No dependency reasoning
- No discovery-based adaptation
"""

import json
from pathlib import Path

from minisweagent import Model
from minisweagent.agents.default import AgentConfig, DefaultAgent
from minisweagent.environments.docker import DockerEnvironment
from minisweagent.models import get_model

from codeclash.agents.player import Player
from codeclash.agents.utils import GameContext


class TodoPlayer(Player):
    """Player that uses simple TODO-list planning (baseline)."""

    def __init__(self, config: dict, environment: DockerEnvironment, game_context: GameContext):
        super().__init__(config, environment=environment, game_context=game_context)
        self.todo_file = self.game_context.log_local / "players" / self.name / "todos.json"
        self.todo_file.parent.mkdir(parents=True, exist_ok=True)
        self._init_todos()

    def _init_todos(self):
        """Initialize the TODO list with base tasks."""
        if not self.todo_file.exists():
            initial_todos = {
                "todos": [
                    {"content": "Analyze opponent strategy", "status": "pending"},
                    {"content": "Improve offensive capabilities", "status": "pending"},
                    {"content": "Improve defensive capabilities", "status": "pending"},
                    {"content": "Fix any bugs", "status": "pending"},
                    {"content": "Optimize performance", "status": "pending"},
                ],
                "round": self.game_context.round,
            }
            self.todo_file.write_text(json.dumps(initial_todos, indent=2))
            self.logger.info(f"Initialized TODO list at {self.todo_file}")

    def _load_todos(self) -> dict:
        """Load todos from file."""
        try:
            return json.loads(self.todo_file.read_text())
        except (json.JSONDecodeError, FileNotFoundError):
            self._init_todos()
            return json.loads(self.todo_file.read_text())

    def _save_todos(self, todos: dict):
        """Save todos to file."""
        self.todo_file.write_text(json.dumps(todos, indent=2))

    def _get_next_todo(self) -> dict | None:
        """Get the next pending TODO item."""
        todos = self._load_todos()
        for todo in todos["todos"]:
            if todo["status"] == "pending":
                return todo
        return None

    def _mark_todo_complete(self, content: str):
        """Mark a TODO item as complete."""
        todos = self._load_todos()
        for todo in todos["todos"]:
            if todo["content"] == content:
                todo["status"] = "completed"
                break
        self._save_todos(todos)

    def _mark_todo_in_progress(self, content: str):
        """Mark a TODO item as in-progress."""
        todos = self._load_todos()
        for todo in todos["todos"]:
            if todo["content"] == content:
                todo["status"] = "in_progress"
                break
        self._save_todos(todos)

    def _add_todo(self, content: str):
        """Add a new TODO item."""
        todos = self._load_todos()
        todos["todos"].append({"content": content, "status": "pending"})
        self._save_todos(todos)

    def run(self):
        """Main agent logic using simple TODO-list planning."""
        # Get current game state
        context = self.game_context.to_template_vars()
        round_num = self.game_context.round

        self.logger.info(f"=== Round {round_num}: TODO-list planning ===")

        # Get next TODO
        next_todo = self._get_next_todo()

        if not next_todo:
            self.logger.warning("No pending TODOs")
            return

        task_content = next_todo["content"]
        self.logger.info(f"Executing TODO: {task_content}")
        self._mark_todo_in_progress(task_content)

        # Use LLM to execute the task
        model = get_model(config=self.config["config"]["model"])
        agent = DefaultAgent(
            model=model,
            env=self.environment,
            **self.config["config"].get("agent", {}),
        )

        try:
            exit_status, result = agent.run(
                task=task_content,
                **context,
            )

            # Mark TODO complete
            self._mark_todo_complete(task_content)
            self.logger.info(f"Completed TODO: {task_content}")

            # Note: Unlike HencePlayer, TodoPlayer does NOT:
            # - Assert discoveries that affect future planning
            # - Reason about dependencies between tasks
            # - Adapt task ordering based on findings
            # - Block/unblock tasks based on discovered issues

        except Exception as e:
            self.logger.error(f"TODO {task_content} failed: {e}")
            # Simple TODO lists don't have a mechanism for handling failures
            # Just move on to the next item
            self._mark_todo_complete(task_content)  # Mark as "done" even if failed
