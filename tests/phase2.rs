// SPDX-License-Identifier: AGPL-3.0-or-later

//! Phase 2 integration tests.
//!
//! TEST-007.2:  LAN peer discovery and sync
//! TEST-007.12: Offline write with sync on reconnection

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

/// Run concurrent `hence status` on two HOMEs and return B's stdout.
///
/// mDNS peer discovery on the same machine can take longer than the
/// standard pre-sync timeout. Cold-start peers (never synced) use a 5s
/// timeout to give mDNS discovery and Noise handshake enough time.
/// This helper retries up to `max_attempts` times, staggering A's start
/// by 500ms so its mDNS listener is registered before B begins querying.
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

        // Start A first so its mDNS listener is ready when B queries.
        // Use HENCE_SYNC_TIMEOUT=10 to give mDNS discovery + Noise
        // handshake enough time (default 2-5s can be tight on some hosts).
        let handle_a = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_a.to_str().unwrap())
                .env("HENCE_SYNC_TIMEOUT", "10")
                .env("HENCE_SYNC_DEBUG", "1")
                .args(["plan", "status", &pp_a])
                .output()
                .unwrap()
        });

        // Stagger B by 500ms to let A's mDNS register and listen
        std::thread::sleep(Duration::from_millis(500));

        let handle_b = std::thread::spawn(move || {
            std::process::Command::new(hence_bin())
                .env("HOME", path_b.to_str().unwrap())
                .env("HENCE_SYNC_TIMEOUT", "10")
                .env("HENCE_SYNC_DEBUG", "1")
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

        let stderr_a = String::from_utf8_lossy(&out_a.as_ref().unwrap().stderr);
        let stderr_b = String::from_utf8_lossy(&out_b.as_ref().unwrap().stderr);
        eprintln!(
            "  sync attempt {attempt}/{max_attempts}: B hasn't received forms yet, retrying…"
        );
        eprintln!("  A stderr:\n{stderr_a}");
        eprintln!("  B stderr:\n{stderr_b}");
        // Brief pause between retries to let OS clean up sockets
        std::thread::sleep(Duration::from_millis(500));
    }

    (out_a.unwrap(), out_b.unwrap())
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

/// Standard test plan with tasks, dependencies, and assignment rules.
const TEST_PLAN: &str = r#"(meta plan
  (id "TEST-P2")
  (title "Phase 2 Test Plan")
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

// ── TEST-007.2: LAN peer discovery and sync ─────────────

/// TEST-007.2: Two hence processes on the same machine share a P2P plan via
/// the same passphrase. A form appended by process A appears in process B's
/// replica within 5 seconds via mDNS discovery and set-union sync.
///
/// Requires mDNS/multicast support on the host machine.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn lan_peer_discovery_and_sync() {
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

    // B: clone A's plan setup (B starts with the same initial content)
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // A: complete a task (offline — no peers yet, but form persists locally)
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

    // A now has completed-models; B does not.
    // Run concurrent status commands — both ephemeral swarms are alive
    // simultaneously, enabling mDNS peer discovery and set-union sync.
    // Retry up to 3 times since mDNS + connection setup may exceed the 2s
    // pre-sync timeout on the first attempt.
    let (out_a, out_b) = run_concurrent_sync(home_a.path(), home_b.path(), &passphrase, 3);

    assert!(
        out_a.status.success(),
        "A: concurrent status failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    assert!(
        out_b.status.success(),
        "B: concurrent status failed: {}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let stdout_b = String::from_utf8_lossy(&out_b.stdout);

    // B should see completed-models synced from A via mDNS + set-union sync
    assert!(
        stdout_b.contains("completed-models"),
        "B's status should contain completed-models after LAN sync.\n\
         B stdout:\n{stdout_b}\n\
         B stderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );
}

// ── TEST-007.12: Offline write with sync on reconnection ─

/// TEST-007.12: `complete` succeeds offline with a warning about local-only
/// changes, and the form syncs to a peer when the network becomes available.
///
/// Phase 1: complete task offline → verify success, warning, local persistence.
/// Phase 2: second peer appears → concurrent sync → form propagates.
#[test]
#[ignore = "requires mDNS; run with `make test-p2p`"]
fn offline_write_with_sync_on_reconnection() {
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
    assert!(cp_a.status.success());
    let passphrase = String::from_utf8_lossy(&cp_a.stdout).trim().to_string();

    // Clone BEFORE completion so B starts with the original content
    clone_p2p_plan(home_a.path(), home_b.path(), &passphrase);

    // ── Phase 1: offline write succeeds with warning ──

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

    // Command succeeds despite no peers available
    assert!(
        complete.status.success(),
        "complete should succeed offline.\nstderr: {}",
        String::from_utf8_lossy(&complete.stderr)
    );

    // Warning about offline mode is printed to stderr
    let stderr = String::from_utf8_lossy(&complete.stderr);
    assert!(
        stderr.contains("no peers"),
        "Should warn 'no peers found' when completing offline.\nstderr:\n{stderr}"
    );

    // Form persisted locally — verify via status
    let status_a = hence_with_home(home_a.path())
        .args(["plan", "status", &passphrase])
        .output()
        .unwrap();
    assert!(status_a.status.success());
    let stdout_a = String::from_utf8_lossy(&status_a.stdout);
    assert!(
        stdout_a.contains("completed-models"),
        "A should have completed-models persisted locally.\nA stdout:\n{stdout_a}"
    );

    // ── Phase 2: sync on reconnection ──
    //
    // B was cloned with the original plan (no completion).
    // Running concurrent commands makes both swarms discoverable via mDNS,
    // simulating "network returns" as a peer becomes available.
    let (_out_a, out_b) = run_concurrent_sync(home_a.path(), home_b.path(), &passphrase, 3);

    assert!(
        out_b.status.success(),
        "B: status failed after reconnection: {}",
        String::from_utf8_lossy(&out_b.stderr)
    );

    let stdout_b = String::from_utf8_lossy(&out_b.stdout);

    // B should see the form that A wrote offline, now synced via mDNS
    assert!(
        stdout_b.contains("completed-models"),
        "B should see completed-models after reconnection sync.\n\
         B stdout:\n{stdout_b}\n\
         B stderr:\n{}",
        String::from_utf8_lossy(&out_b.stderr)
    );
}
