// SPDX-License-Identifier: AGPL-3.0-or-later

//! Error types for the hence CLI.

use std::fmt;

/// Semantic exit codes for the hence CLI.
pub const EXIT_GENERAL: i32 = 1;
pub const EXIT_PARSE: i32 = 2;
pub const EXIT_VALIDATION: i32 = 3;
pub const EXIT_NETWORK: i32 = 4;
pub const EXIT_PERMISSION: i32 = 5;
/// Base for signal exit codes: exit code = 128 + signal_number.
/// SIGINT (2) → 130, SIGTERM (15) → 143.
pub const EXIT_SIGNAL_BASE: i32 = 128;

#[derive(Debug)]
pub struct CliError {
    pub message: String,
    pub code: i32,
}

impl CliError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: EXIT_GENERAL,
        }
    }

    /// Create a parse error (exit code 2): SPL syntax, JSON deserialization, malformed input.
    pub fn parse(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: EXIT_PARSE,
        }
    }

    /// Create a validation error (exit code 3): task not found, invalid state, semantic checks.
    pub fn validation(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: EXIT_VALIDATION,
        }
    }

    /// Create a network error (exit code 4): HTTP failures, remote connections.
    pub fn network(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: EXIT_NETWORK,
        }
    }

    /// Create a permission error (exit code 5): file access denied, unauthorized.
    pub fn permission(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: EXIT_PERMISSION,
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
            let prefix = crate::color::error_prefix(crate::color::use_color_stderr());
            eprintln!("{prefix} {}", self.message);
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
        Self::parse(e.to_string())
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            Self::permission(e.to_string())
        } else {
            Self::new(e.to_string())
        }
    }
}

impl From<serde_json::Error> for CliError {
    fn from(e: serde_json::Error) -> Self {
        Self::parse(e.to_string())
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
