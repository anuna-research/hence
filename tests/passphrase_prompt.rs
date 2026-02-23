// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for passphrase TTY prompt (stdin reading).
//!
//! In the test harness stdin is never a TTY, so these tests exercise the
//! piped-stdin code path.

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn hence() -> Command {
    Command::from(cargo_bin_cmd!("hence"))
}

/// `hence remote forget` with empty stdin (no passphrase) should fail.
#[test]
fn forget_no_arg_empty_stdin_fails() {
    hence()
        .args(["remote", "forget"])
        .write_stdin("")
        .assert()
        .failure()
        .stderr(predicate::str::contains("No passphrase"));
}

/// `hence remote forget` reading passphrase from piped stdin (plan won't exist,
/// but the error message proves the passphrase was read correctly).
#[test]
fn forget_reads_passphrase_from_pipe() {
    hence()
        .args(["remote", "forget"])
        .write_stdin("alpha-bravo-charlie-delta\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("alpha-bravo-charlie-delta"));
}

/// Whitespace around the piped passphrase is trimmed.
#[test]
fn forget_trims_piped_passphrase() {
    hence()
        .args(["remote", "forget"])
        .write_stdin("  alpha-bravo-charlie-delta  \n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("alpha-bravo-charlie-delta"));
}

/// Explicit CLI argument still works (no stdin needed).
#[test]
fn forget_cli_arg_takes_precedence() {
    hence()
        .args(["remote", "forget", "alpha-bravo-charlie-delta"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("alpha-bravo-charlie-delta"));
}
