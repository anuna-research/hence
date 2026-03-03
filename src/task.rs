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
    pub supervision: SupervisionInfo,
}

/// Supervision metadata extracted from plan conclusions.
#[derive(Debug, Clone, Default)]
pub struct SupervisionInfo {
    /// Number of claim attempts (v1=first, v2=first retry, etc.)
    pub attempt_count: u32,
    /// Maximum retries allowed (None = unknown/not set)
    pub max_retries: Option<u32>,
    /// Versions that went stale
    pub stale_versions: Vec<u32>,
    /// Versions that timed out
    pub timeout_versions: Vec<u32>,
    /// Whether the task is permanently failed
    pub permanently_failed: bool,
    /// Whether the evaluator judged the task as failed
    pub failed: bool,
    /// Whether the evaluator flagged for review
    pub needs_review: bool,
    /// Latest evaluator confidence score
    pub confidence: Option<f64>,
    /// Whether the lease is currently active (temporal)
    pub lease_active: bool,
    /// Agent identity from latest delegation
    pub delegated_to: Option<String>,
    /// For upstream-blocked tasks: which deps caused the block and why
    pub blocking_reasons: Vec<BlockingReason>,
    /// Whether any pending question with `(for-task TASK)` is currently derived.
    pub waiting_for_human: bool,
}

impl SupervisionInfo {
    /// Returns true if any supervision state is present.
    pub fn has_info(&self) -> bool {
        self.attempt_count > 0
            || self.permanently_failed
            || self.failed
            || self.needs_review
            || !self.stale_versions.is_empty()
            || !self.timeout_versions.is_empty()
            || self.confidence.is_some()
            || self.lease_active
            || self.delegated_to.is_some()
            || !self.blocking_reasons.is_empty()
            || self.waiting_for_human
    }

    /// Format a human-readable detail string.
    pub fn detail_string(&self) -> String {
        let mut parts = Vec::new();

        if self.waiting_for_human {
            parts.push("waiting for human".to_string());
        }

        if self.permanently_failed {
            let total = self.attempt_count.max(1);
            parts.push(format!("permanently failed ({total} attempts exhausted)"));
        } else if self.failed {
            parts.push("failed".to_string());
        } else if self.needs_review {
            parts.push("needs review".to_string());
        }

        if self.attempt_count > 1 {
            if let Some(max) = self.max_retries {
                let max_attempts = max + 1;
                parts.push(format!("attempt {}/{max_attempts}", self.attempt_count));
            } else {
                parts.push(format!("attempt {}", self.attempt_count));
            }
        }

        if !self.stale_versions.is_empty() {
            let vers: Vec<String> = self
                .stale_versions
                .iter()
                .map(|v| format!("v{v}"))
                .collect();
            parts.push(format!("stale: {}", vers.join(", ")));
        }

        if !self.timeout_versions.is_empty() {
            let vers: Vec<String> = self
                .timeout_versions
                .iter()
                .map(|v| format!("v{v}"))
                .collect();
            parts.push(format!("timeout: {}", vers.join(", ")));
        }

        if self.lease_active {
            parts.push("lease active".to_string());
        }

        if let Some(conf) = self.confidence {
            parts.push(format!("confidence: {conf:.2}"));
        }

        if let Some(ref agent) = self.delegated_to {
            parts.push(format!("@{agent}"));
        }

        parts.join(", ")
    }
}

/// Reason a dependency is blocking a task.
#[derive(Debug, Clone)]
pub struct BlockingReason {
    pub dependency: String,
    pub reason: String,
}

/// A pending question extracted from conclusions and theory metadata.
#[derive(Debug, Clone)]
pub struct PendingQuestion {
    /// Question label (e.g., "db-host" from `pending-question-db-host`)
    pub label: String,
    /// Full ask label (e.g., "ask-db-host")
    pub ask_label: String,
    /// Question text from `(meta ask-LABEL (question "..."))`
    pub question: String,
    /// Associated task from `(meta ask-LABEL (for-task ...))`
    pub for_task: Option<String>,
    /// Facts this question provides from `(meta ask-LABEL (provides ...))`
    pub provides: Vec<String>,
    /// Context note from `(meta ask-LABEL (context "..."))`, empty if absent
    pub context: String,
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

/// Extract question label from a `pending-question-*` literal.
pub fn label_from_pending_question(name: &str) -> Option<String> {
    name.strip_prefix("pending-question-")
        .or_else(|| name.strip_prefix("pending_question_"))
        .map(|rest| rest.to_string())
}

/// Extract all pending question labels from conclusions.
pub fn extract_pending_question_labels(conclusions: &[Conclusion]) -> HashSet<String> {
    conclusions
        .iter()
        .filter(|c| c.is_positive() && !c.literal.negation)
        .filter_map(|c| label_from_pending_question(c.literal.name()))
        .collect()
}

/// Extract task names that are waiting for human input.
///
/// A task is `waiting-for-human` when any `pending-question-LABEL` is derived
/// whose metadata contains `(for-task TASK)` matching that task.
pub fn extract_waiting_for_human(pending_questions: &[PendingQuestion]) -> HashSet<String> {
    pending_questions
        .iter()
        .filter_map(|q| q.for_task.clone())
        .collect()
}

/// Extract pending questions with metadata from conclusions and theory.
///
/// Scans conclusions for `pending-question-LABEL` derivations, then looks up
/// the corresponding `ask-LABEL` metadata in the theory for question text,
/// for-task, and provides fields.
pub fn extract_pending_questions(
    conclusions: &[Conclusion],
    theory: &Theory,
) -> Vec<PendingQuestion> {
    let labels = extract_pending_question_labels(conclusions);
    let mut questions: Vec<PendingQuestion> = labels
        .into_iter()
        .map(|label| {
            let ask_label = format!("ask-{label}");
            let (question, for_task, provides, context) =
                if let Some(meta) = theory.get_meta(&ask_label) {
                    let q = match meta.properties.get("question") {
                        Some(spindle_core::theory::MetaValue::String(s)) => s.clone(),
                        _ => String::new(),
                    };
                    let ft = match meta.properties.get("for-task") {
                        Some(spindle_core::theory::MetaValue::String(s)) => {
                            // Strip "task-" prefix if present (meta stores "task-deploy")
                            Some(s.strip_prefix("task-").unwrap_or(s).to_string())
                        }
                        _ => None,
                    };
                    let prov = match meta.properties.get("provides") {
                        Some(spindle_core::theory::MetaValue::List(items)) => items.clone(),
                        Some(spindle_core::theory::MetaValue::String(s)) => vec![s.clone()],
                        _ => Vec::new(),
                    };
                    let ctx = match meta.properties.get("context") {
                        Some(spindle_core::theory::MetaValue::String(s)) => s.clone(),
                        _ => String::new(),
                    };
                    (q, ft, prov, ctx)
                } else {
                    (String::new(), None, Vec::new(), String::new())
                };

            PendingQuestion {
                label,
                ask_label,
                question,
                for_task,
                provides,
                context,
            }
        })
        .collect();
    questions.sort_by(|a, b| a.label.cmp(&b.label));
    questions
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
    build_task_list_impl(conclusions, None)
}

/// Build the full task list with supervision metadata from conclusions and theory.
pub fn build_task_list_with_supervision(conclusions: &[Conclusion], theory: &Theory) -> Vec<Task> {
    build_task_list_impl(conclusions, Some(theory))
}

fn build_task_list_impl(conclusions: &[Conclusion], theory: Option<&Theory>) -> Vec<Task> {
    let task_names = extract_task_names(conclusions);
    let ready = extract_ready(conclusions);
    let completed = extract_completed(conclusions);
    let claimed = extract_claimed(conclusions);
    let blocked = extract_blocked(conclusions);
    let upstream_blocked = extract_upstream_blocked(conclusions);
    let assignments = extract_parsed_assignments(conclusions);

    let (supervision_map, waiting_tasks) = if let Some(theory) = theory {
        let si = extract_supervision_info(&task_names, conclusions, theory);
        let pqs = extract_pending_questions(conclusions, theory);
        let wt = extract_waiting_for_human(&pqs);
        (si, wt)
    } else {
        (HashMap::new(), HashSet::new())
    };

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
            let mut supervision = supervision_map.get(&name).cloned().unwrap_or_default();
            if waiting_tasks.contains(&name) {
                supervision.waiting_for_human = true;
            }

            Task {
                name,
                state,
                assigned_to,
                supervision,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Supervision info extraction
// ---------------------------------------------------------------------------

/// Extract task dependencies from the theory's readiness rules.
/// Returns a map: task -> list of dependency task names.
pub fn extract_task_deps(
    conclusions: &[Conclusion],
    theory: &Theory,
) -> HashMap<String, Vec<String>> {
    let all_tasks: HashSet<String> = extract_task_names(conclusions).into_iter().collect();
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();

    for rule in theory.rules() {
        for head_lit in rule.head.iter() {
            let head_name = head_lit.name();
            if let Some(target_task) = task_from_ready(head_name)
                && all_tasks.contains(&target_task)
            {
                let entry = deps.entry(target_task).or_default();
                for body_lit in rule.body.iter() {
                    let body_name = body_lit.name();
                    if let Some(dep_task) = task_from_completed(body_name)
                        && all_tasks.contains(&dep_task)
                        && !entry.contains(&dep_task)
                    {
                        entry.push(dep_task);
                    }
                }
            }
        }
    }

    deps
}

/// Extract supervision info for all tasks from conclusions and theory.
fn extract_supervision_info(
    task_names: &[String],
    conclusions: &[Conclusion],
    theory: &Theory,
) -> HashMap<String, SupervisionInfo> {
    use regex::Regex;

    let mut info: HashMap<String, SupervisionInfo> = HashMap::new();

    // Initialize all tasks
    for name in task_names {
        info.insert(name.clone(), SupervisionInfo::default());
    }

    // Single pass over conclusions for non-versioned predicates
    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();

        // permanently-failed-{task}
        if let Some(task) = name
            .strip_prefix("permanently-failed-")
            .or_else(|| name.strip_prefix("permanently_failed_"))
            && let Some(si) = info.get_mut(task)
        {
            si.permanently_failed = true;
        }

        // failed-{task}
        if let Some(task) = strip_prefix_sep(name, "failed")
            && let Some(si) = info.get_mut(&task)
        {
            si.failed = true;
        }

        // needs-review-{task}
        if let Some(task) = name
            .strip_prefix("needs-review-")
            .or_else(|| name.strip_prefix("needs_review_"))
            && let Some(si) = info.get_mut(task)
        {
            si.needs_review = true;
        }
    }

    // Single pass over conclusions for versioned predicates.
    // Generic regexes compiled once, task name extracted from capture groups.
    let claim_re = Regex::new(r"^claim[-_]v(\d+)[-_](.+?)[-_]by[-_](.+)$").unwrap();
    let stale_re = Regex::new(r"^stale[-_]v(\d+)[-_](.+)$").unwrap();
    let timeout_re = Regex::new(r"^timeout[-_]v(\d+)[-_](.+)$").unwrap();
    let leased_re = Regex::new(r"^leased[-_]v(\d+)[-_](.+)$").unwrap();
    let deleg_re = Regex::new(r"^delegated[-_]v(\d+)[-_](.+?)[-_]to[-_]agent:(.+)$").unwrap();
    let conf_re =
        Regex::new(r"^eval[-_]confidence[-_]v(\d+)[-_](.+?)[-_](\d+(?:\.\d+)?)$").unwrap();

    // Track max versions per task (task_name -> (max_claim, max_deleg, max_conf))
    let mut max_vers: HashMap<String, (u32, u32, u32)> = HashMap::new();

    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let cname = c.literal.name();

        if let Some(caps) = claim_re.captures(cname) {
            let task = &caps[2];
            if let (Ok(v), Some(si)) = (caps[1].parse::<u32>(), info.get_mut(task)) {
                let entry = max_vers.entry(task.to_string()).or_default();
                if v > entry.0 {
                    entry.0 = v;
                }
                let _ = si; // just validating task exists
            }
        } else if let Some(caps) = stale_re.captures(cname) {
            let task = &caps[2];
            if let (Ok(v), Some(si)) = (caps[1].parse::<u32>(), info.get_mut(task)) {
                si.stale_versions.push(v);
            }
        } else if let Some(caps) = timeout_re.captures(cname) {
            let task = &caps[2];
            if let (Ok(v), Some(si)) = (caps[1].parse::<u32>(), info.get_mut(task)) {
                si.timeout_versions.push(v);
            }
        } else if let Some(caps) = leased_re.captures(cname) {
            let task = &caps[2];
            if let Some(si) = info.get_mut(task) {
                si.lease_active = true;
            }
        } else if let Some(caps) = deleg_re.captures(cname) {
            let task = &caps[2];
            if let (Ok(v), Some(si)) = (caps[1].parse::<u32>(), info.get_mut(task)) {
                let entry = max_vers.entry(task.to_string()).or_default();
                if v > entry.1 {
                    entry.1 = v;
                    si.delegated_to = Some(caps[3].to_string());
                }
            }
        } else if let Some(caps) = conf_re.captures(cname) {
            let task = &caps[2];
            if let (Ok(v), Some(si)) = (caps[1].parse::<u32>(), info.get_mut(task)) {
                let entry = max_vers.entry(task.to_string()).or_default();
                if v > entry.2 {
                    entry.2 = v;
                    if let Ok(score) = caps[3].parse::<f64>() {
                        si.confidence = Some(score);
                    }
                }
            }
        }
    }

    // Apply max claim versions and sort stale/timeout lists
    for (task_name, (max_claim, _, _)) in &max_vers {
        if let Some(si) = info.get_mut(task_name.as_str()) {
            si.attempt_count = *max_claim;
        }
    }
    for si in info.values_mut() {
        si.stale_versions.sort();
        si.timeout_versions.sort();
    }

    // Extract max_retries from theory metadata for each task
    for task_name in task_names {
        let meta_label = format!("task-{task_name}");
        if let Some(meta_block) = theory.get_meta(&meta_label)
            && let Some(spindle_core::theory::MetaValue::String(retries)) =
                meta_block.properties.get("max-retries")
            && let Ok(n) = retries.parse::<u32>()
            && let Some(si) = info.get_mut(task_name)
        {
            si.max_retries = Some(n);
        }
    }

    // For upstream-blocked tasks, find blocking reasons
    let deps = extract_task_deps(conclusions, theory);
    let upstream_blocked = extract_upstream_blocked(conclusions);

    for task_name in task_names {
        if !upstream_blocked.contains(task_name) {
            continue;
        }
        // Collect dep info snapshot first to avoid borrow conflict
        let blocking: Vec<BlockingReason> = deps
            .get(task_name)
            .map(|task_deps| {
                task_deps
                    .iter()
                    .filter_map(|dep| {
                        let dep_info = info.get(dep)?;
                        let reason = if dep_info.permanently_failed {
                            "permanently failed".to_string()
                        } else if dep_info.failed {
                            "failed".to_string()
                        } else if !dep_info.timeout_versions.is_empty() {
                            format!("timed out (v{})", dep_info.timeout_versions.last().unwrap())
                        } else if !dep_info.stale_versions.is_empty() {
                            format!("stale (v{})", dep_info.stale_versions.last().unwrap())
                        } else if upstream_blocked.contains(dep) {
                            "upstream blocked".to_string()
                        } else {
                            return None; // dep is fine
                        };
                        Some(BlockingReason {
                            dependency: dep.clone(),
                            reason,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        if let Some(si) = info.get_mut(task_name) {
            si.blocking_reasons = blocking;
        }
    }

    info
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

    #[test]
    fn test_label_from_pending_question() {
        assert_eq!(
            label_from_pending_question("pending-question-db-host"),
            Some("db-host".to_string())
        );
        assert_eq!(
            label_from_pending_question("pending_question_db_host"),
            Some("db_host".to_string())
        );
        assert_eq!(label_from_pending_question("pending-db-host"), None);
        assert_eq!(label_from_pending_question("question-db-host"), None);
    }

    #[test]
    fn test_pending_question_derived_when_facts_absent() {
        // r-need fires unconditionally; r-close is inapplicable (no facts known)
        let spl = r#"
            (given task-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (normally r-answered-db-port db-port db-port-known)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let labels = extract_pending_question_labels(&conclusions);
        assert!(
            labels.contains("db-host"),
            "pending-question-db-host should be derived"
        );

        let questions = extract_pending_questions(&conclusions, &theory);
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].label, "db-host");
        assert_eq!(questions[0].question, "What database host?");
        assert_eq!(questions[0].for_task, Some("deploy".to_string()));
        assert_eq!(questions[0].provides, vec!["db-host", "db-port"]);
    }

    #[test]
    fn test_pending_question_not_derived_when_facts_present() {
        // Both facts present → r-close fires → defeats r-need → question closed
        let spl = r#"
            (given task-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (normally r-answered-db-port db-port db-port-known)
            (given db-host)
            (given db-port)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let labels = extract_pending_question_labels(&conclusions);
        assert!(
            labels.is_empty(),
            "pending-question should not be derived when all facts present"
        );
    }

    #[test]
    fn test_pending_question_partial_answer() {
        // Only db-host answered; r-close body (and db-host-known db-port-known)
        // is unsatisfied → r-need undefeated → question still pending.
        let spl = r#"
            (given task-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (normally r-answered-db-port db-port db-port-known)
            (given db-host)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let labels = extract_pending_question_labels(&conclusions);
        assert!(
            labels.contains("db-host"),
            "partial answer: pending-question-db-host should still be derived"
        );
    }

    #[test]
    fn test_waiting_for_human_derived_from_pending_question() {
        // pending-question-db-host has (for-task task-deploy) → waiting-for-human-deploy
        let spl = r#"
            (given task-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (normally r-answered-db-port db-port db-port-known)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let pqs = extract_pending_questions(&conclusions, &theory);
        let waiting = extract_waiting_for_human(&pqs);
        assert!(
            waiting.contains("deploy"),
            "deploy should be waiting-for-human"
        );
    }

    #[test]
    fn test_waiting_for_human_not_derived_when_answered() {
        // All facts present → question closed → no waiting-for-human
        let spl = r#"
            (given task-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (normally r-answered-db-port db-port db-port-known)
            (given db-host)
            (given db-port)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let pqs = extract_pending_questions(&conclusions, &theory);
        let waiting = extract_waiting_for_human(&pqs);
        assert!(
            waiting.is_empty(),
            "no task should be waiting when all questions answered"
        );
    }

    #[test]
    fn test_waiting_for_human_no_for_task() {
        // Question without for-task → no waiting-for-human
        let pqs = vec![PendingQuestion {
            label: "db-host".to_string(),
            ask_label: "ask-db-host".to_string(),
            question: "What database host?".to_string(),
            for_task: None,
            provides: vec!["db-host".to_string()],
            context: String::new(),
        }];
        let waiting = extract_waiting_for_human(&pqs);
        assert!(waiting.is_empty(), "no waiting-for-human without for-task");
    }

    #[test]
    fn test_waiting_for_human_multiple_questions_same_task() {
        // Two pending questions for the same task → only one entry
        let pqs = vec![
            PendingQuestion {
                label: "db-host".to_string(),
                ask_label: "ask-db-host".to_string(),
                question: "What database host?".to_string(),
                for_task: Some("deploy".to_string()),
                provides: vec!["db-host".to_string()],
                context: String::new(),
            },
            PendingQuestion {
                label: "db-port".to_string(),
                ask_label: "ask-db-port".to_string(),
                question: "What database port?".to_string(),
                for_task: Some("deploy".to_string()),
                provides: vec!["db-port".to_string()],
                context: String::new(),
            },
        ];
        let waiting = extract_waiting_for_human(&pqs);
        assert_eq!(waiting.len(), 1);
        assert!(waiting.contains("deploy"));
    }

    #[test]
    fn test_build_task_list_includes_waiting_for_human() {
        // End-to-end: build_task_list_with_supervision sets waiting_for_human
        let spl = r#"
            (given agent-coder-available)
            (given task-deploy)
            (given no-deps-deploy)
            (normally r-ready-deploy (and task-deploy no-deps-deploy) ready-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host db-host-known (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let tasks = build_task_list_with_supervision(&conclusions, &theory);
        let deploy = tasks.iter().find(|t| t.name == "deploy").unwrap();
        assert!(
            deploy.supervision.waiting_for_human,
            "deploy should have waiting_for_human=true"
        );
        assert!(
            deploy.supervision.has_info(),
            "supervision should have info when waiting"
        );
        assert!(
            deploy
                .supervision
                .detail_string()
                .contains("waiting for human"),
            "detail string should include 'waiting for human'"
        );
    }

    #[test]
    fn test_build_task_list_no_waiting_when_answered() {
        // Question answered → waiting_for_human should be false
        let spl = r#"
            (given agent-coder-available)
            (given task-deploy)
            (given no-deps-deploy)
            (normally r-ready-deploy (and task-deploy no-deps-deploy) ready-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host db-host-known (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
            (normally r-answered-db-host db-host db-host-known)
            (given db-host)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let tasks = build_task_list_with_supervision(&conclusions, &theory);
        let deploy = tasks.iter().find(|t| t.name == "deploy").unwrap();
        assert!(
            !deploy.supervision.waiting_for_human,
            "deploy should not have waiting_for_human when question is answered"
        );
    }

    #[test]
    fn test_extract_pending_question_context() {
        // Context field should be extracted from ask metadata (CON-007)
        let spl = r#"
            (given agent-coder-available)
            (given task-deploy)
            (given no-deps-deploy)
            (normally r-ready-deploy (and task-deploy no-deps-deploy) ready-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (context "First deploy to staging — no database exists yet")
              (provides db-host db-port))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host (and db-host-known db-port-known) (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let pqs = extract_pending_questions(&conclusions, &theory);
        assert_eq!(pqs.len(), 1);
        assert_eq!(pqs[0].label, "db-host");
        assert_eq!(
            pqs[0].context,
            "First deploy to staging — no database exists yet"
        );
    }

    #[test]
    fn test_extract_pending_question_no_context() {
        // When context is absent, it should be an empty string
        let spl = r#"
            (given agent-coder-available)
            (given task-deploy)
            (given no-deps-deploy)
            (normally r-ready-deploy (and task-deploy no-deps-deploy) ready-deploy)
            (given ask-db-host)
            (meta ask-db-host
              (question "What database host?")
              (for-task task-deploy)
              (provides db-host))
            (normally r-need-db-host ask-db-host pending-question-db-host)
            (normally r-close-db-host db-host-known (not pending-question-db-host))
            (prefer r-close-db-host r-need-db-host)
        "#;
        let theory = crate::plan::parse_spl_string(spl).unwrap();
        let conclusions = spindle_core::reason(&theory).unwrap();

        let pqs = extract_pending_questions(&conclusions, &theory);
        assert_eq!(pqs.len(), 1);
        assert_eq!(pqs[0].context, "");
    }
}
