// SPDX-License-Identifier: AGPL-3.0-or-later

//! Phase 1 integration tests.
//!
//! TEST-007.8:  Equivalence with local SPL file
//! TEST-007.11: hence cp local-to-P2P round-trip

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use std::path::Path;
use tempfile::TempDir;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

/// Build a `hence` command with HOME set to a temp dir for P2P isolation.
fn hence_with_home(home: &Path) -> Command {
    let mut cmd = hence();
    cmd.env("HOME", home.to_str().unwrap());
    cmd
}

/// Standard test plan SPL text with tasks, dependencies, and assignments.
const TEST_PLAN: &str = r#"(meta plan
  (id "TEST-P1")
  (title "Phase 1 Test Plan")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:tester"))

(given agent-coder-available)
(given agent-reviewer-available)

(given task-auth)
(given task-models)
(given task-crud)

(given no-deps-models)
(given no-deps-auth)

(normally r-models (and task-models no-deps-models) ready-models)
(normally r-auth (and task-auth no-deps-auth) ready-auth)
(normally r-crud completed-models ready-crud)

(normally assign-models (and ready-models agent-coder-available) assign-to-models-coder)
(normally assign-auth (and ready-auth agent-coder-available) assign-to-auth-coder)

(normally assign-auth-reviewer (and ready-auth agent-reviewer-available) assign-to-auth-reviewer)
(prefer assign-auth-reviewer assign-auth)
"#;

// ── TEST-007.8: Equivalence with local SPL file ──────────

/// TEST-007.8: `status` output is identical for local file and P2P plan
/// loaded from the same content.
#[test]
fn equivalence_status_local_vs_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    // Write local plan
    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Get local status output
    let local_output = hence()
        .args(["plan", "status", plan_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(local_output.status.success(), "Local status failed");
    let local_stdout = String::from_utf8_lossy(&local_output.stdout);

    // Create P2P plan from the local file
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_output.status.success(),
        "cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_output.stderr)
    );
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();
    assert!(
        passphrase.split('-').count() == 4,
        "Expected 4-word passphrase, got: {passphrase}"
    );

    // Get P2P status output
    let p2p_output = hence_with_home(home.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    assert!(
        p2p_output.status.success(),
        "P2P status failed: {}",
        String::from_utf8_lossy(&p2p_output.stderr)
    );
    let p2p_stdout = String::from_utf8_lossy(&p2p_output.stdout);

    // Both should contain the same key conclusions
    for keyword in &["ready-models", "ready-auth", "assign-to-auth-reviewer"] {
        assert!(
            local_stdout.contains(keyword),
            "Local status missing '{keyword}': {local_stdout}"
        );
        assert!(
            p2p_stdout.contains(keyword),
            "P2P status missing '{keyword}': {p2p_stdout}"
        );
    }
}

/// TEST-007.8: `next` output is identical for local file and P2P plan.
#[test]
fn equivalence_next_local_vs_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Local next
    let local = hence()
        .args([
            "task",
            "next",
            plan_path.to_str().unwrap(),
            "--agent",
            "coder",
        ])
        .output()
        .unwrap();
    assert!(local.status.success());
    let local_stdout = String::from_utf8_lossy(&local.stdout);

    // Create P2P and get next
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    let p2p = hence_with_home(home.path())
        .args(["task", "next", &passphrase, "--agent", "coder"])
        .output()
        .unwrap();
    assert!(
        p2p.status.success(),
        "P2P next failed: {}",
        String::from_utf8_lossy(&p2p.stderr)
    );
    let p2p_stdout = String::from_utf8_lossy(&p2p.stdout);

    // Both should show models as next action for coder
    assert!(
        local_stdout.contains("models"),
        "Local next missing 'models': {local_stdout}"
    );
    assert!(
        p2p_stdout.contains("models"),
        "P2P next missing 'models': {p2p_stdout}"
    );
}

/// TEST-007.8: `board` output is identical for local file and P2P plan.
#[test]
fn equivalence_board_local_vs_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Local board
    let local = hence()
        .args(["plan", "board", plan_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(local.status.success());
    let local_stdout = String::from_utf8_lossy(&local.stdout);

    // P2P board
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    let p2p = hence_with_home(home.path())
        .args(["plan", "board", &passphrase])
        .output()
        .unwrap();
    assert!(
        p2p.status.success(),
        "P2P board failed: {}",
        String::from_utf8_lossy(&p2p.stderr)
    );
    let p2p_stdout = String::from_utf8_lossy(&p2p.stdout);

    // Both should show READY section
    assert!(
        local_stdout.contains("READY"),
        "Local board missing 'READY': {local_stdout}"
    );
    assert!(
        p2p_stdout.contains("READY"),
        "P2P board missing 'READY': {p2p_stdout}"
    );
}

/// TEST-007.8: `assign` output is identical for local file and P2P plan.
#[test]
fn equivalence_assign_local_vs_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Local assign
    let local = hence()
        .args(["task", "assign", plan_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(local.status.success());
    let local_stdout = String::from_utf8_lossy(&local.stdout);

    // P2P assign
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    let p2p = hence_with_home(home.path())
        .args(["task", "assign", &passphrase])
        .output()
        .unwrap();
    assert!(
        p2p.status.success(),
        "P2P assign failed: {}",
        String::from_utf8_lossy(&p2p.stderr)
    );
    let p2p_stdout = String::from_utf8_lossy(&p2p.stdout);

    // Both should show models assignment
    assert!(
        local_stdout.contains("models"),
        "Local assign missing 'models': {local_stdout}"
    );
    assert!(
        p2p_stdout.contains("models"),
        "P2P assign missing 'models': {p2p_stdout}"
    );
}

/// TEST-007.8: `explain` output is consistent for local and P2P plan.
#[test]
fn equivalence_explain_local_vs_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Local explain
    let local = hence()
        .args([
            "query",
            "explain",
            "ready-models",
            plan_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(local.status.success());

    // P2P explain
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    let p2p = hence_with_home(home.path())
        .args(["query", "explain", "ready-models", &passphrase])
        .output()
        .unwrap();
    assert!(
        p2p.status.success(),
        "P2P explain failed: {}",
        String::from_utf8_lossy(&p2p.stderr)
    );
}

// ── TEST-007.11: hence cp local-to-P2P round-trip ────────

/// TEST-007.11: Copy local file to P2P and back preserves all forms.
#[test]
fn cp_local_to_p2p_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    // Write original plan
    let plan_path = tmp.path().join("original.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // cp local → P2P
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_output.status.success(),
        "cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_output.stderr)
    );
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    // cp P2P → local file
    let exported_path = tmp.path().join("exported.spl");
    let export_output = hence_with_home(home.path())
        .args(["remote", "cp", &passphrase, exported_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        export_output.status.success(),
        "cp P2P → local failed: {}",
        String::from_utf8_lossy(&export_output.stderr)
    );

    // The exported file should exist and contain the same forms
    let exported = std::fs::read_to_string(&exported_path).unwrap();
    assert!(!exported.is_empty(), "Exported file is empty");

    // Verify all key forms are present in the exported file
    let key_forms = [
        "(given task-auth)",
        "(given task-models)",
        "(given task-crud)",
        "(given agent-coder-available)",
        "(given agent-reviewer-available)",
        "(given no-deps-models)",
        "(given no-deps-auth)",
        "(normally r-models",
        "(normally r-auth",
        "(normally r-crud",
        "(normally assign-models",
        "(normally assign-auth ", // note trailing space to avoid matching assign-auth-reviewer
        "(normally assign-auth-reviewer",
        "(prefer assign-auth-reviewer",
    ];

    for form in &key_forms {
        assert!(
            exported.contains(form),
            "Exported file missing form '{form}'\nExported content:\n{exported}"
        );
    }
}

/// TEST-007.11: Round-trip preserves reasoning equivalence.
///
/// Status output from the exported file should match the original.
#[test]
fn cp_roundtrip_reasoning_equivalence() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("original.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // Original status
    let orig_status = hence()
        .args(["plan", "status", plan_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(orig_status.status.success());
    let orig_stdout = String::from_utf8_lossy(&orig_status.stdout);

    // Round-trip: local → P2P → local
    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    let exported_path = tmp.path().join("roundtrip.spl");
    hence_with_home(home.path())
        .args(["remote", "cp", &passphrase, exported_path.to_str().unwrap()])
        .assert()
        .success();

    // Status of round-tripped file
    let rt_status = hence()
        .args(["plan", "status", exported_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(rt_status.status.success());
    let rt_stdout = String::from_utf8_lossy(&rt_status.stdout);

    // Both should derive the same key conclusions
    for keyword in &[
        "ready-models",
        "ready-auth",
        "assign-to-auth-reviewer",
        "assign-to-models-coder",
    ] {
        assert!(
            orig_stdout.contains(keyword),
            "Original status missing '{keyword}'"
        );
        assert!(
            rt_stdout.contains(keyword),
            "Round-trip status missing '{keyword}'"
        );
    }
}

/// TEST-007.11: cp --p2p reports the form count.
#[test]
fn cp_p2p_reports_form_count() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    let output = hence_with_home(home.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should report "Created P2P plan with N forms"
    assert!(
        stderr.contains("Created P2P plan with"),
        "stderr should mention form count: {stderr}"
    );
    assert!(
        stderr.contains("forms"),
        "stderr should contain 'forms': {stderr}"
    );
}

/// TEST-007.11: Appending forms from a local file to an existing P2P plan.
#[test]
fn cp_append_local_to_existing_p2p() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    // Create initial P2P plan with a small plan
    let initial_plan = tmp.path().join("initial.spl");
    std::fs::write(&initial_plan, "(given task-alpha)\n(given no-deps-alpha)\n").unwrap();

    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", initial_plan.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(cp_output.status.success());
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    // Append additional forms from another file
    let extra = tmp.path().join("extra.spl");
    std::fs::write(
        &extra,
        "(given task-beta)\n(normally r-beta task-beta ready-beta)\n",
    )
    .unwrap();

    let append_output = hence_with_home(home.path())
        .args(["remote", "cp", extra.to_str().unwrap(), &passphrase])
        .output()
        .unwrap();
    assert!(
        append_output.status.success(),
        "Append failed: {}",
        String::from_utf8_lossy(&append_output.stderr)
    );

    // Export and verify all forms are present
    let exported = tmp.path().join("merged.spl");
    hence_with_home(home.path())
        .args(["remote", "cp", &passphrase, exported.to_str().unwrap()])
        .assert()
        .success();

    let content = std::fs::read_to_string(&exported).unwrap();
    assert!(content.contains("task-alpha"), "Missing initial form");
    assert!(content.contains("no-deps-alpha"), "Missing initial form");
    assert!(content.contains("task-beta"), "Missing appended form");
    assert!(content.contains("r-beta"), "Missing appended rule");
}

/// TEST-007.11: cp export of non-existent P2P plan fails with clear error.
#[test]
fn cp_export_unknown_p2p_plan_fails() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    let output = hence_with_home(home.path())
        .args([
            "remote",
            "cp",
            "abandon-ability-able-about",
            tmp.path().join("out.spl").to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert!(!output.status.success(), "Should fail for unknown P2P plan");
}

/// TEST-007.11: Duplicate forms are deduplicated during append.
#[test]
fn cp_append_deduplicates_forms() {
    let tmp = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();

    // Create P2P plan
    let initial = tmp.path().join("plan.spl");
    std::fs::write(&initial, "(given task-x)\n(given task-y)\n").unwrap();

    let cp_output = hence_with_home(home.path())
        .args(["remote", "cp", initial.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    let passphrase = String::from_utf8_lossy(&cp_output.stdout)
        .trim()
        .to_string();

    // Append same forms again — should report 0 new
    let append = hence_with_home(home.path())
        .args(["remote", "cp", initial.to_str().unwrap(), &passphrase])
        .output()
        .unwrap();
    assert!(append.status.success());
    let append_stderr = String::from_utf8_lossy(&append.stderr);
    assert!(
        append_stderr.contains("0 new forms") || append_stderr.contains("Appended 0"),
        "Should report 0 new forms on duplicate append: {append_stderr}"
    );
}
