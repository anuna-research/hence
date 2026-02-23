// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for help, version, and --no-color flag behaviour.

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

// ── Bare invocation ──────────────────────────────────────

#[test]
fn bare_hence_shows_help() {
    // Running `hence` with no arguments should display curated help text
    // (clap prints help to stderr when a required subcommand is missing).
    hence()
        .assert()
        .failure()
        .stderr(predicate::str::contains("multi-agent LLM plan coordination"))
        .stderr(predicate::str::contains("Usage:"))
        .stderr(predicate::str::contains("Commands:"));
}

// ── --help / -h ──────────────────────────────────────────

#[test]
fn help_flag_shows_help() {
    hence()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("multi-agent LLM plan coordination"))
        .stdout(predicate::str::contains("hence.run/docs"));
}

#[test]
fn short_help_flag_shows_help() {
    hence()
        .arg("-h")
        .assert()
        .success()
        .stdout(predicate::str::contains("multi-agent LLM plan coordination"));
}

#[test]
fn help_lists_subcommands() {
    hence()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("status"))
        .stdout(predicate::str::contains("board"))
        .stdout(predicate::str::contains("validate"));
}

// ── --version ────────────────────────────────────────────

#[test]
fn version_flag_prints_semver() {
    // --version should print "hence <semver>" and exit 0.
    hence()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"^hence \d+\.\d+\.\d+\s*$").unwrap());
}

// ── --no-color suppresses ANSI ───────────────────────────

#[test]
fn no_color_flag_suppresses_ansi_in_help() {
    let output = hence()
        .args(["--no-color", "--help"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // ESC [ is the ANSI escape introducer (\x1b[)
    assert!(
        !stdout.contains("\x1b["),
        "stdout should not contain ANSI escape codes, got: {stdout}"
    );
    assert!(
        !stderr.contains("\x1b["),
        "stderr should not contain ANSI escape codes, got: {stderr}"
    );
}

#[test]
fn no_color_env_suppresses_ansi_in_help() {
    let output = hence()
        .env("NO_COLOR", "1")
        .arg("--help")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("\x1b["),
        "stdout should not contain ANSI escape codes when NO_COLOR=1"
    );
}
