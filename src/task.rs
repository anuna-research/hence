// SPDX-License-Identifier: AGPL-3.0-or-later

//! Task and agent extraction from conclusions.
//!
//! Handles naming conventions:
//!   - SPL: task-X, ready-X, completed-X, assign-to-X-AGENT
//!   - DFL: task_X, ready_X, completed_X, assignTo_X_AGENT

use std::collections::{HashMap, HashSet};

use spindle_core::conclusion::Conclusion;
use spindle_core::theory::Theory;

/// Task lifecycle state derived from conclusions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Backlog,
    Ready,
    InProgress,
    Blocked,
    UpstreamBlocked,
    Done,
}

/// A task extracted from plan conclusions.
#[derive(Debug, Clone)]
pub struct Task {
    pub name: String,
    pub state: TaskState,
    pub assigned_to: Vec<String>,
}

/// An assignment extracted from conclusions.
#[derive(Debug, Clone)]
pub struct Assignment {
    pub task: String,
    pub agent: String,
    pub literal_name: String,
}

// ---------------------------------------------------------------------------
// Literal name helpers
// ---------------------------------------------------------------------------

/// Check if a literal name starts with a prefix followed by `_`, `-`, or `(`.
fn has_prefix(name: &str, prefix: &str) -> bool {
    name == prefix
        || name.starts_with(&format!("{prefix}_"))
        || name.starts_with(&format!("{prefix}-"))
        || name.starts_with(&format!("{prefix}("))
}

/// Filter positive, non-negated conclusions whose literal name matches a prefix.
fn extract_by_prefix<'a>(conclusions: &'a [Conclusion], prefix: &str) -> Vec<&'a Conclusion> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation && has_prefix(c.literal.name(), prefix))
        .collect()
}

// ---------------------------------------------------------------------------
// Strip-prefix helpers (handle both `_` and `-` separators)
// ---------------------------------------------------------------------------

/// Strip a known prefix (including separator) from a literal name.
/// E.g. strip_prefix_sep("completed-auth", "completed") -> Some("auth")
fn strip_prefix_sep(name: &str, prefix: &str) -> Option<String> {
    name.strip_prefix(&format!("{prefix}_"))
        .or_else(|| name.strip_prefix(&format!("{prefix}-")))
        .map(|rest| rest.to_string())
}

// ---------------------------------------------------------------------------
// Assignment extraction
// ---------------------------------------------------------------------------

/// Extract all assignment conclusions.
/// Supports: `assignTo_TASK_AGENT`, `assign-to-TASK-AGENT`, `assign-TASK-AGENT`
pub fn extract_assignments(conclusions: &[Conclusion]) -> Vec<&Conclusion> {
    let mut result: Vec<&Conclusion> = Vec::new();
    // assignTo covers assignTo_ and assignTo(
    result.extend(extract_by_prefix(conclusions, "assignTo"));
    // assign covers assign-to- and assign-
    result.extend(extract_by_prefix(conclusions, "assign"));
    result
}

/// Parse an assignment literal name into (task, agent).
///
/// Formats:
///   - `assignTo_task_agent`  → task=task, agent=agent
///   - `assign-to-task-agent` → task=task, agent=agent
///   - `assign-task-agent`    → task=task, agent=agent
///
/// For multi-segment tasks like `assign-to-core-types-coder`:
///   task = all parts except last, agent = last part.
///
/// When `known_tasks` is provided, disambiguates hyphenated names by matching
/// against known task names (longest match first). This handles cases like
/// `assign-to-baseline-claude-tester` where both task and agent contain hyphens.
#[allow(dead_code)]
pub fn parse_assignment(name: &str) -> Option<Assignment> {
    parse_assignment_with_context(name, &HashSet::new())
}

/// Parse an assignment with known task names for disambiguation.
pub fn parse_assignment_with_context(
    name: &str,
    known_tasks: &HashSet<String>,
) -> Option<Assignment> {
    // Order matters: check longer prefixes first
    if let Some(rest) = name.strip_prefix("assignTo_") {
        // DFL: assignTo_task_agent — underscores are unambiguous
        let parts: Vec<&str> = rest.splitn(2, '_').collect();
        split_task_agent(parts, name)
    } else if let Some(rest) = name.strip_prefix("assign-to-") {
        // SPL with "to": assign-to-task-agent
        resolve_kebab_assignment(rest, name, known_tasks)
    } else if let Some(rest) = name.strip_prefix("assign-") {
        // SPL without "to": assign-task-agent
        resolve_kebab_assignment(rest, name, known_tasks)
    } else {
        None
    }
}

/// Resolve a kebab-case assignment suffix like `baseline-claude-tester` into
/// (task, agent) using known task names when available, falling back to
/// rightmost-hyphen split.
fn resolve_kebab_assignment(
    rest: &str,
    original: &str,
    known_tasks: &HashSet<String>,
) -> Option<Assignment> {
    if !known_tasks.is_empty() {
        // Try known task names, longest match first, to find where task ends
        let mut candidates: Vec<&String> = known_tasks
            .iter()
            .filter(|t| {
                rest.starts_with(t.as_str())
                    && rest.len() > t.len()
                    && rest.as_bytes()[t.len()] == b'-'
            })
            .collect();
        candidates.sort_by_key(|b| std::cmp::Reverse(b.len()));

        if let Some(task) = candidates.first() {
            let agent = &rest[task.len() + 1..];
            if !agent.is_empty() {
                return Some(Assignment {
                    task: task.to_string(),
                    agent: agent.to_string(),
                    literal_name: original.to_string(),
                });
            }
        }
    }

    // Fallback: rightmost hyphen split (last segment = agent)
    let parts: Vec<&str> = rest.rsplitn(2, '-').collect();
    rsplit_task_agent(parts, original)
}

/// Split "task_agent" or "task-part_agent" using last separator.
fn split_task_agent(parts: Vec<&str>, original: &str) -> Option<Assignment> {
    if parts.len() >= 2 {
        // For DFL: everything after prefix, split by sep, last = agent
        let rest = original.strip_prefix("assignTo_")?;
        let segments: Vec<&str> = rest.split('_').collect();
        if segments.len() >= 2 {
            let agent = segments.last().unwrap().to_string();
            let task = segments[..segments.len() - 1].join("_");
            Some(Assignment {
                task,
                agent,
                literal_name: original.to_string(),
            })
        } else if segments.len() == 1 {
            Some(Assignment {
                task: segments[0].to_string(),
                agent: String::new(),
                literal_name: original.to_string(),
            })
        } else {
            None
        }
    } else if parts.len() == 1 {
        Some(Assignment {
            task: parts[0].to_string(),
            agent: String::new(),
            literal_name: original.to_string(),
        })
    } else {
        None
    }
}

/// For rsplitn(2, '-') the result is [last_part, everything_before].
fn rsplit_task_agent(parts: Vec<&str>, original: &str) -> Option<Assignment> {
    if parts.len() == 2 {
        Some(Assignment {
            task: parts[1].to_string(),
            agent: parts[0].to_string(),
            literal_name: original.to_string(),
        })
    } else if parts.len() == 1 {
        Some(Assignment {
            task: parts[0].to_string(),
            agent: String::new(),
            literal_name: original.to_string(),
        })
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Task name extraction
// ---------------------------------------------------------------------------

/// Extract task name from a ready-* literal.
pub fn task_from_ready(name: &str) -> Option<String> {
    strip_prefix_sep(name, "ready")
}

/// Extract task name from a completed-* literal.
pub fn task_from_completed(name: &str) -> Option<String> {
    strip_prefix_sep(name, "completed")
}

/// Extract task name from a claimed-* literal.
pub fn task_from_claimed(name: &str) -> Option<String> {
    strip_prefix_sep(name, "claimed")
}

/// Extract task name from a blocked-* literal.
pub fn task_from_blocked(name: &str) -> Option<String> {
    strip_prefix_sep(name, "blocked")
}

/// Extract task name from an upstream-blocked-* literal.
pub fn task_from_upstream_blocked(name: &str) -> Option<String> {
    name.strip_prefix("upstream-blocked-")
        .or_else(|| name.strip_prefix("upstream_blocked_"))
        .map(|rest| rest.to_string())
}

// ---------------------------------------------------------------------------
// Bulk extraction from conclusions
// ---------------------------------------------------------------------------

/// Extract all task names from `task-X` / `task_X` facts.
pub fn extract_task_names(conclusions: &[Conclusion]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut tasks = Vec::new();
    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();
        if let Some(task) = strip_prefix_sep(name, "task")
            && seen.insert(task.clone())
        {
            tasks.push(task);
        }
    }
    tasks
}

/// Extract names of completed tasks.
pub fn extract_completed(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| task_from_completed(c.literal.name()))
        .collect()
}

/// Extract names of ready tasks.
pub fn extract_ready(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| task_from_ready(c.literal.name()))
        .collect()
}

/// Extract names of claimed (in-progress) tasks.
pub fn extract_claimed(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| task_from_claimed(c.literal.name()))
        .collect()
}

/// Extract names of blocked tasks.
pub fn extract_blocked(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| task_from_blocked(c.literal.name()))
        .collect()
}

/// Extract names of upstream-blocked tasks (dependency failure propagation).
pub fn extract_upstream_blocked(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| task_from_upstream_blocked(c.literal.name()))
        .collect()
}

/// Parse all assignment conclusions into `Assignment` structs.
///
/// Uses known task names from conclusions to disambiguate hyphenated
/// task/agent boundaries in `assign-to-TASK-AGENT` literals.
pub fn extract_parsed_assignments(conclusions: &[Conclusion]) -> Vec<Assignment> {
    let known_tasks: HashSet<String> = extract_task_names(conclusions).into_iter().collect();
    extract_assignments(conclusions)
        .into_iter()
        .filter_map(|c| parse_assignment_with_context(c.literal.name(), &known_tasks))
        .collect()
}

// ---------------------------------------------------------------------------
// Filtering
// ---------------------------------------------------------------------------

/// Filter assignments to exclude completed tasks.
pub fn filter_completed(
    assignments: Vec<Assignment>,
    completed: &HashSet<String>,
) -> Vec<Assignment> {
    assignments
        .into_iter()
        .filter(|a| !completed.contains(&a.task))
        .collect()
}

// ---------------------------------------------------------------------------
// Task board construction
// ---------------------------------------------------------------------------

/// Build the full task list with states from conclusions.
pub fn build_task_list(conclusions: &[Conclusion]) -> Vec<Task> {
    let task_names = extract_task_names(conclusions);
    let ready = extract_ready(conclusions);
    let completed = extract_completed(conclusions);
    let claimed = extract_claimed(conclusions);
    let blocked = extract_blocked(conclusions);
    let upstream_blocked = extract_upstream_blocked(conclusions);
    let assignments = extract_parsed_assignments(conclusions);

    // Group assignments by task
    let mut assign_map: HashMap<&str, Vec<String>> = HashMap::new();
    for a in &assignments {
        assign_map.entry(&a.task).or_default().push(a.agent.clone());
    }

    task_names
        .into_iter()
        .map(|name| {
            let state = if completed.contains(&name) {
                TaskState::Done
            } else if blocked.contains(&name) {
                TaskState::Blocked
            } else if upstream_blocked.contains(&name) {
                TaskState::UpstreamBlocked
            } else if claimed.contains(&name) {
                TaskState::InProgress
            } else if ready.contains(&name) {
                TaskState::Ready
            } else {
                TaskState::Backlog
            };

            let assigned_to = assign_map.get(name.as_str()).cloned().unwrap_or_default();

            Task {
                name,
                state,
                assigned_to,
            }
        })
        .collect()
}

/// Extract next actions: assignments for ready tasks that are not completed,
/// claimed, blocked, or upstream-blocked.
pub fn extract_next_actions(conclusions: &[Conclusion], _theory: &Theory) -> Vec<Assignment> {
    let ready = extract_ready(conclusions);
    let completed = extract_completed(conclusions);
    let claimed = extract_claimed(conclusions);
    let blocked = extract_blocked(conclusions);
    let upstream_blocked = extract_upstream_blocked(conclusions);
    let assignments = extract_parsed_assignments(conclusions);

    // If no ready tasks, return all assignments (unfiltered)
    if ready.is_empty() {
        return assignments;
    }

    assignments
        .into_iter()
        .filter(|a| {
            ready.contains(&a.task)
                && !completed.contains(&a.task)
                && !claimed.contains(&a.task)
                && !blocked.contains(&a.task)
                && !upstream_blocked.contains(&a.task)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_has_prefix() {
        assert!(has_prefix("task-auth", "task"));
        assert!(has_prefix("task_auth", "task"));
        assert!(has_prefix("assignTo_auth_coder", "assignTo"));
        assert!(has_prefix("assign-to-auth-coder", "assign"));
        assert!(!has_prefix("tasking", "task"));
        // Exact match returns true (bare literal with no suffix)
        assert!(has_prefix("ready", "ready"));
    }

    #[test]
    fn test_strip_prefix_sep() {
        assert_eq!(
            strip_prefix_sep("completed-auth", "completed"),
            Some("auth".into())
        );
        assert_eq!(
            strip_prefix_sep("completed_auth", "completed"),
            Some("auth".into())
        );
        assert_eq!(strip_prefix_sep("completedauth", "completed"), None);
    }

    #[test]
    fn test_parse_assignment_spl() {
        let a = parse_assignment("assign-to-auth-coder").unwrap();
        assert_eq!(a.task, "auth");
        assert_eq!(a.agent, "coder");

        let a = parse_assignment("assign-to-core-types-coder").unwrap();
        assert_eq!(a.task, "core-types");
        assert_eq!(a.agent, "coder");
    }

    #[test]
    fn test_parse_assignment_spl_short() {
        let a = parse_assignment("assign-auth-coder").unwrap();
        assert_eq!(a.task, "auth");
        assert_eq!(a.agent, "coder");
    }

    #[test]
    fn test_parse_assignment_hyphenated_agent_with_context() {
        let mut tasks = HashSet::new();
        tasks.insert("baseline".to_string());
        tasks.insert("local-baseline".to_string());

        // Hyphenated agent: assign-to-baseline-claude-tester
        let a = parse_assignment_with_context("assign-to-baseline-claude-tester", &tasks).unwrap();
        assert_eq!(a.task, "baseline");
        assert_eq!(a.agent, "claude-tester");

        // Multi-segment task + hyphenated agent
        let a = parse_assignment_with_context("assign-to-local-baseline-claude-tester", &tasks)
            .unwrap();
        assert_eq!(a.task, "local-baseline");
        assert_eq!(a.agent, "claude-tester");

        // Fallback when no known tasks match
        let empty: HashSet<String> = HashSet::new();
        let a = parse_assignment_with_context("assign-to-auth-coder", &empty).unwrap();
        assert_eq!(a.task, "auth");
        assert_eq!(a.agent, "coder");
    }

    #[test]
    fn test_parse_assignment_dfl() {
        let a = parse_assignment("assignTo_auth_coder").unwrap();
        assert_eq!(a.task, "auth");
        assert_eq!(a.agent, "coder");

        let a = parse_assignment("assignTo_core_types_security").unwrap();
        assert_eq!(a.task, "core_types");
        assert_eq!(a.agent, "security");
    }

    /// End-to-end test: parse an SPL plan with hyphenated agent name and verify
    /// that build_task_list correctly extracts the task and assignment.
    #[test]
    fn test_build_task_list_hyphenated_agent() {
        let spl = r#"
            (given agent-claude-tester-available)
            (given task-baseline)
            (given no-deps-baseline)
            (normally r-ready-baseline (and task-baseline no-deps-baseline) ready-baseline)
            (normally r-assign-baseline (and ready-baseline agent-claude-tester-available) assign-to-baseline-claude-tester)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let tasks = build_task_list(&conclusions);
        assert_eq!(tasks.len(), 1, "should find 1 task");
        assert_eq!(tasks[0].name, "baseline");
        assert_eq!(tasks[0].state, TaskState::Ready);
        assert_eq!(
            tasks[0].assigned_to,
            vec!["claude-tester"],
            "agent should be claude-tester"
        );
    }

    #[test]
    fn test_task_from_upstream_blocked() {
        assert_eq!(
            task_from_upstream_blocked("upstream-blocked-impl"),
            Some("impl".to_string())
        );
        assert_eq!(
            task_from_upstream_blocked("upstream_blocked_impl"),
            Some("impl".to_string())
        );
        assert_eq!(task_from_upstream_blocked("blocked-impl"), None);
        assert_eq!(task_from_upstream_blocked("upstream-blocked"), None);
    }

    #[test]
    fn test_build_task_list_upstream_blocked_state() {
        let spl = r#"
            (given task-auth)
            (given task-impl)
            (given no-deps-auth)
            (normally r-ready-auth (and task-auth no-deps-auth) ready-auth)
            (normally r-ready-impl (and task-impl completed-auth) ready-impl)
            (given completed-auth)
            (given upstream-blocked-impl)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let tasks = build_task_list(&conclusions);
        let impl_task = tasks.iter().find(|t| t.name == "impl").unwrap();
        assert_eq!(impl_task.state, TaskState::UpstreamBlocked);
    }
}
