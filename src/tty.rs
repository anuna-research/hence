// SPDX-License-Identifier: AGPL-3.0-or-later

//! TTY detection — gate human-friendly formatting on terminal presence.

use is_terminal::IsTerminal;

/// Returns `true` when stdout is connected to an interactive terminal.
/// When `false`, commands should use plain ASCII instead of Unicode
/// box-drawing characters, status icons, and decorative separators.
pub fn is_stdout_tty() -> bool {
    std::io::stdout().is_terminal()
}
