// SPDX-License-Identifier: AGPL-3.0-or-later

//! Color configuration for CLI output.
//!
//! Resolves whether colored output is enabled using the following precedence
//! (highest first):
//!
//! 1. `--no-color` flag  — explicit user override
//! 2. `NO_COLOR` env var — <https://no-color.org/> convention (any non-empty value)
//! 3. `TERM=dumb`        — terminal incapable of color
//! 4. TTY detection      — color enabled only when stdout is a terminal

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// Global flag: `true` when colored output is enabled.
static COLOR_ENABLED: AtomicBool = AtomicBool::new(false);

/// Initialise the color subsystem. Must be called once at startup, after CLI
/// parsing, before any output.
///
/// `no_color_flag` is the value of `--no-color` from the CLI.
pub fn init(no_color_flag: bool) {
    let enabled = resolve(no_color_flag);
    COLOR_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Returns `true` if colored output is currently enabled.
#[inline]
pub fn enabled() -> bool {
    COLOR_ENABLED.load(Ordering::Relaxed)
}

/// Determine whether color should be enabled.
fn resolve(no_color_flag: bool) -> bool {
    // 1. Explicit --no-color flag always wins.
    if no_color_flag {
        return false;
    }

    // 2. NO_COLOR env var (https://no-color.org/): any non-empty value disables color.
    if std::env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
        return false;
    }

    // 3. TERM=dumb — terminal has no capability for color.
    if std::env::var("TERM").is_ok_and(|v| v == "dumb") {
        return false;
    }

    // 4. Fall back to TTY detection on stdout.
    std::io::stdout().is_terminal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_overrides_everything() {
        assert!(!resolve(true));
    }

    #[test]
    fn tty_false_when_not_terminal() {
        // In test harness, stdout is typically not a terminal.
        assert!(!resolve(false));
    }
}
