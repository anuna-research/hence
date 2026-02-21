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
    hence()
        .args(["whoami"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ed25519:"))
        .stdout(predicate::str::contains("PeerId:"));
}

#[test]
fn whoami_json_output() {
    hence()
        .args(["whoami", "--json"])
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

// BUG-003: --tree/--dag with --json should error
#[test]
fn board_tree_json_errors() {
    hence()
        .args(["board", &fixture("basic-tasks.spl"), "--tree", "--json"])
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

// REQ-007.4: mutations without --agent fall back to Ed25519 identity
#[test]
fn mutation_without_agent_uses_identity() {
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();

    hence()
        .env_remove("HENCE_AGENT")
        .args(["complete", &path, "models"])
        .assert()
        .success()
        .stdout(predicate::str::contains("agent:ed25519:"));
}

// ── Plugin integration tests ─────────────────────────────

use std::path::Path;
use tempfile::TempDir;

/// Create an executable script in a directory.
#[cfg(unix)]
fn create_script(dir: &Path, name: &str, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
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
        .args(["claim", plan.to_str().unwrap(), "alpha", "--agent", "coder"])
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
        .args(["claim", plan.to_str().unwrap(), "beta", "--agent", "coder"])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "complete",
            plan.to_str().unwrap(),
            "beta",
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
            "block",
            plan.to_str().unwrap(),
            "delta",
            "some-reason",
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
            "block",
            plan.to_str().unwrap(),
            "epsilon",
            "reason",
            "--agent",
            "coder",
        ])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "unblock",
            plan.to_str().unwrap(),
            "epsilon",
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
            "assert",
            plan.to_str().unwrap(),
            "(given custom-fact)",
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
        .args(["claim", plan.to_str().unwrap(), "eta", "--agent", "coder"])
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
        .args(["claim", plan.to_str().unwrap(), "theta", "--agent", "coder"])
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
        .args(["claim", plan.to_str().unwrap(), "iota", "--agent", "coder"])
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
            .args(["claim", plan.to_str().unwrap(), t, "--agent", "coder"])
            .assert()
            .success();
        hence()
            .current_dir(tmp.path())
            .args(["complete", plan.to_str().unwrap(), t, "--agent", "coder"])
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
        .args(["claim", plan.to_str().unwrap(), "aaa", "--agent", "coder"])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "complete",
            plan.to_str().unwrap(),
            "aaa",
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
        .args(["claim", plan.to_str().unwrap(), "solo", "--agent", "coder"])
        .assert()
        .success();
    hence()
        .current_dir(tmp.path())
        .args([
            "complete",
            plan.to_str().unwrap(),
            "solo",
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
        .args(["validate", plan.to_str().unwrap()])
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
        .args(["validate", plan.to_str().unwrap()])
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
        .args(["validate", plan.to_str().unwrap()])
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
        .args(["validate", plan.to_str().unwrap(), "--strict"])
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
        .args(["board", &fixture("basic-tasks.spl"), "--format", "myformat"])
        .assert()
        .success();

    let content = std::fs::read_to_string(&marker).unwrap();
    // Board JSON should contain task data
    assert!(
        content.contains("ready") || content.contains("tasks"),
        "board formatter should receive JSON: {content}"
    );
}
