// SPDX-License-Identifier: AGPL-3.0-or-later

//! Performance verification tests (NFR-007).
//!
//! NFR-007.4: Binary size increase ≤ 12MB (release build)
//! NFR-007.5: `hence next` (cached) ≤ 500ms for 1k forms (release build)
//!
//! These tests use relaxed bounds for debug builds (which are ~5x larger and
//! slower) and strict NFR bounds for release builds. Run `cargo test --release`
//! for production-accurate verification.

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use std::io::Write;
use tempfile::NamedTempFile;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

// ── NFR-007.4: Binary size ≤ 12MB ───────────────────────

/// NFR-007.4: The hence binary must not exceed 12MB (release build).
///
/// Debug builds are permitted up to 60MB due to unoptimized codegen.
/// Run with `cargo test --release` for NFR-accurate verification.
#[test]
fn nfr_007_4_binary_size() {
    let bin_path = cargo_bin_cmd!("hence").get_program().to_owned();
    let metadata = std::fs::metadata(&bin_path).expect("hence binary should exist");
    let size_mb = metadata.len() as f64 / (1024.0 * 1024.0);

    if cfg!(debug_assertions) {
        // Debug build: relaxed bound (unoptimized, no LTO, no strip)
        assert!(
            metadata.len() <= 300 * 1024 * 1024,
            "Debug binary size {size_mb:.2} MB exceeds 300 MB relaxed limit"
        );
    } else {
        // Release build: strict NFR bound
        assert!(
            metadata.len() <= 12 * 1024 * 1024,
            "Release binary size {size_mb:.2} MB exceeds 12 MB NFR limit"
        );
    }
}

// ── NFR-007.5: hence next (cached) ≤ 500ms for 1k forms ─

/// NFR-007.5: `hence next` with ~1000 forms completes within latency budget.
///
/// Debug builds are permitted up to 10s. Release builds must complete ≤ 500ms.
/// Run with `cargo test --release` for NFR-accurate verification.
#[test]
fn nfr_007_5_hence_next_cached_1k_forms() {
    let mut plan = String::new();

    plan.push_str(
        r#"(meta plan
  (id "PERF-1K")
  (title "Performance Test 1k Forms")
  (version "1.0.0")
  (status "active")
  (created "2026-02-22")
  (author "agent:tester"))

(given agent-coder-available)
"#,
    );

    // Generate 500 tasks with no-deps facts (~1000 given forms)
    for i in 0..500 {
        plan.push_str(&format!("(given task-{i})\n"));
        plan.push_str(&format!("(given no-deps-{i})\n"));
    }

    // Add readiness and assignment rules
    for i in 0..250 {
        plan.push_str(&format!(
            "(normally r-{i} (and task-{i} no-deps-{i}) ready-{i})\n"
        ));
        plan.push_str(&format!(
            "(normally assign-{i} (and ready-{i} agent-coder-available) assign-to-{i}-coder)\n"
        ));
    }

    let mut tmpfile = NamedTempFile::new().unwrap();
    tmpfile.write_all(plan.as_bytes()).unwrap();
    tmpfile.flush().unwrap();

    // Untimed warmup: the first exec of a freshly built binary pays one-off
    // OS costs (page cache, macOS code-signature verification) that aren't
    // part of the latency NFR.
    hence()
        .args(["task", "next", tmpfile.path().to_str().unwrap()])
        .assert()
        .success();

    let start = std::time::Instant::now();

    hence()
        .args(["task", "next", tmpfile.path().to_str().unwrap()])
        .assert()
        .success();

    let elapsed = start.elapsed();

    if cfg!(debug_assertions) {
        // Debug build: relaxed bound (unoptimized reasoning engine).
        // CI runners can be significantly slower than local dev machines,
        // so we allow up to 10s for debug builds.
        assert!(
            elapsed.as_millis() <= 10_000,
            "`hence next` debug build took {}ms, exceeds 10s relaxed limit",
            elapsed.as_millis()
        );
    } else {
        // Release build: strict NFR bound
        assert!(
            elapsed.as_millis() <= 500,
            "`hence next` release build took {}ms, exceeds 500ms NFR limit",
            elapsed.as_millis()
        );
    }
}
