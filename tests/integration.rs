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
        .args(["plan", "status", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d ready-models"))
        .stdout(predicate::str::contains("+d ready-auth"));
}

#[test]
fn status_json_output() {
    hence()
        .args(["plan", "status", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"defeasible\""));
}

#[test]
fn next_shows_assignments() {
    hence()
        .args([
            "task",
            "next",
            &fixture("basic-tasks.spl"),
            "--agent",
            "coder",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("models @coder"));
}

#[test]
fn next_json_output() {
    hence()
        .args([
            "task",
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
        .args(["plan", "board", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("READY"))
        .stdout(predicate::str::contains("DONE"));
}

#[test]
fn board_json_output() {
    hence()
        .args(["plan", "board", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"ready\""));
}

#[test]
fn board_kanban_shows_waiting_column() {
    hence()
        .args(["plan", "board", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("WAITING"))
        .stdout(predicate::str::contains("deploy"));
}

#[test]
fn board_kanban_waiting_shows_question_text() {
    hence()
        .args(["plan", "board", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("WAITING (questions for human)"))
        .stdout(predicate::str::contains(
            "What database host should the API connect to?",
        ));
}

#[test]
fn board_kanban_no_waiting_when_answered() {
    hence()
        .args(["plan", "board", &fixture("ask-pending-answered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("0 waiting"));
}

#[test]
fn board_json_has_waiting_array() {
    let out = hence()
        .args([
            "plan",
            "board",
            &fixture("ask-pending-unanswered.spl"),
            "--json",
        ])
        .output()
        .expect("failed to run hence");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("invalid JSON");
    let waiting = json["waiting"]
        .as_array()
        .expect("waiting should be an array");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["task"], "deploy");
    assert!(
        waiting[0]["questions"][0]["text"]
            .as_str()
            .unwrap()
            .contains("database host")
    );
}

#[test]
fn board_json_waiting_always_present_even_when_empty() {
    let out = hence()
        .args(["plan", "board", &fixture("basic-tasks.spl"), "--json"])
        .output()
        .expect("failed to run hence");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("invalid JSON");
    let waiting = json["waiting"]
        .as_array()
        .expect("waiting should be an array");
    assert!(waiting.is_empty());
}

#[test]
fn board_json_waiting_task_not_in_ready() {
    let out = hence()
        .args([
            "plan",
            "board",
            &fixture("ask-pending-unanswered.spl"),
            "--json",
        ])
        .output()
        .expect("failed to run hence");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("invalid JSON");
    // deploy task is waiting, so it should NOT appear in ready
    let ready = json["ready"].as_array().expect("ready should be an array");
    let deploy_in_ready = ready.iter().any(|t| t["task"] == "deploy");
    assert!(
        !deploy_in_ready,
        "waiting task should not appear in ready bucket"
    );
}

#[test]
fn inbox_top_level_lists_pending_questions() {
    hence()
        .args(["inbox", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Pending questions"))
        .stdout(predicate::str::contains("ask-db-host"))
        .stdout(predicate::str::contains(
            "What database host should the API connect to?",
        ));
}

#[test]
fn inbox_top_level_json_output() {
    hence()
        .args(["inbox", &fixture("ask-pending-unanswered.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pending_questions\""))
        .stdout(predicate::str::contains("\"ask_label\": \"ask-db-host\""))
        .stdout(predicate::str::contains("\"for_task\": \"deploy\""));
}

#[test]
fn inbox_answer_non_interactive_closes_question() {
    let content = std::fs::read_to_string(fixture("ask-pending-unanswered.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args([
            "inbox",
            "answer",
            "ask-db-host",
            &path,
            "--answer",
            "db-host=prod-db.internal, db-port=5432",
            "--yes",
            "--agent",
            "coder",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Proposed SPL"));

    hence()
        .args(["plan", "status", &path])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d pending-question-db-host").not())
        .stdout(predicate::str::contains("+d ~pending-question-db-host"));
}

#[test]
fn inbox_answer_rejects_when_not_pending() {
    let content = std::fs::read_to_string(fixture("ask-pending-unanswered.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    // First answer closes the question.
    hence()
        .args([
            "inbox",
            "answer",
            "ask-db-host",
            &path,
            "--answer",
            "db-host=prod-db.internal, db-port=5432",
            "--yes",
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    // Second submission should be rejected (first-wins).
    hence()
        .args([
            "inbox",
            "answer",
            "ask-db-host",
            &path,
            "--answer",
            "db-host=another.internal, db-port=15432",
            "--yes",
            "--agent",
            "coder",
        ])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("not currently pending"));
}

#[test]
fn inbox_answer_context_includes_findings_and_show_facts() {
    let content = std::fs::read_to_string(fixture("ask-context-assembly.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args([
            "inbox",
            "answer",
            "ask-db-host",
            &path,
            "--answer",
            "db-host=prod-db.internal, db-port=5432",
            "--yes",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan: Context Assembly Fixture"))
        .stdout(predicate::str::contains("Task: task-deploy"))
        .stdout(predicate::str::contains("Acceptance: successful deploy"))
        .stdout(predicate::str::contains("Note: First deploy to staging"))
        .stdout(predicate::str::contains("Recent findings by agent:"))
        .stdout(predicate::str::contains("discovered-db-engine"))
        .stdout(predicate::str::contains("discovered-db-version 15"))
        .stdout(predicate::str::contains("Show facts:"))
        .stdout(predicate::str::contains("staging-region = us-east-1"));
}

#[test]
fn inbox_answer_context_json_includes_findings_and_show_facts() {
    let content = std::fs::read_to_string(fixture("ask-context-assembly.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args([
            "inbox",
            "answer",
            "ask-db-host",
            &path,
            "--answer",
            "db-host=prod-db.internal, db-port=5432",
            "--yes",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"recent_findings\""))
        .stdout(predicate::str::contains("\"show_facts\""))
        .stdout(predicate::str::contains("\"fact\": \"staging-region\""))
        .stdout(predicate::str::contains("discovered-db-engine"));
}

#[test]
fn inbox_answer_reports_label_not_found() {
    hence()
        .args([
            "inbox",
            "answer",
            "ask-no-such-question",
            &fixture("ask-pending-unanswered.spl"),
            "--answer",
            "db-host=prod-db.internal, db-port=5432",
            "--yes",
        ])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("not found in plan"));
}

#[test]
fn assign_shows_assignments() {
    hence()
        .args(["task", "assign", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("models"));
}

// ── Explanation commands ─────────────────────────────────

#[test]
fn explain_shows_derivation() {
    hence()
        .args([
            "query",
            "explain",
            "ready-models",
            &fixture("basic-tasks.spl"),
        ])
        .assert()
        .success();
}

#[test]
fn why_not_shows_missing() {
    hence()
        .args([
            "query",
            "why-not",
            "ready-crud",
            &fixture("basic-tasks.spl"),
        ])
        .assert()
        .success();
}

#[test]
fn require_shows_needed_facts() {
    hence()
        .args([
            "query",
            "require",
            "ready-tests",
            &fixture("basic-tasks.spl"),
        ])
        .assert()
        .success();
}

#[test]
fn what_if_shows_new_conclusions() {
    hence()
        .args([
            "query",
            "what-if",
            &fixture("basic-tasks.spl"),
            "completed-models",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-crud"));
}

#[test]
fn describe_shows_rule() {
    hence()
        .args(["query", "describe", &fixture("basic-tasks.spl"), "r-models"])
        .assert()
        .success()
        .stdout(predicate::str::contains("r-models"));
}

#[test]
fn describe_ask_open() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-pending-unanswered.spl"),
            "ask-db-host",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Ask: ask-db-host (open)"))
        .stdout(predicate::str::contains("Question: What database host"))
        .stdout(predicate::str::contains("For task: task-deploy"))
        .stdout(predicate::str::contains("Provides: db-host, db-port"));
}

#[test]
fn describe_ask_closed() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-pending-answered.spl"),
            "ask-db-host",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Ask: ask-db-host (closed)"));
}

#[test]
fn describe_ask_with_context() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-convention-valid.spl"),
            "ask-db-host",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Context:  First deploy to staging",
        ));
}

#[test]
fn describe_ask_json() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-pending-unanswered.spl"),
            "ask-db-host",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r#""type": "ask""#))
        .stdout(predicate::str::contains(r#""state": "open""#))
        .stdout(predicate::str::contains(r#""for-task": "task-deploy""#))
        .stdout(predicate::str::contains(
            r#""question": "What database host"#,
        ));
}

#[test]
fn describe_ask_json_closed() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-pending-answered.spl"),
            "ask-db-host",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r#""state": "closed""#));
}

#[test]
fn describe_ask_partial_stays_open() {
    hence()
        .args([
            "query",
            "describe",
            &fixture("ask-pending-partial.spl"),
            "ask-db-host",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Ask: ask-db-host (open)"));
}

// ── Utility commands ─────────────────────────────────────

#[test]
fn validate_succeeds() {
    hence()
        .args(["plan", "validate", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[test]
fn validate_json() {
    hence()
        .args(["plan", "validate", &fixture("basic-tasks.spl"), "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"valid\""));
}

#[test]
fn trace_shows_facts_and_rules() {
    hence()
        .args(["query", "trace", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Facts"))
        .stdout(predicate::str::contains("Rules"));
}

#[test]
fn info_shows_plan_metadata() {
    hence()
        .args(["plan", "info", &fixture("basic-tasks.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Basic Task Test"))
        .stdout(predicate::str::contains("TEST-001"));
}

#[test]
fn info_json_output() {
    hence()
        .args(["plan", "info", &fixture("basic-tasks.spl"), "--json"])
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
        .args(["plan", "init", &path_spl])
        .assert()
        .success()
        .stderr(predicate::str::contains("Created"));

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
    hence()
        .args(["agent", "whoami"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ed25519:"))
        .stdout(predicate::str::contains("PeerId:"));
}

#[test]
fn whoami_json_output() {
    hence()
        .args(["agent", "whoami", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"publicKey\""))
        .stdout(predicate::str::contains("\"peerId\""));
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
        .args(["task", "claim", "models", &path, "--agent", "coder"])
        .assert()
        .success()
        .stderr(predicate::str::contains("claim"));

    // Complete the task
    hence()
        .args(["task", "complete", "models", &path, "--agent", "coder"])
        .assert()
        .success()
        .stderr(predicate::str::contains("completed-models"));

    // Verify crud is now ready (since models is completed)
    hence()
        .args(["plan", "status", &path])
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
        .args([
            "task",
            "block",
            "auth",
            "needs-api-key",
            &path,
            "--agent",
            "coder",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("blocked"));

    // Unblock it
    hence()
        .args(["task", "unblock", "auth", &path, "--agent", "coder"])
        .assert()
        .success()
        .stderr(predicate::str::contains("unblocked"));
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
            "task",
            "assert",
            "(given discovered-api-deprecated)",
            &path,
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    // Verify it's in status
    hence()
        .args(["plan", "status", &path])
        .assert()
        .success()
        .stdout(predicate::str::contains("discovered-api-deprecated"));
}

// ── Process mining ───────────────────────────────────────

#[test]
fn extract_log_json() {
    hence()
        .args(["learn", "extract-log", "port.spl", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"cases\""));
}

#[test]
fn extract_log_summary() {
    hence()
        .args(["learn", "extract-log", "port.spl", "--format", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Event Log Summary"));
}

#[test]
fn learn_summary() {
    hence()
        .args(["learn", "rules", "port.spl", "--format", "summary"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Mining Results"));
}

#[test]
fn learn_json() {
    hence()
        .args(["learn", "rules", "port.spl", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"rules\""));
}

// ── Error handling ───────────────────────────────────────

#[test]
fn missing_file_reports_error() {
    hence()
        .args(["plan", "status", "nonexistent.spl"])
        .assert()
        .failure();
}

#[test]
fn invalid_format_reports_error() {
    hence()
        .args(["learn", "extract-log", "port.spl", "--format", "invalid"])
        .assert()
        .failure();
}

// ── Superiority / defeat ─────────────────────────────────

#[test]
fn superiority_overrides_assignment() {
    // In basic-tasks.spl, reviewer is preferred over coder for auth
    hence()
        .args([
            "task",
            "next",
            &fixture("basic-tasks.spl"),
            "--agent",
            "reviewer",
        ])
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
        .args(["plan", "validate", &path])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Invalid"));
}

#[test]
fn validate_missing_file_exits_nonzero() {
    hence()
        .args(["plan", "validate", "nonexistent-file-12345.spl"])
        .assert()
        .failure();
}

// BUG-003: --tree/--dag with --json should error
#[test]
fn board_tree_json_errors() {
    hence()
        .args([
            "plan",
            "board",
            &fixture("basic-tasks.spl"),
            "--tree",
            "--json",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("incompatible with --json"));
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
        .args(["task", "claim", "crud", &path, "--agent", "coder"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not ready"));
}

#[test]
fn claim_non_ready_task_force_succeeds() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args([
            "task", "claim", "crud", &path, "--agent", "coder", "--force",
        ])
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
        .args(["task", "claim", "models", &path, "--agent", "coder"])
        .assert()
        .success();
    hence()
        .args(["task", "complete", "models", &path, "--agent", "coder"])
        .assert()
        .success();

    // Now try to unclaim it — should fail
    hence()
        .args(["task", "unclaim", "models", &path, "--agent", "coder"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already completed"));
}

// UX-001: block should reject completed tasks
#[test]
fn block_completed_task_fails() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .args(["task", "claim", "models", &path, "--agent", "coder"])
        .assert()
        .success();
    hence()
        .args(["task", "complete", "models", &path, "--agent", "coder"])
        .assert()
        .success();

    hence()
        .args([
            "task",
            "block",
            "models",
            "test-reason",
            &path,
            "--agent",
            "coder",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already completed"));
}

// REQ-007.4: mutations without --agent fall back to Ed25519 identity
#[test]
fn mutation_without_agent_uses_identity() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .env_remove("HENCE_AGENT")
        .args(["task", "complete", "models", &path])
        .assert()
        .success()
        .stderr(predicate::str::contains("agent:ed25519:"));
}

// ── Plugin integration tests ─────────────────────────────

use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Create an executable script in a directory.
#[cfg(unix)]
fn create_script(dir: &Path, name: &str, content: &str) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(content.as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Create a ready plan with N independent tasks, all ready for claiming.
fn create_ready_plan(path: &Path, tasks: &[&str]) {
    let mut plan = String::from(
        r#"(meta plan
  (id "TEST-PLUGIN")
  (title "Plugin Test")
  (version "1.0.0")
  (status "active")
  (created "2026-02-18")
  (author "agent:tester"))

(given agent-coder-available)
"#,
    );
    for t in tasks {
        plan.push_str(&format!("\n(given task-{t})"));
        plan.push_str(&format!("\n(given no-deps-{t})"));
        plan.push_str(&format!(
            "\n(normally r-{t} (and task-{t} no-deps-{t}) ready-{t})"
        ));
        plan.push_str(&format!(
            "\n(normally assign-{t} (and ready-{t} agent-coder-available) assign-to-{t}-coder)"
        ));
    }
    plan.push('\n');
    std::fs::write(path, plan).unwrap();
}

// ── Hooks ────────────────────────────────────────────────

#[cfg(unix)]
#[test]
fn hook_post_claim_executes() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-claim",
        &format!(
            "#!/bin/sh\necho \"$HENCE_EVENT $HENCE_TASK $HENCE_AGENT\" > {}\n",
            marker.display()
        ),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["alpha"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "alpha",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("claim"),
        "expected 'claim' in marker: {content}"
    );
    assert!(
        content.contains("alpha"),
        "expected 'alpha' in marker: {content}"
    );
    assert!(
        content.contains("coder"),
        "expected 'coder' in marker: {content}"
    );
}

#[cfg(unix)]
#[test]
fn hook_post_complete_executes() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-complete",
        &format!("#!/bin/sh\necho \"$HENCE_EVENT\" > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["beta", "gamma"]);

    // Claim then complete
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "beta",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "complete",
            "beta",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("complete"),
        "expected 'complete' in marker: {content}"
    );
}

#[cfg(unix)]
#[test]
fn hook_post_block_executes() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-block",
        &format!("#!/bin/sh\necho \"$HENCE_EVENT\" > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["delta"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "block",
            "delta",
            "some-reason",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("block"),
        "expected 'block' in marker: {content}"
    );
}

#[cfg(unix)]
#[test]
fn hook_post_unblock_executes() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-unblock",
        &format!("#!/bin/sh\necho \"$HENCE_EVENT\" > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["epsilon"]);

    // Block then unblock
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "block",
            "epsilon",
            "reason",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "unblock",
            "epsilon",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("unblock"),
        "expected 'unblock' in marker: {content}"
    );
}

#[cfg(unix)]
#[test]
fn hook_post_assert_executes() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-assert",
        &format!("#!/bin/sh\necho \"$HENCE_EVENT\" > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["zeta"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "assert",
            "(given custom-fact)",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("assert"),
        "expected 'assert' in marker: {content}"
    );
}

#[cfg(unix)]
#[test]
fn hook_failure_does_not_affect_exit_code() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    create_script(&hooks_dir, "post-claim", "#!/bin/sh\nexit 1\n");

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["eta"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "eta",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("Warning"));
}

#[cfg(unix)]
#[test]
fn hook_disabled_via_config() {
    let tmp = TempDir::new().unwrap();

    // Create hook
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();
    let marker = tmp.path().join("marker.txt");
    create_script(
        &hooks_dir,
        "post-claim",
        &format!("#!/bin/sh\necho FIRED > {}\n", marker.display()),
    );

    // Create config that disables it
    let config_dir = tmp.path().join(".hence");
    std::fs::write(
        config_dir.join("config.toml"),
        "[hooks]\npost_claim = false\n",
    )
    .unwrap();

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["theta"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "theta",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    assert!(
        !marker.exists(),
        "hook should not fire when disabled via config"
    );
}

#[cfg(unix)]
#[test]
fn hook_timeout_produces_warning() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    create_script(&hooks_dir, "post-claim", "#!/bin/sh\nsleep 30\n");

    // Config with 1-second timeout
    let config_dir = tmp.path().join(".hence");
    std::fs::write(
        config_dir.join("config.toml"),
        "[settings]\nhook_timeout = 1\n",
    )
    .unwrap();

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["iota"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "iota",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .success()
        .stderr(predicate::str::contains("timed out"));
}

// ── Post-plan-complete ───────────────────────────────────

#[cfg(unix)]
#[test]
fn post_plan_complete_fires_when_all_done() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("plan-done.txt");
    create_script(
        &hooks_dir,
        "post-plan-complete",
        &format!("#!/bin/sh\necho DONE > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["one", "two"]);

    // Claim and complete both tasks
    for t in &["one", "two"] {
        hence()
            .current_dir(tmp.path())
            .args([
                "task",
                "claim",
                t,
                plan.to_str().unwrap(),
                "--agent",
                "coder",
            ])
            .assert()
            .success();
        hence()
            .current_dir(tmp.path())
            .args([
                "task",
                "complete",
                t,
                plan.to_str().unwrap(),
                "--agent",
                "coder",
            ])
            .assert()
            .success();
    }

    assert!(marker.exists(), "post-plan-complete marker should exist");
    let content = std::fs::read_to_string(&marker).unwrap();
    assert!(content.contains("DONE"));
}

#[cfg(unix)]
#[test]
fn post_plan_complete_not_on_partial() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("plan-done.txt");
    create_script(
        &hooks_dir,
        "post-plan-complete",
        &format!("#!/bin/sh\necho DONE > {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["aaa", "bbb"]);

    // Complete only one task
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "aaa",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "complete",
            "aaa",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    assert!(
        !marker.exists(),
        "post-plan-complete should NOT fire when tasks remain"
    );
}

#[cfg(unix)]
#[test]
fn post_plan_complete_fires_after_post_complete() {
    let tmp = TempDir::new().unwrap();
    let hooks_dir = tmp.path().join(".hence").join("hooks");
    std::fs::create_dir_all(&hooks_dir).unwrap();

    let marker = tmp.path().join("order.txt");
    // post-complete writes "1", post-plan-complete appends "2"
    create_script(
        &hooks_dir,
        "post-complete",
        &format!("#!/bin/sh\nprintf '1' >> {}\n", marker.display()),
    );
    create_script(
        &hooks_dir,
        "post-plan-complete",
        &format!("#!/bin/sh\nprintf '2' >> {}\n", marker.display()),
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["solo"]);

    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "claim",
            "solo",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "task",
            "complete",
            "solo",
            plan.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    assert_eq!(
        content, "12",
        "post-complete should run before post-plan-complete"
    );
}

// ── Validators ───────────────────────────────────────────

#[cfg(unix)]
#[test]
fn validator_diagnostics_in_output() {
    let tmp = TempDir::new().unwrap();
    let val_dir = tmp.path().join(".hence").join("validators");
    std::fs::create_dir_all(&val_dir).unwrap();

    create_script(
        &val_dir,
        "check-test",
        "#!/bin/sh\necho '[{\"level\":\"warning\",\"message\":\"test warning\"}]'\n",
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["val"]);

    hence()
        .current_dir(tmp.path())
        .args(["plan", "validate", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("[check-test]"))
        .stdout(predicate::str::contains("test warning"));
}

#[cfg(unix)]
#[test]
fn validator_empty_stdout_ok() {
    let tmp = TempDir::new().unwrap();
    let val_dir = tmp.path().join(".hence").join("validators");
    std::fs::create_dir_all(&val_dir).unwrap();

    create_script(&val_dir, "empty-val", "#!/bin/sh\n");

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["v2"]);

    hence()
        .current_dir(tmp.path())
        .args(["plan", "validate", plan.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[cfg(unix)]
#[test]
fn validator_malformed_json_warning() {
    let tmp = TempDir::new().unwrap();
    let val_dir = tmp.path().join(".hence").join("validators");
    std::fs::create_dir_all(&val_dir).unwrap();

    create_script(&val_dir, "bad-json", "#!/bin/sh\necho 'NOT JSON'\n");

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["v3"]);

    hence()
        .current_dir(tmp.path())
        .args(["plan", "validate", plan.to_str().unwrap()])
        .assert()
        .success()
        .stderr(predicate::str::contains("invalid JSON"));
}

#[cfg(unix)]
#[test]
fn validator_strict_promotes_warnings() {
    let tmp = TempDir::new().unwrap();
    let val_dir = tmp.path().join(".hence").join("validators");
    std::fs::create_dir_all(&val_dir).unwrap();

    create_script(
        &val_dir,
        "strict-check",
        "#!/bin/sh\necho '[{\"level\":\"warning\",\"message\":\"strict test\"}]'\n",
    );

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["v4"]);

    hence()
        .current_dir(tmp.path())
        .args(["plan", "validate", plan.to_str().unwrap(), "--strict"])
        .assert()
        .failure();
}

// ── External commands ────────────────────────────────────

#[cfg(unix)]
#[test]
fn external_command_runs() {
    let tmp = TempDir::new().unwrap();
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();

    create_script(&bin_dir, "hence-mytest", "#!/bin/sh\necho PLUGIN_OK\n");

    let orig_path = std::env::var("PATH").unwrap_or_default();
    hence()
        .env("PATH", format!("{}:{}", bin_dir.display(), orig_path))
        .args(["mytest"])
        .assert()
        .success()
        .stdout(predicate::str::contains("PLUGIN_OK"));
}

#[cfg(unix)]
#[test]
fn external_command_passes_args() {
    let tmp = TempDir::new().unwrap();
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();

    create_script(&bin_dir, "hence-echoargs", "#!/bin/sh\necho \"$@\"\n");

    let orig_path = std::env::var("PATH").unwrap_or_default();
    hence()
        .env("PATH", format!("{}:{}", bin_dir.display(), orig_path))
        .args(["echoargs", "hello", "world"])
        .assert()
        .success()
        .stdout(predicate::str::contains("hello world"));
}

#[cfg(unix)]
#[test]
fn external_command_propagates_exit_code() {
    let tmp = TempDir::new().unwrap();
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();

    create_script(&bin_dir, "hence-fail7", "#!/bin/sh\nexit 7\n");

    let orig_path = std::env::var("PATH").unwrap_or_default();
    hence()
        .env("PATH", format!("{}:{}", bin_dir.display(), orig_path))
        .args(["fail7"])
        .assert()
        .failure()
        .code(7);
}

// ── Board formatters ─────────────────────────────────────

#[test]
fn board_format_unknown_shows_error() {
    hence()
        .args([
            "plan",
            "board",
            &fixture("basic-tasks.spl"),
            "--format",
            "fancyhtml",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Unknown board format"))
        .stderr(predicate::str::contains("json, kanban, tree, dag"));
}

#[cfg(unix)]
#[test]
fn board_format_plugin_receives_json() {
    let tmp = TempDir::new().unwrap();
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();

    let marker = tmp.path().join("board-out.txt");
    create_script(
        &bin_dir,
        "hence-board-myformat",
        &format!("#!/bin/sh\ncat > {}\n", marker.display()),
    );

    let orig_path = std::env::var("PATH").unwrap_or_default();
    hence()
        .env("PATH", format!("{}:{}", bin_dir.display(), orig_path))
        .args([
            "plan",
            "board",
            &fixture("basic-tasks.spl"),
            "--format",
            "myformat",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    // Board JSON should contain task data
    assert!(
        content.contains("ready") || content.contains("tasks"),
        "board formatter should receive JSON: {content}"
    );
}

// ── Review command (TEST-013) ────────────────────────────

/// Helper: set up a fake review agent in a temp directory.
/// Creates .hence/config.toml with a custom provider pointing to a script,
/// and a valid SPL plan file.
#[cfg(unix)]
fn setup_review_env(tmp: &TempDir, script_content: &str) -> PathBuf {
    let config_dir = tmp.path().join(".hence");
    std::fs::create_dir_all(&config_dir).unwrap();

    let script_path = tmp.path().join("fake-reviewer");
    create_script(tmp.path(), "fake-reviewer", script_content);

    let config = format!(
        "[[providers]]\n\
         id = \"fake-reviewer\"\n\
         name = \"Fake Reviewer\"\n\
         cli = \"{}\"\n\
         initial_prompt_flag = \"-p\"\n",
        script_path.display()
    );
    std::fs::write(config_dir.join("config.toml"), config).unwrap();

    let plan = tmp.path().join("plan.spl");
    create_ready_plan(&plan, &["auth", "deploy"]);
    plan
}

// ── TEST-013.1: Review Pipeline ──────────────────────────

#[test]
fn review_no_agent_errors() {
    hence()
        .env_remove("HENCE_AGENT")
        .args(["plan", "review", &fixture("basic-tasks.spl")])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Review requires an agent provider",
        ));
}

#[cfg(unix)]
#[test]
fn review_ready_plan_exit_0() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [], \"summary\": \"Plan looks great\", \"ready\": true}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Ready: yes"))
        .stdout(predicate::str::contains("Plan looks great"));
}

#[cfg(unix)]
#[test]
fn review_not_ready_plan_exit_1() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [{\"severity\": \"error\", \"task\": \"auth\", \"message\": \"Missing dependency on models\"}], \"summary\": \"Plan has issues\", \"ready\": false}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains("Ready: no"))
        .stdout(predicate::str::contains("Missing dependency on models"));
}

#[cfg(unix)]
#[test]
fn review_findings_displayed_by_severity() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        concat!(
            "#!/bin/sh\n",
            "cat <<'EOF'\n",
            "{\"findings\": [",
            "{\"severity\": \"error\", \"task\": \"auth\", \"message\": \"Circular dep\"},",
            "{\"severity\": \"warning\", \"task\": \"deploy\", \"message\": \"Vague objective\"},",
            "{\"severity\": \"info\", \"message\": \"Consider tests\"}",
            "], \"summary\": \"Mixed findings\", \"ready\": false}\n",
            "EOF\n",
        ),
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Errors (1):"))
        .stdout(predicate::str::contains("[auth] Circular dep"))
        .stdout(predicate::str::contains("Warnings (1):"))
        .stdout(predicate::str::contains("[deploy] Vague objective"))
        .stdout(predicate::str::contains("Info (1):"))
        .stdout(predicate::str::contains("Consider tests"));
}

#[cfg(unix)]
#[test]
fn review_plan_not_modified() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [], \"summary\": \"OK\", \"ready\": true}'\n",
    );

    let before = std::fs::read_to_string(&plan).unwrap();

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .success();

    let after = std::fs::read_to_string(&plan).unwrap();
    assert_eq!(before, after, "review must not modify the plan file");
}

#[cfg(unix)]
#[test]
fn review_context_flag() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [], \"summary\": \"Reviewed with context\", \"ready\": true}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
            "--context",
            "Rust + Axum web framework",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Reviewed with context"));
}

#[cfg(unix)]
#[test]
fn review_json_output() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [{\"severity\": \"warning\", \"message\": \"test\"}], \"summary\": \"OK\", \"ready\": true}'\n",
    );

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
            "--json",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["ready"].as_bool().unwrap());
    assert!(json["findings"].is_array());
    assert!(json["summary"].is_string());
}

#[cfg(unix)]
#[test]
fn review_invalid_json_fallback() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho 'This is not JSON at all, just plain text'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains(
            "could not parse agent response as JSON",
        ))
        .stdout(predicate::str::contains("This is not JSON at all"));
}

// ── TEST-013.2: Ambiguity Detection ──────────────────────

#[cfg(unix)]
#[test]
fn review_vague_objectives_flagged() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [{\"severity\": \"warning\", \"task\": \"deploy\", \"message\": \"Vague objective: deploy task has no specific acceptance criteria\"}], \"summary\": \"Ambiguity detected\", \"ready\": false}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Warnings"))
        .stdout(predicate::str::contains("Vague objective"));
}

#[cfg(unix)]
#[test]
fn review_missing_deps_flagged() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [{\"severity\": \"error\", \"task\": \"deploy\", \"message\": \"Missing dependency: deploy should depend on tests\"}], \"summary\": \"Dependency gap found\", \"ready\": false}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Errors"))
        .stdout(predicate::str::contains("Missing dependency"));
}

#[cfg(unix)]
#[test]
fn review_undeclared_external_deps_flagged() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [{\"severity\": \"warning\", \"message\": \"Undeclared external dependency: PostgreSQL database assumed but not declared\"}], \"summary\": \"External deps missing\", \"ready\": false}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Warnings"))
        .stdout(predicate::str::contains("Undeclared external dependency"));
}

#[cfg(unix)]
#[test]
fn review_good_plan_positive_assessment() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [], \"summary\": \"Well-structured plan with clear objectives and complete dependencies\", \"ready\": true}'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Ready: yes"))
        .stdout(predicate::str::contains("0 errors, 0 warnings, 0 info"));
}

// ── TEST-013.3: Error Recovery ───────────────────────────

#[cfg(unix)]
#[test]
fn review_non_json_displayed_with_warning() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho 'Agent could not process the plan due to an internal error'\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("could not parse"))
        .stdout(predicate::str::contains("Agent could not process"));
}

#[cfg(unix)]
#[test]
fn review_empty_output_error() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(&tmp, "#!/bin/sh\nexit 0\n");

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("agent returned empty output"));
}

#[cfg(unix)]
#[test]
fn review_agent_nonzero_exit_warning() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho '{\"findings\": [], \"summary\": \"OK\", \"ready\": true}'\nexit 2\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .success() // ready:true → exit 0 despite agent exit code
        .stderr(predicate::str::contains(
            "Warning: agent exited with code 2",
        ));
}

#[cfg(unix)]
#[test]
fn review_agent_failure_stderr_warning() {
    let tmp = TempDir::new().unwrap();
    let plan = setup_review_env(
        &tmp,
        "#!/bin/sh\necho 'Error: API key expired' >&2\nexit 1\n",
    );

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "review",
            plan.to_str().unwrap(),
            "--agent",
            "fake-reviewer",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Warning: agent exited with code 1",
        ))
        .stderr(predicate::str::contains("agent returned empty output"));
}

// ── Translate command (TEST-012) ─────────────────────────

/// Helper: set up a fake translate agent in a temp directory.
/// Creates .hence/config.toml with a custom provider pointing to a script,
/// and a markdown specification file.
#[cfg(unix)]
fn setup_translate_env(
    tmp: &TempDir,
    script_content: &str,
    spec_content: &str,
) -> (PathBuf, PathBuf) {
    let config_dir = tmp.path().join(".hence");
    std::fs::create_dir_all(&config_dir).unwrap();

    let script_path = tmp.path().join("fake-translator");
    create_script(tmp.path(), "fake-translator", script_content);

    let config = format!(
        "[[providers]]\n\
         id = \"fake-translator\"\n\
         name = \"Fake Translator\"\n\
         cli = \"{}\"\n\
         initial_prompt_flag = \"-p\"\n",
        script_path.display()
    );
    std::fs::write(config_dir.join("config.toml"), config).unwrap();

    let spec = tmp.path().join("spec.md");
    std::fs::write(&spec, spec_content).unwrap();

    (spec, tmp.path().to_path_buf())
}

/// Valid SPL that the fake agent can return — 3 tasks with dependencies.
const VALID_SPL_OUTPUT: &str = r#"```spl
(meta plan
  (id "TRANSLATED-001")
  (title "Test Translation")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:translator"))

(given agent-coder-available)

(given task-setup)
(given task-implement)
(given task-test)

(given no-deps-setup)

(normally r-ready-setup (and task-setup no-deps-setup) ready-setup)
(normally r-ready-implement (and task-implement completed-setup) ready-implement)
(normally r-ready-test (and task-test completed-implement) ready-test)

(normally assign-setup (and ready-setup agent-coder-available) assign-to-setup-coder)
(normally assign-implement (and ready-implement agent-coder-available) assign-to-implement-coder)
(normally assign-test (and ready-test agent-coder-available) assign-to-test-coder)
```
"#;

// ── TEST-012.1: Translation Pipeline ─────────────────────

#[cfg(unix)]
#[test]
fn translate_structured_list_produces_valid_spl() {
    let tmp = TempDir::new().unwrap();
    let spec = "# Task List\n\n\
                 1. Setup project scaffolding\n\
                 2. Implement core features (depends on: setup)\n\
                 3. Write tests (depends on: implement)\n";
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, spec);

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "translate should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Validation: SPL parses, has tasks, has ready task
    assert!(
        stdout.contains("(given task-setup)"),
        "output should contain task facts"
    );
    assert!(
        stdout.contains("ready-setup"),
        "output should contain readiness rules"
    );
    assert!(
        stdout.contains("(meta plan"),
        "output should contain plan metadata"
    );
}

#[cfg(unix)]
#[test]
fn translate_prose_produces_valid_spl() {
    let tmp = TempDir::new().unwrap();
    let spec = "# Authentication Service\n\n\
                 Build a JWT-based authentication service. First set up the database models, \
                 then implement the login and registration endpoints, and finally write \
                 integration tests that verify the full auth flow.\n";
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, spec);

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "translate prose should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("(given task-"),
        "output should contain task facts"
    );
    assert!(stdout.contains("normally"), "output should contain rules");
}

#[cfg(unix)]
#[test]
fn translate_mixed_spec_produces_valid_spl() {
    let tmp = TempDir::new().unwrap();
    let spec = "# Payment Integration\n\n\
                 We need to integrate Stripe for payment processing.\n\n\
                 ## Tasks\n\
                 1. Set up Stripe SDK\n\
                 2. Create payment models\n\
                 3. Implement checkout flow (depends on: 1, 2)\n\n\
                 ## Notes\n\
                 Use the test API keys during development.\n";
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, spec);

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "translate mixed spec should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("(given task-"),
        "output should contain task facts"
    );
}

// ── TEST-012.2: Output Handling ──────────────────────────

#[cfg(unix)]
#[test]
fn translate_no_output_flag_prints_stdout() {
    let tmp = TempDir::new().unwrap();
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Without -o, SPL should go to stdout
    assert!(
        stdout.contains("(meta plan"),
        "SPL should be printed to stdout"
    );
    assert!(
        stdout.contains("(given task-setup)"),
        "SPL should contain task facts on stdout"
    );
}

#[cfg(unix)]
#[test]
fn translate_output_flag_writes_file() {
    let tmp = TempDir::new().unwrap();
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");
    let output_path = tmp.path().join("output.spl");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
            "-o",
            output_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert!(
        result.status.success(),
        "translate with -o should succeed; stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    // stdout should NOT contain SPL when -o is used
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        !stdout.contains("(meta plan"),
        "SPL should not go to stdout when -o is used"
    );
    // File should contain the SPL
    let file_content = std::fs::read_to_string(&output_path).unwrap();
    assert!(
        file_content.contains("(meta plan"),
        "output file should contain plan metadata"
    );
    assert!(
        file_content.contains("(given task-setup)"),
        "output file should contain task facts"
    );
    // stderr should mention the output file
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("output.spl"),
        "stderr should mention output file path"
    );
}

#[cfg(unix)]
#[test]
fn translate_context_flag_appended_to_prompt() {
    let tmp = TempDir::new().unwrap();
    // Script that captures the prompt argument and echoes valid SPL
    let script = format!(
        "#!/bin/sh\n\
         # Write the prompt to a file so we can inspect it\n\
         echo \"$2\" > {}/captured-prompt.txt\n\
         cat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n",
        tmp.path().display()
    );
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let output = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
            "--context",
            "Use Rust and the Axum framework",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "translate with --context should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Verify the prompt contained the context
    let captured = std::fs::read_to_string(tmp.path().join("captured-prompt.txt")).unwrap();
    assert!(
        captured.contains("Additional Context"),
        "prompt should include Additional Context section"
    );
    assert!(
        captured.contains("Use Rust and the Axum framework"),
        "prompt should include the --context text"
    );
}

// ── TEST-012.2: Validation (SPL structure checks) ────────

#[cfg(unix)]
#[test]
fn translate_output_parses_as_valid_spl() {
    let tmp = TempDir::new().unwrap();
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");
    let output_path = tmp.path().join("plan.spl");

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
            "-o",
            output_path.to_str().unwrap(),
        ])
        .assert()
        .success();

    // The output file should be parseable by `hence validate`
    hence()
        .args(["plan", "validate", output_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[cfg(unix)]
#[test]
fn translate_output_has_tasks_and_ready() {
    let tmp = TempDir::new().unwrap();
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");
    let output_path = tmp.path().join("plan.spl");

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
            "-o",
            output_path.to_str().unwrap(),
        ])
        .assert()
        .success();

    // Verify >= 1 task via board command
    hence()
        .args(["plan", "board", output_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("READY"));

    // Verify >= 1 ready task via status command
    hence()
        .args(["plan", "status", output_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("ready-setup"));
}

#[cfg(unix)]
#[test]
fn translate_output_deps_resolve_no_cycles() {
    let tmp = TempDir::new().unwrap();
    let script = format!("#!/bin/sh\ncat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n");
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");
    let output_path = tmp.path().join("plan.spl");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
            "-o",
            output_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert!(result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    // No cycle errors or unresolved dep errors in stderr
    assert!(
        !stderr.contains("Circular dependency"),
        "should have no cycles"
    );
    assert!(!stderr.contains("ERROR"), "should have no errors");
}

// ── TEST-012.3: Error Recovery ───────────────────────────

#[cfg(unix)]
#[test]
fn translate_retries_on_invalid_spl_extraction() {
    let tmp = TempDir::new().unwrap();
    // Script that returns invalid output first, then valid SPL on second call.
    // Uses a state file to track invocations.
    let state_file = tmp.path().join("invocation-count");
    let script = format!(
        "#!/bin/sh\n\
         STATE={state}\n\
         if [ ! -f \"$STATE\" ]; then\n\
           echo 1 > \"$STATE\"\n\
           echo 'I cannot help you with that. Here is some prose instead.'\n\
         else\n\
           COUNT=$(cat \"$STATE\")\n\
           echo $((COUNT + 1)) > \"$STATE\"\n\
           cat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n\
         fi\n",
        state = state_file.display()
    );
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        result.status.success(),
        "should succeed after retry; stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("Retry"), "stderr should mention retry");
    assert!(
        stderr.contains("Self-correction succeeded"),
        "should report self-correction success"
    );
}

#[cfg(unix)]
#[test]
fn translate_retries_on_parse_error() {
    let tmp = TempDir::new().unwrap();
    // Script that returns unparseable SPL first, then valid SPL on second call.
    let state_file = tmp.path().join("invocation-count");
    let script = format!(
        "#!/bin/sh\n\
         STATE={state}\n\
         if [ ! -f \"$STATE\" ]; then\n\
           echo 1 > \"$STATE\"\n\
           printf '```spl\\n(given task-auth\\n```\\n'\n\
         else\n\
           COUNT=$(cat \"$STATE\")\n\
           echo $((COUNT + 1)) > \"$STATE\"\n\
           cat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n\
         fi\n",
        state = state_file.display()
    );
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        result.status.success(),
        "should succeed after retry on parse error; stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("Retry"), "stderr should mention retry");
}

#[cfg(unix)]
#[test]
fn translate_retries_on_sanity_failure() {
    let tmp = TempDir::new().unwrap();
    // First attempt: valid SPL but no tasks (fails sanity). Second attempt: valid SPL.
    let state_file = tmp.path().join("invocation-count");
    let no_tasks_spl = r#"```spl
(given bird)
(normally r1 bird flies)
```"#;
    let script = format!(
        "#!/bin/sh\n\
         STATE={state}\n\
         if [ ! -f \"$STATE\" ]; then\n\
           echo 1 > \"$STATE\"\n\
           cat <<'ENDNOSPL'\n{no_tasks_spl}\nENDNOSPL\n\
         else\n\
           COUNT=$(cat \"$STATE\")\n\
           echo $((COUNT + 1)) > \"$STATE\"\n\
           cat <<'ENDOFSPL'\n{VALID_SPL_OUTPUT}\nENDOFSPL\n\
         fi\n",
        state = state_file.display()
    );
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        result.status.success(),
        "should succeed after retry on sanity failure; stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("no tasks"),
        "stderr should report sanity error about missing tasks"
    );
    assert!(stderr.contains("Retry"), "stderr should mention retry");
}

#[cfg(unix)]
#[test]
fn translate_max_three_invocations_then_fails() {
    let tmp = TempDir::new().unwrap();
    // Script that always returns invalid output (prose, never SPL).
    let state_file = tmp.path().join("invocation-count");
    let script = format!(
        "#!/bin/sh\n\
         STATE={state}\n\
         if [ ! -f \"$STATE\" ]; then\n\
           echo 1 > \"$STATE\"\n\
         else\n\
           COUNT=$(cat \"$STATE\")\n\
           echo $((COUNT + 1)) > \"$STATE\"\n\
         fi\n\
         echo 'Sorry, I cannot produce SPL. Here is some random text.'\n",
        state = state_file.display()
    );
    let (spec_path, _) = setup_translate_env(&tmp, &script, "# Plan\n\nDo things.\n");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(
        !result.status.success(),
        "should fail after exhausting all attempts"
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("All 3 translation attempts failed"),
        "stderr should report all attempts exhausted"
    );
    // Verify exactly 3 invocations occurred
    let count: i32 = std::fs::read_to_string(&state_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(count, 3, "should invoke agent exactly 3 times");
}

#[cfg(unix)]
#[test]
fn translate_error_messages_are_clear() {
    let tmp = TempDir::new().unwrap();
    // Script that always returns prose (extraction failure).
    let script = "#!/bin/sh\necho 'I do not understand what SPL is. Here is some text instead.'\n";
    let (spec_path, _) = setup_translate_env(&tmp, script, "# Plan\n\nDo things.\n");

    let result = hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .output()
        .unwrap();

    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    // Should clearly describe what went wrong
    assert!(
        stderr.contains("Could not extract SPL"),
        "error should mention SPL extraction failure"
    );
    assert!(
        stderr.contains("```spl"),
        "error should mention expected format"
    );
}

// ── Translate edge cases ─────────────────────────────────

#[test]
fn translate_no_agent_errors() {
    hence()
        .env_remove("HENCE_AGENT")
        .args(["plan", "translate", "spec.md"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Translate requires an agent provider",
        ));
}

#[cfg(unix)]
#[test]
fn translate_missing_spec_errors() {
    let tmp = TempDir::new().unwrap();
    let config_dir = tmp.path().join(".hence");
    std::fs::create_dir_all(&config_dir).unwrap();
    let script_path = tmp.path().join("fake-translator");
    create_script(tmp.path(), "fake-translator", "#!/bin/sh\necho ok\n");
    let config = format!(
        "[[providers]]\n\
         id = \"fake-translator\"\n\
         name = \"Fake Translator\"\n\
         cli = \"{}\"\n\
         initial_prompt_flag = \"-p\"\n",
        script_path.display()
    );
    std::fs::write(config_dir.join("config.toml"), config).unwrap();

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            "nonexistent-spec.md",
            "--agent",
            "fake-translator",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not found"));
}

#[cfg(unix)]
#[test]
fn translate_empty_agent_output_errors() {
    let tmp = TempDir::new().unwrap();
    let (spec_path, _) = setup_translate_env(&tmp, "#!/bin/sh\nexit 0\n", "# Plan\n\nDo things.\n");

    hence()
        .current_dir(tmp.path())
        .args([
            "plan",
            "translate",
            spec_path.to_str().unwrap(),
            "--agent",
            "fake-translator",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("empty output"));
}

// ── SPEC-011: Ask Convention Validation (TEST-001) ────────

#[test]
fn validate_ask_convention_valid() {
    // TEST-001.1: Valid declaration parses without errors
    hence()
        .args(["plan", "validate", &fixture("ask-convention-valid.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Valid"));
}

#[test]
fn validate_ask_convention_valid_json() {
    // TEST-001.1: Valid declaration in JSON mode
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-valid.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"valid\": true"));
}

#[test]
fn validate_ask_convention_missing_provides() {
    // TEST-001.2: Missing (provides) rejected
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-missing-provides.spl"),
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("ask-x missing (provides) block"));
}

#[test]
fn validate_ask_convention_missing_provides_json() {
    // TEST-001.2: Missing (provides) in JSON mode
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-missing-provides.spl"),
            "--json",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("ask-convention-error"))
        .stdout(predicate::str::contains("missing (provides) block"));
}

#[test]
fn validate_ask_convention_missing_rule() {
    // TEST-001.3: Missing rule warned
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-missing-rule.spl"),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("has no rule deriving"));
}

#[test]
fn validate_ask_convention_orphaned_task() {
    // TEST-001.4: Orphaned for-task
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-orphaned-task.spl"),
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("references unknown task"));
}

#[test]
fn validate_ask_convention_orphaned_task_json() {
    // TEST-001.4: Orphaned for-task in JSON mode
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-orphaned-task.spl"),
            "--json",
        ])
        .assert()
        .failure()
        .stdout(predicate::str::contains("ask-convention-error"))
        .stdout(predicate::str::contains(
            "references unknown task 'task-nonexistent'",
        ));
}

#[test]
fn validate_ask_convention_no_false_positive_undefined() {
    // Answer facts (db-host, db-port) used in r-answered rule bodies should
    // NOT trigger "undefined literal" warnings since they are runtime-asserted.
    hence()
        .args([
            "plan",
            "validate",
            &fixture("ask-convention-valid.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"warnings\": 0"));
}

// ── Pending question derivation (TEST-002 / TEST-008) ────

#[test]
fn pending_question_derived_when_facts_absent() {
    // TEST-002.1: pending-question-db-host derived when answer facts absent
    hence()
        .args(["plan", "status", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d pending-question-db-host"));
}

#[test]
fn pending_question_not_derived_when_facts_present() {
    // TEST-002.2: pending-question-db-host NOT derived when all facts present.
    // The negation ~pending-question-db-host IS derived (r-close defeats r-need),
    // so check for the positive form "+d pending-question-db-host" being absent.
    hence()
        .args(["plan", "status", &fixture("ask-pending-answered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d pending-question-db-host").not())
        .stdout(predicate::str::contains("+d ~pending-question-db-host"));
}

#[test]
fn pending_question_appears_in_status_section() {
    // TEST-002.3: pending questions shown in dedicated section
    hence()
        .args(["plan", "status", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Pending questions:"))
        .stdout(predicate::str::contains("db-host"));
}

#[test]
fn pending_question_status_json_includes_pending_questions() {
    // pending_questions array present in JSON output
    hence()
        .args([
            "plan",
            "status",
            &fixture("ask-pending-unanswered.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pending_questions\""))
        .stdout(predicate::str::contains("\"label\": \"db-host\""))
        .stdout(predicate::str::contains("\"for_task\": \"deploy\""));
}

#[test]
fn pending_question_status_json_empty_when_answered() {
    // pending_questions array empty when all facts present
    hence()
        .args([
            "plan",
            "status",
            &fixture("ask-pending-answered.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"pending_questions\": []"));
}

#[test]
fn pending_question_partial_answer_keeps_question_open() {
    // TEST-008.2: partial answer — only db-host asserted, db-port still absent.
    // The r-need-db-port rule still fires, so pending-question-db-host remains.
    hence()
        .args(["plan", "status", &fixture("ask-pending-partial.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("+d pending-question-db-host"));
}

#[test]
fn pending_question_closed_by_full_answer() {
    // TEST-008.1: all answer facts close the question via superiority.
    // Both db-host and db-port asserted → r-close defeats r-need →
    // pending-question-db-host is NOT derived (its complement is).
    hence()
        .args(["plan", "status", &fixture("ask-pending-answered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("Pending questions:").not())
        .stdout(predicate::str::contains("+d pending-question-db-host").not());
}

// ── Waiting-for-human derivation ─────────────────────────────────────

#[test]
fn waiting_for_human_shown_in_status_when_pending_question() {
    // When a pending-question has for-task, the supervision summary should
    // show "waiting for human" for that task.
    hence()
        .args(["plan", "status", &fixture("ask-pending-unanswered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("waiting for human"));
}

#[test]
fn waiting_for_human_not_shown_when_answered() {
    // When all questions are answered, "waiting for human" should not appear.
    hence()
        .args(["plan", "status", &fixture("ask-pending-answered.spl")])
        .assert()
        .success()
        .stdout(predicate::str::contains("waiting for human").not());
}

#[test]
fn waiting_for_human_json_flag_when_pending() {
    // JSON output should include waiting_for_human: true in supervision.
    hence()
        .args([
            "plan",
            "status",
            &fixture("ask-pending-unanswered.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"waiting_for_human\": true"));
}

#[test]
fn waiting_for_human_json_absent_when_answered() {
    // JSON output should NOT include waiting_for_human when questions answered.
    hence()
        .args([
            "plan",
            "status",
            &fixture("ask-pending-answered.spl"),
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("waiting_for_human").not());
}
