// SPDX-License-Identifier: AGPL-3.0-or-later

//! Passive agent liveness monitoring (REQ-006.4).
//!
//! Observes PTY output activity (stdout/stderr timestamps) and worktree file
//! modifications (mtime changes) to determine whether an agent is still
//! actively working — without requiring agent cooperation.
//!
//! The supervisor creates an [`ActivityMonitor`] when launching an agent, wraps
//! the PTY reader with [`TimestampedReader`], and polls the monitor at
//! 1-second intervals.  The monitor maintains `last_activity_at` as the most
//! recent timestamp from either signal source.
//!
//! Worktree scanning uses depth-limited directory traversal (top 3 levels),
//! skips `.git` and dotfiles, and caches the file list between polls.  On
//! macOS (HFS+) mtime has 1-second resolution; the 5-minute idle timeout
//! provides sufficient margin.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Maximum directory depth for worktree scanning (top 3 levels: 0, 1, 2).
const MAX_SCAN_DEPTH: usize = 3;

/// How often the cached file list is refreshed to pick up new files.
const CACHE_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Minimum interval between consecutive polls (must not poll more than once
/// per second).
const MIN_POLL_INTERVAL: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// ActivityMonitor
// ---------------------------------------------------------------------------

/// Passive liveness monitor that observes PTY output and worktree modifications.
///
/// # Thread safety
///
/// The PTY timestamp is shared via `Arc<AtomicI64>` with the output reader
/// thread.  All other state is owned by the monitor and accessed only from
/// the polling thread.
pub struct ActivityMonitor {
    /// Shared epoch-millis timestamp updated by [`TimestampedReader`].
    pty_timestamp: Arc<AtomicI64>,
    /// Worktree root to scan for file modifications.
    worktree_path: PathBuf,
    /// Cached list of files to check (refreshed every [`CACHE_REFRESH_INTERVAL`]).
    cached_files: Vec<PathBuf>,
    /// When the file cache was last rebuilt.
    cache_refreshed_at: Instant,
    /// Last poll instant — used to enforce [`MIN_POLL_INTERVAL`].
    last_poll: Instant,
    /// Most recent worktree mtime observed (epoch millis).
    last_worktree_mtime_ms: i64,
}

impl ActivityMonitor {
    /// Create a new monitor for the given worktree path.
    ///
    /// Performs an initial file-list scan and sets both signal timestamps to
    /// "now" so that idle time starts from monitor creation.
    pub fn new(worktree_path: PathBuf) -> Self {
        let now = Instant::now();
        let now_ms = epoch_millis_now();
        let cached_files = scan_file_list(&worktree_path);

        Self {
            pty_timestamp: Arc::new(AtomicI64::new(now_ms)),
            worktree_path,
            cached_files,
            cache_refreshed_at: now,
            // Allow the first poll() call to execute immediately.
            last_poll: now - MIN_POLL_INTERVAL - Duration::from_millis(1),
            last_worktree_mtime_ms: now_ms,
        }
    }

    /// Clone the shared PTY timestamp handle for use by a [`TimestampedReader`].
    pub fn pty_timestamp_handle(&self) -> Arc<AtomicI64> {
        Arc::clone(&self.pty_timestamp)
    }

    /// Poll the worktree for file modifications.
    ///
    /// Throttled to at most once per second.  Also refreshes the cached file
    /// list every [`CACHE_REFRESH_INTERVAL`] to pick up newly created files.
    pub fn poll(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.last_poll) < MIN_POLL_INTERVAL {
            return;
        }
        self.last_poll = now;

        // Periodically rebuild the file list to discover new files.
        if now.duration_since(self.cache_refreshed_at) >= CACHE_REFRESH_INTERVAL {
            self.cached_files = scan_file_list(&self.worktree_path);
            self.cache_refreshed_at = now;
        }

        // Scan cached files for the most recent mtime.
        let mut max_mtime = self.last_worktree_mtime_ms;
        for path in &self.cached_files {
            if let Ok(meta) = std::fs::metadata(path) {
                if let Ok(mtime) = meta.modified() {
                    let ms = system_time_to_epoch_ms(mtime);
                    if ms > max_mtime {
                        max_mtime = ms;
                    }
                }
            }
        }
        self.last_worktree_mtime_ms = max_mtime;
    }

    /// Most recent activity timestamp in epoch milliseconds.
    ///
    /// Returns the maximum of the PTY output timestamp and the worktree
    /// mtime timestamp.
    pub fn last_activity_epoch_ms(&self) -> i64 {
        let pty = self.pty_timestamp.load(Ordering::Relaxed);
        let wt = self.last_worktree_mtime_ms;
        pty.max(wt)
    }

    /// Most recent activity as a [`SystemTime`].
    #[allow(dead_code)]
    pub fn last_activity_at(&self) -> SystemTime {
        let ms = self.last_activity_epoch_ms();
        UNIX_EPOCH + Duration::from_millis(ms as u64)
    }

    /// Seconds elapsed since the most recent activity signal.
    pub fn idle_seconds(&self) -> f64 {
        let last_ms = self.last_activity_epoch_ms();
        let now_ms = epoch_millis_now();
        ((now_ms - last_ms) as f64 / 1000.0).max(0.0)
    }
}

// ---------------------------------------------------------------------------
// TimestampedReader
// ---------------------------------------------------------------------------

/// A [`Read`] wrapper that records the timestamp of every successful read.
///
/// Used to wrap the PTY output reader so the [`ActivityMonitor`] can observe
/// PTY output activity without modifying the output-streaming logic.
pub struct TimestampedReader<R> {
    inner: R,
    timestamp: Arc<AtomicI64>,
}

impl<R> TimestampedReader<R> {
    /// Wrap an inner reader with a shared timestamp handle.
    pub fn new(inner: R, timestamp: Arc<AtomicI64>) -> Self {
        Self { inner, timestamp }
    }
}

impl<R: Read> Read for TimestampedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.timestamp.store(epoch_millis_now(), Ordering::Relaxed);
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// File scanning
// ---------------------------------------------------------------------------

/// Scan the worktree for files up to [`MAX_SCAN_DEPTH`] levels deep.
///
/// Skips entries whose names start with `.` (dotfiles, `.git`, etc.).
fn scan_file_list(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    scan_dir(root, 0, &mut files);
    files
}

/// Recursive depth-limited directory walker.
fn scan_dir(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    if depth >= MAX_SCAN_DEPTH {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        // Skip dotfiles (.git, .env, .hidden, etc.)
        if name_str.starts_with('.') {
            continue;
        }

        let path = entry.path();
        if path.is_dir() {
            scan_dir(&path, depth + 1, files);
        } else {
            files.push(path);
        }
    }
}

// ---------------------------------------------------------------------------
// Time helpers
// ---------------------------------------------------------------------------

/// Current time as epoch milliseconds.
fn epoch_millis_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Convert a [`SystemTime`] to epoch milliseconds.
fn system_time_to_epoch_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_files_within_depth() {
        let dir = tempfile::tempdir().unwrap();
        // Depth 0
        std::fs::write(dir.path().join("a.rs"), "").unwrap();
        // Depth 1
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/b.rs"), "").unwrap();
        // Depth 2
        std::fs::create_dir(dir.path().join("src/cmd")).unwrap();
        std::fs::write(dir.path().join("src/cmd/c.rs"), "").unwrap();

        let files = scan_file_list(dir.path());
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn scan_stops_at_depth_limit() {
        let dir = tempfile::tempdir().unwrap();
        // Depth 2 (within limit)
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/b/shallow.rs"), "").unwrap();
        // Depth 3 (beyond limit — should be skipped)
        std::fs::create_dir_all(dir.path().join("a/b/c")).unwrap();
        std::fs::write(dir.path().join("a/b/c/deep.rs"), "").unwrap();

        let files = scan_file_list(dir.path());
        let names: Vec<&str> = files
            .iter()
            .filter_map(|p| p.file_name()?.to_str())
            .collect();
        assert!(names.contains(&"shallow.rs"));
        assert!(!names.contains(&"deep.rs"));
    }

    #[test]
    fn scan_skips_dotfiles_and_git() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("visible.rs"), "").unwrap();
        std::fs::write(dir.path().join(".hidden"), "").unwrap();
        std::fs::create_dir_all(dir.path().join(".git/objects")).unwrap();
        std::fs::write(dir.path().join(".git/HEAD"), "").unwrap();

        let files = scan_file_list(dir.path());
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0].file_name().unwrap().to_str().unwrap(),
            "visible.rs"
        );
    }

    #[test]
    fn scan_empty_dir_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let files = scan_file_list(dir.path());
        assert!(files.is_empty());
    }

    #[test]
    fn timestamped_reader_updates_on_read() {
        let data = b"hello world";
        let cursor = std::io::Cursor::new(data.to_vec());
        let ts = Arc::new(AtomicI64::new(0));
        let mut reader = TimestampedReader::new(cursor, Arc::clone(&ts));

        let mut buf = [0u8; 32];
        let n = reader.read(&mut buf).unwrap();
        assert_eq!(n, 11);
        assert!(ts.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn timestamped_reader_no_update_on_eof() {
        let cursor = std::io::Cursor::new(Vec::new());
        let ts = Arc::new(AtomicI64::new(42));
        let mut reader = TimestampedReader::new(cursor, Arc::clone(&ts));

        let mut buf = [0u8; 32];
        let n = reader.read(&mut buf).unwrap();
        assert_eq!(n, 0);
        // Timestamp unchanged on EOF (0 bytes read).
        assert_eq!(ts.load(Ordering::Relaxed), 42);
    }

    #[test]
    fn monitor_tracks_initial_activity() {
        let dir = tempfile::tempdir().unwrap();
        let monitor = ActivityMonitor::new(dir.path().to_path_buf());
        // Just created — idle time should be very small.
        assert!(monitor.idle_seconds() < 5.0);
    }

    #[test]
    fn monitor_pty_handle_is_shared() {
        let dir = tempfile::tempdir().unwrap();
        let monitor = ActivityMonitor::new(dir.path().to_path_buf());
        let handle = monitor.pty_timestamp_handle();

        // Update via handle.
        let future_ts = epoch_millis_now() + 5000;
        handle.store(future_ts, Ordering::Relaxed);

        // Monitor sees the update.
        assert_eq!(monitor.last_activity_epoch_ms(), future_ts);
    }

    #[test]
    fn monitor_last_activity_is_max_of_signals() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = ActivityMonitor::new(dir.path().to_path_buf());

        // Set PTY timestamp far in the future.
        let future_ts = epoch_millis_now() + 60_000;
        monitor.pty_timestamp.store(future_ts, Ordering::Relaxed);

        // Worktree mtime is at creation time (older).
        assert_eq!(monitor.last_activity_epoch_ms(), future_ts);

        // Now set worktree mtime even further in the future.
        monitor.last_worktree_mtime_ms = future_ts + 1000;
        assert_eq!(monitor.last_activity_epoch_ms(), future_ts + 1000);
    }

    #[test]
    fn monitor_poll_does_not_panic_on_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = ActivityMonitor::new(dir.path().to_path_buf());
        monitor.last_poll = Instant::now() - Duration::from_secs(2);
        monitor.poll();
        // Verify the monitor is still functional.
        assert!(monitor.idle_seconds() < 5.0);
    }

    #[test]
    fn monitor_poll_does_not_panic_on_missing_dir() {
        let monitor_path = PathBuf::from("/tmp/hence-test-nonexistent-dir-12345");
        let mut monitor = ActivityMonitor::new(monitor_path);
        monitor.last_poll = Instant::now() - Duration::from_secs(2);
        monitor.poll(); // should not panic
    }

    #[test]
    fn idle_seconds_non_negative() {
        let dir = tempfile::tempdir().unwrap();
        let monitor = ActivityMonitor::new(dir.path().to_path_buf());
        assert!(monitor.idle_seconds() >= 0.0);
    }

    #[test]
    fn last_activity_at_returns_valid_system_time() {
        let dir = tempfile::tempdir().unwrap();
        let monitor = ActivityMonitor::new(dir.path().to_path_buf());
        let activity = monitor.last_activity_at();
        // Should be reasonably close to now.
        let elapsed = SystemTime::now()
            .duration_since(activity)
            .unwrap_or_default();
        assert!(elapsed < Duration::from_secs(5));
    }

    #[test]
    fn epoch_millis_now_is_positive() {
        assert!(epoch_millis_now() > 0);
    }

    #[test]
    fn system_time_to_epoch_ms_roundtrip() {
        let now = SystemTime::now();
        let ms = system_time_to_epoch_ms(now);
        let reconstructed = UNIX_EPOCH + Duration::from_millis(ms as u64);
        // Should be within 1ms of original.
        let diff = now
            .duration_since(reconstructed)
            .or_else(|_| reconstructed.duration_since(now))
            .unwrap_or_default();
        assert!(diff < Duration::from_millis(2));
    }
}
