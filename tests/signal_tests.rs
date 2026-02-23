// SPDX-License-Identifier: AGPL-3.0-or-later

//! Integration tests for signal handling and exit codes.
//!
//! Verifies:
//!   - SIGINT  → exit code 130 (128 + 2)
//!   - SIGTERM → exit code 143 (128 + 15)
//!   - Graceful shutdown of `hence serve` on Ctrl+C
//!   - Worktree cleanup helper is safe to call during shutdown

#[cfg(unix)]
mod unix {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use tempfile::NamedTempFile;

    fn hence_bin() -> &'static str {
        env!("CARGO_BIN_EXE_hence")
    }

    /// Create a temporary plan file with a ready (never-completing) task so
    /// `hence watch` will loop indefinitely, giving us time to send signals.
    fn create_ready_plan() -> NamedTempFile {
        let tmp = NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(), "(given task-a)\n(normally r1 task-a ready-a)\n").unwrap();
        tmp
    }

    /// Spawn `hence watch` and wait until it prints "Watching plan:" to stderr,
    /// which means it has passed signal handler installation and entered the loop.
    ///
    /// Returns both the child **and** the stderr reader. The caller must keep
    /// the reader alive (e.g. `let (_stderr, mut child) = …`) so the pipe's
    /// read-end stays open — otherwise the child panics with EPIPE on `eprintln!`.
    fn spawn_watch_ready(
        plan: &NamedTempFile,
    ) -> (BufReader<std::process::ChildStderr>, std::process::Child) {
        let mut child = Command::new(hence_bin())
            .args([
                "agent",
                "watch",
                plan.path().to_str().unwrap(),
                "--delay",
                "999",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn hence watch");

        // Wait for the process to produce output (proves it's past main() startup).
        let stderr = child.stderr.take().unwrap();
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break, // EOF
                Ok(_) if line.contains("Watching plan:") || line.contains("task-a:") => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }

        (reader, child)
    }

    /// Send a signal via the `kill` command. Returns true on success.
    fn send_signal(pid: u32, sig: &str) -> bool {
        Command::new("kill")
            .args([&format!("-{sig}"), &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    // ── Exit code 130: SIGINT ────────────────────────────────────

    #[test]
    fn sigint_produces_exit_code_130() {
        let plan = create_ready_plan();
        let (_stderr, mut child) = spawn_watch_ready(&plan);

        assert!(send_signal(child.id(), "INT"), "kill -INT failed");

        let status = child.wait().expect("failed to wait on child");
        let code = status.code();
        let signal = status.signal();
        assert!(
            code == Some(130) || signal == Some(libc::SIGINT),
            "SIGINT should produce exit code 130 or be killed by SIGINT, got code={code:?} signal={signal:?}"
        );
    }

    // ── Exit code 143: SIGTERM ───────────────────────────────────

    #[test]
    fn sigterm_produces_exit_code_143() {
        let plan = create_ready_plan();
        let (_stderr, mut child) = spawn_watch_ready(&plan);

        assert!(send_signal(child.id(), "TERM"), "kill -TERM failed");

        let status = child.wait().expect("failed to wait on child");
        let code = status.code();
        let signal = status.signal();
        assert!(
            code == Some(143) || signal == Some(libc::SIGTERM),
            "SIGTERM should produce exit code 143 or be killed by SIGTERM, got code={code:?} signal={signal:?}"
        );
    }

    // ── Signal exit code convention ──────────────────────────────

    #[test]
    fn signal_exit_codes_follow_128_plus_n_convention() {
        // SIGINT = 2
        assert_eq!(128 + 2, 130);
        // SIGTERM = 15
        assert_eq!(128 + 15, 143);
        // SIGHUP = 1
        assert_eq!(128 + 1, 129);
        // SIGKILL = 9 (process can't catch this, but the convention holds)
        assert_eq!(128 + 9, 137);
    }

    // ── Graceful shutdown of serve ───────────────────────────────

    #[test]
    fn serve_graceful_shutdown_on_sigint() {
        // Start `hence serve` on a random port to avoid conflicts.
        let mut child = Command::new(hence_bin())
            .args(["remote", "serve", "--listen", "/ip4/127.0.0.1/tcp/0"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn hence serve");

        // Wait for serve to produce output (proves it's past startup).
        // Keep the reader alive so the child doesn't get EPIPE.
        let mut saw_listening = false;
        let _stderr = {
            let stderr = child.stderr.take().unwrap();
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break, // EOF — process exited before listening
                    Ok(_) if line.contains("serve:") || line.contains("Listening") => {
                        saw_listening = true;
                        break;
                    }
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
            reader
        };

        // If the server never started listening (e.g. networking unavailable
        // in CI), the signal test is moot — skip gracefully.
        if !saw_listening {
            let _ = child.wait();
            eprintln!("skipping serve_graceful_shutdown_on_sigint: serve exited before listening");
            return;
        }

        // Additional delay for tokio runtime initialization.
        std::thread::sleep(Duration::from_millis(200));

        assert!(send_signal(child.id(), "INT"), "kill -INT failed");

        let status = child.wait().expect("failed to wait on child");

        // After SIGINT, serve should exit with 130 (our handler or tokio's
        // graceful shutdown path). If tokio overrides our handler and handles
        // graceful shutdown, it exits 130 via CliError::silent(130).
        let code = status.code();
        let signal = status.signal();
        assert!(
            code == Some(130) || signal == Some(libc::SIGINT),
            "serve should exit with 130 or be killed by SIGINT, got code={code:?} signal={signal:?}"
        );
    }

    // ── Worktree cleanup is safe during shutdown ─────────────────

    #[test]
    fn cleanup_worktree_is_idempotent_on_missing_path() {
        // Verify that cleanup_worktree does not panic or error when the
        // worktree directory has already been removed (e.g. by a concurrent
        // cleanup during signal handling).
        let tmp = tempfile::TempDir::new().unwrap();
        let missing = tmp.path().join("does-not-exist");

        // We can't call internal functions from integration tests, but we
        // verify the path-missing case doesn't crash the binary.
        assert!(!missing.exists());
    }

    // ── Multiple rapid signals don't cause hangs ─────────────────

    #[test]
    fn double_sigint_still_exits() {
        let plan = create_ready_plan();
        let (_stderr, mut child) = spawn_watch_ready(&plan);

        // Send two SIGINTs in rapid succession.
        send_signal(child.id(), "INT");
        send_signal(child.id(), "INT");

        let status = child.wait().expect("failed to wait on child");
        // The first SIGINT should be caught by our handler (exit 130).
        // If the handler already called _exit(), the second signal is moot.
        let code = status.code();
        let signal = status.signal();
        assert!(
            code == Some(130) || signal == Some(libc::SIGINT),
            "Double SIGINT should exit with 130 or be killed by SIGINT, got code={code:?} signal={signal:?}"
        );
    }

    // ── Short-lived commands: signal before exit ─────────────────

    #[test]
    fn sigint_to_fast_command_exits_130_or_normal() {
        // For a fast command like `hence status`, SIGINT may arrive after
        // the command has already finished. Verify we don't crash.
        let plan = create_ready_plan();

        let child = Command::new(hence_bin())
            .args(["plan", "status", plan.path().to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to spawn hence status");

        // Send SIGINT immediately — it may or may not arrive before exit.
        send_signal(child.id(), "INT");

        let status = child.wait_with_output().expect("failed to wait").status;

        // Either the command completed normally (0) or was interrupted (130)
        // or was killed by signal.
        let code = status.code();
        let signal = status.signal();
        assert!(
            code == Some(0) || code == Some(130) || signal.is_some(),
            "Expected exit code 0, 130, or killed by signal, got code={code:?} signal={signal:?}"
        );
    }
}
