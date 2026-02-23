// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for REQ-010: Simulation Mode (Dry Run).
//!
//! Covers TEST-010.1 (Dry Run Lifecycle), TEST-010.2 (Claim Defeat),
//! and TEST-010.3 (Dry Run Overrides Cleanup).

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use serde_json::Value;
use tempfile::TempDir;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

/// Create a temporary directory with a git repo and a plan that has a ready task.
/// Returns (dir, plan_path, PATH_env_with_dummy_claude).
fn setup_dry_run_env() -> (TempDir, std::path::PathBuf, String) {
    let dir = TempDir::new().unwrap();

    // Initialize git repo with initial commit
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

    // Create a dummy "claude" script that exits immediately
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
    let path_env = format!("{}:{}", bin_dir.display(), path_var);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Dry Run Test Plan"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    (dir, plan_path, path_env)
}

/// Parse all lines of NDJSON content into a vec of JSON values.
fn parse_ndjson(content: &str) -> Vec<Value> {
    content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("each line should be valid JSON"))
        .collect()
}

/// Extract worktree path from stderr output (matches "Worktree:  /path/to/worktree" in DRY RUN summary).
fn extract_worktree_path(stderr: &str) -> Option<String> {
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Worktree:") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-010.1: Dry Run Lifecycle
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_010_1_dry_run_completes_without_agent() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    // Run spawn with --dry-run
    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    // Should succeed
    assert!(
        output.status.success(),
        "dry-run should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should print dry run summary
    assert!(
        stderr.contains("--- DRY RUN ---"),
        "stderr should contain DRY RUN header; got:\n{stderr}"
    );
    assert!(
        stderr.contains("--- END DRY RUN ---"),
        "stderr should contain END DRY RUN footer; got:\n{stderr}"
    );

    // Summary should contain task, agent, worktree, tokens, layers
    assert!(stderr.contains("Task:"), "dry run summary should show Task");
    assert!(
        stderr.contains("Agent:"),
        "dry run summary should show Agent"
    );
    assert!(
        stderr.contains("Worktree:"),
        "dry run summary should show Worktree"
    );
    assert!(
        stderr.contains("Tokens:"),
        "dry run summary should show Tokens"
    );
    assert!(
        stderr.contains("Layers:"),
        "dry run summary should show Layers"
    );

    // Should report defeat of claim
    assert!(
        stderr.contains("Defeated claim"),
        "stderr should report claim defeat; got:\n{stderr}"
    );
}

#[test]
fn test_010_1_worktree_created_with_manifest() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(output.status.success());

    let stderr = String::from_utf8_lossy(&output.stderr);
    let worktree_path = extract_worktree_path(&stderr)
        .expect("should be able to extract worktree path from dry run summary");

    // Worktree directory should exist (retained for inspection)
    assert!(
        std::path::Path::new(&worktree_path).exists(),
        "worktree should exist at: {worktree_path}"
    );

    // Context manifest should be written to the worktree
    let manifest_path = std::path::Path::new(&worktree_path).join(".hence/context-manifest.json");
    assert!(
        manifest_path.exists(),
        "context manifest should exist in worktree at: {}",
        manifest_path.display()
    );

    // Manifest should be valid JSON
    let manifest_content = std::fs::read_to_string(&manifest_path).unwrap();
    let manifest: Value =
        serde_json::from_str(&manifest_content).expect("context manifest should be valid JSON");
    assert!(
        manifest.get("task_id").is_some(),
        "manifest should have task_id"
    );
    assert!(
        manifest.get("token_budget").is_some(),
        "manifest should have token_budget"
    );
    assert!(
        manifest.get("tokens_used").is_some(),
        "manifest should have tokens_used"
    );
}

#[test]
fn test_010_1_context_assembled_with_show_prompt() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
            "--show-prompt",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "dry-run with --show-prompt should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // With --dry-run --show-prompt, the assembled prompt should appear on stdout
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.trim().is_empty(),
        "stdout should contain the assembled prompt"
    );

    // Prompt should contain the task header
    assert!(
        stdout.contains("# Task:") || stdout.contains("task"),
        "prompt should reference the task; got stdout:\n{stdout}"
    );

    // Stderr should NOT contain the prompt (it goes to stdout in dry-run mode)
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("--- ASSEMBLED PROMPT ---"),
        "prompt should not be on stderr in dry-run mode (it goes to stdout)"
    );
}

#[test]
fn test_010_1_no_completed_fact_in_plan() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(output.status.success());

    // Read the plan file — it should NOT contain any completed fact
    let plan_content = std::fs::read_to_string(&plan_path).unwrap();
    assert!(
        !plan_content.contains("completed-auth"),
        "plan should not contain completed-auth after dry-run; got:\n{plan_content}"
    );
    assert!(
        !plan_content.contains("(given completed-"),
        "plan should not contain any completed fact after dry-run; got:\n{plan_content}"
    );
}

#[test]
fn test_010_1_events_emitted_up_to_dry_run_complete() {
    let (dir, plan_path, path_env) = setup_dry_run_env();
    let events_path = dir.path().join("events.ndjson");

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "dry-run with --events should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);
    let event_types: Vec<&str> = events
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();

    // Should contain lifecycle events up to dry_run_complete
    assert!(
        event_types.contains(&"spawn_start"),
        "should contain spawn_start; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"spawn_claimed"),
        "should contain spawn_claimed; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"worktree_created"),
        "should contain worktree_created; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"context_assembled"),
        "should contain context_assembled; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"dry_run_complete"),
        "should contain dry_run_complete; got: {event_types:?}"
    );

    // Should NOT contain agent or post-agent events
    assert!(
        !event_types.contains(&"agent_launched"),
        "should NOT contain agent_launched in dry-run; got: {event_types:?}"
    );
    assert!(
        !event_types.contains(&"agent_exited"),
        "should NOT contain agent_exited in dry-run; got: {event_types:?}"
    );
    assert!(
        !event_types.contains(&"evaluation_complete"),
        "should NOT contain evaluation_complete in dry-run; got: {event_types:?}"
    );
    assert!(
        !event_types.contains(&"spawn_complete"),
        "should NOT contain spawn_complete in dry-run; got: {event_types:?}"
    );

    // dry_run_complete should be the last event
    assert_eq!(
        event_types.last(),
        Some(&"dry_run_complete"),
        "last event should be dry_run_complete; got: {event_types:?}"
    );

    // Verify event ordering: spawn_start < spawn_claimed < worktree_created < context_assembled < dry_run_complete
    let start_idx = event_types
        .iter()
        .position(|e| *e == "spawn_start")
        .unwrap();
    let claimed_idx = event_types
        .iter()
        .position(|e| *e == "spawn_claimed")
        .unwrap();
    let wt_idx = event_types
        .iter()
        .position(|e| *e == "worktree_created")
        .unwrap();
    let ctx_idx = event_types
        .iter()
        .position(|e| *e == "context_assembled")
        .unwrap();
    let dry_idx = event_types
        .iter()
        .position(|e| *e == "dry_run_complete")
        .unwrap();

    assert!(start_idx < claimed_idx, "spawn_start before spawn_claimed");
    assert!(
        claimed_idx < wt_idx,
        "spawn_claimed before worktree_created"
    );
    assert!(
        wt_idx < ctx_idx,
        "worktree_created before context_assembled"
    );
    assert!(
        ctx_idx < dry_idx,
        "context_assembled before dry_run_complete"
    );

    // dry_run_complete event should have expected data fields
    let dry_run_event = events
        .iter()
        .find(|e| e["event"].as_str() == Some("dry_run_complete"))
        .unwrap();
    assert!(
        dry_run_event["data"]["token_count"].is_number(),
        "dry_run_complete should have token_count"
    );
    assert!(
        dry_run_event["data"]["worktree_path"].is_string(),
        "dry_run_complete should have worktree_path"
    );
}

#[test]
fn test_010_1_dry_run_with_watch_spawn() {
    let (dir, plan_path, path_env) = setup_dry_run_env();
    let events_path = dir.path().join("events.ndjson");

    // Run watch --spawn --dry-run --max-tasks 1 so it spawns one dry-run then exits
    let output = hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--spawn",
            "--agent",
            "claude",
            "--dry-run",
            "--max-tasks",
            "1",
            "--delay",
            "1",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Watch should complete (it spawns one dry-run task and hits max-tasks limit)
    assert!(
        output.status.success(),
        "watch --spawn --dry-run --max-tasks 1 should succeed; stderr:\n{stderr}"
    );

    // Should indicate spawning and dry-run completion
    assert!(
        stderr.contains("Spawning agent for task"),
        "watch should spawn agent for a task; got:\n{stderr}"
    );
    assert!(
        stderr.contains("--- DRY RUN ---") || stderr.contains("dry-run complete"),
        "watch should show dry-run output; got:\n{stderr}"
    );

    // After dry-run in watch mode, the task should return to ready state
    // (claim defeated), so the plan can be read again
    let plan_content = std::fs::read_to_string(&plan_path).unwrap();
    assert!(
        plan_content.contains("unclaimed-auth"),
        "plan should contain unclaimed-auth after watch dry-run; got:\n{plan_content}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-010.2: Claim Defeat
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_010_2_plan_contains_unclaimed_fact() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .success();

    let plan_content = std::fs::read_to_string(&plan_path).unwrap();

    // Plan should contain the unclaimed trigger fact
    assert!(
        plan_content.contains("unclaimed-auth"),
        "plan should contain (given unclaimed-auth) after dry-run; got:\n{plan_content}"
    );

    // Plan should also contain the claim (claim happens before unclaim)
    assert!(
        plan_content.contains("claim-v1-auth-by-claude"),
        "plan should contain claim fact; got:\n{plan_content}"
    );
}

#[test]
fn test_010_2_board_shows_task_as_ready_after_dry_run() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    // Perform dry-run
    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .success();

    // Board should show task as ready (not claimed, not in-progress)
    let output = hence()
        .args(["plan", "board", plan_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let board: Value =
        serde_json::from_str(stdout.trim()).expect("board --json should produce valid JSON");

    // The board JSON should show auth in the ready column
    let ready = board.get("ready").and_then(|v| v.as_array());
    assert!(
        ready.is_some(),
        "board JSON should have a 'ready' key; got:\n{stdout}"
    );
    let ready_tasks: Vec<&str> = ready
        .unwrap()
        .iter()
        .filter_map(|v| v.get("task").and_then(|t| t.as_str()))
        .collect();
    assert!(
        ready_tasks.contains(&"auth"),
        "auth should be in ready column after dry-run; ready tasks: {ready_tasks:?}"
    );
}

#[test]
fn test_010_2_subsequent_spawn_can_claim_same_task() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    // First dry-run
    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .success();

    // Second dry-run should also succeed (task returned to ready state)
    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "second dry-run should succeed; stderr:\n{stderr}"
    );

    // Second dry-run should have claimed with a new version
    assert!(
        stderr.contains("Claimed task"),
        "second dry-run should claim the task; got:\n{stderr}"
    );
    assert!(
        stderr.contains("Defeated claim"),
        "second dry-run should defeat its claim; got:\n{stderr}"
    );
}

#[test]
fn test_010_2_multiple_dry_runs_succeed() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    // Run three consecutive dry-runs
    for i in 1..=3 {
        let output = hence()
            .args([
                "agent",
                "spawn",
                plan_path.to_str().unwrap(),
                "--agent",
                "claude",
                "--dry-run",
            ])
            .env("PATH", &path_env)
            .current_dir(dir.path())
            .timeout(std::time::Duration::from_secs(30))
            .output()
            .unwrap();

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "dry-run #{i} should succeed; stderr:\n{stderr}"
        );
        assert!(
            stderr.contains("--- DRY RUN ---"),
            "dry-run #{i} should print summary; got:\n{stderr}"
        );
    }

    // Plan should have three sets of claim + unclaim
    let plan_content = std::fs::read_to_string(&plan_path).unwrap();

    // Each dry-run appends a claim and an unclaim block
    // Count the unclaimed-auth facts (one per dry-run)
    let unclaim_count = plan_content.matches("unclaimed-auth").count();
    assert!(
        unclaim_count >= 3,
        "plan should contain at least 3 unclaimed-auth facts (one per dry-run); got {unclaim_count};\nplan:\n{plan_content}"
    );

    // After all three dry-runs, the task should still be ready
    let output = hence()
        .args(["plan", "board", plan_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let board: Value = serde_json::from_str(stdout.trim()).expect("board JSON should be valid");
    let ready = board.get("ready").and_then(|v| v.as_array());
    assert!(
        ready.is_some(),
        "board should have ready key after 3 dry-runs"
    );
    let ready_tasks: Vec<&str> = ready
        .unwrap()
        .iter()
        .filter_map(|v| v.get("task").and_then(|t| t.as_str()))
        .collect();
    assert!(
        ready_tasks.contains(&"auth"),
        "auth should still be ready after 3 dry-runs; ready: {ready_tasks:?}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-010.3: Dry Run Overrides Cleanup
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_010_3_dry_run_cleanup_retains_worktree() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
            "--cleanup",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "dry-run --cleanup should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Extract and verify worktree path still exists
    let worktree_path =
        extract_worktree_path(&stderr).expect("should extract worktree path from dry run summary");
    assert!(
        std::path::Path::new(&worktree_path).exists(),
        "worktree should be retained despite --cleanup; path: {worktree_path}"
    );
}

#[test]
fn test_010_3_cleanup_warning_on_stderr() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
            "--cleanup",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(output.status.success());

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should warn that --cleanup is ignored
    assert!(
        stderr.contains("--cleanup ignored"),
        "stderr should contain --cleanup ignored warning; got:\n{stderr}"
    );
    assert!(
        stderr.contains("dry-run retains worktree"),
        "warning should explain worktree retention; got:\n{stderr}"
    );
}

#[test]
fn test_010_3_dry_run_without_cleanup_retains_worktree() {
    let (dir, plan_path, path_env) = setup_dry_run_env();

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--dry-run",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "dry-run should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Extract and verify worktree path still exists
    let worktree_path =
        extract_worktree_path(&stderr).expect("should extract worktree path from dry run summary");
    assert!(
        std::path::Path::new(&worktree_path).exists(),
        "worktree should be retained (default behavior with --dry-run); path: {worktree_path}"
    );

    // Without --cleanup, there should be no cleanup warning
    assert!(
        !stderr.contains("--cleanup ignored"),
        "should NOT warn about --cleanup when it wasn't passed"
    );
}
