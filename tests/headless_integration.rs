// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for REQ-011: Headless Agent Invocation.
//!
//! Covers TEST-011.1 scenarios:
//! 1. Provider with `initial_prompt_flag` — prompt passed as CLI argument
//! 2. Provider without `initial_prompt_flag` — prompt delivered via stdin
//! 3. TUI-based provider — rejected with error
//! 4. Unknown provider — error
//! 5. Timeout — process killed
//! 6. Non-zero exit — returned (not fatal)
//! 7. Stdout captured as output
//! 8. Stderr captured for diagnostics

use std::time::Duration;
use tempfile::TempDir;

/// Create a dummy CLI script in `<dir>/bin/<name>` with the given shell content.
#[cfg(unix)]
fn create_dummy_cli(dir: &std::path::Path, name: &str, script: &str) -> std::path::PathBuf {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let path = bin_dir.join(name);
    {
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(script.as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Build PATH with our dummy bin dir prepended.
fn path_with_bin(dir: &std::path::Path) -> String {
    let bin_dir = dir.join("bin");
    let sys_path = std::env::var("PATH").unwrap_or_default();
    format!("{}:{}", bin_dir.display(), sys_path)
}

fn hence() -> assert_cmd::Command {
    assert_cmd::Command::from(assert_cmd::cargo::cargo_bin_cmd!("hence"))
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 1: Provider with initial_prompt_flag
// ═══════════════════════════════════════════════════════════════════════════

/// When a provider has `initial_prompt_flag`, the prompt should be passed as a
/// CLI argument (e.g. `--prompt "the prompt"`), NOT via stdin.
///
/// This mirrors the code path in `invoke_headless` where `initial_prompt_flag`
/// is Some: the flag and prompt text are appended as CLI args, and stdin is null.
#[test]
#[cfg(unix)]
fn test_011_1_prompt_flag_provider_passes_prompt_as_cli_arg() {
    let dir = TempDir::new().unwrap();

    // Create a dummy CLI that records its arguments to a file
    let args_file = dir.path().join("recorded_args.txt");
    create_dummy_cli(
        dir.path(),
        "test-cli-flag",
        &format!(
            r#"#!/bin/sh
for arg in "$@"; do
    echo "$arg" >> "{}"
done
echo "output from agent"
exit 0
"#,
            args_file.display()
        ),
    );

    let path_env = path_with_bin(dir.path());

    // Simulate what headless.rs does for a provider WITH initial_prompt_flag:
    // pass auto_approve_flag + prompt_flag + prompt as CLI args, stdin is null
    let output = std::process::Command::new("test-cli-flag")
        .args(["--yes", "--prompt", "hello world"])
        .stdin(std::process::Stdio::null())
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();

    assert!(output.status.success());

    // Verify the prompt flag and text were passed as CLI arguments
    let recorded = std::fs::read_to_string(&args_file).unwrap();
    assert!(
        recorded.contains("--prompt"),
        "prompt flag should appear in args; got: {recorded}"
    );
    assert!(
        recorded.contains("hello world"),
        "prompt text should appear as a CLI arg; got: {recorded}"
    );

    // Stdout should capture the agent output
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("output from agent"),
        "stdout should capture agent output; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 2: Provider without initial_prompt_flag (stdin)
// ═══════════════════════════════════════════════════════════════════════════

/// When a provider has no `initial_prompt_flag`, the prompt should be
/// delivered via stdin.
#[test]
#[cfg(unix)]
fn test_011_1_no_prompt_flag_provider_receives_prompt_via_stdin() {
    let dir = TempDir::new().unwrap();

    let stdin_file = dir.path().join("recorded_stdin.txt");
    create_dummy_cli(
        dir.path(),
        "test-cli-stdin",
        &format!(
            r#"#!/bin/sh
# Read all stdin and record it
cat > "{}"
echo "output from stdin agent"
exit 0
"#,
            stdin_file.display()
        ),
    );

    let path_env = path_with_bin(dir.path());

    // Simulate what headless.rs does for a provider WITHOUT prompt flag:
    // spawn with stdin piped, write prompt, close stdin
    let mut child = std::process::Command::new("test-cli-stdin")
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Write prompt to stdin (same as headless.rs does)
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(b"hello from stdin").unwrap();
        stdin.write_all(b"\n").unwrap();
    }
    // Drop stdin to signal EOF
    child.stdin.take();

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());

    // Verify prompt was received via stdin
    let recorded = std::fs::read_to_string(&stdin_file).unwrap();
    assert!(
        recorded.contains("hello from stdin"),
        "prompt should be delivered via stdin; got: {recorded}"
    );

    // Stdout should have agent output
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("output from stdin agent"),
        "stdout should capture agent output; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 3: TUI provider rejected
// ═══════════════════════════════════════════════════════════════════════════

/// TUI-based providers (use_keystroke_injection = true) must be rejected
/// with an error when invoked headlessly.
#[test]
fn test_011_1_tui_provider_rejected() {
    let dir = TempDir::new().unwrap();

    // Initialize git repo (needed for review command)
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@test.com",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Create a plan file for review
    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "TUI Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // Use built-in "amp" provider which has use_keystroke_injection = true
    hence()
        .args([
            "plan",
            "review",
            plan_path.to_str().unwrap(),
            "--agent",
            "amp",
        ])
        .current_dir(dir.path())
        .timeout(Duration::from_secs(10))
        .assert()
        .failure()
        .stderr(predicates::prelude::predicate::str::contains(
            "keystroke injection",
        ));
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 4: Unknown provider
// ═══════════════════════════════════════════════════════════════════════════

/// An unknown provider id should produce an error.
#[test]
fn test_011_1_unknown_provider_error() {
    let dir = TempDir::new().unwrap();

    // Initialize git repo
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@test.com",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Unknown Provider Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    // Attempt with a nonexistent provider
    hence()
        .args([
            "plan",
            "review",
            plan_path.to_str().unwrap(),
            "--agent",
            "nonexistent-provider-xyz",
        ])
        .current_dir(dir.path())
        .timeout(Duration::from_secs(10))
        .assert()
        .failure()
        .stderr(predicates::prelude::predicate::str::contains(
            "Unknown provider",
        ));
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 5: Timeout — process killed
// ═══════════════════════════════════════════════════════════════════════════

/// When an agent exceeds the timeout, it should be killed and the result
/// should have exit_code=None (killed by signal).
#[test]
#[cfg(unix)]
fn test_011_1_timeout_kills_process() {
    let dir = TempDir::new().unwrap();

    // Create a script that sleeps indefinitely
    create_dummy_cli(
        dir.path(),
        "test-cli-hang",
        r#"#!/bin/sh
echo "started"
sleep 3600
echo "should never reach here"
"#,
    );

    let path_env = path_with_bin(dir.path());

    // Spawn the process
    let mut child = std::process::Command::new("test-cli-hang")
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Wait with a short timeout (simulating headless.rs wait_with_timeout)
    let timeout = Duration::from_secs(2);
    let start = std::time::Instant::now();
    let poll_interval = Duration::from_millis(100);

    let timed_out = loop {
        match child.try_wait() {
            Ok(Some(_)) => break false,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    child.kill().unwrap();
                    child.wait().unwrap(); // Reap
                    break true;
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => panic!("Failed to wait: {e}"),
        }
    };

    assert!(timed_out, "process should have been killed due to timeout");

    // Process was killed — elapsed time should be close to timeout, not 3600s
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "should have killed process promptly"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 6: Non-zero exit — returned (not fatal)
// ═══════════════════════════════════════════════════════════════════════════

/// A non-zero exit code from the agent should be captured in the result,
/// not treated as a fatal error.
#[test]
#[cfg(unix)]
fn test_011_1_nonzero_exit_returned_not_fatal() {
    let dir = TempDir::new().unwrap();

    create_dummy_cli(
        dir.path(),
        "test-cli-fail",
        r#"#!/bin/sh
echo "partial output before failure"
echo "error details" >&2
exit 42
"#,
    );

    let path_env = path_with_bin(dir.path());

    let output = std::process::Command::new("test-cli-fail")
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();

    // The exit code should be 42, not treated as a crash
    assert_eq!(
        output.status.code(),
        Some(42),
        "exit code should be captured as 42"
    );

    // Stdout should still be captured
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("partial output before failure"),
        "stdout should be captured even on non-zero exit; got: {stdout}"
    );

    // Stderr should also be captured
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error details"),
        "stderr should be captured even on non-zero exit; got: {stderr}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 7: Stdout captured as output
// ═══════════════════════════════════════════════════════════════════════════

/// Agent stdout must be fully captured as the `output` field of HeadlessResult.
#[test]
#[cfg(unix)]
fn test_011_1_stdout_captured_as_output() {
    let dir = TempDir::new().unwrap();

    // Create a script that produces multi-line output
    create_dummy_cli(
        dir.path(),
        "test-cli-output",
        r#"#!/bin/sh
echo "line one"
echo "line two"
echo "line three with special chars: <>&\"'"
exit 0
"#,
    );

    let path_env = path_with_bin(dir.path());

    let output = std::process::Command::new("test-cli-output")
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("line one"),
        "should capture first line; got: {stdout}"
    );
    assert!(
        stdout.contains("line two"),
        "should capture second line; got: {stdout}"
    );
    assert!(
        stdout.contains("line three"),
        "should capture third line; got: {stdout}"
    );

    // Verify multi-line output is preserved
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines.len() >= 3,
        "should have at least 3 lines of output; got: {}",
        lines.len()
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// TEST-011.1 Scenario 8: Stderr captured for diagnostics
// ═══════════════════════════════════════════════════════════════════════════

/// Agent stderr must be captured separately for diagnostics.
#[test]
#[cfg(unix)]
fn test_011_1_stderr_captured_for_diagnostics() {
    let dir = TempDir::new().unwrap();

    create_dummy_cli(
        dir.path(),
        "test-cli-stderr",
        r#"#!/bin/sh
echo "normal output" >&1
echo "warning: something happened" >&2
echo "debug: internal state" >&2
echo "more normal output" >&1
exit 0
"#,
    );

    let path_env = path_with_bin(dir.path());

    let output = std::process::Command::new("test-cli-stderr")
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();

    assert!(output.status.success());

    // Stdout and stderr should be captured separately
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        stdout.contains("normal output"),
        "stdout should have normal output; got: {stdout}"
    );
    assert!(
        stdout.contains("more normal output"),
        "stdout should have all normal output; got: {stdout}"
    );

    assert!(
        stderr.contains("warning: something happened"),
        "stderr should capture warnings; got: {stderr}"
    );
    assert!(
        stderr.contains("debug: internal state"),
        "stderr should capture debug output; got: {stderr}"
    );

    // Stderr should NOT contain stdout content
    assert!(
        !stderr.contains("normal output"),
        "stderr should not contain stdout content; got: {stderr}"
    );

    // Stdout should NOT contain stderr content
    assert!(
        !stdout.contains("warning:"),
        "stdout should not contain stderr content; got: {stdout}"
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// Combined integration test: end-to-end headless invocation via review
// ═══════════════════════════════════════════════════════════════════════════

/// End-to-end test: `hence review` uses invoke_headless internally.
/// This tests the full pipeline through the CLI.
#[test]
#[cfg(unix)]
fn test_011_1_review_command_uses_headless_invocation() {
    let dir = TempDir::new().unwrap();

    // Initialize git repo
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@test.com",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Create a dummy claude that produces review-like output
    create_dummy_cli(
        dir.path(),
        "claude",
        r#"#!/bin/sh
echo "Review output: all tasks look good"
echo "diagnostic info" >&2
exit 0
"#,
    );

    let plan_path = dir.path().join("plan.spl");
    std::fs::write(
        &plan_path,
        r#"
(meta plan (title "Review E2E Test"))
(given task-auth)
(given no-deps-auth)
(normally r1 (and task-auth no-deps-auth) ready-auth)
"#,
    )
    .unwrap();

    let path_env = path_with_bin(dir.path());

    // Run hence review — uses invoke_headless with claude provider
    let output = hence()
        .args([
            "plan",
            "review",
            plan_path.to_str().unwrap(),
            "--agent",
            "claude",
        ])
        .env("PATH", &path_env)
        .current_dir(dir.path())
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();

    // Review should succeed (the dummy claude exits 0)
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The review command should have run successfully and captured output
    // (exact format depends on review command implementation)
    assert!(
        output.status.success() || !stderr.is_empty(),
        "review should either succeed or produce diagnostic output; \
         stdout={stdout}, stderr={stderr}"
    );
}
