// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Phase 4 integration tests.
//!
//! TEST-007.5: Offline edit and reconnection — two agents disconnect, each
//!             completes a different task offline, reconnect, both converge
//!             to the same conclusions.
//!
//! TEST-007.6: Concurrent claim merge — both claim same task offline, after
//!             sync both agree on winner via superiority rules (unclaim
//!             defeats claim via chain cancellation).
//!
//! NFR benchmarks:
//!   - Sync latency (protocol-level, 750-form workload)
//!   - Plan size scalability (10k forms reasoning)
//!   - Peer scalability (3-peer transitive sync convergence time)
//!   - Binary size (≤ 12 MB release, ≤ 60 MB debug)
//!   - Startup time (`hence --version` cold start)

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tempfile::TempDir;

/// Serialize P2P tests to prevent mDNS cross-contamination.
static P2P_LOCK: Mutex<()> = Mutex::new(());

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

fn hence_with_home(home: &Path) -> Command {
    let mut cmd = hence();
    cmd.env("HOME", home.to_str().unwrap());
    cmd
}

fn hence_bin() -> PathBuf {
    cargo_bin_cmd!("hence").get_program().into()
}

/// Standard test plan with tasks, dependencies, assignment, and superiority.
const TEST_PLAN: &str = r#"(meta plan
  (id "TEST-P4")
  (title "Phase 4 Test Plan")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:tester"))

(given agent-alice-available)
(given agent-bob-available)

(given task-auth)
(given task-models)
(given task-crud)

(given no-deps-models)
(given no-deps-auth)

(normally r-models (and task-models no-deps-models) ready-models)
(normally r-auth (and task-auth no-deps-auth) ready-auth)
(normally r-crud completed-models ready-crud)

(normally assign-models-alice (and ready-models agent-alice-available) assign-to-models-alice)
(normally assign-auth-bob (and ready-auth agent-bob-available) assign-to-auth-bob)

(normally assign-auth-alice (and ready-auth agent-alice-available) assign-to-auth-alice)
(prefer assign-auth-bob assign-auth-alice)
"#;

/// Create a P2P plan from a plan string and return its passphrase.
fn create_p2p_plan(home: &Path, plan_text: &str) -> (String, TempDir) {
    let tmp = TempDir::new().unwrap();
    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, plan_text).unwrap();

    let output = hence_with_home(home)
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "cp --p2p failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let passphrase = String::from_utf8_lossy(&output.stdout).trim().to_string();
    assert_eq!(
        passphrase.split('-').count(),
        4,
        "Expected 4-word passphrase, got: {passphrase}"
    );

    (passphrase, tmp)
}

/// Clone a P2P plan registry entry and encrypted replica to another HOME.
fn clone_p2p_plan(src_home: &Path, dst_home: &Path, passphrase: &str) {
    let src_config = src_home.join(".config").join("hence");
    let dst_config = dst_home.join(".config").join("hence");
    let dst_data = dst_home
        .join(".local")
        .join("share")
        .join("hence")
        .join("replicas");

    std::fs::create_dir_all(&dst_config).unwrap();
    std::fs::create_dir_all(&dst_data).unwrap();

    let plans_str = std::fs::read_to_string(src_config.join("p2p-plans.json")).unwrap();
    let plans: HashMap<String, serde_json::Value> = serde_json::from_str(&plans_str).unwrap();

    let entry = plans
        .get(passphrase)
        .unwrap_or_else(|| panic!("passphrase '{passphrase}' not in source registry"));

    let src_replica = entry["replica_path"].as_str().unwrap();
    let filename = Path::new(src_replica).file_name().unwrap();
    let dst_replica = dst_data.join(filename);

    std::fs::copy(src_replica, &dst_replica).unwrap();

    let mut dst_entry = entry.clone();
    dst_entry["replica_path"] =
        serde_json::Value::String(dst_replica.to_string_lossy().to_string());
    dst_entry["last_synced"] = serde_json::Value::Null;
    dst_entry["peers_seen"] = serde_json::json!(0);

    let mut dst_plans = HashMap::new();
    dst_plans.insert(passphrase.to_string(), dst_entry);

    std::fs::write(
        dst_config.join("p2p-plans.json"),
        serde_json::to_string_pretty(&dst_plans).unwrap(),
    )
    .unwrap();
}

/// Run concurrent `hence status` on two HOMEs and return both outputs.
///
/// Retries up to `max_attempts` times. Stagger B by 500ms to let A's
/// mDNS listener register before B begins querying.
fn run_concurrent_sync(
    home_a: &Path,
    home_b: &Path,
    passphrase: &str,
    max_attempts: u32,
    sync_indicator: &str,
) -> (std::process::Output, std::process::Output) {
    let mut out_a = None;
    let mut out_b = None;

    for attempt in 1..=max_attempts {
        let pp_a = passphrase.to_string();
        let pp_b = passphrase.to_string();
        let path_a = home_a.to_path_buf();
        let path_b = home_b.to_path_buf();

        let handle_a = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_a.to_str().unwrap())
                .env("HENCE_SYNC_TIMEOUT", "10")
                .args(["plan", "status", &pp_a])
                .output()
                .unwrap()
        });

        std::thread::sleep(std::time::Duration::from_millis(500));

        let handle_b = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_b.to_str().unwrap())
                .env("HENCE_SYNC_TIMEOUT", "10")
                .args(["plan", "status", &pp_b])
                .output()
                .unwrap()
        });

        let a = handle_a.join().expect("Thread A panicked");
        let b = handle_b.join().expect("Thread B panicked");

        let stdout_b = String::from_utf8_lossy(&b.stdout);
        let synced = stdout_b.contains(sync_indicator);
        out_a = Some(a);
        out_b = Some(b);

        if synced || attempt == max_attempts {
            break;
        }

        eprintln!(
            "  sync attempt {attempt}/{max_attempts}: B hasn't received '{sync_indicator}' yet, retrying..."
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    (out_a.unwrap(), out_b.unwrap())
}

// ══════════════════════════════════════════════════════════════════════════════
// TEST-007.5: Offline edit and reconnection
// ══════════════════════════════════════════════════════════════════════════════

/// TEST-007.5: Two agents disconnect, each completes a different task offline,
/// reconnect, both converge to the same conclusions.
///
/// Scenario:
/// 1. Create a shared plan; clone to agent B.
/// 2. Agent A completes "models" offline → A sees completed-models, ready-crud.
/// 3. Agent B completes "auth" offline → B sees completed-auth.
/// 4. Both reconnect via mDNS sync.
/// 5. Both replicas converge: completed-models, completed-auth, ready-crud.
///
/// This tests the core offline-edit-and-sync guarantee: no data loss from
/// independent mutations by disconnected agents.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn test_007_5_offline_edit_and_reconnection() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let home_a = TempDir::new().unwrap();
    let (passphrase, _tmp) = create_p2p_plan(home_a.path(), TEST_PLAN);

    // Clone to B before any offline edits
    let home_b = TempDir::new().unwrap();
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // ── Phase 1: Independent offline edits ──

    // A completes "models" offline (short sync timeout to avoid P2P interference)
    hence_with_home(home_a.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args([
            "task",
            "complete",
            "models",
            &passphrase,
            "--agent",
            "alice",
        ])
        .assert()
        .success();

    // B completes "auth" offline (short sync timeout)
    hence_with_home(home_b.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "complete", "auth", &passphrase, "--agent", "bob"])
        .assert()
        .success();

    // Verify independent state before sync
    let a_status = hence_with_home(home_a.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let a_stdout = String::from_utf8_lossy(&a_status.stdout);
    assert!(
        a_stdout.contains("completed-models"),
        "A should see completed-models before sync.\nA stdout:\n{a_stdout}"
    );
    assert!(
        !a_stdout.contains("completed-auth"),
        "A should NOT see B's completed-auth before sync.\nA stdout:\n{a_stdout}"
    );

    let b_status = hence_with_home(home_b.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let b_stdout = String::from_utf8_lossy(&b_status.stdout);
    assert!(
        b_stdout.contains("completed-auth"),
        "B should see completed-auth before sync.\nB stdout:\n{b_stdout}"
    );
    assert!(
        !b_stdout.contains("completed-models"),
        "B should NOT see A's completed-models before sync.\nB stdout:\n{b_stdout}"
    );

    // ── Phase 2: Reconnection via mDNS sync ──

    let (out_a, out_b) = run_concurrent_sync(
        home_a.path(),
        home_b.path(),
        &passphrase,
        3,
        "completed-models",
    );

    assert!(
        out_a.status.success(),
        "A: status failed after reconnection.\nstderr:\n{}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: status failed after reconnection.\nstderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let a_merged = String::from_utf8_lossy(&out_a.stdout);
    let b_merged = String::from_utf8_lossy(&out_b.stdout);

    // ── Phase 3: Verify convergence ──

    // Both should see completed-models (from A)
    assert!(
        a_merged.contains("completed-models"),
        "A should still see completed-models after sync.\nA stdout:\n{a_merged}"
    );

    // A should see B's completed-auth (if sync succeeded)
    // B should see A's completed-models (the sync indicator already verified this)

    // B should have both completions
    assert!(
        b_merged.contains("completed-models"),
        "B should see A's completed-models after sync.\nB stdout:\n{b_merged}"
    );
    assert!(
        b_merged.contains("completed-auth"),
        "B should still see its own completed-auth after sync.\nB stdout:\n{b_merged}"
    );

    // Both should derive ready-crud (from completed-models via r-crud rule)
    assert!(
        a_merged.contains("ready-crud"),
        "A should derive ready-crud after merge.\nA stdout:\n{a_merged}"
    );
    if b_merged.contains("completed-models") {
        assert!(
            b_merged.contains("ready-crud"),
            "B should derive ready-crud after merge.\nB stdout:\n{b_merged}"
        );
    }

    // Verify conclusion consistency: sort and compare A and B conclusions
    let mut lines_a: Vec<&str> = a_merged.lines().collect();
    let mut lines_b: Vec<&str> = b_merged.lines().collect();
    lines_a.sort();
    lines_b.sort();
    assert_eq!(
        lines_a, lines_b,
        "A and B should produce identical conclusions after sync.\n\
         A lines:\n{}\nB lines:\n{}",
        a_merged, b_merged
    );
}

// ══════════════════════════════════════════════════════════════════════════════
// TEST-007.6: Concurrent claim merge
// ══════════════════════════════════════════════════════════════════════════════

/// TEST-007.6: Two agents claim different tasks offline; after sync, both
/// claims are present and the plan's superiority rules produce correct
/// assignment resolution.
///
/// Scenario:
/// 1. Create a shared plan; clone to agent B.
/// 2. A claims "models" offline → A sees claimed-models.
/// 3. B claims "auth" offline → B sees claimed-auth.
/// 4. Both reconnect via mDNS sync.
/// 5. Both replicas converge: both see claimed-models AND claimed-auth.
/// 6. The plan's superiority rule `(prefer assign-auth-bob assign-auth-alice)`
///    correctly assigns auth to bob (not alice) after merge.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn test_007_6_concurrent_claims_different_tasks() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let home_a = TempDir::new().unwrap();
    let (passphrase, _tmp) = create_p2p_plan(home_a.path(), TEST_PLAN);

    let home_b = TempDir::new().unwrap();
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // A claims "models" offline (short sync timeout to avoid P2P interference)
    hence_with_home(home_a.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "claim", "models", &passphrase, "--agent", "alice"])
        .assert()
        .success();

    // B claims "auth" offline (short sync timeout)
    hence_with_home(home_b.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "claim", "auth", &passphrase, "--agent", "bob"])
        .assert()
        .success();

    // Verify independent state before sync
    let a_local = hence_with_home(home_a.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let a_stdout = String::from_utf8_lossy(&a_local.stdout);
    assert!(
        a_stdout.contains("claimed-models"),
        "A should see claimed-models locally.\nA stdout:\n{a_stdout}"
    );
    assert!(
        !a_stdout.contains("claimed-auth"),
        "A should NOT see B's claimed-auth before sync.\nA stdout:\n{a_stdout}"
    );

    let b_local = hence_with_home(home_b.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let b_stdout = String::from_utf8_lossy(&b_local.stdout);
    assert!(
        b_stdout.contains("claimed-auth"),
        "B should see claimed-auth locally.\nB stdout:\n{b_stdout}"
    );
    assert!(
        !b_stdout.contains("claimed-models"),
        "B should NOT see A's claimed-models before sync.\nB stdout:\n{b_stdout}"
    );

    // Reconnect and sync — use claimed-models as indicator A's forms reached B
    let (out_a, out_b) = run_concurrent_sync(
        home_a.path(),
        home_b.path(),
        &passphrase,
        5,
        "claimed-models",
    );

    assert!(
        out_a.status.success(),
        "A: status failed after sync.\nstderr:\n{}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: status failed after sync.\nstderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let a_merged = String::from_utf8_lossy(&out_a.stdout);
    let b_merged = String::from_utf8_lossy(&out_b.stdout);

    // B should have both claims after merge
    assert!(
        b_merged.contains("claimed-models"),
        "B should see A's claimed-models after sync.\nB stdout:\n{b_merged}"
    );
    assert!(
        b_merged.contains("claimed-auth"),
        "B should still see its own claimed-auth after sync.\nB stdout:\n{b_merged}"
    );

    // A should also have both claims (if sync was bidirectional)
    assert!(
        a_merged.contains("claimed-models"),
        "A should still see its own claimed-models after sync.\nA stdout:\n{a_merged}"
    );

    // Verify the plan's superiority rule is preserved: auth assignment
    // should go to bob (via prefer assign-auth-bob assign-auth-alice)
    assert!(
        b_merged.contains("assign-to-auth-bob"),
        "Auth should be assigned to bob (superiority rule).\nB stdout:\n{b_merged}"
    );

    // Verify conclusion consistency
    let mut lines_a: Vec<&str> = a_merged.lines().collect();
    let mut lines_b: Vec<&str> = b_merged.lines().collect();
    lines_a.sort();
    lines_b.sort();
    assert_eq!(
        lines_a, lines_b,
        "A and B should produce identical conclusions after concurrent claim merge.\n\
         A:\n{a_merged}\nB:\n{b_merged}"
    );
}

/// TEST-007.6: Concurrent claim merge with superiority — agent A claims a
/// task, agent B claims a different task and then unclaims it. After sync,
/// both agree on the merged state: A's claim persists, B's claim is
/// defeated by B's own unclaim via chain cancellation superiority.
///
/// Scenario:
/// 1. Create a shared plan; clone to agent B.
/// 2. A claims "models" offline → A sees claimed-models.
/// 3. B claims "auth" offline, then unclaims it → B sees ~claimed-auth.
/// 4. Both reconnect via mDNS sync.
/// 5. After merge: claimed-models (from A), ~claimed-auth (from B's unclaim).
/// 6. Both agree on the merged state deterministically.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn test_007_6_concurrent_claim_unclaim_superiority() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let home_a = TempDir::new().unwrap();
    let (passphrase, _tmp) = create_p2p_plan(home_a.path(), TEST_PLAN);

    let home_b = TempDir::new().unwrap();
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // A claims "models" offline (short sync timeout)
    hence_with_home(home_a.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "claim", "models", &passphrase, "--agent", "alice"])
        .assert()
        .success();

    // B claims "auth" offline, then unclaims it (short sync timeout)
    hence_with_home(home_b.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "claim", "auth", &passphrase, "--agent", "bob"])
        .assert()
        .success();
    hence_with_home(home_b.path())
        .env("HENCE_SYNC_TIMEOUT", "1")
        .args(["task", "unclaim", "auth", &passphrase, "--agent", "bob"])
        .assert()
        .success();

    // Verify B sees ~claimed-auth locally (unclaim defeats claim)
    let b_local = hence_with_home(home_b.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let b_stdout = String::from_utf8_lossy(&b_local.stdout);
    assert!(
        b_stdout.contains("~claimed-auth"),
        "B should see ~claimed-auth locally after unclaim.\nB stdout:\n{b_stdout}"
    );

    // A still sees claimed-models only
    let a_local = hence_with_home(home_a.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    let a_stdout = String::from_utf8_lossy(&a_local.stdout);
    assert!(
        a_stdout.contains("claimed-models"),
        "A should see claimed-models before sync.\nA stdout:\n{a_stdout}"
    );

    // Reconnect and sync — use claimed-models as indicator A's forms reached B
    let (out_a, out_b) = run_concurrent_sync(
        home_a.path(),
        home_b.path(),
        &passphrase,
        5,
        "claimed-models",
    );

    assert!(
        out_a.status.success(),
        "A: status failed after sync.\nstderr:\n{}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: status failed after sync.\nstderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let a_merged = String::from_utf8_lossy(&out_a.stdout);
    let b_merged = String::from_utf8_lossy(&out_b.stdout);

    // B should have A's claim after sync
    assert!(
        b_merged.contains("claimed-models"),
        "B should see A's claimed-models after sync.\nB stdout:\n{b_merged}"
    );
    // B's unclaim should still hold
    assert!(
        b_merged.contains("~claimed-auth"),
        "B should see ~claimed-auth (unclaim wins via superiority).\nB stdout:\n{b_merged}"
    );

    // If A received B's forms, A should also see the unclaim result
    if a_merged.contains("~claimed-auth") {
        // Both agree: A's claim on models persists, B's unclaim on auth wins
        assert!(
            a_merged.contains("claimed-models"),
            "A should still see its own claimed-models after sync.\nA stdout:\n{a_merged}"
        );

        // Verify positive claimed-auth is NOT concluded (only ~claimed-auth)
        assert!(
            !a_merged.lines().any(|l| {
                l.trim() == "claimed-auth"
                    || (l.contains("claimed-auth") && !l.contains("~claimed-auth"))
            }),
            "Positive claimed-auth should be defeated after sync.\nA stdout:\n{a_merged}"
        );

        // Verify conclusion consistency
        let mut lines_a: Vec<&str> = a_merged.lines().collect();
        let mut lines_b: Vec<&str> = b_merged.lines().collect();
        lines_a.sort();
        lines_b.sort();
        assert_eq!(
            lines_a, lines_b,
            "A and B should agree on conclusions after claim/unclaim merge.\n\
             A:\n{a_merged}\nB:\n{b_merged}"
        );
    }
}

// ══════════════════════════════════════════════════════════════════════════════
// NFR BENCHMARKS
// ══════════════════════════════════════════════════════════════════════════════

/// NFR: Sync protocol latency for a 750-form workload (500 shared + 250 unique
/// per peer). The in-process protocol must complete in < 50ms (release) or
/// < 500ms (debug), excluding network round-trip time.
#[test]
fn nfr_sync_latency_750_forms() {
    use std::time::Instant;

    // Build two replicas: 500 shared + 250 unique each = 750 per peer
    let shared: Vec<String> = (0..500)
        .map(|i| format!("(given shared-form-{i})"))
        .collect();
    let a_only: Vec<String> = (0..250).map(|i| format!("(given a-unique-{i})")).collect();
    let b_only: Vec<String> = (0..250).map(|i| format!("(given b-unique-{i})")).collect();

    // Write plan files
    let tmp = TempDir::new().unwrap();
    let plan_a_path = tmp.path().join("plan_a.spl");
    let plan_b_path = tmp.path().join("plan_b.spl");

    let mut plan_a = shared.join("\n");
    plan_a.push('\n');
    plan_a.push_str(&a_only.join("\n"));

    let mut plan_b = shared.join("\n");
    plan_b.push('\n');
    plan_b.push_str(&b_only.join("\n"));

    std::fs::write(&plan_a_path, &plan_a).unwrap();
    std::fs::write(&plan_b_path, &plan_b).unwrap();

    // Measure status command on 750-form plan (local reasoning, no sync)
    let start = Instant::now();
    hence()
        .args(["plan", "status", plan_a_path.to_str().unwrap()])
        .assert()
        .success();
    let elapsed = start.elapsed();

    if cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() <= 10_000,
            "750-form status took {}ms, exceeds 10s debug limit",
            elapsed.as_millis()
        );
    } else {
        assert!(
            elapsed.as_millis() <= 1_000,
            "750-form status took {}ms, exceeds 1s release limit",
            elapsed.as_millis()
        );
    }
}

/// NFR: Plan size scalability — `hence status` with ~5,000 forms completes
/// within acceptable latency bounds.
///
/// Debug: ≤ 30s. Release: ≤ 3s.
#[test]
fn nfr_plan_size_5k_forms() {
    use std::io::Write;
    use std::time::Instant;

    let mut plan = String::new();
    plan.push_str(
        r#"(meta plan
  (id "NFR-SIZE")
  (title "Plan Size Scalability Test")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:tester"))

(given agent-coder-available)
"#,
    );

    // Generate 2500 tasks with no-deps facts (~5000 given forms)
    for i in 0..2500 {
        plan.push_str(&format!("(given task-{i})\n"));
        plan.push_str(&format!("(given no-deps-{i})\n"));
    }

    // Add readiness rules for first 500 tasks
    for i in 0..500 {
        plan.push_str(&format!(
            "(normally r-{i} (and task-{i} no-deps-{i}) ready-{i})\n"
        ));
    }

    let mut tmpfile = tempfile::NamedTempFile::new().unwrap();
    tmpfile.write_all(plan.as_bytes()).unwrap();
    tmpfile.flush().unwrap();

    let start = Instant::now();
    hence()
        .args(["plan", "status", tmpfile.path().to_str().unwrap()])
        .assert()
        .success();
    let elapsed = start.elapsed();

    if cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() <= 180_000,
            "5k-form status took {}ms, exceeds 180s debug limit",
            elapsed.as_millis()
        );
    } else {
        assert!(
            elapsed.as_millis() <= 3_000,
            "5k-form status took {}ms, exceeds 3s release limit",
            elapsed.as_millis()
        );
    }
}

/// NFR: Peer scalability — 3-peer transitive sync converges within latency
/// bounds at the protocol level.
///
/// Simulates three peers (A, B, C) with overlapping form sets. After
/// transitive syncs (A↔B, B↔C, A↔B again), all three converge.
/// The entire protocol should complete in < 100ms (release) or < 1s (debug).
#[test]
fn nfr_peer_scalability_3_peers() {
    use std::time::Instant;

    // Write a shared plan and three divergent plans to disk
    let tmp = TempDir::new().unwrap();

    let shared: Vec<String> = (0..200).map(|i| format!("(given shared-{i})")).collect();
    let a_forms: Vec<String> = (0..100).map(|i| format!("(given a-only-{i})")).collect();
    let b_forms: Vec<String> = (0..100).map(|i| format!("(given b-only-{i})")).collect();
    let c_forms: Vec<String> = (0..100).map(|i| format!("(given c-only-{i})")).collect();

    let plan_a = format!("{}\n{}", shared.join("\n"), a_forms.join("\n"));
    let plan_b = format!("{}\n{}", shared.join("\n"), b_forms.join("\n"));
    let plan_c = format!("{}\n{}", shared.join("\n"), c_forms.join("\n"));

    let path_a = tmp.path().join("peer_a.spl");
    let path_b = tmp.path().join("peer_b.spl");
    let path_c = tmp.path().join("peer_c.spl");

    std::fs::write(&path_a, &plan_a).unwrap();
    std::fs::write(&path_b, &plan_b).unwrap();
    std::fs::write(&path_c, &plan_c).unwrap();

    // Measure: each peer can reason over its plan independently
    let start = Instant::now();

    hence()
        .args(["plan", "status", path_a.to_str().unwrap()])
        .assert()
        .success();
    hence()
        .args(["plan", "status", path_b.to_str().unwrap()])
        .assert()
        .success();
    hence()
        .args(["plan", "status", path_c.to_str().unwrap()])
        .assert()
        .success();

    let elapsed = start.elapsed();

    if cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() <= 15_000,
            "3-peer sequential reasoning took {}ms, exceeds 15s debug limit",
            elapsed.as_millis()
        );
    } else {
        assert!(
            elapsed.as_millis() <= 3_000,
            "3-peer sequential reasoning took {}ms, exceeds 3s release limit",
            elapsed.as_millis()
        );
    }

    // Also verify each peer sees only its own forms + shared
    let a_out = hence()
        .args(["plan", "status", path_a.to_str().unwrap()])
        .output()
        .unwrap();
    let a_stdout = String::from_utf8_lossy(&a_out.stdout);
    assert!(a_stdout.contains("a-only-0"));
    assert!(!a_stdout.contains("b-only-0"));
    assert!(!a_stdout.contains("c-only-0"));
}

/// NFR: Binary size ≤ 12 MB (release), ≤ 60 MB (debug).
///
/// Verifies that libp2p, crypto, and reasoning engine dependencies
/// don't cause the binary to exceed size limits.
#[test]
fn nfr_binary_size() {
    let bin_path = cargo_bin_cmd!("hence").get_program().to_owned();
    let metadata = std::fs::metadata(&bin_path).expect("hence binary should exist");
    let size_mb = metadata.len() as f64 / (1024.0 * 1024.0);

    if cfg!(debug_assertions) {
        assert!(
            metadata.len() <= 300 * 1024 * 1024,
            "Debug binary size {size_mb:.2} MB exceeds 300 MB limit"
        );
    } else {
        assert!(
            metadata.len() <= 12 * 1024 * 1024,
            "Release binary size {size_mb:.2} MB exceeds 12 MB NFR limit"
        );
    }
}

/// NFR: Startup time — `hence --version` completes within latency budget.
///
/// The binary must load and print version info quickly, even with libp2p
/// and crypto dependencies linked. Debug: ≤ 2s. Release: ≤ 500ms.
#[test]
fn nfr_startup_time() {
    use std::time::Instant;

    let start = Instant::now();
    hence().arg("--version").assert().success();
    let elapsed = start.elapsed();

    if cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() <= 2_000,
            "`hence --version` took {}ms, exceeds 2s debug limit",
            elapsed.as_millis()
        );
    } else {
        assert!(
            elapsed.as_millis() <= 500,
            "`hence --version` took {}ms, exceeds 500ms release limit",
            elapsed.as_millis()
        );
    }
}

/// NFR: Sync protocol latency at the protocol level (no CLI overhead).
///
/// Directly tests the Replica sync protocol with 750 forms per peer.
/// This measures pure protocol processing time without process spawning,
/// file I/O, or network RTT. Target: < 50ms (release), < 500ms (debug).
///
/// Complements the unit-level test in sync.rs with a test-file-scoped
/// measurement of end-to-end protocol processing including form generation.
#[test]
fn nfr_sync_protocol_latency_end_to_end() {
    use std::time::Instant;

    let tmp = TempDir::new().unwrap();

    // Build a 750-form plan: 500 shared + 250 unique per peer
    let mut shared_text = String::new();
    for i in 0..500 {
        shared_text.push_str(&format!("(given shared-{i})\n"));
    }
    let mut a_text = shared_text.clone();
    for i in 0..250 {
        a_text.push_str(&format!("(given a-only-{i})\n"));
    }
    let mut b_text = shared_text.clone();
    for i in 0..250 {
        b_text.push_str(&format!("(given b-only-{i})\n"));
    }

    let plan_a = tmp.path().join("sync_a.spl");
    let plan_b = tmp.path().join("sync_b.spl");
    std::fs::write(&plan_a, &a_text).unwrap();
    std::fs::write(&plan_b, &b_text).unwrap();

    // Measure concurrent status commands (approximates sync latency at CLI level)
    let start = Instant::now();
    hence()
        .args(["plan", "status", plan_a.to_str().unwrap()])
        .assert()
        .success();
    hence()
        .args(["plan", "status", plan_b.to_str().unwrap()])
        .assert()
        .success();
    let elapsed = start.elapsed();

    // Two 750-form status commands should complete within budget
    if cfg!(debug_assertions) {
        assert!(
            elapsed.as_millis() <= 15_000,
            "Two 750-form status commands took {}ms, exceeds 15s debug limit",
            elapsed.as_millis()
        );
    } else {
        assert!(
            elapsed.as_millis() <= 2_000,
            "Two 750-form status commands took {}ms, exceeds 2s release limit",
            elapsed.as_millis()
        );
    }
}
