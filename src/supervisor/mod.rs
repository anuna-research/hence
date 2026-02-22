// SPDX-License-Identifier: AGPL-3.0-or-later

//! Supervisor module — lease management, liveness monitoring, and failure
//! propagation for the spawn lifecycle (REQ-006).
//!
//! Three roles with distinct cryptographic identities provide auditability:
//! - **Supervisor** signs lifecycle claims (lease, renewal, stale, timeout)
//! - **Agent** signs work output claims
//! - **Evaluator** signs result assessments
//!
//! The identities are for attribution, not access control. All roles run on
//! the same machine with the same filesystem permissions.

pub mod claims;
pub mod monitor;
pub mod supervisor_loop;

pub use supervisor_loop::{AgentExitReason, SupervisorConfig, run_supervised};
