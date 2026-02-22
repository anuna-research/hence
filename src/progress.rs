// SPDX-License-Identifier: AGPL-3.0-or-later

//! Progress feedback — indicatif spinners for long-running operations.
//!
//! Spinners are shown on stderr when the terminal is interactive and
//! `NO_COLOR` is not set. When either condition is false, messages are
//! printed as plain `eprintln!` lines instead.

use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

/// Create a spinner on stderr for a long-running operation.
///
/// Returns a [`ProgressBar`] configured with the given message.
/// When stderr is not a TTY or `NO_COLOR` is set, returns a hidden
/// progress bar that produces no output (callers use `finish_with_message`
/// which falls back to an `eprintln!` in that case via [`finish_spinner`]).
pub fn spinner(message: &str) -> ProgressBar {
    if crate::color::use_color_stderr() {
        let pb = ProgressBar::new_spinner();
        pb.set_style(
            ProgressStyle::default_spinner()
                .template("{spinner:.cyan} {msg}")
                .expect("valid template")
                .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]),
        );
        pb.set_message(message.to_string());
        pb.enable_steady_tick(Duration::from_millis(80));
        pb
    } else {
        eprintln!("{message}");
        ProgressBar::hidden()
    }
}

/// Finish a spinner with a success message.
///
/// Shows a green checkmark when color is available, plain text otherwise.
pub fn finish(pb: &ProgressBar, message: &str) {
    if pb.is_hidden() {
        eprintln!("{message}");
    } else {
        pb.set_style(
            ProgressStyle::default_spinner()
                .template("{msg}")
                .expect("valid template"),
        );
        let colored = format!("\x1b[32m\u{2713}\x1b[0m {message}");
        pb.finish_with_message(colored);
    }
}

/// Finish a spinner with a warning message.
pub fn finish_warn(pb: &ProgressBar, message: &str) {
    if pb.is_hidden() {
        eprintln!("{message}");
    } else {
        pb.set_style(
            ProgressStyle::default_spinner()
                .template("{msg}")
                .expect("valid template"),
        );
        let colored = format!("\x1b[33m\u{25b6}\x1b[0m {message}");
        pb.finish_with_message(colored);
    }
}

/// Abandon a spinner (e.g. on error) — clears the line.
pub fn abandon(pb: &ProgressBar) {
    if !pb.is_hidden() {
        pb.finish_and_clear();
    }
}
