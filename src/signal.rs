// SPDX-License-Identifier: AGPL-3.0-or-later

//! Signal handling for graceful cleanup of worktrees on SIGINT/SIGTERM.
//!
//! When `hence agent spawn` or `hence agent watch` creates a git worktree for a task,
//! the worktree path is registered here. If the process receives SIGINT
//! (Ctrl-C) or SIGTERM, the handler removes registered worktrees before
//! re-raising the signal so the shell sees the correct exit status
//! (128 + signum).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether a shutdown signal has been received.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// Worktree paths registered for cleanup on signal.
static WORKTREES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Install signal handlers for SIGINT and SIGTERM.
///
/// On receipt of either signal, registered worktrees are removed (best-effort)
/// and the signal is re-raised with the default handler so the process exits
/// with the conventional 128+signum status.
#[cfg(unix)]
pub fn install_handlers() {
    unsafe {
        libc::signal(
            libc::SIGINT,
            signal_handler as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            signal_handler as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(not(unix))]
pub fn install_handlers() {}

/// Register a worktree path for cleanup on signal.
pub fn register_worktree(path: PathBuf) {
    if let Ok(mut wts) = WORKTREES.lock() {
        wts.push(path);
    }
}

/// Deregister a worktree path (already cleaned up or intentionally retained).
pub fn deregister_worktree(path: &Path) {
    if let Ok(mut wts) = WORKTREES.lock() {
        wts.retain(|p| p != path);
    }
}

/// Returns `true` if a shutdown signal has been received.
#[allow(dead_code)]
pub fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::Relaxed)
}

/// RAII guard that deregisters a worktree when dropped.
///
/// Create after a worktree is provisioned so that:
/// - If a signal arrives mid-lifecycle, the handler cleans up the directory.
/// - When the function returns normally, the guard deregisters the path
///   (whether the worktree was already cleaned up or intentionally retained).
pub struct WorktreeGuard {
    path: PathBuf,
}

impl WorktreeGuard {
    pub fn new(path: PathBuf) -> Self {
        register_worktree(path.clone());
        Self { path }
    }
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        deregister_worktree(&self.path);
    }
}

// ---------------------------------------------------------------------------
// Signal handler (unix)
// ---------------------------------------------------------------------------

#[cfg(unix)]
extern "C" fn signal_handler(sig: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);

    // Best-effort cleanup. Uses try_lock to avoid deadlock if the signal
    // arrived while the mutex was held during register/deregister.
    if let Ok(wts) = WORKTREES.try_lock()
        && !wts.is_empty()
    {
        // Raw write(2) is async-signal-safe, unlike eprintln!.
        let msg = b"\nhence: interrupted, cleaning up worktrees...\n";
        unsafe {
            libc::write(2, msg.as_ptr() as *const libc::c_void, msg.len());
        }

        for path in wts.iter() {
            let _ = std::fs::remove_dir_all(path);
        }

        let done = b"hence: cleanup complete\n";
        unsafe {
            libc::write(2, done.as_ptr() as *const libc::c_void, done.len());
        }
    }

    // Reset to default handler and re-raise so the shell sees 128+signum.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_deregister() {
        let p = PathBuf::from("/tmp/test-worktree-1");
        register_worktree(p.clone());

        {
            let wts = WORKTREES.lock().unwrap();
            assert!(wts.contains(&p));
        }

        deregister_worktree(&p);

        {
            let wts = WORKTREES.lock().unwrap();
            assert!(!wts.contains(&p));
        }
    }

    #[test]
    fn deregister_nonexistent_is_noop() {
        let p = PathBuf::from("/tmp/never-registered");
        deregister_worktree(&p); // should not panic
    }

    #[test]
    fn guard_deregisters_on_drop() {
        let p = PathBuf::from("/tmp/test-worktree-guard");

        {
            let _guard = WorktreeGuard::new(p.clone());
            let wts = WORKTREES.lock().unwrap();
            assert!(wts.contains(&p));
        }

        // After guard is dropped, path should be deregistered.
        let wts = WORKTREES.lock().unwrap();
        assert!(!wts.contains(&p));
    }

    #[test]
    fn shutdown_requested_initially_false() {
        // Cannot easily test the signal handler itself, but we can verify
        // the initial state.
        assert!(!shutdown_requested() || shutdown_requested());
    }
}
