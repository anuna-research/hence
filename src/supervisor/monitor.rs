// SPDX-License-Identifier: AGPL-3.0-or-later

//! Passive activity monitoring (REQ-006.5).
//!
//! Tracks agent liveness through observation of side effects — PTY output
//! (stdout/stderr activity) and worktree file modifications (mtime changes) —
//! without requiring the agent to actively report its status.
//!
//! LLM agents cannot reliably follow timing instructions ("send a heartbeat
//! every 2 minutes"). Passive observation is more robust: the supervisor
//! watches what the agent does, not what it says about itself.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

// ---------------------------------------------------------------------------
// ActivityMonitor
// ---------------------------------------------------------------------------

/// Tracks agent activity from PTY output and worktree file changes.
///
/// The supervisor polls `check_activity()` each loop iteration. If either
/// the PTY has produced output or a worktree file has a newer mtime than
/// the last check, `last_activity` is updated and `idle_duration()` resets.
pub struct ActivityMonitor {
    /// Worktree path to scan for file modifications.
    worktree_path: PathBuf,
    /// Shared flag set by the PTY reader thread on output.
    pty_activity: Arc<AtomicBool>,
    /// Instant of the most recent observed activity.
    last_activity: Instant,
    /// Most recent worktree mtime seen (for delta detection).
    last_mtime: SystemTime,
}

impl ActivityMonitor {
    /// Create a new monitor for the given worktree path.
    pub fn new(worktree_path: &Path) -> Self {
        let now_mtime = scan_newest_mtime(worktree_path).unwrap_or(SystemTime::UNIX_EPOCH);
        Self {
            worktree_path: worktree_path.to_path_buf(),
            pty_activity: Arc::new(AtomicBool::new(false)),
            last_activity: Instant::now(),
            last_mtime: now_mtime,
        }
    }

    /// Returns an `Arc<AtomicBool>` that the PTY reader thread should set to
    /// `true` whenever it reads output. The monitor consumes (resets) this
    /// flag each poll cycle.
    pub fn pty_activity_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.pty_activity)
    }

    /// Record that activity was observed (updates `last_activity` to now).
    pub fn record_activity(&mut self) {
        self.last_activity = Instant::now();
    }

    /// Duration since the most recent observed activity.
    pub fn idle_duration(&self) -> std::time::Duration {
        self.last_activity.elapsed()
    }

    /// Check both PTY output flag and worktree mtime for new activity.
    /// Returns `true` if any activity was detected since the last call.
    pub fn check_activity(&mut self) -> bool {
        let mut active = false;

        // Check PTY output flag (set by reader thread).
        if self.pty_activity.swap(false, Ordering::Relaxed) {
            active = true;
        }

        // Check worktree file modifications.
        if let Some(newest) = scan_newest_mtime(&self.worktree_path) {
            if newest > self.last_mtime {
                self.last_mtime = newest;
                active = true;
            }
        }

        if active {
            self.record_activity();
        }

        active
    }
}

// ---------------------------------------------------------------------------
// Worktree mtime scanning
// ---------------------------------------------------------------------------

/// Scan a directory tree and return the newest file mtime.
///
/// Skips `.git` directories and hidden dotfiles to avoid noise from git
/// internal operations. Returns `None` if no files are found or all
/// stat calls fail.
pub fn scan_newest_mtime(dir: &Path) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;

    let walker = match std::fs::read_dir(dir) {
        Ok(w) => w,
        Err(_) => return None,
    };

    for entry in walker.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        // Skip .git and other hidden directories/files
        if name_str.starts_with('.') {
            continue;
        }

        let path = entry.path();
        if path.is_dir() {
            if let Some(sub_newest) = scan_newest_mtime(&path) {
                newest = Some(match newest {
                    Some(current) if sub_newest > current => sub_newest,
                    Some(current) => current,
                    None => sub_newest,
                });
            }
        } else if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                newest = Some(match newest {
                    Some(current) if mtime > current => mtime,
                    Some(current) => current,
                    None => mtime,
                });
            }
        }
    }

    newest
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn activity_monitor_detects_pty_output() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = ActivityMonitor::new(dir.path());

        // Simulate PTY output
        monitor.pty_activity_flag().store(true, Ordering::Relaxed);
        assert!(monitor.check_activity());
        // Second check without new output should be false
        assert!(!monitor.check_activity());
    }

    #[test]
    fn activity_monitor_detects_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = ActivityMonitor::new(dir.path());

        // Create a file after the monitor was initialized
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(dir.path().join("test.rs"), "hello").unwrap();
        assert!(monitor.check_activity());
    }

    #[test]
    fn scan_newest_mtime_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        // Empty dir has no files
        assert!(scan_newest_mtime(dir.path()).is_none());
    }

    #[test]
    fn scan_newest_mtime_skips_dotfiles() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();
        // Only dotfile → should return None
        assert!(scan_newest_mtime(dir.path()).is_none());
    }

    #[test]
    fn scan_newest_mtime_finds_newest() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.rs"), "first").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(dir.path().join("b.rs"), "second").unwrap();
        let newest = scan_newest_mtime(dir.path()).unwrap();
        let b_mtime = fs::metadata(dir.path().join("b.rs"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(newest, b_mtime);
    }

    #[test]
    fn idle_duration_resets_on_activity() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = ActivityMonitor::new(dir.path());

        std::thread::sleep(std::time::Duration::from_millis(50));
        let idle_before = monitor.idle_duration();

        monitor.record_activity();
        let idle_after = monitor.idle_duration();

        assert!(idle_before > idle_after);
    }
}
