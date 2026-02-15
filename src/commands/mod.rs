// SPDX-License-Identifier: AGPL-3.0-or-later

//! Command implementations.

pub mod app;

// Display commands
pub mod assign;
pub mod board;
pub mod next;
pub mod status;

// Task lifecycle
pub mod assert;
pub mod block;
pub mod claim;
pub mod complete;
pub mod unblock;
pub mod unclaim;

// Explanation commands
pub mod describe;
pub mod explain;
pub mod require;
pub mod what_if;
pub mod why_not;

// Utility commands
pub mod info;
pub mod init;
pub mod llm;
pub mod trace;
pub mod validate;
pub mod whoami;

// Skill management
pub mod skill;

// Remote plan commands
pub mod remote;

// Process mining
pub mod mining;

// Interactive
pub mod repl;
