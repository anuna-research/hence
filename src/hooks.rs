// SPDX-License-Identifier: AGPL-3.0-or-later

//! Lifecycle hook execution for hence plugins.
//!
//! Hooks are scripts in `$XDG_CONFIG_HOME/hence/hooks/` (global, default
//! `~/.config/hence/hooks/`) and `.hence/hooks/` (local) that run after
//! lifecycle events (claim, complete, block, unblock, assert). Hook failures
//! produce warnings but never affect the primary operation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::config;
use crate::lifecycle;

/// A lifecycle event that triggers hooks.
#[derive(Debug, Clone, Copy)]
#[allow(clippy::enum_variant_names)]
pub enum HookEvent {
    PostClaim,
    PostComplete,
    PostBlock,
    PostUnblock,
    PostAssert,
    PostPlanComplete,
    PostQuestion,
    PostQuestionClosed,
}

impl HookEvent {
    /// Hook script filename (e.g. "post-claim").
    pub fn script_name(self) -> &'static str {
        match self {
            Self::PostClaim => "post-claim",
            Self::PostComplete => "post-complete",
            Self::PostBlock => "post-block",
            Self::PostUnblock => "post-unblock",
            Self::PostAssert => "post-assert",
            Self::PostPlanComplete => "post-plan-complete",
            Self::PostQuestion => "post-question",
            Self::PostQuestionClosed => "post-question-closed",
        }
    }

    /// Event type string for HENCE_EVENT env var.
    pub fn event_type(self) -> &'static str {
        match self {
            Self::PostClaim => "claim",
            Self::PostComplete => "complete",
            Self::PostBlock => "block",
            Self::PostUnblock => "unblock",
            Self::PostAssert => "assert",
            Self::PostPlanComplete => "plan-complete",
            Self::PostQuestion => "post-question",
            Self::PostQuestionClosed => "post-question-closed",
        }
    }
}

/// Context passed to a hook.
pub struct HookContext<'a> {
    pub plan_file: &'a str,
    pub task: &'a str,
    pub agent: &'a str,
}

/// Find hook scripts to execute. Returns paths in execution order (local first, then global).
fn find_hooks(event: HookEvent) -> Vec<PathBuf> {
    let name = event.script_name();
    let mut hooks = Vec::new();

    // Local hooks first
    let local = Path::new(".hence").join("hooks").join(name);
    if local.exists() && is_executable(&local) {
        hooks.push(local);
    }

    // Global hooks
    if let Some(global_dir) = config::global_config_dir() {
        let global = global_dir.join("hooks").join(name);
        if global.exists() && is_executable(&global) {
            hooks.push(global);
        }
    }

    hooks
}

/// Check if a hook is disabled via config.
fn is_hook_disabled(event: HookEvent, cfg: &config::Config) -> bool {
    let setting = match event {
        HookEvent::PostClaim => &cfg.hooks.post_claim,
        HookEvent::PostComplete => &cfg.hooks.post_complete,
        HookEvent::PostBlock => &cfg.hooks.post_block,
        HookEvent::PostUnblock => &cfg.hooks.post_unblock,
        HookEvent::PostAssert => &cfg.hooks.post_assert,
        HookEvent::PostPlanComplete => &cfg.hooks.post_plan_complete,
        HookEvent::PostQuestion => &cfg.hooks.post_question,
        HookEvent::PostQuestionClosed => &cfg.hooks.post_question_closed,
    };
    matches!(setting, Some(config::HookSetting::Enabled(false)))
}

/// Execute all hooks for a lifecycle event. Never returns an error —
/// hook failures are printed as warnings to stderr.
pub fn run_hooks(event: HookEvent, ctx: &HookContext<'_>) {
    let cfg = config::load().unwrap_or_default();

    if is_hook_disabled(event, &cfg) {
        return;
    }

    let hooks = find_hooks(event);
    if hooks.is_empty() {
        return;
    }

    let timeout = Duration::from_secs(cfg.settings.hook_timeout);
    let plan_abs =
        std::fs::canonicalize(ctx.plan_file).unwrap_or_else(|_| PathBuf::from(ctx.plan_file));

    for hook_path in hooks {
        run_single_hook(&hook_path, event, ctx, &plan_abs, timeout);
    }
}

/// Execute a single hook script.
fn run_single_hook(
    path: &Path,
    event: HookEvent,
    ctx: &HookContext<'_>,
    plan_abs: &Path,
    timeout: Duration,
) {
    let hook_name = event.script_name();

    let result = Command::new(path)
        .arg(plan_abs)
        .arg(ctx.task)
        .arg(ctx.agent)
        .env("HENCE_HOOK", hook_name)
        .env("HENCE_PLAN", plan_abs)
        .env("HENCE_TASK", ctx.task)
        .env("HENCE_AGENT", ctx.agent)
        .env("HENCE_EVENT", event.event_type())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .spawn();

    match result {
        Ok(mut child) => {
            match child.wait_timeout(timeout) {
                Ok(Some(status)) => {
                    if !status.success() {
                        let code = status.code().unwrap_or(-1);
                        eprintln!("Warning: hook '{hook_name}' failed (exit {code})");
                    }
                }
                Ok(None) => {
                    // Timed out — kill the process
                    let _ = child.kill();
                    let _ = child.wait();
                    eprintln!(
                        "Warning: hook '{hook_name}' timed out after {}s",
                        timeout.as_secs()
                    );
                }
                Err(e) => {
                    eprintln!("Warning: hook '{hook_name}' wait failed: {e}");
                }
            }
        }
        Err(e) => {
            eprintln!("Warning: hook '{hook_name}' failed to execute: {e}");
        }
    }
}

// ---------------------------------------------------------------------------
// Question lifecycle hooks (CON-007)
// ---------------------------------------------------------------------------

/// Lightweight question info for hook event diff detection.
#[derive(Debug, Clone)]
pub struct QuestionInfo {
    /// Question label (e.g. "ask-db-host")
    pub label: String,
    /// Question text from metadata
    pub text: String,
    /// Context note from metadata, empty if absent
    pub context: String,
    /// For-task label including prefix (e.g. "task-deploy"), empty if absent
    pub for_task: String,
}

/// Owned context for question lifecycle hooks (needed for background thread).
#[derive(Debug, Clone)]
pub struct QuestionHookContext {
    pub plan_file: String,
    pub agent: String,
    pub question: QuestionInfo,
    pub plan_token: String,
}

/// Execute hooks for a question lifecycle event in a background thread.
///
/// Fire-and-forget semantics: the supervisor does not wait for hook completion
/// before resuming the poll cycle (CON-007).
pub fn run_question_hooks_background(event: HookEvent, ctx: QuestionHookContext) {
    std::thread::spawn(move || {
        run_question_hooks(event, &ctx);
    });
}

/// Execute all hooks for a question lifecycle event.
fn run_question_hooks(event: HookEvent, ctx: &QuestionHookContext) {
    let cfg = config::load().unwrap_or_default();

    if is_hook_disabled(event, &cfg) {
        return;
    }

    let hooks = find_hooks(event);
    if hooks.is_empty() {
        return;
    }

    let timeout = Duration::from_secs(cfg.settings.hook_timeout);
    let plan_abs = std::fs::canonicalize(&ctx.plan_file)
        .unwrap_or_else(|_| PathBuf::from(&ctx.plan_file));
    let timestamp = lifecycle::iso_timestamp();

    for hook_path in hooks {
        run_single_question_hook(&hook_path, event, ctx, &plan_abs, &timestamp, timeout);
    }
}

/// Execute a single question lifecycle hook script.
fn run_single_question_hook(
    path: &Path,
    event: HookEvent,
    ctx: &QuestionHookContext,
    plan_abs: &Path,
    timestamp: &str,
    timeout: Duration,
) {
    let hook_name = event.script_name();

    let result = Command::new(path)
        .env("HENCE_EVENT", event.event_type())
        .env("HENCE_HOOK", hook_name)
        .env("HENCE_QUESTION", &ctx.question.label)
        .env("HENCE_QUESTION_TEXT", &ctx.question.text)
        .env("HENCE_QUESTION_CONTEXT", &ctx.question.context)
        .env("HENCE_TASK", &ctx.question.for_task)
        .env("HENCE_PLAN_TOKEN", &ctx.plan_token)
        .env("HENCE_PLAN", plan_abs)
        .env("HENCE_AGENT", &ctx.agent)
        .env("HENCE_TIMESTAMP", timestamp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .spawn();

    match result {
        Ok(mut child) => match child.wait_timeout(timeout) {
            Ok(Some(status)) => {
                if !status.success() {
                    let code = status.code().unwrap_or(-1);
                    eprintln!("Warning: hook '{hook_name}' failed (exit {code})");
                }
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!(
                    "Warning: hook '{hook_name}' timed out after {}s",
                    timeout.as_secs()
                );
            }
            Err(e) => {
                eprintln!("Warning: hook '{hook_name}' wait failed: {e}");
            }
        },
        Err(e) => {
            eprintln!("Warning: hook '{hook_name}' failed to execute: {e}");
        }
    }
}

/// Compute question diff and fire hooks for lifecycle transitions.
///
/// Compares the current set of pending questions against the previous set
/// and fires `post-question` for newly derived questions and
/// `post-question-closed` for questions no longer derived (CON-007).
///
/// Returns the new `prev_questions` map for the next cycle.
pub fn fire_question_diff_hooks(
    prev_questions: &HashMap<String, QuestionInfo>,
    current_questions: Vec<QuestionInfo>,
    plan_file: &str,
    agent: &str,
    plan_token: &str,
) -> HashMap<String, QuestionInfo> {
    let current: HashMap<String, QuestionInfo> = current_questions
        .into_iter()
        .map(|q| (q.label.clone(), q))
        .collect();

    // Newly derived -> fire post-question
    for (label, info) in &current {
        if !prev_questions.contains_key(label) {
            run_question_hooks_background(
                HookEvent::PostQuestion,
                QuestionHookContext {
                    plan_file: plan_file.to_string(),
                    agent: agent.to_string(),
                    question: info.clone(),
                    plan_token: plan_token.to_string(),
                },
            );
        }
    }

    // No longer derived -> fire post-question-closed
    for (label, info) in prev_questions {
        if !current.contains_key(label) {
            run_question_hooks_background(
                HookEvent::PostQuestionClosed,
                QuestionHookContext {
                    plan_file: plan_file.to_string(),
                    agent: agent.to_string(),
                    question: info.clone(),
                    plan_token: plan_token.to_string(),
                },
            );
        }
    }

    current
}

/// Check if a path is executable (Unix).
#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.exists()
}

/// Extension trait for `Child` to support wait with timeout.
trait WaitTimeout {
    fn wait_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>>;
}

impl WaitTimeout for std::process::Child {
    fn wait_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        let start = std::time::Instant::now();
        let poll_interval = Duration::from_millis(100);

        loop {
            match self.try_wait()? {
                Some(status) => return Ok(Some(status)),
                None => {
                    if start.elapsed() >= timeout {
                        return Ok(None);
                    }
                    std::thread::sleep(poll_interval);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_event_script_names() {
        assert_eq!(HookEvent::PostClaim.script_name(), "post-claim");
        assert_eq!(HookEvent::PostComplete.script_name(), "post-complete");
        assert_eq!(HookEvent::PostBlock.script_name(), "post-block");
        assert_eq!(HookEvent::PostUnblock.script_name(), "post-unblock");
        assert_eq!(HookEvent::PostAssert.script_name(), "post-assert");
        assert_eq!(
            HookEvent::PostPlanComplete.script_name(),
            "post-plan-complete"
        );
        assert_eq!(HookEvent::PostQuestion.script_name(), "post-question");
        assert_eq!(
            HookEvent::PostQuestionClosed.script_name(),
            "post-question-closed"
        );
    }

    #[test]
    fn hook_event_types() {
        assert_eq!(HookEvent::PostClaim.event_type(), "claim");
        assert_eq!(HookEvent::PostComplete.event_type(), "complete");
        assert_eq!(HookEvent::PostBlock.event_type(), "block");
        assert_eq!(HookEvent::PostUnblock.event_type(), "unblock");
        assert_eq!(HookEvent::PostAssert.event_type(), "assert");
        assert_eq!(HookEvent::PostPlanComplete.event_type(), "plan-complete");
        assert_eq!(HookEvent::PostQuestion.event_type(), "post-question");
        assert_eq!(
            HookEvent::PostQuestionClosed.event_type(),
            "post-question-closed"
        );
    }

    #[test]
    fn is_hook_disabled_for_false() {
        let cfg = config::Config {
            hooks: config::HooksConfig {
                post_claim: Some(config::HookSetting::Enabled(false)),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_hook_disabled(HookEvent::PostClaim, &cfg));
    }

    #[test]
    fn is_hook_disabled_for_true() {
        let cfg = config::Config {
            hooks: config::HooksConfig {
                post_claim: Some(config::HookSetting::Enabled(true)),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!is_hook_disabled(HookEvent::PostClaim, &cfg));
    }

    #[test]
    fn is_hook_disabled_for_none() {
        let cfg = config::Config::default();
        assert!(!is_hook_disabled(HookEvent::PostClaim, &cfg));
    }

    #[test]
    fn is_hook_disabled_for_script() {
        let cfg = config::Config {
            hooks: config::HooksConfig {
                post_claim: Some(config::HookSetting::Script("notify.sh".into())),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!is_hook_disabled(HookEvent::PostClaim, &cfg));
    }

    #[test]
    fn is_hook_disabled_all_events() {
        let cfg = config::Config {
            hooks: config::HooksConfig {
                post_claim: Some(config::HookSetting::Enabled(false)),
                post_complete: Some(config::HookSetting::Enabled(false)),
                post_block: Some(config::HookSetting::Enabled(false)),
                post_unblock: Some(config::HookSetting::Enabled(false)),
                post_assert: Some(config::HookSetting::Enabled(false)),
                post_plan_complete: Some(config::HookSetting::Enabled(false)),
                post_question: Some(config::HookSetting::Enabled(false)),
                post_question_closed: Some(config::HookSetting::Enabled(false)),
            },
            ..Default::default()
        };
        assert!(is_hook_disabled(HookEvent::PostClaim, &cfg));
        assert!(is_hook_disabled(HookEvent::PostComplete, &cfg));
        assert!(is_hook_disabled(HookEvent::PostBlock, &cfg));
        assert!(is_hook_disabled(HookEvent::PostUnblock, &cfg));
        assert!(is_hook_disabled(HookEvent::PostAssert, &cfg));
        assert!(is_hook_disabled(HookEvent::PostPlanComplete, &cfg));
        assert!(is_hook_disabled(HookEvent::PostQuestion, &cfg));
        assert!(is_hook_disabled(HookEvent::PostQuestionClosed, &cfg));
    }

    #[test]
    fn is_hook_disabled_question_events() {
        let cfg = config::Config {
            hooks: config::HooksConfig {
                post_question: Some(config::HookSetting::Enabled(false)),
                post_question_closed: Some(config::HookSetting::Enabled(false)),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_hook_disabled(HookEvent::PostQuestion, &cfg));
        assert!(is_hook_disabled(HookEvent::PostQuestionClosed, &cfg));
    }

    #[test]
    fn is_hook_not_disabled_question_events_default() {
        let cfg = config::Config::default();
        assert!(!is_hook_disabled(HookEvent::PostQuestion, &cfg));
        assert!(!is_hook_disabled(HookEvent::PostQuestionClosed, &cfg));
    }

    #[test]
    fn wait_timeout_returns_some_for_fast_process() {
        let mut child = Command::new("true").spawn().unwrap();
        let result = child.wait_timeout(Duration::from_secs(5));
        assert!(result.is_ok());
        let status = result.unwrap();
        assert!(status.is_some());
        assert!(status.unwrap().success());
    }

    // ── Question diff detection tests (CON-007) ──────────────────

    fn make_question(label: &str, text: &str, for_task: &str) -> QuestionInfo {
        QuestionInfo {
            label: label.to_string(),
            text: text.to_string(),
            context: String::new(),
            for_task: for_task.to_string(),
        }
    }

    /// fire_question_diff_hooks returns the correct new map when starting empty.
    #[test]
    fn diff_empty_to_one_question() {
        let prev = HashMap::new();
        let current = vec![make_question("ask-db-host", "What DB host?", "task-deploy")];

        // No hook scripts installed, so hooks won't fire but diff logic still runs.
        let new_prev = fire_question_diff_hooks(&prev, current, "plan.spl", "agent-a", "");

        assert_eq!(new_prev.len(), 1);
        assert!(new_prev.contains_key("ask-db-host"));
    }

    /// No diff when questions are unchanged across cycles.
    #[test]
    fn diff_no_change() {
        let mut prev = HashMap::new();
        prev.insert(
            "ask-db-host".to_string(),
            make_question("ask-db-host", "What DB host?", "task-deploy"),
        );
        let current = vec![make_question("ask-db-host", "What DB host?", "task-deploy")];

        let new_prev = fire_question_diff_hooks(&prev, current, "plan.spl", "agent-a", "");

        assert_eq!(new_prev.len(), 1);
        assert!(new_prev.contains_key("ask-db-host"));
    }

    /// Question removed from current set.
    #[test]
    fn diff_question_closed() {
        let mut prev = HashMap::new();
        prev.insert(
            "ask-db-host".to_string(),
            make_question("ask-db-host", "What DB host?", "task-deploy"),
        );
        let current = vec![];

        let new_prev = fire_question_diff_hooks(&prev, current, "plan.spl", "agent-a", "");

        assert!(new_prev.is_empty());
    }

    /// Mixed: one question added, one removed in same cycle.
    #[test]
    fn diff_simultaneous_add_and_remove() {
        let mut prev = HashMap::new();
        prev.insert(
            "ask-db-host".to_string(),
            make_question("ask-db-host", "What DB host?", "task-deploy"),
        );
        let current = vec![make_question("ask-db-port", "What DB port?", "task-deploy")];

        let new_prev = fire_question_diff_hooks(&prev, current, "plan.spl", "agent-a", "");

        assert_eq!(new_prev.len(), 1);
        assert!(!new_prev.contains_key("ask-db-host"));
        assert!(new_prev.contains_key("ask-db-port"));
    }

    /// Multiple new questions added at once.
    #[test]
    fn diff_multiple_new_questions() {
        let prev = HashMap::new();
        let current = vec![
            make_question("ask-db-host", "What DB host?", "task-deploy"),
            make_question("ask-db-port", "What DB port?", "task-deploy"),
        ];

        let new_prev = fire_question_diff_hooks(&prev, current, "plan.spl", "agent-a", "");

        assert_eq!(new_prev.len(), 2);
    }

    /// QuestionInfo preserves context field.
    #[test]
    fn question_info_with_context() {
        let q = QuestionInfo {
            label: "ask-db-host".to_string(),
            text: "What DB host?".to_string(),
            context: "First deploy to staging".to_string(),
            for_task: "task-deploy".to_string(),
        };
        assert_eq!(q.context, "First deploy to staging");
    }
}
