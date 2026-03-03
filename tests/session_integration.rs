// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for REQ-014: Run Sessions.
//!
//! Covers TEST-014.1 (Session Lifecycle) and TEST-014.2 (Session-Scoped Events).

use std::sync::atomic::{AtomicU64, Ordering};

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

fn hence_with_home(home: &std::path::Path) -> Command {
    let mut cmd = hence();
    cmd.env("HOME", home.to_str().unwrap());
    cmd
}

/// Generate a unique session name to avoid collisions with stale DB entries
/// from prior test runs (sessions persist in ~/.hence/sessions.db).
fn unique_session(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("{prefix}-{pid}-{n}")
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
(meta plan (title "Session Test Plan"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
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
// TEST-014.1: Session Lifecycle
// ═══════════════════════════════════════════════════════════════════════════

/// TEST-014.1 Scenario 1: First `--session sprint-14` creates a new session record.
#[test]
fn test_014_1_first_session_creates_record() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("create");

    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Verify the session was created and is visible via `hence session`
    hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout(predicate::str::contains(&session_name).and(predicate::str::contains("active")));
}

/// TEST-014.1 Scenario 2: Second `--session sprint-14` resumes existing session.
#[test]
fn test_014_1_second_session_resumes() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("resume");

    // First invocation — creates session
    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Retrieve session details to get the created_at timestamp
    let first_output = hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();
    let first_json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&first_output.stdout).trim()).unwrap();
    let first_created = first_json["created_at"].as_str().unwrap().to_string();

    // Second invocation — resumes the same session (same plan, no changes)
    let events_path2 = dir.path().join("events2.ndjson");
    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path2.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Verify the session still exists with the same created_at (was resumed, not recreated)
    let second_output = hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();
    let second_json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&second_output.stdout).trim()).unwrap();
    let second_created = second_json["created_at"].as_str().unwrap().to_string();

    assert_eq!(
        first_created, second_created,
        "resumed session should keep the same created_at timestamp"
    );
}

/// TEST-014.1 Scenario 3: Plan SHA256 change emits warning on resume and updates hash.
#[test]
fn test_014_1_plan_hash_change_warns() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("hash-change");

    // First invocation — creates session with plan hash
    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // Get original plan hash
    let first_output = hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();
    let first_json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&first_output.stdout).trim()).unwrap();
    let first_hash = first_json["plan_hash"].as_str().unwrap().to_string();

    // Modify the plan file (change its content so SHA256 differs)
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Session Test Plan v2 - Modified"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // Second invocation — should warn about plan hash change
    let events_path2 = dir.path().join("events2.ndjson");
    let output = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path2.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();

    // stderr should contain a warning about the plan change
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("plan file changed") || stderr.contains("warning"),
        "should warn about plan hash change; stderr: {stderr}"
    );

    // The stored hash should now be updated
    let second_output = hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();
    let second_json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&second_output.stdout).trim()).unwrap();
    let second_hash = second_json["plan_hash"].as_str().unwrap().to_string();

    assert_ne!(
        first_hash, second_hash,
        "plan hash should have been updated after plan change"
    );
}

/// TEST-014.1 Scenario 4: All tasks done -> session status becomes `completed`.
///
/// Uses `hence watch` with a plan where all tasks are already completed.
#[test]
fn test_014_1_all_tasks_done_completes_session() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    let session_name = unique_session("complete");

    // All tasks already completed
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "All Done Plan"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    // Watch with session — should complete and set session status to "completed"
    hence_with_home(dir.path())
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    // Session should now be completed
    hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout(predicate::str::contains("completed"));
}

/// TEST-014.1 Scenario 5: `hence session sprint-14` shows details and task states.
#[test]
fn test_014_1_session_shows_details() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("details");

    // Create a session
    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    // JSON output should contain session metadata and task states
    let output = hence_with_home(dir.path())
        .args(["session", &session_name, "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "hence session should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: Value = serde_json::from_str(stdout.trim()).unwrap();

    // Session metadata
    assert_eq!(json["name"], *session_name);
    assert!(json["status"].is_string(), "should have status field");
    assert!(json["plan_path"].is_string(), "should have plan_path");
    assert!(json["plan_hash"].is_string(), "should have plan_hash");
    assert!(json["created_at"].is_string(), "should have created_at");
    assert!(json["updated_at"].is_string(), "should have updated_at");

    // Task states
    assert!(json["tasks"].is_array(), "should have tasks array");
    let tasks = json["tasks"].as_array().unwrap();
    assert!(!tasks.is_empty(), "should have at least one task");
    for task in tasks {
        assert!(task["name"].is_string(), "task should have name");
        assert!(task["state"].is_string(), "task should have state");
    }

    // Progress
    assert!(json["progress"].is_object(), "should have progress object");
    assert!(
        json["progress"]["total"].is_number(),
        "should have total task count"
    );

    // Human-readable output should also work
    hence_with_home(dir.path())
        .args(["session", &session_name])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout(
            predicate::str::contains(format!("Session: {session_name}"))
                .and(predicate::str::contains("Status:"))
                .and(predicate::str::contains("Plan:"))
                .and(predicate::str::contains("Tasks:")),
        );
}

/// TEST-014.1 Scenario 5 (additional): `hence session` for nonexistent session errors.
#[test]
fn test_014_1_session_not_found_errors() {
    let home = TempDir::new().unwrap();
    let session_name = unique_session("nonexistent");
    hence_with_home(home.path())
        .args(["session", &session_name])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .failure()
        .stderr(predicate::str::contains("session not found"));
}

/// TEST-014.1 Scenario 6: `hence sessions` lists all sessions.
#[test]
fn test_014_1_sessions_lists_all() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let session_alpha = unique_session("list-alpha");
    let session_beta = unique_session("list-beta");

    // Create two sessions
    for name in [&session_alpha, &session_beta] {
        let events_path = dir.path().join(format!("{name}-events.ndjson"));
        let _ = hence_with_home(dir.path())
            .args([
                "agent",
                "spawn",
                plan_path.to_str().unwrap(),
                "--agent",
                "claude",
                "--session",
                name,
                "--events",
                events_path.to_str().unwrap(),
            ])
            .env("PATH", &path_env)
            .current_dir(dir.path())
            .timeout(std::time::Duration::from_secs(30))
            .assert();
    }

    // JSON list should contain both sessions
    let output = hence_with_home(dir.path())
        .args(["sessions", "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let sessions: Vec<Value> = serde_json::from_str(stdout.trim()).unwrap();

    let names: Vec<&str> = sessions.iter().filter_map(|s| s["name"].as_str()).collect();
    assert!(
        names.contains(&session_alpha.as_str()),
        "should contain {session_alpha}; got: {names:?}"
    );
    assert!(
        names.contains(&session_beta.as_str()),
        "should contain {session_beta}; got: {names:?}"
    );

    // Each session entry should have required fields
    for session in &sessions {
        if let Some(name) = session["name"].as_str() {
            if name == session_alpha || name == session_beta {
                assert!(session["status"].is_string(), "should have status");
                assert!(session["plan_path"].is_string(), "should have plan_path");
                assert!(session["created_at"].is_string(), "should have created_at");
                assert!(session["updated_at"].is_string(), "should have updated_at");
            }
        }
    }

    // Human-readable list should also show them
    hence_with_home(dir.path())
        .args(["sessions"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stdout(
            predicate::str::contains(&session_alpha).and(predicate::str::contains(&session_beta)),
        );
}

/// TEST-014.1 Scenario 7: Concurrent access — two watch processes with different
/// session names do not corrupt the database.
///
/// SQLite provides flock-based concurrency safety. We verify that two concurrent
/// session creations succeed without error.
#[test]
fn test_014_1_concurrent_access_safe() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    let session_1 = unique_session("concurrent-a");
    let session_2 = unique_session("concurrent-b");

    // Plan with all tasks completed so watch exits immediately
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Concurrent Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    // Launch two watch processes concurrently with different session names
    let events1 = dir.path().join("events1.ndjson");
    let events2 = dir.path().join("events2.ndjson");

    let child1 = std::process::Command::new(assert_cmd::cargo::cargo_bin!("hence"))
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--session",
            &session_1,
            "--events",
            events1.to_str().unwrap(),
        ])
        .env("HOME", dir.path().to_str().unwrap())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    let child2 = std::process::Command::new(assert_cmd::cargo::cargo_bin!("hence"))
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--session",
            &session_2,
            "--events",
            events2.to_str().unwrap(),
        ])
        .env("HOME", dir.path().to_str().unwrap())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Wait for both to complete
    let result1 = child1.wait_with_output().unwrap();
    let result2 = child2.wait_with_output().unwrap();

    assert!(
        result1.status.success(),
        "first concurrent watch should succeed; stderr: {}",
        String::from_utf8_lossy(&result1.stderr)
    );
    assert!(
        result2.status.success(),
        "second concurrent watch should succeed; stderr: {}",
        String::from_utf8_lossy(&result2.stderr)
    );

    // Both sessions should be visible in the sessions list
    let output = hence_with_home(dir.path())
        .args(["sessions", "--json"])
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let sessions: Vec<Value> = serde_json::from_str(stdout.trim()).unwrap();
    let names: Vec<&str> = sessions.iter().filter_map(|s| s["name"].as_str()).collect();

    assert!(
        names.contains(&session_1.as_str()),
        "should contain first concurrent session; got: {names:?}"
    );
    assert!(
        names.contains(&session_2.as_str()),
        "should contain second concurrent session; got: {names:?}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-014.2: Session-Scoped Events
// ═══════════════════════════════════════════════════════════════════════════

/// TEST-014.2 Scenario 1: `--session` + `--events` → events contain `session` field.
#[test]
fn test_014_2_session_and_events_includes_session_field() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("evt-tag");

    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    assert!(events_path.exists(), "events file should be created");
    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    assert!(!events.is_empty(), "should have at least one event");

    // Every event should have the session field set to the CLI argument
    for event in &events {
        assert_eq!(
            event["session"].as_str(),
            Some(session_name.as_str()),
            "every event should have session='{}'; event: {}",
            session_name,
            event["event"]
        );
    }
}

/// TEST-014.2 Scenario 2: `--events` without `--session` → events omit `session` field.
#[test]
fn test_014_2_events_without_session_omits_field() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");

    let _ = hence_with_home(dir.path())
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

    assert!(events_path.exists(), "events file should be created");
    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    assert!(!events.is_empty(), "should have at least one event");

    // No event should have a session field
    for event in &events {
        assert!(
            event.get("session").is_none(),
            "without --session, events should omit session field; event: {} has session: {:?}",
            event["event"],
            event.get("session")
        );
    }
}

/// TEST-014.2 Scenario 3: Session field value matches CLI argument exactly.
#[test]
fn test_014_2_session_field_matches_cli_arg() {
    let (dir, plan_path) = setup_git_with_ready_plan();
    let path_env = path_with_dummy_claude(dir.path());
    let events_path = dir.path().join("events.ndjson");
    let session_name = unique_session("sprint-2026-w08-rc1");

    let _ = hence_with_home(dir.path())
        .args([
            "agent",
            "spawn",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(std::time::Duration::from_secs(30))
        .assert();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    assert!(!events.is_empty(), "should have events");

    for event in &events {
        let session_val = event["session"]
            .as_str()
            .expect("event should have session field");
        assert_eq!(
            session_val, session_name,
            "session field should exactly match CLI arg '{session_name}'; got: '{session_val}'"
        );
    }
}

/// TEST-014.2: Session tagging works with `watch` command too (not just spawn).
#[test]
fn test_014_2_watch_session_events_tagged() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");
    let session_name = unique_session("watch-evt");

    // All tasks completed so watch exits immediately
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Watch Session Events"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence_with_home(dir.path())
        .args([
            "agent",
            "watch",
            plan_path.to_str().unwrap(),
            "--delay",
            "1",
            "--session",
            &session_name,
            "--events",
            events_path.to_str().unwrap(),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .assert()
        .success();

    let content = std::fs::read_to_string(&events_path).unwrap();
    let events = parse_ndjson(&content);

    assert!(!events.is_empty(), "watch should emit events");

    for event in &events {
        assert_eq!(
            event["session"].as_str(),
            Some(session_name.as_str()),
            "every watch event should have session='{}'; event: {}",
            session_name,
            event["event"]
        );
    }
}

/// TEST-014.2: Watch without session omits session field from events.
#[test]
fn test_014_2_watch_events_without_session_omits_field() {
    let dir = TempDir::new().unwrap();
    let plan_path = dir.path().join("plan.spl");

    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Watch No Session"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
(given completed-auth)
"#,
    )
    .unwrap();

    let events_path = dir.path().join("events.ndjson");

    hence_with_home(dir.path())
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

    assert!(!events.is_empty(), "watch should emit events");

    for event in &events {
        assert!(
            event.get("session").is_none(),
            "watch events without --session should omit session field; event: {} has session: {:?}",
            event["event"],
            event.get("session")
        );
    }
}
