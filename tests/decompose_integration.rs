// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for TEST-015.1: Decompose command.
//!
//! Uses the fake-provider pattern (shell script returning canned SPL)
//! to test `hence plan decompose` without live LLM invocation.
//!
//! Covers 12 scenarios:
//! 1.  decompose_produces_valid_spl
//! 2.  decompose_subtasks_are_namespaced
//! 3.  decompose_includes_bridging_rule
//! 4.  decompose_initially_ready_subtask_exists
//! 5.  decompose_no_cycles
//! 6.  decompose_output_flag_writes_file
//! 7.  decompose_stdout_default
//! 8.  decompose_context_flag_in_prompt
//! 9.  decompose_json_output
//! 10. decompose_task_not_found_errors
//! 11. decompose_task_already_completed_errors
//! 12. decompose_no_agent_errors

use std::time::Duration;

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

/// Create a dummy CLI script in `<dir>/bin/<name>` with the given shell content.
#[cfg(unix)]
fn create_dummy_cli(dir: &std::path::Path, name: &str, script: &str) -> std::path::PathBuf {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let path = bin_dir.join(name);
    {
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(script.as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Build PATH with our dummy bin dir prepended.
fn path_with_bin(dir: &std::path::Path) -> String {
    let bin_dir = dir.join("bin");
    let sys_path = std::env::var("PATH").unwrap_or_default();
    format!("{}:{}", bin_dir.display(), sys_path)
}

// ---------------------------------------------------------------------------
// Canned SPL for the fake provider
// ---------------------------------------------------------------------------

/// A valid subplan for decomposing task "auth" into two subtasks.
/// - Properly namespaced: task-auth-schema, task-auth-endpoints
/// - Includes bridging rule concluding completed-auth
/// - task-auth-schema is initially ready (no-deps-auth-schema)
/// - No cycles
const CANNED_SUBPLAN: &str = r#"```spl
;; Subplan: auth decomposition
(given task-auth-schema)
(given task-auth-endpoints)
(given no-deps-auth-schema)

(normally r-ready-auth-schema (and task-auth-schema no-deps-auth-schema) ready-auth-schema)
(normally r-ready-auth-endpoints (and task-auth-endpoints completed-auth-schema) ready-auth-endpoints)

(normally r-auth-bridging (and completed-auth-schema completed-auth-endpoints) completed-auth)

(meta task-auth-schema (description "Define database schema for authentication"))
(meta task-auth-endpoints (description "Implement authentication API endpoints"))
```"#;

/// Parent plan with task-auth that can be decomposed.
const PARENT_PLAN: &str = r#"(meta plan
  (id "TEST-015")
  (title "Decompose Test Plan")
  (version "1.0.0")
  (status "active")
  (created "2026-03-04")
  (author "agent:tester"))

(given agent-coder-available)

(given task-auth)
(given task-models)

(given no-deps-auth)
(given no-deps-models)

(normally r-auth (and task-auth no-deps-auth) ready-auth)
(normally r-models (and task-models no-deps-models) ready-models)

(meta task-auth (description "Implement authentication"))
(meta task-models (description "Implement data models"))
"#;

/// Parent plan where task-auth is already completed.
const PARENT_PLAN_COMPLETED: &str = r#"(meta plan
  (id "TEST-015-DONE")
  (title "Decompose Test Plan - Completed Task")
  (version "1.0.0")
  (status "active")
  (created "2026-03-04")
  (author "agent:tester"))

(given agent-coder-available)
(given task-auth)
(given no-deps-auth)
(normally r-auth (and task-auth no-deps-auth) ready-auth)

(meta task-auth (description "Implement authentication"))

;; Simulate completed-auth via lifecycle claims
(claims supervisor:test
  :at "2026-03-04T00:00:00Z"
  (given completed-auth)
)
"#;

/// Create the fake claude provider that outputs canned SPL.
fn setup_fake_provider(dir: &std::path::Path, output: &str) {
    let script = format!(
        "#!/bin/sh\ncat <<'CANNED_EOF'\n{output}\nCANNED_EOF\n"
    );
    create_dummy_cli(dir, "claude", &script);
}

/// Create a fake provider that records args to a file, then outputs canned SPL.
fn setup_recording_provider(
    dir: &std::path::Path,
    args_file: &std::path::Path,
    output: &str,
) {
    let script = format!(
        r#"#!/bin/sh
for arg in "$@"; do
    echo "$arg" >> "{}"
done
cat <<'CANNED_EOF'
{output}
CANNED_EOF
"#,
        args_file.display()
    );
    create_dummy_cli(dir, "claude", &script);
}

/// Common args for decompose: `plan decompose auth <plan_path> --agent claude`
/// CLI usage: hence plan decompose <TASK> [FILE] [OPTIONS]
fn decompose_args(plan_path: &std::path::Path) -> Vec<String> {
    vec![
        "plan".into(),
        "decompose".into(),
        "auth".into(),
        plan_path.to_str().unwrap().into(),
        "--agent".into(),
        "claude".into(),
    ]
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 1: decompose_produces_valid_spl
// ═══════════════════════════════════════════════════════════════════════════

/// Decompose generates parseable SPL subplan.
#[test]
#[cfg(unix)]
fn decompose_produces_valid_spl() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose should succeed; stdout={stdout}, stderr={stderr}"
    );

    // The stdout should contain valid SPL s-expressions
    assert!(
        stdout.contains("(given task-auth-schema)"),
        "output should contain subplan SPL; got: {stdout}"
    );
    assert!(
        stdout.contains("(normally r-auth-bridging"),
        "output should contain bridging rule; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 2: decompose_subtasks_are_namespaced
// ═══════════════════════════════════════════════════════════════════════════

/// All subtask identifiers use `{TASK}-` prefix (e.g. `task-auth-schema`).
#[test]
#[cfg(unix)]
fn decompose_subtasks_are_namespaced() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose should succeed; stderr={stderr}"
    );

    // All task-* facts should be namespaced under auth-
    assert!(
        stdout.contains("task-auth-schema"),
        "subtask should be namespaced as task-auth-*; got: {stdout}"
    );
    assert!(
        stdout.contains("task-auth-endpoints"),
        "subtask should be namespaced as task-auth-*; got: {stdout}"
    );

    // Rule labels should also be namespaced
    assert!(
        stdout.contains("r-ready-auth-schema") || stdout.contains("r-auth-"),
        "rule labels should use auth- prefix; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 3: decompose_includes_bridging_rule
// ═══════════════════════════════════════════════════════════════════════════

/// Subplan has >= 1 rule concluding `completed-{TASK}`.
#[test]
#[cfg(unix)]
fn decompose_includes_bridging_rule() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose should succeed; stderr={stderr}"
    );

    // The bridging rule must conclude completed-auth
    assert!(
        stdout.contains("completed-auth)"),
        "subplan must include bridging rule concluding completed-auth; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 4: decompose_initially_ready_subtask_exists
// ═══════════════════════════════════════════════════════════════════════════

/// At least one subtask has `no-deps-{TASK}-*` (initially ready).
#[test]
#[cfg(unix)]
fn decompose_initially_ready_subtask_exists() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose should succeed; stderr={stderr}"
    );

    // At least one subtask should have no-deps-auth-*
    assert!(
        stdout.contains("no-deps-auth-"),
        "at least one subtask must be initially ready (no-deps-auth-*); got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 5: decompose_no_cycles
// ═══════════════════════════════════════════════════════════════════════════

/// Subplan dependency DAG is acyclic.
/// The canned subplan has a linear dependency: schema -> endpoints -> completed-auth.
/// If the command succeeds, sanity checks (which include cycle detection) passed.
#[test]
#[cfg(unix)]
fn decompose_no_cycles() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .assert()
        .success();
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 6: decompose_output_flag_writes_file
// ═══════════════════════════════════════════════════════════════════════════

/// `-o` writes subplan to specified file.
#[test]
#[cfg(unix)]
fn decompose_output_flag_writes_file() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let out_path = dir.path().join("auth-subplan.spl");

    hence()
        .args([
            "plan",
            "decompose",
            "auth",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "-o",
            out_path.to_str().unwrap(),
        ])
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .assert()
        .success();

    // File should exist
    assert!(
        out_path.exists(),
        "output file should be created at {}",
        out_path.display()
    );

    // File should contain valid SPL
    let content = std::fs::read_to_string(&out_path).unwrap();
    assert!(
        content.contains("task-auth-schema"),
        "output file should contain subplan SPL; got: {content}"
    );

    // File should contain the header comment
    assert!(
        content.contains(";; Subplan: auth"),
        "output file should contain header comment; got: {content}"
    );

    // File should contain the decomposition guard
    assert!(
        content.contains("decomposed-auth"),
        "output file should contain decomposition guard; got: {content}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 7: decompose_stdout_default
// ═══════════════════════════════════════════════════════════════════════════

/// Without `-o` or `--merge`, prints to stdout.
#[test]
#[cfg(unix)]
fn decompose_stdout_default() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args(&decompose_args(&plan_path))
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose should succeed; stderr={stderr}"
    );

    // Stdout should contain the subplan SPL
    assert!(
        stdout.contains("task-auth-schema"),
        "stdout should contain subplan SPL; got: {stdout}"
    );

    // Stdout should also contain the decomposition guard
    assert!(
        stdout.contains("decomposed-auth"),
        "stdout should contain decomposition guard; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 8: decompose_context_flag_in_prompt
// ═══════════════════════════════════════════════════════════════════════════

/// `--context` text appears in assembled prompt passed to the agent.
#[test]
#[cfg(unix)]
fn decompose_context_flag_in_prompt() {
    let dir = TempDir::new().unwrap();
    let args_file = dir.path().join("recorded_args.txt");
    setup_recording_provider(dir.path(), &args_file, CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let context_text = "Use PostgreSQL for the database layer";

    let output = hence()
        .args([
            "plan",
            "decompose",
            "auth",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--context",
            context_text,
        ])
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "decompose should succeed; stderr={stderr}"
    );

    // The recorded args should contain the prompt which includes the context.
    // The claude provider uses -p flag, so the prompt is the last CLI arg.
    let recorded = std::fs::read_to_string(&args_file).unwrap();
    assert!(
        recorded.contains(context_text),
        "prompt passed to agent should contain --context text; got: {recorded}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 9: decompose_json_output
// ═══════════════════════════════════════════════════════════════════════════

/// `--json` produces valid JSON per CON-015.5.
#[test]
#[cfg(unix)]
fn decompose_json_output() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    let output = hence()
        .args([
            "plan",
            "decompose",
            "auth",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
            "--json",
        ])
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "decompose --json should succeed; stderr={stderr}"
    );

    // Parse stdout as JSON
    let json: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
        panic!("stdout should be valid JSON; error={e}, stdout={stdout}")
    });

    // Verify CON-015.5 schema fields
    assert_eq!(
        json["task"].as_str(),
        Some("auth"),
        "JSON should contain task name"
    );

    assert!(
        json["subtasks"].is_array(),
        "JSON should contain subtasks array"
    );

    assert!(
        json["bridging_rule"].is_string(),
        "JSON should contain bridging_rule"
    );

    assert!(
        json["spl"].is_string(),
        "JSON should contain spl text"
    );

    assert!(
        json["validation"].is_object(),
        "JSON should contain validation object"
    );
    assert_eq!(
        json["validation"]["terminal_check"].as_str(),
        Some("pass"),
        "terminal_check should pass"
    );

    assert_eq!(
        json["output_mode"].as_str(),
        Some("stdout"),
        "output_mode should be stdout"
    );

    assert!(
        json["output_path"].is_null(),
        "output_path should be null for stdout mode"
    );

    assert_eq!(
        json["merged"].as_bool(),
        Some(false),
        "merged should be false for stdout mode"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 10: decompose_task_not_found_errors
// ═══════════════════════════════════════════════════════════════════════════

/// Nonexistent task -> clear error, exit code 1.
#[test]
#[cfg(unix)]
fn decompose_task_not_found_errors() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    hence()
        .args([
            "plan",
            "decompose",
            "nonexistent-task",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .assert()
        .failure()
        .stderr(predicate::str::contains("not found"));
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 11: decompose_task_already_completed_errors
// ═══════════════════════════════════════════════════════════════════════════

/// Completed task -> clear error, exit code 1.
#[test]
#[cfg(unix)]
fn decompose_task_already_completed_errors() {
    let dir = TempDir::new().unwrap();
    setup_fake_provider(dir.path(), CANNED_SUBPLAN);

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN_COMPLETED).unwrap();

    hence()
        .args([
            "plan",
            "decompose",
            "auth",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .env("PATH", path_with_bin(dir.path()))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .assert()
        .failure()
        .stderr(predicate::str::contains("already completed"));
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-015.1 Scenario 12: decompose_no_agent_errors
// ═══════════════════════════════════════════════════════════════════════════

/// Missing `--agent` (and no HENCE_AGENT env) -> clear error.
#[test]
fn decompose_no_agent_errors() {
    let dir = TempDir::new().unwrap();

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(&plan_path, PARENT_PLAN).unwrap();

    // No --agent flag and explicitly unset HENCE_AGENT
    hence()
        .args([
            "plan",
            "decompose",
            "auth",
            plan_path.to_str().unwrap(),
        ])
        .env_remove("HENCE_AGENT")
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires an agent"));
}
