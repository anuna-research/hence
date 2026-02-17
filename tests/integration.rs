// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for hence CLI commands.

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use tempfile::NamedTempFile;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

fn fixture(name: &str) -> String {
    format!("tests/fixtures/{name}")
}

// ── Display commands ─────────────────────────────────────

#[test]
fn status_shows_conclusions() {
    hence()
        .args(["status", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d ready-models"))
        .stdout(predicate::str::contains("+d ready-auth"));
}

#[test]
fn status_json_output() {
    hence()
        .args(["status", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"defeasible\""));
}

#[test]
fn next_shows_assignments() {
    hence()
        .args(["next", &fixture("basic-tasks.spl"), "--agent", "coder"])
        .assert()
        .success()
        .stdout(predicate::str::contains("models @coder"));
}

#[test]
fn next_json_output() {
    hence()
        .args([
            "next",
            &fixture("basic-tasks.spl"),
            "--agent",
            "coder",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"next_actions\""));
}

#[test]
fn board_shows_tasks() {
    hence()
        .args(["board", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("READY"))
        .stdout(predicate::str::contains("DONE"));
}

#[test]
fn board_json_output() {
    hence()
        .args(["board", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"ready\""));
}

#[test]
fn assign_shows_assignments() {
    hence()
        .args(["assign", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("models"));
}

// ── Explanation commands ─────────────────────────────────

#[test]
fn explain_shows_derivation() {
    hence()
        .args(["explain", &fixture("basic-tasks.spl"), "ready-models"])
        .assert()
        .success();
}

#[test]
fn why_not_shows_missing() {
    hence()
        .args(["why-not", &fixture("basic-tasks.spl"), "ready-crud"])
        .assert()
        .success();
}

#[test]
fn require_shows_needed_facts() {
    hence()
        .args(["require", &fixture("basic-tasks.spl"), "ready-tests"])
        .assert()
        .success();
}

#[test]
fn what_if_shows_new_conclusions() {
    hence()
        .args(["what-if", &fixture("basic-tasks.spl"), "completed-models"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-crud"));
}

#[test]
fn describe_shows_rule() {
    hence()
        .args(["describe", &fixture("basic-tasks.spl"), "r-models"])
        .assert()
        .success()
        .stdout(predicate::str::contains("r-models"));
}

// ── Utility commands ─────────────────────────────────────

#[test]
fn validate_succeeds() {
    hence()
        .args(["validate", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[test]
fn validate_json() {
    hence()
        .args(["validate", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"valid\""));
}

#[test]
fn trace_shows_facts_and_rules() {
    hence()
        .args(["trace", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Facts"))
        .stdout(predicate::str::contains("Rules"));
}

#[test]
fn info_shows_plan_metadata() {
    hence()
        .args(["info", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Basic Task Test"))
        .stdout(predicate::str::contains("TEST-001"));
}

#[test]
fn info_json_output() {
    hence()
        .args(["info", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"title\""))
        .stdout(predicate::str::contains("\"id\""));
}

#[test]
fn init_creates_plan() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap();
    // Remove the file so init can create it
    std::fs::remove_file(path).unwrap();
    let path_spl = format!("{path}.spl");

    hence()
        .args(["init", &path_spl])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created"));

    // Verify the file was created and contains valid SPL
    let content = std::fs::read_to_string(&path_spl).unwrap();
    assert!(content.contains("(meta plan"));
    assert!(content.contains("(given task-"));

    // Clean up
    let _ = std::fs::remove_file(&path_spl);
}

#[test]
fn llm_outputs_reference() {
    hence()
        .args(["llm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("SPL"))
        .stdout(predicate::str::contains("given"));
}

#[test]
fn whoami_outputs_key() {
    hence().args(["whoami"]).assert().success();
}

#[test]
fn whoami_json_output() {
    hence()
        .args(["whoami", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"publicKey\""));
}

// ── Task lifecycle ───────────────────────────────────────

#[test]
fn lifecycle_claim_complete() {
    // Copy fixture to a temp file
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // Claim a task
    hence()
        .args(["claim", &path, "models", "--agent", "coder"])
        .assert()
        .success()
        .stdout(predicate::str::contains("claim"));

    // Complete the task
    hence()
        .args(["complete", &path, "models", "--agent", "coder"])
        .assert()
        .success()
        .stdout(predicate::str::contains("completed-models"));

    // Verify crud is now ready (since models is completed)
    hence()
        .args(["status", &path])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-crud"));
}

#[test]
fn lifecycle_block_unblock() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // Block a task
    hence()
        .args(["block", &path, "auth", "needs-api-key", "--agent", "coder"])
        .assert()
        .success()
        .stdout(predicate::str::contains("blocked"));

    // Unblock it
    hence()
        .args(["unblock", &path, "auth", "--agent", "coder"])
        .assert()
        .success()
        .stdout(predicate::str::contains("unblocked"));
}

#[test]
fn lifecycle_assert_fact() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // Assert a new fact
    hence()
        .args([
            "assert",
            &path,
            "(given discovered-api-deprecated)",
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    // Verify it's in status
    hence()
        .args(["status", &path])
        .assert()
        .success()
        .stdout(predicate::str::contains("discovered-api-deprecated"));
}

// ── Process mining ───────────────────────────────────────

#[test]
fn extract_log_json() {
    hence()
        .args(["extract-log", "port.spl", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"cases\""));
}

#[test]
fn extract_log_summary() {
    hence()
        .args(["extract-log", "port.spl", "--format", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Event Log Summary"));
}

#[test]
fn learn_summary() {
    hence()
        .args(["learn", "port.spl", "--format", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Mining Results"));
}

#[test]
fn learn_json() {
    hence()
        .args(["learn", "port.spl", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"rules\""));
}

// ── Error handling ───────────────────────────────────────

#[test]
fn missing_file_reports_error() {
    hence()
        .args(["status", "nonexistent.spl"])
        .assert()
        .failure();
}

#[test]
fn invalid_format_reports_error() {
    hence()
        .args(["extract-log", "port.spl", "--format", "invalid"])
        .assert()
        .failure();
}

// ── Superiority / defeat ─────────────────────────────────

#[test]
fn superiority_overrides_assignment() {
    // In basic-tasks.spl, reviewer is preferred over coder for auth
    hence()
        .args(["next", &fixture("basic-tasks.spl"), "--agent", "reviewer"])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth @reviewer"));
}

// ── SPEC-006 bug fixes ──────────────────────────────────

// BUG-002: validate should return exit code 1 for invalid plans
#[test]
fn validate_invalid_plan_exits_nonzero() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, "(given broken").unwrap();

    hence()
        .args(["validate", &path])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Invalid"));
}

#[test]
fn validate_missing_file_exits_nonzero() {
    hence()
        .args(["validate", "nonexistent-file-12345.spl"])
        .assert()
        .failure();
}

// BUG-003: --tree/--dag with --json should warn
#[test]
fn board_tree_json_warns() {
    hence()
        .args(["board", &fixture("basic-tasks.spl"), "--tree", "--json"])
        .assert()
        .success()
        .stderr(predicate::str::contains("--tree/--dag flags are ignored"));
}

// UX-001: claim should reject non-ready tasks
#[test]
fn claim_non_ready_task_fails() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // crud depends on completed-models, so it's not ready
    hence()
        .args(["claim", &path, "crud", "--agent", "coder"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("not ready"));
}

#[test]
fn claim_non_ready_task_force_succeeds() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args(["claim", &path, "crud", "--agent", "coder", "--force"])
        .assert()
        .success()
        .stdout(predicate::str::contains("claim"));
}

// UX-001: unclaim should reject completed tasks
#[test]
fn unclaim_completed_task_fails() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // Claim then complete a task
    hence()
        .args(["claim", &path, "models", "--agent", "coder"])
        .assert()
        .success();
    hence()
        .args(["complete", &path, "models", "--agent", "coder"])
        .assert()
        .success();

    // Now try to unclaim it — should fail
    hence()
        .args(["unclaim", &path, "models", "--agent", "coder"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("already completed"));
}

// UX-001: block should reject completed tasks
#[test]
fn block_completed_task_fails() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args(["claim", &path, "models", "--agent", "coder"])
        .assert()
        .success();
    hence()
        .args(["complete", &path, "models", "--agent", "coder"])
        .assert()
        .success();

    hence()
        .args(["block", &path, "models", "test-reason", "--agent", "coder"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("already completed"));
}

// UX-002: mutations without --agent should fail
#[test]
fn mutation_without_agent_fails() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .env_remove("HENCE_AGENT")
        .args(["complete", &path, "models"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--agent is required"));
}
