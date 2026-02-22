// SPDX-License-Identifier: AGPL-3.0-or-later

//! ANSI color support — respects `NO_COLOR` and TTY detection.

use crate::task::TaskState;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const CYAN: &str = "\x1b[36m";

/// Returns `true` when stdout should include ANSI color codes.
/// Respects the `NO_COLOR` environment variable (<https://no-color.org/>).
pub fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && crate::tty::is_stdout_tty()
}

/// Returns `true` when stderr should include ANSI color codes.
pub fn use_color_stderr() -> bool {
    use is_terminal::IsTerminal;
    std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal()
}

/// Wrap a string with the ANSI color for a task state.
pub fn state(s: &str, task_state: TaskState, color: bool) -> String {
    if !color {
        return s.to_string();
    }
    let code = match task_state {
        TaskState::Done => GREEN,
        TaskState::Ready => CYAN,
        TaskState::InProgress => YELLOW,
        TaskState::Blocked => RED,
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
