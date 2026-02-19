// SPDX-License-Identifier: AGPL-3.0-or-later

//! Supervisor module — manages agent lifecycle with leases, liveness
//! monitoring, and failure propagation (REQ-006).
//!
//! The supervisor is the spawn process itself. It holds a time-bounded lease
//! on a task, monitors agent liveness through passive observation, and asserts
//! staleness when activity ceases. The plan's defeasible logic propagates
//! failure consequences through the dependency graph.

pub mod monitor;
pub mod supervisor_loop;
