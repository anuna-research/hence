// SPDX-License-Identifier: AGPL-3.0-or-later

//! Error types for the hence CLI.

use std::fmt;

#[derive(Debug)]
pub struct CliError {
    pub message: String,
    pub code: i32,
}

impl CliError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 1,
        }
    }

    /// Create a silent error that exits with a code but prints nothing.
    pub fn silent(code: i32) -> Self {
        Self {
            message: String::new(),
            code,
        }
    }

    pub fn exit(&self) -> ! {
        if !self.message.is_empty() {
            eprintln!("Error: {}", self.message);
        }
        std::process::exit(self.code);
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CliError {}

impl From<spindle_core::error::SpindleError> for CliError {
    fn from(e: spindle_core::error::SpindleError) -> Self {
        Self::new(e.to_string())
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        Self::new(e.to_string())
    }
}

impl From<serde_json::Error> for CliError {
    fn from(e: serde_json::Error) -> Self {
        Self::new(e.to_string())
    }
}

impl From<rusqlite::Error> for CliError {
    fn from(e: rusqlite::Error) -> Self {
        Self::new(e.to_string())
    }
}

impl From<git2::Error> for CliError {
    fn from(e: git2::Error) -> Self {
        Self::new(e.to_string())
    }
}
