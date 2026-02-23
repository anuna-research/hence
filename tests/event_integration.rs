// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for REQ-009: NDJSON Event Streaming.
//!
//! Covers TEST-009.1 (Event Sink I/O), TEST-009.2 (Spawn Event Completeness),
//! and TEST-009.3 (Watch Event Completeness).

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

/// Create a temporary directory with a git repo and a plan that has a ready task.
fn setup_git_with_ready_plan() -> (TempDir, std::path::PathBuf) {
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

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Event Test Plan"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    (dir, plan_path)
}

/// Create a temporary directory with a plan that has no ready tasks.
fn setup_plan_no_ready_tasks() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();

    // Initialize git repo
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
(meta plan (title "No Ready Plan"))
(given task-auth)
(given task-tests)
(normally r1 (and task-tests completed-auth) ready-tests)
"#,
    )
    .unwrap();

    (dir, plan_path)
}

/// Build PATH env var with dummy claude prepended.
fn path_with_dummy_claude(dir: &std::path::Path) -> String {
    let bin_dir = dir.join("bin");
    let path_var = std::env::var("PATH").unwrap_or_default();
    format!("{}:{}", bin_dir.display(), path_var)
}

/// Parse all lines of NDJSON content into a vec of JSON values.
fn parse_ndjson(content: &str) -> Vec<Value> {
    content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("each line should be valid JSON"))
        .collect()
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-009.1: Event Sink I/O
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_009_1_file_target_writes_ndjson() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // File should exist and contain NDJSON
    assert!(events_path.exists(), "events file should be created");
    let content = std::fs::read_to_string(&events_path).unwrap();
    assert!(!content.is_empty(), "events file should not be empty");

    // Each line should be valid JSON
    let events = parse_ndjson(&content);
    assert!(!events.is_empty(), "should have at least one event line");

    // Every event should have the required base fields
    for event in &events {
        assert!(event["ts"].is_string(), "event should have ts field");
        assert!(event["event"].is_string(), "event should have event field");
        assert!(event["plan"].is_string(), "event should have plan field");
        assert!(event["data"].is_object(), "event should have data object");
    }
}

#[test]
fn test_009_1_stdout_target_works() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            "-",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Events should appear on stdout as NDJSON
    let events = parse_ndjson(&stdout);
    assert!(
        !events.is_empty(),
        "stdout should contain event lines; got: {stdout}"
    );

    // Status messages should be on stderr
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Loading plan") || stderr.contains("Selected task"),
        "stderr should contain status messages"
    );
}

#[test]
fn test_009_1_no_events_no_output() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());

    let output = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    // Without --events, stdout should have no NDJSON event output
    let stdout = String::from_utf8_lossy(&output.stdout);
    // If there's any stdout, it shouldn't be event NDJSON (it could be --json output,
    // but --json wasn't passed either, so stdout should be empty)
    if !stdout.trim().is_empty() {
        // Verify none of the lines look like event JSON
        for line in stdout.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                assert!(
                    v.get("event").is_none(),
                    "without --events, stdout should not contain event JSON"
                );
            }
        }
    }
}

#[test]
fn test_009_1_parent_dirs_created() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("nested/deep/dir/events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    // The parent dirs don't exist yet
    assert!(!dir.path().join("nested").exists());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Parent directories should have been created and events file should exist
    assert!(
        events_path.exists(),
        "events file should be created even with nested parent dirs"
    );
    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);
    assert!(!events.is_empty(), "should have events in nested file");
}

#[test]
fn test_009_1_readonly_path_errors_at_startup() {
    // Root bypasses filesystem permission checks, so this test is meaningless as root.
    #[cfg(unix)]
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("Skipping: running as root, permission checks are bypassed");
        return;
    }

    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "RO Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // Create a readonly directory
    let ro_dir = dir.path().join("readonly");
    std::fs::create_dir(&ro_dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o444)).unwrap();
    }

    let events_path = ro_dir.join("events.ndjson");

    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("Failed to open events file")
                .or(predicate::str::contains("Permission denied"))
                .or(predicate::str::contains("events")),
        );

    // Restore permissions for cleanup
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn test_009_1_append_mode_preserves_existing() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    // Write existing content to the events file
    let existing_line =
        r#"{"ts":"2026-01-01T00:00:00.000Z","event":"pre_existing","plan":"old.spl","data":{}}"#;
    std::fs::write(&events_path, format!("{existing_line}\n")).unwrap();

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let lines: Vec<&str> = content.lines().collect();

    // First line should be the pre-existing content
    assert!(
        lines.len() > 1,
        "should have pre-existing line plus new events; got {} lines",
        lines.len()
    );

    let first: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(
        first["event"], "pre_existing",
        "first line should be the pre-existing event"
    );

    // Subsequent lines should be new events
    let second: Value = serde_json::from_str(lines[1]).unwrap();
    assert_ne!(
        second["event"], "pre_existing",
        "second line should be a new event"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-009.2: Spawn Event Completeness
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_009_2_successful_spawn_lifecycle_events() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);
    let event_types: Vec<&str> = events
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();

    // Verify core lifecycle events are present and in order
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
        event_types.contains(&"agent_launched"),
        "should contain agent_launched; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"agent_exited"),
        "should contain agent_exited; got: {event_types:?}"
    );
    assert!(
        event_types.contains(&"evaluation_complete"),
        "should contain evaluation_complete; got: {event_types:?}"
    );

    // spawn_complete OR spawn_failed should be the last event
    let last_type = event_types.last().unwrap();
    assert!(
        *last_type == "spawn_complete" || *last_type == "spawn_failed",
        "last event should be spawn_complete or spawn_failed; got: {last_type}"
    );

    // Verify ordering: spawn_start must come before spawn_claimed
    let start_idx = event_types
        .iter()
        .position(|e| *e == "spawn_start")
        .unwrap();
    let claimed_idx = event_types
        .iter()
        .position(|e| *e == "spawn_claimed")
        .unwrap();
    assert!(
        start_idx < claimed_idx,
        "spawn_start should come before spawn_claimed"
    );

    // Verify ordering: agent_launched before agent_exited
    let launched_idx = event_types
        .iter()
        .position(|e| *e == "agent_launched")
        .unwrap();
    let exited_idx = event_types
        .iter()
        .position(|e| *e == "agent_exited")
        .unwrap();
    assert!(
        launched_idx < exited_idx,
        "agent_launched should come before agent_exited"
    );
}

#[test]
fn test_009_2_failed_spawn_no_ready_task() {
    let (dir, plan_path) = setup_plan_no_ready_tasks();
    let events_path = dir.path().join("events.ndjson");

    // The plan has no ready tasks, so spawn should succeed but emit no lifecycle events
    // (it exits early with "No ready tasks")
    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // If events file exists, check what's in it
    if events_path.exists() {
        let content = std::fs::read_to_string(&events_path).unwrap();
        if !content.trim().is_empty() {
            let events = parse_ndjson(&content);
            let event_types: Vec<&str> = events
                .iter()
                .map(|e| e["event"].as_str().unwrap())
                .collect();

            // No ready task means no spawn lifecycle events should fire.
            // The spawn exits before creating any events (before spawn_start even).
            assert!(
                !event_types.contains(&"agent_launched"),
                "should not contain agent_launched when no task is ready"
            );
        }
    }
}

#[test]
fn test_009_2_failed_spawn_emits_spawn_failed() {
    let dir = TempDir::new().unwrap();

    // Initialize git repo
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
(meta plan (title "Fail Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    // Use a nonexistent provider that will cause spawn to fail
    let result = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "nonexistent-provider-xyz",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .failure();

    // Check that spawn_failed was emitted
    if events_path.exists() {
        let content = std::fs::read_to_string(&events_path).unwrap();
        if !content.trim().is_empty() {
            let events = parse_ndjson(&content);
            let event_types: Vec<&str> = events
                .iter()
                .map(|e| e["event"].as_str().unwrap())
                .collect();
            assert!(
                event_types.contains(&"spawn_failed"),
                "failed spawn should emit spawn_failed; got: {event_types:?}"
            );
        }
    }
    let _ = result;
}

#[test]
fn test_009_2_events_have_valid_schema_fields() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    for event in &events {
        // ts: ISO 8601 UTC with millisecond precision
        let ts = event["ts"].as_str().unwrap();
        assert!(ts.ends_with('Z'), "ts should end with Z: {ts}");
        assert!(ts.contains('T'), "ts should contain T separator: {ts}");
        assert!(
            ts.contains('.'),
            "ts should have millisecond precision: {ts}"
        );

        // event: non-empty string
        let event_type = event["event"].as_str().unwrap();
        assert!(!event_type.is_empty(), "event type should not be empty");

        // plan: non-empty string
        let plan = event["plan"].as_str().unwrap();
        assert!(!plan.is_empty(), "plan should not be empty");

        // data: must be an object
        assert!(
            event["data"].is_object(),
            "data must be an object for event: {event_type}"
        );
    }
}

#[test]
fn test_009_2_task_scoped_events_have_task_field() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    // Task-scoped events (spawn lifecycle events after task selection)
    let task_scoped_events = [
        "spawn_start",
        "spawn_claimed",
        "worktree_created",
        "context_assembled",
        "agent_launched",
        "agent_exited",
        "evaluation_complete",
        "spawn_complete",
    ];

    for event in &events {
        let event_type = event["event"].as_str().unwrap();
        if task_scoped_events.contains(&event_type) {
            assert!(
                event.get("task").is_some() && event["task"].is_string(),
                "task-scoped event '{event_type}' should have a task field"
            );
            let task = event["task"].as_str().unwrap();
            assert!(
                !task.is_empty(),
                "task field should not be empty for {event_type}"
            );
        }
    }
}

#[test]
fn test_009_2_session_tag_applied_to_events() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let events_path = dir.path().join("events.ndjson");
    let path_env = path_with_dummy_claude(dir.path());

    let _ = hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--events",
            events_path.to_str().unwrap(),
            "--session",
            "test-session-42",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    for event in &events {
        assert_eq!(
            event["session"].as_str(),
            Some("test-session-42"),
            "every event should have session=test-session-42"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-009.3: Watch Event Completeness
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_009_3_watch_state_changes_emit_events() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    // Create a plan where all tasks are completed so watch exits immediately
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Watch Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);
    let event_types: Vec<&str> = events
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();

    // watch_start should be first
    assert!(
        event_types.first() == Some(&"watch_start"),
        "first event should be watch_start; got: {event_types:?}"
    );

    // cycle_start should be present
    assert!(
        event_types.contains(&"cycle_start"),
        "should contain cycle_start; got: {event_types:?}"
    );

    // state_change should be present (auth goes from unknown -> completed)
    assert!(
        event_types.contains(&"state_change"),
        "should contain state_change; got: {event_types:?}"
    );

    // watch_complete should be last
    assert!(
        event_types.last() == Some(&"watch_complete"),
        "last event should be watch_complete; got: {event_types:?}"
    );
}

#[test]
fn test_009_3_watch_complete_has_summary() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Watch Complete Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    // Find watch_complete event
    let complete_event = events
        .iter()
        .find(|e| e["event"].as_str() == Some("watch_complete"))
        .expect("should have watch_complete event");

    // Should have summary data
    assert!(
        complete_event["data"]["cycles"].is_number(),
        "watch_complete data should have cycles count"
    );
    assert!(
        complete_event["data"]["tasks_spawned"].is_number(),
        "watch_complete data should have tasks_spawned count"
    );
}

#[test]
fn test_009_3_events_file_and_json_coexist() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    // Plan where all tasks complete immediately so watch exits
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Coexist Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    let output = hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--events",
            events_path.to_str().unwrap(),
            "--json",
        ])
        .timeout(std::time::Duration::from_secs(15))
        .output()
        .unwrap();

    // Events file should have NDJSON events
    assert!(events_path.exists(), "events file should exist");
    let event_content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&event_content);
    assert!(!events.is_empty(), "events file should have events");

    // stdout should have JSON state changes (--json output)
    let stdout = String::from_utf8_lossy(&output.stdout);
    // With --json, watch outputs state changes as JSON to stdout
    // and events go to the file — they don't interfere
    if !stdout.trim().is_empty() {
        for line in stdout.lines() {
            if !line.trim().is_empty() {
                let parsed: Value =
                    serde_json::from_str(line).expect("--json output should be valid JSON");
                // JSON output lines from watch are state changes or plan_complete
                assert!(
                    parsed.get("task").is_some() || parsed.get("event").is_some(),
                    "JSON output should have task or event field"
                );
            }
        }
    }
}

#[test]
fn test_009_3_events_stdout_and_json_conflicts() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Conflict Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // --events - and --json both write to stdout → should error
    hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--events",
            "-",
            "--json",
        ])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("--events -")
                .and(predicate::str::contains("--json"))
                .and(predicate::str::contains("stdout")),
        );
}

#[test]
fn test_009_3_spawn_events_stdout_and_json_conflicts() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Spawn Conflict Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // For spawn as well: --events - and --json conflict
    hence()
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--events",
            "-",
            "--json",
        ])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("--events -")
                .and(predicate::str::contains("--json"))
                .and(predicate::str::contains("stdout")),
        );
}

#[test]
fn test_009_3_watch_start_has_config_data() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Watch Start Config"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "2",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    let watch_start = events
        .iter()
        .find(|e| e["event"].as_str() == Some("watch_start"))
        .expect("should have watch_start event");

    // watch_start data should contain delay, max_tasks, spawn_enabled
    assert!(
        watch_start["data"]["delay_secs"].is_number(),
        "watch_start should have delay_secs"
    );
    assert_eq!(
        watch_start["data"]["delay_secs"].as_u64(),
        Some(2),
        "delay_secs should match --delay value"
    );
    assert!(
        watch_start["data"]["spawn_enabled"].is_boolean(),
        "watch_start should have spawn_enabled"
    );
}

#[test]
fn test_009_3_state_change_event_structure() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "State Change Structure"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence()
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    // Find state_change events
    let state_changes: Vec<&Value> = events
        .iter()
        .filter(|e| e["event"].as_str() == Some("state_change"))
        .collect();

    assert!(
        !state_changes.is_empty(),
        "should have at least one state_change event"
    );

    for sc in &state_changes {
        // state_change should have task field (task-scoped)
        assert!(
            sc["task"].is_string(),
            "state_change should have task field"
        );

        // data should have previous and current
        assert!(
            sc["data"]["previous"].is_string(),
            "state_change data should have previous"
        );
        assert!(
            sc["data"]["current"].is_string(),
            "state_change data should have current"
        );
    }
}
