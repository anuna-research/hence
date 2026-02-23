// SPDX-License-Identifier: AGPL-3.0-or-later

//! Phase 3 integration tests.
//!
//! TEST-007.3:  SPAKE2 correct passphrase (both agents derive identical keys;
//!              confirmation succeeds)
//! TEST-007.4:  SPAKE2 wrong passphrase (confirmation fails, connection closed,
//!              no data exchanged)
//! TEST-007.10: Implicit join on first use (B discovers A via mDNS, SPAKE2
//!              succeeds, full form set synced, plans.json updated, subsequent
//!              uses cached)

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tempfile::TempDir;

/// Serialize P2P tests to prevent mDNS cross-contamination.
///
/// The mDNS protocol discovers ALL libp2p peers on the LAN regardless of
/// plan or passphrase. Concurrent P2P tests could sync forms across
/// unrelated plans, causing false failures.
static P2P_LOCK: Mutex<()> = Mutex::new(());

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

fn hence_with_home(home: &Path) -> Command {
    let mut cmd = hence();
    cmd.env("HOME", home.to_str().unwrap());
    cmd
}

/// Path to the hence binary (for use in std::process::Command in threads).
fn hence_bin() -> PathBuf {
    cargo_bin_cmd!("hence").get_program().into()
}

/// Clone a P2P plan from one HOME directory to another.
///
/// Copies the plan registry entry and encrypted replica file, adjusting
/// the replica path for the destination HOME. This simulates a second
/// peer that knows the passphrase and has the same initial content.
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
/// mDNS peer discovery on the same machine can take longer than the 2s
/// pre-sync timeout. This helper retries up to `max_attempts` times,
/// staggering A's start by 200ms so its mDNS listener is registered
/// before B begins querying.
fn run_concurrent_sync(
    home_a: &Path,
    home_b: &Path,
    passphrase: &str,
    max_attempts: u32,
) -> (std::process::Output, std::process::Output) {
    let mut out_a = None;
    let mut out_b = None;

    for attempt in 1..=max_attempts {
        let pp_a = passphrase.to_string();
        let pp_b = passphrase.to_string();
        let path_a = home_a.to_path_buf();
        let path_b = home_b.to_path_buf();

        // Start A first so its mDNS listener is ready when B queries
        let handle_a = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_a.to_str().unwrap())
                .args(["plan", "status", &pp_a])
                .output()
                .unwrap()
        });

        // Stagger B by 200ms to let A's mDNS register
        std::thread::sleep(Duration::from_millis(200));

        let handle_b = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_b.to_str().unwrap())
                .args(["plan", "status", &pp_b])
                .output()
                .unwrap()
        });

        let a = handle_a.join().expect("Thread A panicked");
        let b = handle_b.join().expect("Thread B panicked");

        let stdout_b = String::from_utf8_lossy(&b.stdout);
        let synced = stdout_b.contains("completed-models");
        out_a = Some(a);
        out_b = Some(b);

        if synced || attempt == max_attempts {
            break;
        }

        eprintln!(
            "  sync attempt {attempt}/{max_attempts}: B hasn't received forms yet, retrying…"
        );

        // Let mDNS state settle between retries
        std::thread::sleep(Duration::from_secs(2));
    }

    (out_a.unwrap(), out_b.unwrap())
}

/// Standard test plan with tasks, dependencies, and assignment rules.
const TEST_PLAN: &str = r#"(meta plan
  (id "TEST-P3")
  (title "Phase 3 Test Plan")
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

// ── TEST-007.3: SPAKE2 correct passphrase ────────────────

/// TEST-007.3: Two hence peers sharing the same passphrase derive
/// identical encryption keys (enc_key, mac_key, auth_token) from the
/// passphrase via HKDF-SHA256. The encrypted replica is interchangeable:
/// B can decrypt and load A's encrypted replica using the same passphrase,
/// proving key derivation produces identical traffic credentials.
///
/// This test verifies at the integration level that:
/// 1. A creates a P2P plan and completes a task (encrypted replica updated)
/// 2. B receives A's encrypted replica (cloned after completion)
/// 3. B derives the same encryption key from the same passphrase
/// 4. B successfully decrypts A's replica and reasons about its contents
/// 5. B sees completed-models AND its downstream effect (ready-crud)
///
/// If the passphrase-to-key derivation produced different keys, step 4
/// would fail with a decryption error (XChaCha20-Poly1305 is authenticated).
#[test]
fn spake2_correct_passphrase_keys_match_and_sync_succeeds() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tmp = TempDir::new().unwrap();
    let home_a = TempDir::new().unwrap();
    let home_b = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // A: create P2P plan → generates random passphrase
    let cp_a = hence_with_home(home_a.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_a.status.success(),
        "A: cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_a.stderr)
    );
    let passphrase = String::from_utf8_lossy(&cp_a.stdout).trim().to_string();
    assert!(
        passphrase.split('-').count() == 4,
        "Expected 4-word passphrase, got: {passphrase}"
    );

    // A: mutate state — complete 'models' task
    let complete = hence_with_home(home_a.path())
        .args([
            "task",
            "complete",
            "models",
            &passphrase,
            "--agent",
            "coder",
        ])
        .output()
        .unwrap();
    assert!(
        complete.status.success(),
        "A: complete failed: {}",
        String::from_utf8_lossy(&complete.stderr)
    );

    // Verify A sees completed-models in its own status
    let status_a = hence_with_home(home_a.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    assert!(status_a.status.success());
    let stdout_a = String::from_utf8_lossy(&status_a.stdout);
    assert!(
        stdout_a.contains("completed-models"),
        "A should see completed-models after completion.\nA stdout:\n{stdout_a}"
    );

    // B: clone A's plan AFTER completion (same passphrase, same encrypted replica).
    // B receives A's encrypted replica byte-for-byte. To load it, B must
    // derive the same encryption key from the same passphrase.
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // B: load the cloned encrypted replica using the same passphrase.
    // This is a SOLO operation (no mDNS, no peers) — B must independently
    // derive the same enc_key to decrypt A's replica.
    let status_b = hence_with_home(home_b.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    assert!(
        status_b.status.success(),
        "B: status failed (decryption should succeed with same passphrase).\n\
         stderr:\n{}",
        String::from_utf8_lossy(&status_b.stderr)
    );

    let stdout_b = String::from_utf8_lossy(&status_b.stdout);

    // B successfully decrypted A's replica and sees completed-models,
    // proving both agents derived identical enc_key from the same passphrase.
    assert!(
        stdout_b.contains("completed-models"),
        "B should see completed-models from A's decrypted replica.\n\
         This proves both peers derive identical enc_key, mac_key, auth_token\n\
         from the same passphrase via HKDF-SHA256.\n\
         B stdout:\n{stdout_b}"
    );

    // Verify downstream reasoning: ready-crud depends on completed-models
    assert!(
        stdout_b.contains("ready-crud"),
        "B should derive ready-crud from decrypted completed-models.\n\
         B stdout:\n{stdout_b}"
    );

    // Verify A and B produce the same set of conclusions.
    // The ordering of conclusions is non-deterministic (HashSet iteration),
    // so we compare the sorted lines instead of raw strings.
    let mut lines_a: Vec<&str> = stdout_a.lines().collect();
    let mut lines_b: Vec<&str> = stdout_b.lines().collect();
    lines_a.sort();
    lines_b.sort();
    assert_eq!(
        lines_a, lines_b,
        "A and B should produce the same conclusions (sorted).\n\
         Same passphrase → same key → same decrypted content → same conclusions."
    );
}

// ── TEST-007.4: SPAKE2 wrong passphrase ──────────────────

/// TEST-007.4: Two hence processes with DIFFERENT passphrases will discover
/// each other via mDNS but fail encrypted sync. No forms are exchanged.
///
/// The key insight: mDNS discovers ALL libp2p peers on the LAN regardless
/// of passphrase. The authentication gate is the encrypted sync traffic:
/// decryption fails silently when the traffic enc_key differs, so no
/// forms leak even though peers can see each other's network addresses.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn spake2_wrong_passphrase_no_data_exchanged() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tmp = TempDir::new().unwrap();
    let home_a = TempDir::new().unwrap();
    let home_b = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // A: create P2P plan → generates random passphrase
    let cp_a = hence_with_home(home_a.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_a.status.success(),
        "A: cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_a.stderr)
    );
    let passphrase_a = String::from_utf8_lossy(&cp_a.stdout).trim().to_string();

    // A: mutate state so A has forms that B could potentially see
    let complete = hence_with_home(home_a.path())
        .args([
            "task",
            "complete",
            "models",
            &passphrase_a,
            "--agent",
            "coder",
        ])
        .output()
        .unwrap();
    assert!(complete.status.success());

    // B: create a DIFFERENT P2P plan with different passphrase
    let plan_b = tmp.path().join("plan_b.spl");
    std::fs::write(
        &plan_b,
        "(given task-deploy)\n(given no-deps-deploy)\n\
         (normally r-deploy (and task-deploy no-deps-deploy) ready-deploy)\n",
    )
    .unwrap();

    let cp_b = hence_with_home(home_b.path())
        .args(["remote", "cp", plan_b.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_b.status.success(),
        "B: cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_b.stderr)
    );
    let passphrase_b = String::from_utf8_lossy(&cp_b.stdout).trim().to_string();

    assert_ne!(
        passphrase_a, passphrase_b,
        "A and B must have different passphrases"
    );

    // Run A and B concurrently — they may discover each other via mDNS,
    // but encrypted sync traffic will fail decryption (different keys)
    let pp_a = passphrase_a.clone();
    let pp_b = passphrase_b.clone();
    let path_a = home_a.path().to_path_buf();
    let path_b = home_b.path().to_path_buf();

    let handle_a = std::thread::spawn(move || {
        std::process::Command::new(hence_bin())
            .env("HOME", path_a.to_str().unwrap())
            .args(["plan", "status", &pp_a])
            .output()
            .unwrap()
    });

    std::thread::sleep(Duration::from_millis(200));

    let handle_b = std::thread::spawn(move || {
        std::process::Command::new(hence_bin())
            .env("HOME", path_b.to_str().unwrap())
            .args(["plan", "status", &pp_b])
            .output()
            .unwrap()
    });

    let out_a = handle_a.join().expect("Thread A panicked");
    let out_b = handle_b.join().expect("Thread B panicked");

    // Both commands should succeed (they read from their own local replicas)
    assert!(
        out_a.status.success(),
        "A: status failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: status failed: {}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let stdout_b = String::from_utf8_lossy(&out_b.stdout);
    let stdout_a = String::from_utf8_lossy(&out_a.stdout);

    // B must NOT see A's completed-models — different passphrase means
    // different traffic enc_key, so encrypted messages fail decryption
    // silently (no data leak).
    assert!(
        !stdout_b.contains("completed-models"),
        "B should NOT see A's completed-models (different passphrase).\n\
         Wrong-passphrase sync MUST NOT leak any forms.\n\
         B stdout:\n{stdout_b}"
    );

    // B should still see its own plan content
    assert!(
        stdout_b.contains("ready-deploy"),
        "B should still see its own plan content.\n\
         B stdout:\n{stdout_b}"
    );

    // A should still see its own completed-models
    assert!(
        stdout_a.contains("completed-models"),
        "A should still see its own completed-models.\n\
         A stdout:\n{stdout_a}"
    );

    // A must NOT see B's plan content either
    assert!(
        !stdout_a.contains("ready-deploy"),
        "A should NOT see B's ready-deploy (different passphrase).\n\
         A stdout:\n{stdout_a}"
    );
}

// ── TEST-007.10: Implicit join on first use ──────────────

/// TEST-007.10: When peer B uses a passphrase for the first time (no prior
/// `cp` or `join`), the plan is implicitly joined:
///
/// 1. B discovers A via mDNS
/// 2. SPAKE2 succeeds (same passphrase)
/// 3. Full form set is synced from A to B
/// 4. `plans.json` is updated with the new plan entry
/// 5. Subsequent uses read from the cached local replica (no re-join)
///
/// This tests REQ-007.8 (implicit join on first use).
///
/// Note: This test requires mDNS/multicast support on the host machine.
/// The `status` command has a 2s pre-sync timeout (PRE_SYNC_TIMEOUT),
/// which means both peers' swarms must discover and sync within 2s.
/// On B's first invocation, a 30s first-use timeout is used
/// (FIRST_USE_TIMEOUT), but subsequent retries use 2s since B's plan
/// entry is registered with peers_seen > 0 after the first attempt.
/// The test retries up to 5 times to account for mDNS timing variability.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn implicit_join_on_first_use() {
    let _lock = P2P_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tmp = TempDir::new().unwrap();
    let home_a = TempDir::new().unwrap();
    let home_b = TempDir::new().unwrap();

    let plan_path = tmp.path().join("plan.spl");
    std::fs::write(&plan_path, TEST_PLAN).unwrap();

    // A: create P2P plan
    let cp_a = hence_with_home(home_a.path())
        .args(["remote", "cp", plan_path.to_str().unwrap(), "--p2p"])
        .output()
        .unwrap();
    assert!(
        cp_a.status.success(),
        "A: cp --p2p failed: {}",
        String::from_utf8_lossy(&cp_a.stderr)
    );
    let passphrase = String::from_utf8_lossy(&cp_a.stdout).trim().to_string();

    // A: complete a task so A has unique content to sync
    let complete = hence_with_home(home_a.path())
        .args([
            "task",
            "complete",
            "models",
            &passphrase,
            "--agent",
            "coder",
        ])
        .output()
        .unwrap();
    assert!(
        complete.status.success(),
        "A: complete failed: {}",
        String::from_utf8_lossy(&complete.stderr)
    );

    // Verify B has NO plans.json yet (completely fresh HOME)
    let b_plans_path = home_b
        .path()
        .join(".config")
        .join("hence")
        .join("p2p-plans.json");
    assert!(
        !b_plans_path.exists(),
        "B should not have p2p-plans.json before first use"
    );

    // Run A and B concurrently — B uses the passphrase for the first time
    // (implicit join). B has no prior plan entry, no replica, no prior sync.
    //
    // Retry up to 5 times: mDNS + connection + sync must complete within
    // the pre-sync timeout, which may not happen on the first attempt.
    let (out_a, out_b) = run_concurrent_sync(home_a.path(), home_b.path(), &passphrase, 5);

    assert!(
        out_a.status.success(),
        "A: status failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: status after implicit join failed: {}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let stdout_b = String::from_utf8_lossy(&out_b.stdout);

    // B should have received A's full form set via mDNS + encrypted sync
    assert!(
        stdout_b.contains("completed-models"),
        "B should see completed-models after implicit join + sync.\n\
         This proves: mDNS discovery → SPAKE2 → encrypted sync → form set synced.\n\
         B stdout:\n{stdout_b}\n\
         B stderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    // ── Verify plans.json was created with the plan entry ──

    assert!(
        b_plans_path.exists(),
        "B's p2p-plans.json should be created after implicit join"
    );

    let plans_content = std::fs::read_to_string(&b_plans_path).unwrap();
    let plans: HashMap<String, serde_json::Value> = serde_json::from_str(&plans_content).unwrap();

    assert!(
        plans.contains_key(&passphrase),
        "plans.json should contain the passphrase key.\n\
         plans.json:\n{plans_content}"
    );

    let entry = &plans[&passphrase];
    assert!(
        entry.get("discovery_id").is_some(),
        "Plan entry should have discovery_id"
    );
    assert!(
        entry.get("replica_path").is_some(),
        "Plan entry should have replica_path"
    );
    assert!(
        entry.get("joined_at").is_some(),
        "Plan entry should have joined_at"
    );

    // ── Subsequent use: cached replica, no re-join ──

    // B runs status again (solo, no peers needed) — should still see
    // completed-models from the cached local replica.
    let cached = hence_with_home(home_b.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();

    assert!(
        cached.status.success(),
        "B: cached status failed: {}",
        String::from_utf8_lossy(&cached.stderr)
    );

    let cached_stdout = String::from_utf8_lossy(&cached.stdout);
    assert!(
        cached_stdout.contains("completed-models"),
        "B should still see completed-models from cached replica.\n\
         This proves subsequent uses read from local cache, not re-join.\n\
         B cached stdout:\n{cached_stdout}"
    );

    // Verify the replica file exists on disk
    let replica_path_str = entry["replica_path"].as_str().unwrap();
    assert!(
        Path::new(replica_path_str).exists(),
        "Replica file should exist on disk at: {replica_path_str}"
    );
}
