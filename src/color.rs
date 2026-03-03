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

use crate::task::TaskState;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const MAGENTA: &str = "\x1b[35m";
const CYAN: &str = "\x1b[36m";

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

/// Returns `true` when stdout should include ANSI color codes.
/// Delegates to the global `enabled()` flag after `init()` has been called.
#[inline]
pub fn use_color() -> bool {
    enabled()
}

/// Returns `true` when stderr should include ANSI color codes.
pub fn use_color_stderr() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal()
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

// ── Color formatting helpers ──────────────────────────────────

/// Wrap a string with the ANSI color for a task state.
pub fn state(s: &str, task_state: TaskState, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    let code = match task_state {
        TaskState::Done => GREEN,
        TaskState::Ready => CYAN,
        TaskState::InProgress => YELLOW,
        TaskState::Blocked | TaskState::UpstreamBlocked => RED,
        TaskState::Backlog => DIM,
    };
    format!("{code}{s}{RESET}")
}

/// "Error:" prefix — bold red when color is enabled.
pub fn error_prefix(color: bool) -> &'static str {
    if color {
        "\x1b[1;31mError:\x1b[0m"
    } else {
        "Error:"
    }
}

/// "Warning:" prefix — bold yellow when color is enabled.
pub fn warn_prefix(color: bool) -> &'static str {
    if color {
        "\x1b[1;33mWarning:\x1b[0m"
    } else {
        "Warning:"
    }
}

/// "warning:" prefix (lowercase) — bold yellow when color is enabled.
pub fn warn_prefix_lower(color: bool) -> &'static str {
    if color {
        "\x1b[1;33mwarning:\x1b[0m"
    } else {
        "warning:"
    }
}

pub fn bold(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{BOLD}{s}{RESET}")
}

pub fn dim(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{DIM}{s}{RESET}")
}

pub fn cyan(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{CYAN}{s}{RESET}")
}

pub fn green(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{GREEN}{s}{RESET}")
}

pub fn red(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{RED}{s}{RESET}")
}

pub fn magenta(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{MAGENTA}{s}{RESET}")
}

pub fn yellow(s: &str, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    format!("{YELLOW}{s}{RESET}")
}

/// Replace Unicode status icons in a rendered line with colored versions.
/// Used for char-buffer based renderers (DAG view) where ANSI codes cannot
/// be embedded during layout.
pub fn colorize_status_icons(line: &str, color: bool) -> String {
    if !color {
        return line.to_string();
    }
    line.replace("\u{2713}", &format!("{GREEN}\u{2713}{RESET}"))
        .replace("\u{25cf}", &format!("{CYAN}\u{25cf}{RESET}"))
        .replace("\u{25b6}", &format!("{YELLOW}\u{25b6}{RESET}"))
        .replace("\u{2717}", &format!("{RED}\u{2717}{RESET}"))
        .replace("\u{25cb}", &format!("{DIM}\u{25cb}{RESET}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_overrides_everything() {
        assert!(!resolve(true));
    }

    #[test]
    fn no_color_env_disables_color() {
        // NO_COLOR env var disables color regardless of TTY status.
        unsafe { std::env::set_var("NO_COLOR", "1") };
        assert!(!resolve(false));
        unsafe { std::env::remove_var("NO_COLOR") };
    }
}
