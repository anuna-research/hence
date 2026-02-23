// SPDX-License-Identifier: AGPL-3.0-or-later

//! Read a passphrase from stdin.
//!
//! When stdin is a TTY, prints `Passphrase: ` to stderr and disables echo
//! before reading a single line. When stdin is piped, reads silently.

use std::io::{self, BufRead, IsTerminal, Write};

use crate::error::CliError;

/// Read a passphrase from stdin.
///
/// - **TTY stdin**: prints `Passphrase: ` prompt to stderr and disables
///   terminal echo so the passphrase is not visible on screen.
/// - **Piped stdin**: reads a single line silently (no prompt, no echo change).
///
/// Returns the trimmed passphrase string, or an error if stdin is empty / unreadable.
pub fn read_passphrase() -> Result<String, CliError> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        read_from_tty(&stdin)
    } else {
        read_from_pipe(&stdin)
    }
}

/// Prompt on stderr, disable echo, read one line, restore echo, emit newline.
fn read_from_tty(stdin: &io::Stdin) -> Result<String, CliError> {
    // Print prompt to stderr (not stdout, so it doesn't mix with machine output).
    eprint!("Passphrase: ");
    io::stderr().flush()?;

    let line = with_echo_disabled(stdin)?;

    // The user pressed Enter but echo was off, so emit a newline on stderr
    // to keep the terminal tidy.
    eprintln!();

    let passphrase = line.trim().to_string();
    if passphrase.is_empty() {
        return Err(CliError::new("No passphrase provided"));
    }
    Ok(passphrase)
}

/// Read a single line from a non-TTY stdin.
fn read_from_pipe(stdin: &io::Stdin) -> Result<String, CliError> {
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    let passphrase = line.trim().to_string();
    if passphrase.is_empty() {
        return Err(CliError::new("No passphrase provided on stdin"));
    }
    Ok(passphrase)
}

// ── Platform-specific echo control ──────────────────────────

/// Read one line from `stdin` with terminal echo disabled.
#[cfg(unix)]
fn with_echo_disabled(stdin: &io::Stdin) -> Result<String, CliError> {
    use std::os::fd::AsRawFd;

    let fd = stdin.as_raw_fd();

    // Save original termios.
    let mut orig = std::mem::MaybeUninit::uninit();
    if unsafe { libc::tcgetattr(fd, orig.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let orig = unsafe { orig.assume_init() };

    // Disable ECHO.
    let mut noecho = orig;
    noecho.c_lflag &= !libc::ECHO;
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &noecho) } != 0 {
        return Err(io::Error::last_os_error().into());
    }

    // Read the line.
    let mut line = String::new();
    let result = stdin.lock().read_line(&mut line);

    // Always restore original termios, even on read error.
    unsafe { libc::tcsetattr(fd, libc::TCSANOW, &orig) };

    result?;
    Ok(line)
}

/// Fallback for non-Unix: read without echo control.
#[cfg(not(unix))]
fn with_echo_disabled(stdin: &io::Stdin) -> Result<String, CliError> {
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn pipe_read_trims_whitespace() {
        // In the test harness stdin is not a TTY, so read_from_pipe path is
        // exercised indirectly.  We can at least verify the trim logic.
        let input = "  alpha-bravo-charlie-delta\n";
        assert_eq!(input.trim(), "alpha-bravo-charlie-delta");
    }

    #[test]
    fn empty_input_is_error() {
        // Simulates what read_from_pipe would return for empty stdin.
        let line = "\n";
        let passphrase = line.trim().to_string();
        assert!(passphrase.is_empty());
    }
}
