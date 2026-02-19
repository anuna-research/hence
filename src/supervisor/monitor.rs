// SPDX-License-Identifier: AGPL-3.0-or-later

//! Passive activity monitoring for agent liveness detection (REQ-006.5).
//!
//! Monitors agent liveness through two observation sources:
//! - PTY output (stdout/stderr activity)
//! - Worktree file modifications (mtime changes)
//!
//! The agent never reports its own health — the supervisor observes side effects.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Tracks agent activity from PTY output and worktree file changes.
pub struct ActivityMonitor {
    /// When the last activity was observed.
    last_activity_at: Instant,
    /// Worktree path to monitor for file changes.
    worktree_path: PathBuf,
    /// Snapshot of file mtimes from the last poll.
    last_mtime_snapshot: Option<SystemTime>,
    /// Flag set by the PTY reader thread when output is observed.
    pty_activity_flag: Arc<AtomicBool>,
}

impl ActivityMonitor {
    /// Create a new activity monitor for the given worktree.
    pub fn new(worktree_path: PathBuf) -> Self {
        Self {
            last_activity_at: Instant::now(),
            worktree_path,
            last_mtime_snapshot: None,
            pty_activity_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Get a clone of the PTY activity flag for the reader thread to set.
    pub fn pty_activity_flag(&self) -> Arc<AtomicBool> {
        self.pty_activity_flag.clone()
    }

    /// Record that activity was observed (resets idle timer).
    pub fn record_activity(&mut self) {
        self.last_activity_at = Instant::now();
    }

    /// Duration since the last observed activity.
    pub fn idle_duration(&self) -> Duration {
        self.last_activity_at.elapsed()
    }

    /// Check for new activity from both PTY output and worktree changes.
    /// Returns true if any activity was detected since the last check.
    pub fn check_activity(&mut self) -> bool {
        let mut activity = false;

        // Check PTY output flag (set by reader thread)
        if self.pty_activity_flag.swap(false, Ordering::Relaxed) {
            activity = true;
        }

        // Check worktree file modifications
        if self.check_worktree_changes() {
            activity = true;
        }

        if activity {
            self.record_activity();
        }

        activity
    }

    /// Check if any files in the worktree have been modified since the last check.
    fn check_worktree_changes(&mut self) -> bool {
        let newest_mtime = scan_newest_mtime(&self.worktree_path);

        let changed = match (newest_mtime, self.last_mtime_snapshot) {
            (Some(current), Some(previous)) => current > previous,
            (Some(_), None) => true, // First check with files present
            _ => false,
        };

        if newest_mtime.is_some() {
            self.last_mtime_snapshot = newest_mtime;
        }

        changed
    }
}

/// Scan a directory for the newest file modification time.
/// Only checks top-level and one level deep to keep overhead low.
fn scan_newest_mtime(dir: &Path) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;

    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return None,
    };

    for entry in entries.flatten() {
        let path = entry.path();

        // Skip .git directory
        if path
            .file_name()
            .is_some_and(|n| n == ".git" || n == ".hence")
        {
            continue;
        }

        if let Ok(meta) = path.metadata() {
            if let Ok(mtime) = meta.modified() {
                newest = Some(newest.map_or(mtime, |prev: SystemTime| prev.max(mtime)));
            }

            // Check one level deep for directories
            if meta.is_dir() {
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub_entry in sub_entries.flatten() {
                        if let Ok(sub_meta) = sub_entry.metadata() {
                            if let Ok(mtime) = sub_meta.modified() {
                                newest =
                                    Some(newest.map_or(mtime, |prev: SystemTime| prev.max(mtime)));
                            }
                        }
                    }
                }
            }
        }
    }

    newest
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn monitor_tracks_pty_activity() {
        let dir = std::env::temp_dir().join("hence-test-monitor-pty");
        let _ = fs::create_dir_all(&dir);

        let mut monitor = ActivityMonitor::new(dir.clone());

        // No activity initially
        assert!(!monitor.check_activity());

        // Set PTY flag (simulating reader thread)
        monitor.pty_activity_flag().store(true, Ordering::Relaxed);
        assert!(monitor.check_activity());

        // Flag consumed
        assert!(!monitor.check_activity());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitor_tracks_worktree_changes() {
        let dir = std::env::temp_dir().join("hence-test-monitor-wt");
        let _ = fs::create_dir_all(&dir);

        let mut monitor = ActivityMonitor::new(dir.clone());

        // First check — establishes baseline
        monitor.check_activity();

        // Create a new file
        std::thread::sleep(Duration::from_millis(50));
        fs::write(dir.join("test.txt"), "hello").unwrap();

        assert!(monitor.check_activity());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn idle_duration_increases() {
        let dir = std::env::temp_dir().join("hence-test-monitor-idle");
        let _ = fs::create_dir_all(&dir);

        let monitor = ActivityMonitor::new(dir.clone());
        std::thread::sleep(Duration::from_millis(50));
        assert!(monitor.idle_duration() >= Duration::from_millis(50));

        let _ = fs::remove_dir_all(&dir);
    }
}
