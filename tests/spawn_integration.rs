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

// ── Refinement defeater: quality-passed defeats ready-refine ─────────────

/// Helper: write the refinement plan template with optional extra facts appended.
fn write_refinement_plan(dir: &std::path::Path, extra_facts: &str) -> std::path::PathBuf {
    let plan_path = dir.join("refinement.spl");
    let plan = format!(
        r#"
(given agent-refiner-available)
(given task-draft)
(given task-refine)

(meta task-draft
  (description "Produce the initial draft")
  (acceptance "Draft complete"))

(meta task-refine
  (description "Refine until quality criteria met")
  (acceptance "Quality gate passes")
  (repeatable "true")
  (max-retries "5"))

(given no-deps-draft)
(normally r-ready-draft (and task-draft no-deps-draft) ready-draft)
(normally r-ready-refine (and task-refine completed-draft) ready-refine)

; Defeater: quality-passed stops the refinement loop
(except d-quality-achieved quality-passed (not ready-refine))
(prefer d-quality-achieved r-ready-refine)

(normally r-assign-draft (and ready-draft agent-refiner-available) assign-to-draft-refiner)
(normally r-assign-refine (and ready-refine agent-refiner-available) assign-to-refine-refiner)

{extra_facts}
"#
    );
    std::fs::write(&plan_path, plan).unwrap();
    plan_path
}

#[test]
fn refinement_ready_refine_fires_without_defeater() {
    // When completed-draft is present but quality-passed is NOT,
    // ready-refine should be concluded.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(dir.path(), "(given completed-draft)");

    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-refine"));
}

#[test]
fn refinement_quality_passed_defeats_ready_refine() {
    // When both completed-draft AND quality-passed are present,
    // the defeater should prevent ready-refine from being concluded.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(
        dir.path(),
        "(given completed-draft)\n(given quality-passed)",
    );

    let output = hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success();

    // ready-refine should NOT appear in conclusions
    output.stdout(predicate::str::contains("ready-refine").not());
}

#[test]
fn refinement_board_shows_refine_not_ready_after_quality_passed() {
    // Board view: with quality-passed, task-refine should NOT be in READY column.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(
        dir.path(),
        "(given completed-draft)\n(given quality-passed)",
    );

    // In JSON mode, verify refine is in backlog (defeated), not ready
    let output = hence()
        .args(["plan", "board", plan.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let board: serde_json::Value = serde_json::from_str(&stdout).unwrap();

    // The ready array should NOT contain refine
    let ready = board["ready"].as_array().unwrap();
    assert!(
        !ready.iter().any(|t| t["task"] == "refine"),
        "task-refine should not be in ready column; got:\n{stdout}"
    );

    // Refine should be in backlog (defeated by quality-passed)
    let backlog = board["backlog"].as_array().unwrap();
    assert!(
        backlog.iter().any(|t| t["task"] == "refine"),
        "task-refine should be in backlog when quality-passed defeats ready-refine; got:\n{stdout}"
    );
}

#[test]
fn refinement_what_if_quality_passed_removes_ready_refine() {
    // what-if: starting from a plan where ready-refine fires,
    // adding quality-passed should show that ready-refine is defeated.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(dir.path(), "(given completed-draft)");

    // First verify ready-refine is present
    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-refine"));

    // what-if quality-passed: ready-refine should no longer appear
    let output = hence()
        .args([
            "query",
            "what-if",
            plan.to_str().unwrap(),
            "quality-passed",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    // The what-if output should NOT include ready-refine as a new conclusion
    // (it should be defeated). It may show it as removed/defeated.
    assert!(
        !stdout.contains("+ready-refine"),
        "what-if should not show ready-refine as a new conclusion; got:\n{stdout}"
    );
}

#[test]
fn refinement_assert_quality_passed_defeats_ready_refine() {
    // End-to-end: start with ready-refine active, then assert quality-passed
    // via `hence task assert`, and verify ready-refine is no longer concluded.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(dir.path(), "(given completed-draft)");

    // Verify ready-refine is active
    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-refine"));

    // Assert quality-passed via the CLI (same as record-refinement.sh would do)
    hence()
        .args([
            "task",
            "assert",
            "(given quality-passed)",
            plan.to_str().unwrap(),
        ])
        .env("HENCE_AGENT", "test-agent")
        .assert()
        .success();

    // Now ready-refine should be defeated
    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-refine").not());
}

#[test]
fn refinement_assignment_also_defeated_after_quality_passed() {
    // When ready-refine is defeated, the assignment rule that depends on it
    // (assign-to-refine-refiner) should also NOT fire.
    let dir = tempfile::tempdir().unwrap();
    let plan = write_refinement_plan(
        dir.path(),
        "(given completed-draft)\n(given quality-passed)",
    );

    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("assign-to-refine-refiner").not());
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

// ── Race-Judge integration: plan logic ──────────────────────────────────

/// Write the race plan template with optional extra facts appended.
fn write_race_plan(dir: &std::path::Path, extra_facts: &str) -> std::path::PathBuf {
    let plan_path = dir.join("race.spl");
    let plan = format!(
        r#"
(meta plan (title "Race Test") (status "active"))

(given agent-racer-available)
(given agent-judge-available)

(given task-approach-a)
(given task-approach-b)
(given task-approach-c)
(given task-judge)

(meta task-approach-a
  (description "Approach A: implement independently")
  (acceptance "Working implementation committed")
  (auto-merge "false"))

(meta task-approach-b
  (description "Approach B: implement independently")
  (acceptance "Working implementation committed")
  (auto-merge "false"))

(meta task-approach-c
  (description "Approach C: implement independently")
  (acceptance "Working implementation committed")
  (auto-merge "false"))

(meta task-judge
  (description "Compare all approach branches and select the best")
  (acceptance "Valid PICK verdict in judge-verdict.txt; winning branch merged")
  (evaluate-check "verdict-valid" "./judge.sh" 1.0))

(given no-deps-approach-a)
(given no-deps-approach-b)
(given no-deps-approach-c)

(normally r-ready-approach-a (and task-approach-a no-deps-approach-a) ready-approach-a)
(normally r-ready-approach-b (and task-approach-b no-deps-approach-b) ready-approach-b)
(normally r-ready-approach-c (and task-approach-c no-deps-approach-c) ready-approach-c)

(normally r-ready-judge
  (and task-judge completed-approach-a completed-approach-b completed-approach-c)
  ready-judge)

(normally r-assign-approach-a (and ready-approach-a agent-racer-available) assign-to-approach-a-racer)
(normally r-assign-approach-b (and ready-approach-b agent-racer-available) assign-to-approach-b-racer)
(normally r-assign-approach-c (and ready-approach-c agent-racer-available) assign-to-approach-c-racer)
(normally r-assign-judge (and ready-judge agent-judge-available) assign-to-judge-judge)

{extra_facts}
"#
    );
    std::fs::write(&plan_path, plan).unwrap();
    plan_path
}

#[test]
fn race_board_shows_approaches_ready_judge_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let plan = write_race_plan(dir.path(), "");

    // All three approaches should be ready
    let output = hence()
        .args(["plan", "board", plan.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let board: serde_json::Value = serde_json::from_str(&stdout).unwrap();

    let ready = board["ready"].as_array().unwrap();
    let ready_names: Vec<&str> = ready.iter().filter_map(|t| t["task"].as_str()).collect();
    assert!(ready_names.contains(&"approach-a"), "approach-a should be ready; got: {ready_names:?}");
    assert!(ready_names.contains(&"approach-b"), "approach-b should be ready; got: {ready_names:?}");
    assert!(ready_names.contains(&"approach-c"), "approach-c should be ready; got: {ready_names:?}");
    assert!(!ready_names.contains(&"judge"), "judge should NOT be ready; got: {ready_names:?}");

    // Judge should be in backlog (blocked on completions)
    let backlog = board["backlog"].as_array().unwrap();
    assert!(
        backlog.iter().any(|t| t["task"] == "judge"),
        "judge should be in backlog; got:\n{stdout}"
    );
}

#[test]
fn race_what_if_all_completed_unlocks_judge() {
    let dir = tempfile::tempdir().unwrap();
    let plan = write_race_plan(dir.path(), "");

    // what-if all three are completed: judge should become ready
    let output = hence()
        .args([
            "query",
            "what-if",
            plan.to_str().unwrap(),
            "completed-approach-a",
            "completed-approach-b",
            "completed-approach-c",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ready-judge"),
        "what-if should show ready-judge; got:\n{stdout}"
    );
}

#[test]
fn race_partial_completion_does_not_unlock_judge() {
    let dir = tempfile::tempdir().unwrap();
    // Only two approaches completed — judge should NOT be ready
    let plan = write_race_plan(
        dir.path(),
        "(given completed-approach-a)\n(given completed-approach-b)",
    );

    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-judge").not());
}

#[test]
fn race_all_completed_unlocks_judge() {
    let dir = tempfile::tempdir().unwrap();
    let plan = write_race_plan(
        dir.path(),
        "(given completed-approach-a)\n(given completed-approach-b)\n(given completed-approach-c)",
    );

    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-judge"));
}

#[test]
fn race_assert_completions_unlocks_judge() {
    let dir = tempfile::tempdir().unwrap();
    let plan = write_race_plan(dir.path(), "");

    // Assert completions one by one
    for fact in &[
        "(given completed-approach-a)",
        "(given completed-approach-b)",
        "(given completed-approach-c)",
    ] {
        hence()
            .args(["task", "assert", fact, plan.to_str().unwrap()])
            .env("HENCE_AGENT", "test-agent")
            .assert()
            .success();
    }

    // Judge should now be ready
    hence()
        .args(["plan", "status", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-judge"));
}

#[test]
fn race_judge_board_shows_judge_ready_after_completions() {
    let dir = tempfile::tempdir().unwrap();
    let plan = write_race_plan(
        dir.path(),
        "(given completed-approach-a)\n(given completed-approach-b)\n(given completed-approach-c)",
    );

    let output = hence()
        .args(["plan", "board", plan.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let board: serde_json::Value = serde_json::from_str(&stdout).unwrap();

    let ready = board["ready"].as_array().unwrap();
    assert!(
        ready.iter().any(|t| t["task"] == "judge"),
        "judge should be in ready column after all approaches complete; got:\n{stdout}"
    );
}

// ── Race-Judge integration: judge.sh verdict validation ─────────────────

#[test]
fn race_judge_sh_accepts_valid_verdict() {
    let dir = tempfile::tempdir().unwrap();

    // Copy judge.sh into the temp dir
    let judge_sh = include_str!("../src/commands/templates/judge.sh");
    let judge_path = dir.path().join("judge.sh");
    std::fs::write(&judge_path, judge_sh).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&judge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Write a valid verdict
    std::fs::write(dir.path().join("judge-verdict.txt"), "PICK approach-b\n").unwrap();

    let output = std::process::Command::new("bash")
        .arg("judge.sh")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "judge.sh should exit 0 for valid verdict; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Valid verdict"), "should print valid verdict message; got: {stdout}");
}

#[test]
fn race_judge_sh_rejects_missing_verdict_file() {
    let dir = tempfile::tempdir().unwrap();

    let judge_sh = include_str!("../src/commands/templates/judge.sh");
    let judge_path = dir.path().join("judge.sh");
    std::fs::write(&judge_path, judge_sh).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&judge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // No verdict file — should fail
    let output = std::process::Command::new("bash")
        .arg("judge.sh")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "judge.sh should exit 1 when verdict file is missing"
    );
}

#[test]
fn race_judge_sh_rejects_invalid_approach() {
    let dir = tempfile::tempdir().unwrap();

    let judge_sh = include_str!("../src/commands/templates/judge.sh");
    let judge_path = dir.path().join("judge.sh");
    std::fs::write(&judge_path, judge_sh).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&judge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Invalid approach name
    std::fs::write(dir.path().join("judge-verdict.txt"), "PICK approach-z\n").unwrap();

    let output = std::process::Command::new("bash")
        .arg("judge.sh")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "judge.sh should exit 1 for invalid approach name"
    );
}

#[test]
fn race_judge_sh_rejects_no_pick_line() {
    let dir = tempfile::tempdir().unwrap();

    let judge_sh = include_str!("../src/commands/templates/judge.sh");
    let judge_path = dir.path().join("judge.sh");
    std::fs::write(&judge_path, judge_sh).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&judge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // File exists but no PICK line
    std::fs::write(
        dir.path().join("judge-verdict.txt"),
        "I think approach-b is best\n",
    )
    .unwrap();

    let output = std::process::Command::new("bash")
        .arg("judge.sh")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "judge.sh should exit 1 when no PICK line found"
    );
}

// ── Race-Judge integration: merge-winner.sh end-to-end ──────────────────

#[test]
fn race_merge_winner_merges_winning_branch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Initialize git repo
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@test.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@test.com")
            .output()
            .unwrap()
    };

    git(&["init", "-b", "main"]);
    std::fs::write(root.join("README.md"), "initial\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "init"]);

    // Create integration branch from main
    git(&["branch", "integration"]);

    // Create approach branches with distinct content
    git(&["checkout", "-b", "race/approach-a"]);
    std::fs::write(root.join("solution.txt"), "approach-a solution\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "approach-a work"]);

    git(&["checkout", "main"]);
    git(&["checkout", "-b", "race/approach-b"]);
    std::fs::write(root.join("solution.txt"), "approach-b solution\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "approach-b work"]);

    git(&["checkout", "main"]);
    git(&["checkout", "-b", "race/approach-c"]);
    std::fs::write(root.join("solution.txt"), "approach-c solution\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "approach-c work"]);

    // Go back to main, write merge-winner.sh and judge verdict
    git(&["checkout", "main"]);
    let merge_sh = include_str!("../src/commands/templates/merge-winner.sh");
    let merge_path = root.join("merge-winner.sh");
    std::fs::write(&merge_path, merge_sh).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&merge_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(root.join("judge-verdict.txt"), "PICK approach-b\n").unwrap();

    // Run merge-winner.sh with env vars
    let output = std::process::Command::new("bash")
        .arg("merge-winner.sh")
        .current_dir(root)
        .env("HENCE_PLAN_NAME", "race")
        .env("HENCE_INTEGRATION_BRANCH", "integration")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "merge-winner.sh should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Successfully merged"),
        "should print success message; got: {stdout}"
    );

    // Verify we are on the integration branch after the script
    let head = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let branch = String::from_utf8_lossy(&head.stdout).trim().to_string();
    assert_eq!(branch, "integration", "should be on integration branch after merge");

    // Verify the winning approach's content is present
    let content = std::fs::read_to_string(root.join("solution.txt")).unwrap();
    assert!(
        content.contains("approach-b solution"),
        "integration branch should contain approach-b's solution; got: {content}"
    );

    // Verify merge commit message
    let log = git(&["log", "--oneline", "-1"]);
    let msg = String::from_utf8_lossy(&log.stdout);
    assert!(
        msg.contains("approach-b"),
        "merge commit should mention approach-b; got: {msg}"
    );
}
