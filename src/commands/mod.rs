// SPDX-License-Identifier: AGPL-3.0-or-later

//! Command implementations.

pub mod app;

// Display commands
pub mod assign;
pub mod board;
pub mod next;
pub mod status;
pub mod summary;

// Task lifecycle
pub mod assert;
pub mod block;
pub mod claim;
pub mod complete;
pub mod unblock;
pub mod unclaim;

// Review
pub mod review;

// Translation & Decomposition
pub mod decompose;
pub mod plan_common;
pub mod translate;

// Session management
pub mod session;

// Spawn
pub mod spawn;
pub mod watch;

// Explanation commands
pub mod describe;
pub mod explain;
pub mod require;
pub mod what_if;
pub mod why_not;

// Discovery journal
pub mod journal;

// Discovery findings
pub mod findings;

// Utility commands
pub mod info;
pub mod init;
pub mod llm;
pub mod trace;
pub mod validate;
pub mod whoami;

// Shell completions
pub mod completions;

// Skill management
pub mod skill;

// P2P plan commands
pub mod forget;
pub mod serve;

// Remote plan commands
pub mod remote;

// Process mining
pub mod mining;

// Interactive
pub mod repl;
