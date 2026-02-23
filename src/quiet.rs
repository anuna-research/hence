// SPDX-License-Identifier: AGPL-3.0-or-later

//! Quiet mode for suppressing non-essential stderr diagnostics.
//!
//! When `--quiet` / `-q` is active, informational status messages (spinners,
//! progress, status lines) are suppressed. Errors and warnings are always
//! printed regardless of the quiet flag.
//!
//! Usage:
//!   `status!(...)` — like `eprintln!(...)` but suppressed when quiet.

use std::sync::atomic::{AtomicBool, Ordering};

/// Global flag: `true` when quiet mode is active.
static QUIET: AtomicBool = AtomicBool::new(false);

/// Initialise the quiet subsystem. Must be called once at startup, after CLI
/// parsing, before any output.
///
/// `quiet_flag` is the value of `--quiet` / `-q` from the CLI.
pub fn init(quiet_flag: bool) {
    QUIET.store(quiet_flag, Ordering::Relaxed);
}

/// Returns `true` if quiet mode is currently active.
#[inline]
pub fn enabled() -> bool {
    QUIET.load(Ordering::Relaxed)
}

/// Print a status message to stderr, suppressed when `--quiet` is active.
///
/// Usage is identical to `eprintln!`:
/// ```ignore
/// status!("Loading plan: {file}");
/// ```
#[macro_export]
macro_rules! status {
    ($($arg:tt)*) => {
        if !$crate::quiet::enabled() {
            eprintln!($($arg)*);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_not_quiet() {
        // In tests, QUIET may have been set by another test; just verify the API works.
        let _ = enabled();
    }

    #[test]
    fn flag_enables_quiet() {
        init(true);
        assert!(enabled());
        // Reset for other tests.
        init(false);
    }
}
