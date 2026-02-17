// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plan-file locking for safe concurrent access to local plan files.
//!
//! Uses advisory file locking (`flock` on Unix) to serialize plan mutations
//! from concurrent spawn processes. The lock file is created at
//! `{plan-path}.lock`.
//!
//! ## Protocol (REQ-005.18)
//!
//! 1. Acquire OS-level advisory lock (`flock`)
//! 2. Recover: read the file and truncate any trailing partial S-expression
//! 3. (Versioned mutations only) Scan for version numbers, compute next
//! 4. Append the new entry
//! 5. `fsync` the file descriptor
//! 6. Release the lock (automatic on drop)

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::CliError;

/// Guard that holds an advisory lock on a plan file.
///
/// The lock is released when this guard is dropped (the OS releases the
/// `flock` when the file descriptor is closed, and the `.lock` sentinel
/// file is removed).
pub struct PlanFileLock {
    _lock_file: File,
    lock_path: PathBuf,
    plan_path: PathBuf,
}

impl PlanFileLock {
    /// Acquire an exclusive advisory lock on the plan file.
    ///
    /// Creates a lock file at `{plan_path}.lock` and blocks until the lock
    /// is obtained. The plan file itself is not opened here — use
    /// [`read_plan`], [`append`], or [`read_and_recover`] for I/O.
    pub fn acquire(plan_path: &Path) -> Result<Self, CliError> {
        let lock_path = lock_path_for(plan_path);

        let lock_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&lock_path)
            .map_err(|e| {
                CliError::new(format!(
                    "Failed to create lock file {}: {e}",
                    lock_path.display()
                ))
            })?;

        flock_exclusive(&lock_file)?;

        Ok(Self {
            _lock_file: lock_file,
            lock_path,
            plan_path: plan_path.to_path_buf(),
        })
    }

    /// Read the entire plan file contents under the lock.
    #[allow(dead_code)]
    pub fn read_plan(&self) -> Result<String, CliError> {
        let mut buf = String::new();
        // If the plan file doesn't exist yet, return empty string.
        match File::open(&self.plan_path) {
            Ok(mut f) => {
                f.read_to_string(&mut buf).map_err(|e| {
                    CliError::new(format!(
                        "Failed to read plan file {}: {e}",
                        self.plan_path.display()
                    ))
                })?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CliError::new(format!(
                    "Failed to open plan file {}: {e}",
                    self.plan_path.display()
                )));
            }
        }
        Ok(buf)
    }

    /// Append content to the plan file under the lock, followed by `fsync`.
    pub fn append(&self, content: &str) -> Result<(), CliError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.plan_path)
            .map_err(|e| {
                CliError::new(format!(
                    "Failed to open plan file for append {}: {e}",
                    self.plan_path.display()
                ))
            })?;

        file.write_all(content.as_bytes()).map_err(|e| {
            CliError::new(format!(
                "Failed to write to plan file {}: {e}",
                self.plan_path.display()
            ))
        })?;

        file.sync_all().map_err(|e| {
            CliError::new(format!(
                "Failed to fsync plan file {}: {e}",
                self.plan_path.display()
            ))
        })?;

        Ok(())
    }

    /// Read the plan file, recover any trailing partial S-expression by
    /// truncating to the last complete top-level form, and return the
    /// cleaned content.
    ///
    /// A "complete" top-level form is a balanced `(…)` at nesting depth 0.
    /// If the file ends mid-form (unbalanced parens), bytes after the last
    /// complete form are removed from the file on disk.
    #[allow(dead_code)]
    pub fn read_and_recover(&self) -> Result<String, CliError> {
        // Open for read+write so we can truncate if needed.
        let mut file = match OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.plan_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(String::new());
            }
            Err(e) => {
                return Err(CliError::new(format!(
                    "Failed to open plan file {}: {e}",
                    self.plan_path.display()
                )));
            }
        };

        let mut contents = String::new();
        file.read_to_string(&mut contents).map_err(|e| {
            CliError::new(format!(
                "Failed to read plan file {}: {e}",
                self.plan_path.display()
            ))
        })?;

        let truncate_pos = find_last_balanced_position(&contents);

        if truncate_pos < contents.len() {
            // There is a trailing partial form — truncate.
            let clean = &contents[..truncate_pos];

            file.seek(SeekFrom::Start(truncate_pos as u64))
                .map_err(|e| {
                    CliError::new(format!(
                        "Failed to seek plan file {}: {e}",
                        self.plan_path.display()
                    ))
                })?;
            file.set_len(truncate_pos as u64).map_err(|e| {
                CliError::new(format!(
                    "Failed to truncate plan file {}: {e}",
                    self.plan_path.display()
                ))
            })?;
            file.sync_all().map_err(|e| {
                CliError::new(format!(
                    "Failed to fsync plan file {}: {e}",
                    self.plan_path.display()
                ))
            })?;

            Ok(clean.to_string())
        } else {
            Ok(contents)
        }
    }

    /// Path to the plan file.
    #[allow(dead_code)]
    pub fn plan_path(&self) -> &Path {
        &self.plan_path
    }
}

impl Drop for PlanFileLock {
    fn drop(&mut self) {
        // flock is automatically released when the file descriptor is closed.
        // Clean up the sentinel lock file (best-effort).
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Compute the lock-file path for a given plan path.
///
/// `foo.spl` → `foo.spl.lock`, `bar` → `bar.lock`.
fn lock_path_for(plan_path: &Path) -> PathBuf {
    let mut lock_name = plan_path.file_name().unwrap_or_default().to_os_string();
    lock_name.push(".lock");
    plan_path.with_file_name(lock_name)
}

/// Acquire an exclusive `flock` on the given file (blocking).
#[cfg(unix)]
fn flock_exclusive(file: &File) -> Result<(), CliError> {
    use std::os::unix::io::AsRawFd;
    let fd = file.as_raw_fd();
    // Safety: fd is a valid open file descriptor.
    let ret = unsafe { libc::flock(fd, libc::LOCK_EX) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        return Err(CliError::new(format!("Failed to acquire file lock: {err}")));
    }
    Ok(())
}

/// On non-Unix platforms, advisory locking is best-effort (no-op).
/// Windows LockFileEx support can be added later.
#[cfg(not(unix))]
fn flock_exclusive(_file: &File) -> Result<(), CliError> {
    Ok(())
}

/// Find the byte position just past the last fully balanced top-level
/// S-expression in `text`.
///
/// Walks the text tracking parenthesis depth (respecting double-quoted
/// strings and `;`-line comments). Returns the byte offset immediately
/// after the closing `)` of the last complete top-level form, including
/// any trailing whitespace that follows it. If no forms are found, returns 0.
/// If the entire text is balanced, returns `text.len()`.
#[allow(dead_code)]
fn find_last_balanced_position(text: &str) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();

    let mut depth: usize = 0;
    // Byte offset just past the last top-level `)`.
    let mut last_complete: usize = 0;
    let mut i: usize = 0;

    while i < len {
        let b = bytes[i];

        // Skip line comments: ; … \n
        if b == b';' {
            i += 1;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Skip double-quoted strings (handle escaped chars).
        if b == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i += 2; // skip escaped char
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        if b == b'(' {
            depth += 1;
            i += 1;
            continue;
        }

        if b == b')' {
            depth = depth.saturating_sub(1);
            i += 1;
            if depth == 0 {
                // Consume trailing whitespace that belongs with this form.
                let mut end = i;
                while end < len && bytes[end].is_ascii_whitespace() {
                    end += 1;
                }
                last_complete = end;
            }
            continue;
        }

        i += 1;
    }

    // If we're at depth 0, the whole file is balanced.
    if depth == 0 { len } else { last_complete }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_text_returns_full_length() {
        let text = "(given foo)\n(normally r bar baz)\n";
        assert_eq!(find_last_balanced_position(text), text.len());
    }

    #[test]
    fn trailing_partial_is_truncated() {
        let text = "(given foo)\n(normally r bar";
        let pos = find_last_balanced_position(text);
        assert_eq!(&text[..pos], "(given foo)\n");
    }

    #[test]
    fn nested_forms_handled() {
        let text = "(claims agent:a\n  (given x))\n(partial";
        let pos = find_last_balanced_position(text);
        assert_eq!(&text[..pos], "(claims agent:a\n  (given x))\n");
    }

    #[test]
    fn string_with_parens_ignored() {
        let text = "(given \"a (b) c\")\n";
        assert_eq!(find_last_balanced_position(text), text.len());
    }

    #[test]
    fn comment_with_parens_ignored() {
        let text = "(given foo) ; a ( comment\n";
        assert_eq!(find_last_balanced_position(text), text.len());
    }

    #[test]
    fn empty_text() {
        assert_eq!(find_last_balanced_position(""), 0);
    }

    #[test]
    fn no_forms_just_whitespace() {
        let text = "  \n  \n";
        assert_eq!(find_last_balanced_position(text), text.len());
    }

    #[test]
    fn multiple_complete_forms_then_partial() {
        let text = "(a)\n(b)\n(c)\n(d incomplete";
        let pos = find_last_balanced_position(text);
        assert_eq!(&text[..pos], "(a)\n(b)\n(c)\n");
    }

    #[test]
    fn lock_path_with_extension() {
        let p = Path::new("/tmp/plan.spl");
        assert_eq!(lock_path_for(p), PathBuf::from("/tmp/plan.spl.lock"));
    }

    #[test]
    fn lock_path_without_extension() {
        let p = Path::new("/tmp/myplan");
        assert_eq!(lock_path_for(p), PathBuf::from("/tmp/myplan.lock"));
    }

    #[cfg(unix)]
    #[test]
    fn acquire_and_read_empty() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");
        // Plan file doesn't exist yet — should be fine.
        let lock = PlanFileLock::acquire(&plan).unwrap();
        let content = lock.read_plan().unwrap();
        assert_eq!(content, "");
    }

    #[cfg(unix)]
    #[test]
    fn append_creates_and_syncs() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");
        let lock = PlanFileLock::acquire(&plan).unwrap();
        lock.append("(given foo)\n").unwrap();
        let content = lock.read_plan().unwrap();
        assert_eq!(content, "(given foo)\n");
    }

    #[cfg(unix)]
    #[test]
    fn read_and_recover_truncates_partial() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");
        std::fs::write(&plan, "(given foo)\n(partial broken").unwrap();
        let lock = PlanFileLock::acquire(&plan).unwrap();
        let content = lock.read_and_recover().unwrap();
        assert_eq!(content, "(given foo)\n");
        // Verify on-disk truncation.
        let raw = std::fs::read_to_string(&plan).unwrap();
        assert_eq!(raw, "(given foo)\n");
    }

    #[cfg(unix)]
    #[test]
    fn read_and_recover_noop_when_balanced() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");
        std::fs::write(&plan, "(given foo)\n(given bar)\n").unwrap();
        let lock = PlanFileLock::acquire(&plan).unwrap();
        let content = lock.read_and_recover().unwrap();
        assert_eq!(content, "(given foo)\n(given bar)\n");
    }

    #[cfg(unix)]
    #[test]
    fn lock_file_cleaned_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("test.spl");
        let lock_path = lock_path_for(&plan);
        {
            let _lock = PlanFileLock::acquire(&plan).unwrap();
            assert!(lock_path.exists());
        }
        assert!(!lock_path.exists());
    }
}
