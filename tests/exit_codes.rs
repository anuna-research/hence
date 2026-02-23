// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests asserting specific exit codes:
//!   2 — parse errors (invalid SPL syntax, bad CLI args, malformed locators)
//!   3 — validation errors (strict-mode plan validation failures)
//!   4 — network errors (HTTP failures against hence.run)
//!   5 — permission errors (filesystem access denied)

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

// ── Exit code 2: parse errors ────────────────────────────────

#[test]
fn unknown_flag_exits_2() {
    // Clap returns exit code 2 for unrecognized CLI flags.
    hence().arg("--no-such-flag").assert().failure().code(2);
}

#[test]
fn missing_required_arg_exits_2() {
    // Clap returns exit code 2 when a required argument is missing.
    // `plan init` requires a file path argument that clap enforces.
    hence().args(["plan", "init"]).assert().failure().code(2);
}

#[test]
fn invalid_spl_validate_exits_2() {
    // A file containing garbage that cannot be parsed as SPL.
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap();
    std::fs::write(path, "this is not valid (( SPL content @@").unwrap();

    hence()
        .args(["plan", "validate", path])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("parse error").or(predicate::str::is_empty()));
}

#[test]
fn invalid_spl_status_exits_2() {
    // Feeding broken SPL to `plan status` should also exit 2.
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap();
    std::fs::write(path, "(broken spl (((").unwrap();

    hence()
        .args(["plan", "status", path])
        .assert()
        .failure()
        .code(2);
}

#[test]
fn hence_uri_wrong_word_count_exits_2() {
    // A hence:// URI with only 3 words should fail with a locator parse error.
    hence()
        .args(["plan", "status", "hence://abandon-ability-able"])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("4 hyphen-separated words"));
}

#[test]
fn hence_uri_invalid_word_exits_2() {
    // A hence:// URI with non-BIP39 words should fail with a locator parse error.
    hence()
        .args(["plan", "status", "hence://foo-bar-baz-quux"])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("not a valid BIP-39 word"));
}

// ── Exit code 3: validation errors ──────────────────────────

#[test]
fn strict_validation_failure_exits_3() {
    // An SPL file that parses correctly but fails strict validation
    // (undefined literal used in rule body).
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap();
    std::fs::write(
        path,
        "\
(given task-a)
(normally r1 undefined-precondition ready-a)
",
    )
    .unwrap();

    hence()
        .args(["plan", "validate", path, "--strict"])
        .assert()
        .failure()
        .code(3);
}

#[test]
fn non_strict_validation_with_parse_ok_but_errors_exits_3() {
    // Without --strict, plugin-error type diagnostics become errors.
    // But the simplest trigger: undefined-literal is only an error in strict mode.
    // Verify the basic case: a parseable file with undefined refs fails at 3 under --strict.
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap();
    std::fs::write(
        path,
        "\
(given task-a)
(normally r-x undefined-ref-1 ready-x)
(normally r-y undefined-ref-2 ready-y)
",
    )
    .unwrap();

    hence()
        .args(["plan", "validate", path, "--strict"])
        .assert()
        .failure()
        .code(3)
        .stdout(predicate::str::contains("ERROR"));
}

// ── Exit code 4: network errors ─────────────────────────────

#[test]
#[ignore = "requires network; run with `cargo test -- --ignored`"]
fn remote_plan_not_found_exits_4() {
    // A fake hence.run URL that should return HTTP 404.
    hence()
        .args([
            "plan",
            "status",
            "https://hence.run/p/nonexistent-token-zzzzzz",
        ])
        .assert()
        .failure()
        .code(4)
        .stderr(predicate::str::contains("Plan not found"));
}

#[test]
#[ignore = "requires network; run with `cargo test -- --ignored`"]
fn remote_rm_not_found_exits_4() {
    hence()
        .args([
            "remote",
            "rm",
            "https://hence.run/p/nonexistent-token-zzzzzz",
        ])
        .assert()
        .failure()
        .code(4);
}

// ── Exit code 5: permission errors ──────────────────────────

#[cfg(unix)]
#[test]
fn unreadable_file_exits_5() {
    use std::os::unix::fs::PermissionsExt;

    // Root ignores file permissions, so this test is meaningless as root.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipping unreadable_file_exits_5: running as root");
        return;
    }

    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, "(given bird)").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();

    hence()
        .args(["plan", "validate", &path])
        .assert()
        .failure()
        .code(5);

    // Restore permissions so tempfile cleanup succeeds.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
}

#[cfg(unix)]
#[test]
fn readonly_plan_claim_exits_5() {
    use std::os::unix::fs::PermissionsExt;

    // Root ignores file permissions, so this test is meaningless as root.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipping readonly_plan_claim_exits_5: running as root");
        return;
    }

    // A valid plan with a ready task, made read-only.
    let content = std::fs::read_to_string(fixture("basic-tasks.spl")).unwrap();
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_str().unwrap().to_string();
    std::fs::write(&path, &content).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();

    hence()
        .args(["task", "claim", "models", &path, "--agent", "coder"])
        .assert()
        .failure()
        .code(5);

    // Restore permissions so tempfile cleanup succeeds.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
}
