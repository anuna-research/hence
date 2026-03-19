// SPDX-License-Identifier: AGPL-3.0-or-later

//! Context Evaluator — analyzes agent results after execution.
//!
//! After an agent finishes its task the evaluator:
//! 1. Computes a diff summary between the task branch and the integration branch.
//! 2. Runs optional evaluate-check commands defined in the plan.
//! 3. Derives a confidence score and a recommended status.
//! 4. Extracts basic learnings from the diff for future memory storage.
//! 5. Writes an evaluation result to `{worktree}/.hence/eval-result.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::CliError;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Result of evaluating agent execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatorResult {
    pub recommended_status: String,
    pub confidence: f64,
    pub exit_code: i32,
    pub diff_summary: DiffSummary,
    pub learnings: Vec<Learning>,
    pub branch_name: String,
    pub evaluated_at: String,
    pub checks_passed: u32,
    pub checks_failed: u32,
}

/// Summary of the git diff between the task branch and the integration branch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffSummary {
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub file_list: Vec<String>,
    /// Number of untracked or unstaged files in the worktree.
    pub dirty_files: usize,
}

/// A learning extracted from the agent's execution for memory persistence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Learning {
    pub key: String,
    pub content: String,
    pub memory_type: String,
    pub confidence: f64,
}

/// Configuration for evaluation.
pub struct EvaluatorConfig {
    pub worktree_path: PathBuf,
    pub branch_name: String,
    pub integration_branch: String,
    pub exit_code: i32,
    pub task_id: String,
    pub evaluate_checks: Vec<EvaluateCheck>,
    pub evaluate_threshold: f64,
    /// HENCE_* environment variables to inject into evaluate-check subprocesses.
    pub env: HashMap<String, String>,
}

/// A named check command to run during evaluation.
#[derive(Debug, Clone)]
pub struct EvaluateCheck {
    #[allow(dead_code)]
    pub name: String,
    pub command: String,
    pub weight: f64,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Evaluate agent execution results.
pub fn evaluate(config: &EvaluatorConfig) -> Result<EvaluatorResult, CliError> {
    let diff = compute_diff_summary(&config.worktree_path, &config.integration_branch)?;

    let check_results = run_evaluate_checks(&config.evaluate_checks, &config.worktree_path, &config.env);

    let confidence = compute_confidence(config.exit_code, &diff, &check_results);

    let checks_passed = check_results.iter().filter(|(_, ok)| *ok).count() as u32;
    let checks_failed = check_results.iter().filter(|(_, ok)| !*ok).count() as u32;

    let recommended_status = if confidence >= config.evaluate_threshold {
        "completed".to_string()
    } else if confidence > 0.0 {
        "needs-review".to_string()
    } else {
        "failed".to_string()
    };

    let learnings = extract_learnings(&config.task_id, &diff);

    Ok(EvaluatorResult {
        recommended_status,
        confidence,
        exit_code: config.exit_code,
        diff_summary: diff,
        learnings,
        branch_name: config.branch_name.clone(),
        evaluated_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        checks_passed,
        checks_failed,
    })
}

/// Compute the diff summary between the current HEAD and the integration branch.
///
/// Runs `git diff --stat {integration_branch}...HEAD` inside the worktree and
/// parses the output. Also runs `git diff --name-only` for the file list.
pub fn compute_diff_summary(
    worktree_path: &Path,
    integration_branch: &str,
) -> Result<DiffSummary, CliError> {
    // Get --stat output for insertions/deletions summary.
    let stat_output = Command::new("git")
        .args(["diff", "--stat", &format!("{integration_branch}...HEAD")])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to run git diff --stat: {e}")))?;

    let stat_text = String::from_utf8_lossy(&stat_output.stdout);
    let (files_changed, insertions, deletions) = parse_diff_stat(&stat_text);

    // Get --name-only output for the file list.
    let name_output = Command::new("git")
        .args([
            "diff",
            "--name-only",
            &format!("{integration_branch}...HEAD"),
        ])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to run git diff --name-only: {e}")))?;

    let name_text = String::from_utf8_lossy(&name_output.stdout);
    let file_list: Vec<String> = name_text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();

    // Count untracked and unstaged files (work the agent did but didn't commit).
    let status_output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to run git status: {e}")))?;

    let dirty_files = String::from_utf8_lossy(&status_output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .count();

    Ok(DiffSummary {
        files_changed,
        insertions,
        deletions,
        file_list,
        dirty_files,
    })
}

/// Run each evaluate check command in the worktree directory.
///
/// Returns a list of `(check, passed)` pairs. HENCE_* environment variables
/// are injected into each subprocess so scripts can access plan metadata
/// (e.g. `$HENCE_EXPERIMENT_METRIC`, `$HENCE_PLAN`).
pub fn run_evaluate_checks(
    checks: &[EvaluateCheck],
    worktree_path: &Path,
    env: &HashMap<String, String>,
) -> Vec<(EvaluateCheck, bool)> {
    checks
        .iter()
        .map(|check| {
            let passed = Command::new("sh")
                .args(["-c", &check.command])
                .current_dir(worktree_path)
                .envs(env)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            (check.clone(), passed)
        })
        .collect()
}

/// Compute confidence from exit code, diff summary, and check results.
///
/// Base confidence:
/// - 1.0 if exit_code == 0 and diff is non-empty
/// - 0.5 if exit_code == 0 and diff is empty
/// - 0.0 if exit_code != 0
///
/// If evaluate checks exist, the base is multiplied by the fraction of
/// passing weighted checks: `base * (sum of passing weights / total weights)`.
pub fn compute_confidence(
    exit_code: i32,
    diff: &DiffSummary,
    check_results: &[(EvaluateCheck, bool)],
) -> f64 {
    let base = if exit_code != 0 {
        0.0
    } else if diff.files_changed > 0 || diff.dirty_files > 0 {
        1.0
    } else {
        0.5
    };

    if check_results.is_empty() {
        return base;
    }

    let total_weight: f64 = check_results.iter().map(|(c, _)| c.weight).sum();
    if total_weight == 0.0 {
        return base;
    }

    let passing_weight: f64 = check_results
        .iter()
        .filter(|(_, passed)| *passed)
        .map(|(c, _)| c.weight)
        .sum();

    base * (passing_weight / total_weight)
}

/// Write the evaluation result to `{worktree_path}/.hence/eval-result.json`.
pub fn write_eval_result(result: &EvaluatorResult, worktree_path: &Path) -> Result<(), CliError> {
    let hence_dir = worktree_path.join(".hence");
    std::fs::create_dir_all(&hence_dir)?;
    let path = hence_dir.join("eval-result.json");
    let json = serde_json::to_string_pretty(result)?;
    std::fs::write(path, json)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Parse the summary line of `git diff --stat` output.
///
/// The last line typically looks like:
/// ` 3 files changed, 42 insertions(+), 10 deletions(-)`
fn parse_diff_stat(stat_output: &str) -> (usize, usize, usize) {
    // Find the summary line (the last non-empty line).
    let summary = stat_output.lines().rfind(|l| !l.is_empty());
    let summary = match summary {
        Some(s) => s,
        None => return (0, 0, 0),
    };

    let mut files_changed: usize = 0;
    let mut insertions: usize = 0;
    let mut deletions: usize = 0;

    // Parse "N file(s) changed"
    if let Some(idx) = summary.find("file") {
        let before = summary[..idx].trim();
        // The number is the last token before "file"
        if let Some(n) = before.split_whitespace().last() {
            files_changed = n.parse().unwrap_or(0);
        }
    }

    // Parse "N insertion(s)(+)"
    if let Some(idx) = summary.find("insertion") {
        let before = &summary[..idx];
        if let Some(n) = before.split_whitespace().last() {
            insertions = n.parse().unwrap_or(0);
        }
    }

    // Parse "N deletion(s)(-)"
    if let Some(idx) = summary.find("deletion") {
        let before = &summary[..idx];
        if let Some(n) = before.split_whitespace().last() {
            deletions = n.parse().unwrap_or(0);
        }
    }

    (files_changed, insertions, deletions)
}

/// Extract basic learnings from the diff summary.
///
/// Creates an episodic memory summarizing what files were changed.
fn extract_learnings(task_id: &str, diff: &DiffSummary) -> Vec<Learning> {
    if diff.files_changed == 0 {
        return vec![];
    }

    let file_summary = if diff.file_list.len() <= 5 {
        diff.file_list.join(", ")
    } else {
        let first_five: Vec<&str> = diff.file_list.iter().take(5).map(|s| s.as_str()).collect();
        format!(
            "{} and {} more",
            first_five.join(", "),
            diff.file_list.len() - 5
        )
    };

    vec![Learning {
        key: format!("task-{task_id}-changes"),
        content: format!(
            "Modified {} files (+{}, -{}): {}",
            diff.files_changed, diff.insertions, diff.deletions, file_summary
        ),
        memory_type: "episodic".to_string(),
        confidence: 0.8,
    }]
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // parse_diff_stat
    // -----------------------------------------------------------------------

    #[test]
    fn test_parse_diff_stat_normal() {
        let input = " src/main.rs | 10 ++++------\n src/lib.rs  |  5 ++---\n 2 files changed, 6 insertions(+), 9 deletions(-)\n";
        let (files, ins, del) = parse_diff_stat(input);
        assert_eq!(files, 2);
        assert_eq!(ins, 6);
        assert_eq!(del, 9);
    }

    #[test]
    fn test_parse_diff_stat_single_file() {
        let input = " foo.rs | 1 +\n 1 file changed, 1 insertion(+)\n";
        let (files, ins, del) = parse_diff_stat(input);
        assert_eq!(files, 1);
        assert_eq!(ins, 1);
        assert_eq!(del, 0);
    }

    #[test]
    fn test_parse_diff_stat_empty() {
        let (files, ins, del) = parse_diff_stat("");
        assert_eq!(files, 0);
        assert_eq!(ins, 0);
        assert_eq!(del, 0);
    }

    #[test]
    fn test_parse_diff_stat_deletions_only() {
        let input = " old.rs | 3 ---\n 1 file changed, 3 deletions(-)\n";
        let (files, ins, del) = parse_diff_stat(input);
        assert_eq!(files, 1);
        assert_eq!(ins, 0);
        assert_eq!(del, 3);
    }

    // -----------------------------------------------------------------------
    // compute_confidence
    // -----------------------------------------------------------------------

    #[test]
    fn test_confidence_success_with_diff() {
        let diff = DiffSummary {
            files_changed: 3,
            insertions: 10,
            deletions: 2,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let c = compute_confidence(0, &diff, &[]);
        assert!((c - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_success_no_diff() {
        let diff = DiffSummary {
            files_changed: 0,
            insertions: 0,
            deletions: 0,
            file_list: vec![],
            dirty_files: 0,
        };
        let c = compute_confidence(0, &diff, &[]);
        assert!((c - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_nonzero_exit() {
        let diff = DiffSummary {
            files_changed: 5,
            insertions: 100,
            deletions: 0,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let c = compute_confidence(1, &diff, &[]);
        assert!((c - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_with_checks_all_pass() {
        let diff = DiffSummary {
            files_changed: 1,
            insertions: 5,
            deletions: 0,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let checks = vec![
            (
                EvaluateCheck {
                    name: "lint".into(),
                    command: "true".into(),
                    weight: 0.5,
                },
                true,
            ),
            (
                EvaluateCheck {
                    name: "test".into(),
                    command: "true".into(),
                    weight: 0.5,
                },
                true,
            ),
        ];
        let c = compute_confidence(0, &diff, &checks);
        assert!((c - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_with_checks_half_pass() {
        let diff = DiffSummary {
            files_changed: 1,
            insertions: 5,
            deletions: 0,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let checks = vec![
            (
                EvaluateCheck {
                    name: "lint".into(),
                    command: "true".into(),
                    weight: 0.5,
                },
                true,
            ),
            (
                EvaluateCheck {
                    name: "test".into(),
                    command: "false".into(),
                    weight: 0.5,
                },
                false,
            ),
        ];
        let c = compute_confidence(0, &diff, &checks);
        assert!((c - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_with_checks_none_pass() {
        let diff = DiffSummary {
            files_changed: 1,
            insertions: 5,
            deletions: 0,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let checks = vec![(
            EvaluateCheck {
                name: "test".into(),
                command: "false".into(),
                weight: 1.0,
            },
            false,
        )];
        let c = compute_confidence(0, &diff, &checks);
        assert!((c - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_nonzero_exit_with_checks() {
        // Even if checks pass, nonzero exit means 0.0 base.
        let diff = DiffSummary {
            files_changed: 1,
            insertions: 5,
            deletions: 0,
            file_list: vec!["a.rs".into()],
            dirty_files: 0,
        };
        let checks = vec![(
            EvaluateCheck {
                name: "test".into(),
                command: "true".into(),
                weight: 1.0,
            },
            true,
        )];
        let c = compute_confidence(1, &diff, &checks);
        assert!((c - 0.0).abs() < f64::EPSILON);
    }

    // -----------------------------------------------------------------------
    // extract_learnings
    // -----------------------------------------------------------------------

    #[test]
    fn test_extract_learnings_empty_diff() {
        let diff = DiffSummary {
            files_changed: 0,
            insertions: 0,
            deletions: 0,
            file_list: vec![],
            dirty_files: 0,
        };
        let learnings = extract_learnings("task-1", &diff);
        assert!(learnings.is_empty());
    }

    #[test]
    fn test_extract_learnings_with_changes() {
        let diff = DiffSummary {
            files_changed: 2,
            insertions: 10,
            deletions: 3,
            file_list: vec!["src/main.rs".into(), "src/lib.rs".into()],
            dirty_files: 0,
        };
        let learnings = extract_learnings("task-2", &diff);
        assert_eq!(learnings.len(), 1);
        assert!(learnings[0].content.contains("Modified 2 files"));
        assert!(learnings[0].content.contains("src/main.rs"));
        assert_eq!(learnings[0].memory_type, "episodic");
    }

    #[test]
    fn test_extract_learnings_many_files_truncated() {
        let diff = DiffSummary {
            files_changed: 7,
            insertions: 50,
            deletions: 10,
            file_list: (1..=7).map(|i| format!("file{i}.rs")).collect(),
            dirty_files: 0,
        };
        let learnings = extract_learnings("task-3", &diff);
        assert_eq!(learnings.len(), 1);
        assert!(learnings[0].content.contains("and 2 more"));
    }

    // -----------------------------------------------------------------------
    // write_eval_result
    // -----------------------------------------------------------------------

    #[test]
    fn test_write_eval_result() {
        let dir = tempfile::tempdir().unwrap();
        let result = EvaluatorResult {
            recommended_status: "completed".to_string(),
            confidence: 0.9,
            exit_code: 0,
            diff_summary: DiffSummary {
                files_changed: 1,
                insertions: 5,
                deletions: 2,
                file_list: vec!["src/main.rs".into()],
                dirty_files: 0,
            },
            learnings: vec![],
            branch_name: "hence/task-1-v1".to_string(),
            evaluated_at: "2026-01-01T00:00:00Z".to_string(),
            checks_passed: 0,
            checks_failed: 0,
        };

        write_eval_result(&result, dir.path()).unwrap();

        let path = dir.path().join(".hence/eval-result.json");
        assert!(path.exists());

        let content = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["recommended_status"], "completed");
        assert_eq!(parsed["confidence"], 0.9);
        assert_eq!(parsed["exit_code"], 0);
    }

    // -----------------------------------------------------------------------
    // compute_diff_summary (integration test with temp git repo)
    // -----------------------------------------------------------------------

    #[test]
    fn test_compute_diff_summary_with_temp_repo() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = dir.path();

        // Init a repo and create a commit on main.
        let status = Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        assert!(status.success());

        // Configure user.
        Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        // Create initial file and commit.
        std::fs::write(repo_path.join("file.txt"), "initial").unwrap();
        Command::new("git")
            .args(["add", "file.txt"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "initial"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        // Create integration branch.
        Command::new("git")
            .args(["branch", "integration"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        // Make changes on main.
        std::fs::write(repo_path.join("file.txt"), "modified\nnew line\n").unwrap();
        std::fs::write(repo_path.join("new_file.rs"), "fn main() {}").unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "changes"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        let diff = compute_diff_summary(repo_path, "integration").unwrap();
        assert_eq!(diff.files_changed, 2);
        assert!(diff.insertions > 0);
        assert!(diff.file_list.contains(&"file.txt".to_string()));
        assert!(diff.file_list.contains(&"new_file.rs".to_string()));
    }

    // -----------------------------------------------------------------------
    // evaluate (integration)
    // -----------------------------------------------------------------------

    #[test]
    fn test_evaluate_success_with_diff() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = dir.path();

        // Set up a test repo.
        Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        std::fs::write(repo_path.join("a.rs"), "old").unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["branch", "integration"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        // Make a change.
        std::fs::write(repo_path.join("a.rs"), "new content").unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "change"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        let config = EvaluatorConfig {
            worktree_path: repo_path.to_path_buf(),
            branch_name: "main".to_string(),
            integration_branch: "integration".to_string(),
            exit_code: 0,
            task_id: "task-1".to_string(),
            evaluate_checks: vec![],
            evaluate_threshold: 0.5,
            env: HashMap::new(),
        };

        let result = evaluate(&config).unwrap();
        assert_eq!(result.recommended_status, "completed");
        assert!((result.confidence - 1.0).abs() < f64::EPSILON);
        assert!(!result.learnings.is_empty());
    }

    #[test]
    fn test_evaluate_failure() {
        let dir = tempfile::tempdir().unwrap();
        let repo_path = dir.path();

        // Minimal repo setup.
        Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        std::fs::write(repo_path.join("a.rs"), "old").unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(repo_path)
            .status()
            .unwrap();
        Command::new("git")
            .args(["branch", "integration"])
            .current_dir(repo_path)
            .status()
            .unwrap();

        let config = EvaluatorConfig {
            worktree_path: repo_path.to_path_buf(),
            branch_name: "main".to_string(),
            integration_branch: "integration".to_string(),
            exit_code: 1, // non-zero
            task_id: "task-fail".to_string(),
            evaluate_checks: vec![],
            evaluate_threshold: 0.5,
            env: HashMap::new(),
        };

        let result = evaluate(&config).unwrap();
        assert_eq!(result.recommended_status, "failed");
        assert!((result.confidence - 0.0).abs() < f64::EPSILON);
    }
}
