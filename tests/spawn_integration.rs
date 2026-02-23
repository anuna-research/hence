// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for the hence spawn subsystem.
//!
//! These tests exercise the spawn, watch, and related commands via the CLI
//! binary, since hence is a binary-only crate with no library target.

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

// ── Spawn command: help and argument parsing ────────────────────────────

#[test]
fn spawn_help() {
    hence()
        .args(["agent", "spawn", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Spawn an agent to execute a task"));
}

#[test]
fn spawn_help_shows_agent_flag() {
    hence()
        .args(["agent", "spawn", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--agent"));
}

#[test]
fn spawn_help_shows_task_flag() {
    hence()
        .args(["agent", "spawn", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--task"));
}

// ── Watch command: help ─────────────────────────────────────────────────

#[test]
fn watch_help() {
    hence()
        .args(["agent", "watch", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Watch a plan"));
}

#[test]
fn watch_help_shows_spawn_flag() {
    hence()
        .args(["agent", "watch", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--spawn"));
}

#[test]
fn watch_help_shows_max_tasks_flag() {
    hence()
        .args(["agent", "watch", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--max-tasks"));
}

// ── Spawn: error cases ─────────────────────────────────────────────────

#[test]
fn spawn_no_file_errors() {
    hence()
        .args(["agent", "spawn", "nonexistent.spl", "--agent", "claude"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not found").or(predicate::str::contains("No such file")));
}

#[test]
fn spawn_outside_git_repo_errors() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("test.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given agent-claude-available)
(normally r2 (and ready-auth agent-claude-available) assign-to-auth-claude)
"#,
    )
    .unwrap();

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .current_dir(dir.path())
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("git repository").or(predicate::str::contains("Not inside")),
        );
}

// ── Spawn: plan with no ready tasks ─────────────────────────────────────

#[test]
fn spawn_empty_plan_no_ready_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("empty.spl");
    std::fs::write(&plan_path, "(meta plan (title \"Empty Plan\"))").unwrap();

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("No ready tasks"));
}

#[test]
fn spawn_plan_no_ready_tasks_in_git_repo() {
    let dir = tempfile::tempdir().unwrap();

    // Initialize a git repo with an initial commit
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@test.com",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Test Plan"))
(given task-auth)
(given task-tests)
(normally r1 (and task-tests completed-auth) ready-tests)
;; auth has no readiness rule, so nothing is ready
"#,
    )
    .unwrap();

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .current_dir(dir.path())
        .assert()
        .success()
        .stderr(predicate::str::contains("No ready tasks"));
}

// ── Board: works with spawn-style plans ─────────────────────────────────

#[test]
fn board_shows_tasks_from_spawn_plan() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given agent-claude-available)
(normally r2 (and ready-auth agent-claude-available) assign-to-auth-claude)
"#,
    )
    .unwrap();

    hence()
        .args(["plan", "board", plan_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth"));
}

#[test]
fn board_shows_ready_column() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    hence()
        .args(["plan", "board", plan_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("READY"));
}

#[test]
fn board_json_includes_ready_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    hence()
        .args(["plan", "board", plan_path.to_str().unwrap(), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"ready\""))
        .stdout(predicate::str::contains("auth"));
}

// ── Validate: IMPL-005 plan ─────────────────────────────────────────────

#[test]
fn validate_impl_005_plan() {
    hence()
        .args(["plan", "validate", "plans/IMPL-005-spawn.spl"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[test]
fn validate_impl_005_plan_json() {
    hence()
        .args(["plan", "validate", "plans/IMPL-005-spawn.spl", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"valid\""));
}

// ── Status/info for IMPL-005 plan ───────────────────────────────────────

#[test]
fn info_impl_005_shows_metadata() {
    hence()
        .args(["plan", "info", "plans/IMPL-005-spawn.spl"])
        .assert()
        .success()
        .stdout(predicate::str::contains("IMPL-005"))
        .stdout(predicate::str::contains("Spawn"));
}

#[test]
fn board_impl_005_shows_tasks() {
    hence()
        .args(["plan", "board", "plans/IMPL-005-spawn.spl"])
        .assert()
        .success()
        .stdout(predicate::str::contains("DONE"));
}

// ── Spawn plan lifecycle: multi-task plan with dependencies ─────────────

#[test]
fn status_shows_spawn_plan_conclusions() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Spawn Test Plan"))
(given task-auth)
(given task-models)
(given task-crud)
(given no-deps-auth)
(given no-deps-models)
(normally r-auth (and task-auth no-deps-auth) ready-auth)
(normally r-models (and task-models no-deps-models) ready-models)
(normally r-crud (and task-crud completed-models) ready-crud)
"#,
    )
    .unwrap();

    // auth and models should be ready, crud should not
    hence()
        .args(["plan", "status", plan_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-auth"))
        .stdout(predicate::str::contains("ready-models"));
}

#[test]
fn what_if_completing_task_unlocks_dependent() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given task-models)
(given task-crud)
(given no-deps-auth)
(given no-deps-models)
(normally r-auth (and task-auth no-deps-auth) ready-auth)
(normally r-models (and task-models no-deps-models) ready-models)
(normally r-crud (and task-crud completed-models) ready-crud)
"#,
    )
    .unwrap();

    // Completing models should make crud ready
    hence()
        .args([
            "query",
            "what-if",
            plan_path.to_str().unwrap(),
            "completed-models",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-crud"));
}

// ── Provider detection via spawn ────────────────────────────────────────

#[test]
fn spawn_unknown_provider_errors() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "nonexistent-provider-xyz",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Unknown provider"));
}

// ── Claim versioning through spawn ──────────────────────────────────────

#[test]
fn spawn_claims_task_in_plan_file() {
    let dir = tempfile::tempdir().unwrap();

    // Initialize a git repo
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@test.com",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Create a dummy "claude" script that exits immediately, so spawn doesn't
    // try to launch the real CLI (which would hang or not exist in CI).
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir(&bin_dir).unwrap();
    let dummy_claude = bin_dir.join("claude");
    std::fs::write(&dummy_claude, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dummy_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    let new_path = format!("{}:{}", bin_dir.display(), path_var);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Claim Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given agent-claude-available)
(normally r2 (and ready-auth agent-claude-available) assign-to-auth-claude)
"#,
    )
    .unwrap();

    // Spawn claims the task, creates a worktree, then launches the dummy
    // "claude" which exits immediately. The claim should be in the plan file.
    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .env("PATH", &new_path)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Verify the plan file was modified to contain a claim
    let content = std::fs::read_to_string(&plan_path).unwrap();
    assert!(
        content.contains("claim-v1-auth-by-claude"),
        "Plan file should contain versioned claim; got:\n{content}"
    );
}

// ── Explain command works with spawn-style plans ────────────────────────

#[test]
fn explain_ready_task_in_spawn_plan() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    hence()
        .args([
            "query",
            "explain",
            "ready-auth",
            plan_path.to_str().unwrap(),
        ])
        .assert()
        .success();
}

#[test]
fn why_not_blocked_task_in_spawn_plan() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given task-crud)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(normally r2 (and task-crud completed-auth) ready-crud)
"#,
    )
    .unwrap();

    // crud is not ready because auth is not completed
    hence()
        .args([
            "query",
            "why-not",
            "ready-crud",
            plan_path.to_str().unwrap(),
        ])
        .assert()
        .success();
}

// ── Assignment rules in spawn plans ─────────────────────────────────────

#[test]
fn assign_shows_spawn_plan_assignments() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(given task-auth)
(given no-deps-auth)
(normally r-ready (and task-auth no-deps-auth) ready-auth)
(given agent-claude-available)
(normally r-assign (and ready-auth agent-claude-available) assign-to-auth-claude)
"#,
    )
    .unwrap();

    hence()
        .args(["task", "assign", plan_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth"));
}

// ── Validate catches issues in broken plans ─────────────────────────────

#[test]
fn validate_good_spawn_plan() {
    let dir = tempfile::tempdir().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Valid Spawn Plan"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    hence()
        .args(["plan", "validate", plan_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}
