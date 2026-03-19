// SPDX-License-Identifier: AGPL-3.0-or-later

//! Merge Coordinator — sequentially merges completed task branches into the
//! integration branch (REQ-005.25).
//!
//! After the evaluator confirms a task is complete with sufficient confidence,
//! the merge coordinator:
//! 1. Acquires a cross-process file lock to serialize merges.
//! 2. Checks whether the task branch is already merged (idempotent).
//! 3. Performs a `merge --no-ff` of the task branch into the integration branch.
//! 4. On conflict: aborts the merge and returns `MergeStatus::Conflict`.
//! 5. On success: creates a merge commit and returns `MergeStatus::Merged`.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::container::worktree::repo_name;
use crate::context::evaluator::EvaluatorResult;
use crate::error::CliError;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Result of a merge attempt.
#[derive(Debug, Clone, Serialize)]
pub struct MergeResult {
    pub status: MergeStatus,
    pub task_id: String,
    pub branch_name: String,
    pub integration_branch: String,
    pub message: String,
}

/// Outcome status of a merge operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum MergeStatus {
    /// Successfully merged with a merge commit.
    Merged,
    /// Skipped because the task failed or confidence was below threshold.
    Skipped,
    /// Merge conflict detected; merge was aborted.
    Conflict,
    /// Branch was already merged (idempotent).
    AlreadyMerged,
}

/// Configuration for a merge operation.
pub struct MergeConfig {
    pub project_root: PathBuf,
    pub task_id: String,
    /// Task branch name, e.g. `"hence/auth-v1"`.
    pub branch_name: String,
    /// Integration branch name, e.g. `"hence/plan-IMPL-005"`.
    pub integration_branch: String,
    pub eval_result: EvaluatorResult,
    /// Confidence threshold; default 0.7.
    pub threshold: f64,
}

/// RAII guard that holds a cross-process merge lock.
///
/// The lock file is created at `../worktrees/{repo-name}/.hence-merge.lock`
/// relative to the project root. It is removed when the guard is dropped.
pub struct MergeLock {
    _lock_file: File,
    lock_path: PathBuf,
}

impl Drop for MergeLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Main entry point: merge a completed task branch into the integration branch.
///
/// Returns `MergeStatus::Skipped` if the evaluation result does not recommend
/// merging (status != "completed" or confidence < threshold).
///
/// The merge is performed as `--no-ff` to preserve the task branch identity
/// in the commit graph.
pub fn merge_task_branch(config: &MergeConfig) -> Result<MergeResult, CliError> {
    // Gate: only merge when the evaluator recommends "completed" and
    // confidence meets the threshold.
    if config.eval_result.recommended_status != "completed"
        || config.eval_result.confidence < config.threshold
    {
        return Ok(MergeResult {
            status: MergeStatus::Skipped,
            task_id: config.task_id.clone(),
            branch_name: config.branch_name.clone(),
            integration_branch: config.integration_branch.clone(),
            message: format!(
                "Skipped: status={}, confidence={:.2} (threshold={:.2})",
                config.eval_result.recommended_status,
                config.eval_result.confidence,
                config.threshold,
            ),
        });
    }

    let repo = git2::Repository::open(&config.project_root)?;

    // Check idempotent case: branch already merged.
    if is_branch_merged(&repo, &config.branch_name, &config.integration_branch)? {
        return Ok(MergeResult {
            status: MergeStatus::AlreadyMerged,
            task_id: config.task_id.clone(),
            branch_name: config.branch_name.clone(),
            integration_branch: config.integration_branch.clone(),
            message: format!(
                "Branch '{}' is already merged into '{}'",
                config.branch_name, config.integration_branch,
            ),
        });
    }

    // Resolve the integration branch (our) commit.
    let our_branch = repo
        .find_branch(&config.integration_branch, git2::BranchType::Local)
        .map_err(|e| {
            CliError::new(format!(
                "Failed to find integration branch '{}': {e}",
                config.integration_branch,
            ))
        })?;
    let our_commit = our_branch.get().peel_to_commit().map_err(|e| {
        CliError::new(format!(
            "Failed to peel integration branch '{}' to commit: {e}",
            config.integration_branch,
        ))
    })?;

    // Resolve the task branch (their) commit.
    let their_branch = repo
        .find_branch(&config.branch_name, git2::BranchType::Local)
        .map_err(|e| {
            CliError::new(format!(
                "Failed to find task branch '{}': {e}",
                config.branch_name,
            ))
        })?;
    let their_commit = their_branch.get().peel_to_commit().map_err(|e| {
        CliError::new(format!(
            "Failed to peel task branch '{}' to commit: {e}",
            config.branch_name,
        ))
    })?;

    // Find the merge base (common ancestor).
    let merge_base_oid = repo
        .merge_base(our_commit.id(), their_commit.id())
        .map_err(|e| {
            CliError::new(format!(
                "Failed to find merge base between '{}' and '{}': {e}",
                config.integration_branch, config.branch_name,
            ))
        })?;
    let ancestor_commit = repo
        .find_commit(merge_base_oid)
        .map_err(|e| CliError::new(format!("Failed to find merge base commit: {e}")))?;

    // Perform in-memory 3-way tree merge (no working directory changes).
    let ancestor_tree = ancestor_commit.tree()?;
    let our_tree = our_commit.tree()?;
    let their_tree = their_commit.tree()?;

    let merge_opts = git2::MergeOptions::new();
    let mut merged_index = repo
        .merge_trees(&ancestor_tree, &our_tree, &their_tree, Some(&merge_opts))
        .map_err(|e| CliError::new(format!("Failed to merge trees: {e}")))?;

    // Check for conflicts.
    if merged_index.has_conflicts() {
        return Ok(MergeResult {
            status: MergeStatus::Conflict,
            task_id: config.task_id.clone(),
            branch_name: config.branch_name.clone(),
            integration_branch: config.integration_branch.clone(),
            message: format!(
                "Merge conflict detected merging '{}' into '{}'; merge aborted",
                config.branch_name, config.integration_branch,
            ),
        });
    }

    // Write the merged tree to the repository object database.
    let tree_oid = merged_index.write_tree_to(&repo)?;
    let tree = repo.find_tree(tree_oid)?;

    // Create the merge commit, updating the integration branch ref directly
    // (no HEAD checkout, no working directory changes).
    let sig = repo
        .signature()
        .or_else(|_| git2::Signature::now("hence", "hence@localhost"))?;
    let commit_msg = format!(
        "Merge '{}' into '{}'",
        config.branch_name, config.integration_branch,
    );
    let integration_ref = format!("refs/heads/{}", config.integration_branch);
    repo.commit(
        Some(&integration_ref),
        &sig,
        &sig,
        &commit_msg,
        &tree,
        &[&our_commit, &their_commit],
    )?;

    Ok(MergeResult {
        status: MergeStatus::Merged,
        task_id: config.task_id.clone(),
        branch_name: config.branch_name.clone(),
        integration_branch: config.integration_branch.clone(),
        message: commit_msg,
    })
}

/// Acquire a cross-process merge lock.
///
/// Creates a file lock at `../worktrees/{repo-name}/.hence-merge.lock`
/// relative to the project root. Uses `flock` on Unix for advisory locking.
pub fn acquire_merge_lock(project_root: &Path) -> Result<MergeLock, CliError> {
    let name = repo_name(project_root);
    let lock_path = project_root
        .parent()
        .unwrap_or(project_root)
        .join("worktrees")
        .join(&name)
        .join(".hence-merge.lock");

    // Ensure the parent directory exists.
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            CliError::new(format!(
                "Failed to create lock directory '{}': {e}",
                parent.display(),
            ))
        })?;
    }

    let lock_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&lock_path)
        .map_err(|e| {
            CliError::new(format!(
                "Failed to create merge lock file '{}': {e}",
                lock_path.display(),
            ))
        })?;

    flock_exclusive(&lock_file)?;

    Ok(MergeLock {
        _lock_file: lock_file,
        lock_path,
    })
}

/// Check if `branch` is already merged into `into`.
///
/// Uses `git2::Repository::merge_base` to determine whether the tip of
/// `branch` is an ancestor of the tip of `into`.
pub fn is_branch_merged(
    repo: &git2::Repository,
    branch: &str,
    into: &str,
) -> Result<bool, CliError> {
    let branch_ref = repo
        .find_branch(branch, git2::BranchType::Local)
        .map_err(|e| CliError::new(format!("Failed to find branch '{branch}': {e}")))?;
    let branch_commit = branch_ref
        .get()
        .peel_to_commit()
        .map_err(|e| CliError::new(format!("Failed to peel branch '{branch}' to commit: {e}")))?;

    let into_ref = repo
        .find_branch(into, git2::BranchType::Local)
        .map_err(|e| CliError::new(format!("Failed to find branch '{into}': {e}")))?;
    let into_commit = into_ref
        .get()
        .peel_to_commit()
        .map_err(|e| CliError::new(format!("Failed to peel branch '{into}' to commit: {e}")))?;

    // If the merge base of both branches equals the branch commit,
    // then `branch` is an ancestor of `into` (i.e. already merged).
    let merge_base = repo
        .merge_base(branch_commit.id(), into_commit.id())
        .map_err(|e| {
            CliError::new(format!(
                "Failed to compute merge base between '{branch}' and '{into}': {e}",
            ))
        })?;

    Ok(merge_base == branch_commit.id())
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Acquire an exclusive `flock` on the given file (blocking).
#[cfg(unix)]
fn flock_exclusive(file: &File) -> Result<(), CliError> {
    use std::os::unix::io::AsRawFd;
    let fd = file.as_raw_fd();
    // Safety: fd is a valid open file descriptor.
    let ret = unsafe { libc::flock(fd, libc::LOCK_EX) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        return Err(CliError::new(format!(
            "Failed to acquire merge lock: {err}"
        )));
    }
    Ok(())
}

/// On non-Unix platforms, advisory locking is best-effort (no-op).
#[cfg(not(unix))]
fn flock_exclusive(_file: &File) -> Result<(), CliError> {
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::evaluator::{DiffSummary, EvaluatorResult};
    use std::fs;
    use tempfile::TempDir;

    /// Create a temporary git repository with an initial commit on `main`.
    fn init_test_repo(dir: &Path) -> git2::Repository {
        let repo = git2::Repository::init(dir).expect("init repo");

        // Configure a dummy user for commits.
        {
            let mut cfg = repo.config().expect("repo config");
            cfg.set_str("user.name", "Test").expect("set user.name");
            cfg.set_str("user.email", "test@example.com")
                .expect("set user.email");
        }

        // Create an initial commit so HEAD / main exists.
        {
            let sig = repo.signature().expect("signature");
            let tree_id = {
                let mut index = repo.index().expect("index");
                let dummy_path = dir.join("README.md");
                fs::write(&dummy_path, "# test").expect("write readme");
                index
                    .add_path(Path::new("README.md"))
                    .expect("add to index");
                index.write().expect("write index");
                index.write_tree().expect("write tree")
            };
            let tree = repo.find_tree(tree_id).expect("find tree");
            repo.commit(Some("HEAD"), &sig, &sig, "initial commit", &tree, &[])
                .expect("initial commit");
        }

        // Make sure the main branch is named "main".
        {
            let head_name = repo
                .head()
                .expect("HEAD")
                .shorthand()
                .expect("branch name")
                .to_string();
            if head_name != "main" {
                let mut branch = repo
                    .find_branch(&head_name, git2::BranchType::Local)
                    .expect("find branch");
                branch.rename("main", false).expect("rename to main");
            }
        }

        repo
    }

    /// Helper to create a default passing EvaluatorResult.
    fn passing_eval_result(branch: &str) -> EvaluatorResult {
        EvaluatorResult {
            recommended_status: "completed".to_string(),
            confidence: 1.0,
            exit_code: 0,
            diff_summary: DiffSummary {
                files_changed: 1,
                insertions: 5,
                deletions: 0,
                file_list: vec!["src/main.rs".into()],
                dirty_files: 0,
            },
            learnings: vec![],
            branch_name: branch.to_string(),
            evaluated_at: "2026-01-01T00:00:00Z".to_string(),
            checks_passed: 0,
            checks_failed: 0,
        }
    }

    /// Helper to create a commit on a branch in the test repo.
    fn add_commit_on_branch(
        repo: &git2::Repository,
        dir: &Path,
        branch_name: &str,
        filename: &str,
        content: &str,
    ) {
        // Checkout the branch.
        let branch = repo
            .find_branch(branch_name, git2::BranchType::Local)
            .expect("find branch");
        let refname = branch.get().name().expect("ref name").to_string();
        repo.set_head(&refname).expect("set head");
        let mut co = git2::build::CheckoutBuilder::new();
        co.force();
        repo.checkout_head(Some(&mut co)).expect("checkout");

        // Write file, add, commit.
        fs::write(dir.join(filename), content).expect("write file");
        let mut index = repo.index().expect("index");
        index.add_path(Path::new(filename)).expect("add to index");
        index.write().expect("write index");
        let tree_oid = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_oid).expect("find tree");
        let sig = repo.signature().expect("signature");
        let head_commit = repo.head().expect("HEAD").peel_to_commit().expect("peel");
        repo.commit(
            Some("HEAD"),
            &sig,
            &sig,
            &format!("add {filename}"),
            &tree,
            &[&head_commit],
        )
        .expect("commit");
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: skip on failed task
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_skips_failed_task() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let _repo = init_test_repo(&dir);

        let mut eval = passing_eval_result("hence/task-v1");
        eval.recommended_status = "failed".to_string();
        eval.confidence = 0.0;

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-1".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);
        assert!(result.message.contains("Skipped"));
        assert!(result.message.contains("failed"));
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: skip on low confidence
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_skips_low_confidence() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let _repo = init_test_repo(&dir);

        let mut eval = passing_eval_result("hence/task-v1");
        eval.confidence = 0.5; // below threshold

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-2".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);
        assert!(result.message.contains("0.50"));
        assert!(result.message.contains("0.70"));
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: skip on needs-review status
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_skips_needs_review() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let _repo = init_test_repo(&dir);

        let mut eval = passing_eval_result("hence/task-v1");
        eval.recommended_status = "needs-review".to_string();

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-3".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: successful merge
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_successful() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        // Create integration branch from main.
        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-IMPL-005", &main_commit, false)
            .unwrap();

        // Create task branch from integration branch and add a commit.
        repo.branch("hence/task-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/task-v1", "task_file.rs", "fn task() {}");

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-4".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: passing_eval_result("hence/task-v1"),
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Merged);
        assert!(result.message.contains("Merge"));

        // Verify the merge commit exists on the integration branch.
        let integ_branch = repo
            .find_branch("hence/plan-IMPL-005", git2::BranchType::Local)
            .unwrap();
        let integ_commit = integ_branch.get().peel_to_commit().unwrap();
        assert_eq!(
            integ_commit.parent_count(),
            2,
            "merge commit should have 2 parents"
        );

        // Verify that the task file is present in the integration branch tree.
        let tree = integ_commit.tree().unwrap();
        assert!(tree.get_name("task_file.rs").is_some());
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: already merged (idempotent)
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_already_merged() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        // Create integration and task branches.
        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-IMPL-005", &main_commit, false)
            .unwrap();
        repo.branch("hence/task-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/task-v1", "task_file.rs", "fn task() {}");

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-5".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: passing_eval_result("hence/task-v1"),
            threshold: 0.7,
        };

        // First merge should succeed.
        let result1 = merge_task_branch(&config).unwrap();
        assert_eq!(result1.status, MergeStatus::Merged);

        // Second merge should be idempotent (AlreadyMerged).
        let result2 = merge_task_branch(&config).unwrap();
        assert_eq!(result2.status, MergeStatus::AlreadyMerged);
        assert!(result2.message.contains("already merged"));
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: conflict detection
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_conflict() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        // Create integration and task branches from main.
        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-IMPL-005", &main_commit, false)
            .unwrap();
        repo.branch("hence/task-v1", &main_commit, false).unwrap();

        // Add conflicting changes on both branches to the SAME file.
        // Integration branch: modify README.md.
        add_commit_on_branch(
            &repo,
            &dir,
            "hence/plan-IMPL-005",
            "README.md",
            "Integration branch content — line A\nline B\n",
        );

        // Task branch: modify README.md differently.
        add_commit_on_branch(
            &repo,
            &dir,
            "hence/task-v1",
            "README.md",
            "Task branch content — line X\nline Y\n",
        );

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-6".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-IMPL-005".to_string(),
            eval_result: passing_eval_result("hence/task-v1"),
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Conflict);
        assert!(result.message.contains("conflict"));
    }

    // -----------------------------------------------------------------------
    // is_branch_merged
    // -----------------------------------------------------------------------

    #[test]
    fn test_is_branch_merged_false() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let repo = init_test_repo(dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("integration", &main_commit, false).unwrap();
        repo.branch("feature", &main_commit, false).unwrap();

        // Add a commit on feature that's not in integration.
        add_commit_on_branch(&repo, dir, "feature", "new.rs", "fn new() {}");

        let merged = is_branch_merged(&repo, "feature", "integration").unwrap();
        assert!(!merged);
    }

    #[test]
    fn test_is_branch_merged_true_same_commit() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let repo = init_test_repo(dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("integration", &main_commit, false).unwrap();
        repo.branch("feature", &main_commit, false).unwrap();

        // Both point to the same commit, so feature is "merged".
        let merged = is_branch_merged(&repo, "feature", "integration").unwrap();
        assert!(merged);
    }

    #[test]
    fn test_is_branch_merged_true_ancestor() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let repo = init_test_repo(dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &main_commit, false).unwrap();
        repo.branch("integration", &main_commit, false).unwrap();

        // Add a commit on integration — feature's tip is an ancestor.
        add_commit_on_branch(&repo, dir, "integration", "extra.rs", "fn extra() {}");

        let merged = is_branch_merged(&repo, "feature", "integration").unwrap();
        assert!(merged);
    }

    // -----------------------------------------------------------------------
    // acquire_merge_lock
    // -----------------------------------------------------------------------

    #[cfg(unix)]
    #[test]
    fn test_acquire_merge_lock() {
        let tmp = TempDir::new().unwrap();
        let project_root = tmp.path().join("myrepo");
        fs::create_dir_all(&project_root).unwrap();

        let lock = acquire_merge_lock(&project_root).unwrap();
        let expected_lock_path = tmp
            .path()
            .join("worktrees")
            .join("myrepo")
            .join(".hence-merge.lock");
        assert!(expected_lock_path.exists());

        // Drop should clean up.
        drop(lock);
        assert!(!expected_lock_path.exists());
    }

    // -----------------------------------------------------------------------
    // merge with threshold at boundary
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_at_exact_threshold() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-P1", &main_commit, false).unwrap();
        repo.branch("hence/task-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/task-v1", "f.rs", "fn f() {}");

        // Confidence exactly at threshold should succeed.
        let mut eval = passing_eval_result("hence/task-v1");
        eval.confidence = 0.7;

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-boundary".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-P1".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Merged);
    }

    #[test]
    fn test_merge_just_below_threshold() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let _repo = init_test_repo(&dir);

        let mut eval = passing_eval_result("hence/task-v1");
        eval.confidence = 0.6999;

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-below".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-P1".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);
    }

    // -----------------------------------------------------------------------
    // merge_task_branch: working directory preservation (regression test)
    // -----------------------------------------------------------------------

    #[test]
    fn test_merge_does_not_modify_working_directory() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        // Write a plan.spl with claims to the working directory and commit it.
        let plan_content = r#"(meta plan (id "TEST") (title "Test") (status "active"))
(given task-a)
(claims agent:claude
  :at "2026-01-01T00:00:00Z"
  (given completed-a)
)
"#;
        fs::write(dir.join("plan.spl"), plan_content).unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(Path::new("plan.spl")).unwrap();
            index.write().unwrap();
            let tree_oid = index.write_tree().unwrap();
            let tree = repo.find_tree(tree_oid).unwrap();
            let sig = repo.signature().unwrap();
            let head = repo.head().unwrap().peel_to_commit().unwrap();
            repo.commit(
                Some("HEAD"),
                &sig,
                &sig,
                "add plan with claims",
                &tree,
                &[&head],
            )
            .unwrap();
        }

        // Create integration branch (shares the plan.spl with claims).
        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-P1", &main_commit, false).unwrap();

        // Create task branch and add a new file (non-conflicting).
        repo.branch("hence/task-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/task-v1", "task_file.rs", "fn task() {}");

        // Point HEAD back to main so the working directory has plan.spl with claims.
        checkout_main(&repo, &dir);

        // Verify plan.spl has claims before merge.
        let before = fs::read_to_string(dir.join("plan.spl")).unwrap();
        assert!(
            before.contains("completed-a"),
            "plan.spl should have claims before merge"
        );

        // Perform the merge.
        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "task-wd".to_string(),
            branch_name: "hence/task-v1".to_string(),
            integration_branch: "hence/plan-P1".to_string(),
            eval_result: passing_eval_result("hence/task-v1"),
            threshold: 0.7,
        };
        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Merged);

        // Verify plan.spl in working directory is UNCHANGED.
        let after = fs::read_to_string(dir.join("plan.spl")).unwrap();
        assert_eq!(
            before, after,
            "plan.spl must not be modified by merge_task_branch"
        );

        // Also verify HEAD hasn't moved (still on main, not integration branch).
        let head_name = repo.head().unwrap().shorthand().unwrap().to_string();
        assert_eq!(head_name, "main", "HEAD should still point to main");
    }

    /// Helper to checkout main and restore working directory.
    fn checkout_main(repo: &git2::Repository, dir: &Path) {
        let branch = repo.find_branch("main", git2::BranchType::Local).unwrap();
        let refname = branch.get().name().unwrap().to_string();
        repo.set_head(&refname).unwrap();
        let mut co = git2::build::CheckoutBuilder::new();
        co.force();
        repo.checkout_head(Some(&mut co)).unwrap();
        // Re-read index from disk to match working directory.
        let _ = dir; // used by caller for path context
    }

    // ===================================================================
    // Integration Branch Invariant
    //
    // The integration branch represents the *cumulative best state*:
    //   - Kept experiments (completed, high confidence) merge in.
    //   - Discarded experiments (failed, low confidence, or auto-merge
    //     disabled) do NOT alter the integration branch.
    //
    // These tests verify that invariant across single and multi-experiment
    // sequences.
    // ===================================================================

    #[test]
    fn test_integration_branch_unchanged_after_discard() {
        // A discarded experiment (failed evaluation) must not alter the
        // integration branch HEAD.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-EXP", &main_commit, false)
            .unwrap();

        // Record integration branch HEAD before the experiment.
        let integ_oid_before = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();

        // Create an experiment branch with changes.
        repo.branch("hence/experiment-v1", &main_commit, false)
            .unwrap();
        add_commit_on_branch(
            &repo,
            &dir,
            "hence/experiment-v1",
            "experiment.rs",
            "fn worse() {}",
        );

        // Evaluator says: failed (experiment discarded).
        let mut eval = passing_eval_result("hence/experiment-v1");
        eval.recommended_status = "failed".to_string();
        eval.confidence = 0.0;

        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "experiment-1".to_string(),
            branch_name: "hence/experiment-v1".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: eval,
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);

        // Integration branch HEAD must be unchanged.
        let integ_oid_after = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();
        assert_eq!(
            integ_oid_before, integ_oid_after,
            "integration branch must not change after a discarded experiment"
        );

        // Experiment file must NOT be in the integration branch tree.
        let tree = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .tree()
            .unwrap();
        assert!(
            tree.get_name("experiment.rs").is_none(),
            "discarded experiment's files must not appear in integration branch"
        );
    }

    #[test]
    fn test_integration_branch_updated_after_keep() {
        // A kept experiment (completed with high confidence) must be
        // merged into the integration branch.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-EXP", &main_commit, false)
            .unwrap();

        let integ_oid_before = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();

        // Create an experiment branch with an improvement.
        repo.branch("hence/experiment-v1", &main_commit, false)
            .unwrap();
        add_commit_on_branch(
            &repo,
            &dir,
            "hence/experiment-v1",
            "improvement.rs",
            "fn faster() {}",
        );

        // Evaluator says: completed with high confidence (keep).
        let config = MergeConfig {
            project_root: dir.clone(),
            task_id: "experiment-1".to_string(),
            branch_name: "hence/experiment-v1".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: passing_eval_result("hence/experiment-v1"),
            threshold: 0.7,
        };

        let result = merge_task_branch(&config).unwrap();
        assert_eq!(result.status, MergeStatus::Merged);

        // Integration branch HEAD must have advanced.
        let integ_oid_after = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();
        assert_ne!(
            integ_oid_before, integ_oid_after,
            "integration branch must advance after a kept experiment"
        );

        // Experiment file must be present in integration branch tree.
        let tree = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .tree()
            .unwrap();
        assert!(
            tree.get_name("improvement.rs").is_some(),
            "kept experiment's files must appear in integration branch"
        );
    }

    #[test]
    fn test_cumulative_state_keeps_only_successful_experiments() {
        // Multiple experiments run in sequence. Only the successful ones
        // should appear in the integration branch — the cumulative best
        // state invariant.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-EXP", &main_commit, false)
            .unwrap();

        // ── Experiment 1: KEEP (completed, high confidence) ──
        repo.branch("hence/exp-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/exp-v1", "kept_1.rs", "fn v1() {}");

        let result1 = merge_task_branch(&MergeConfig {
            project_root: dir.clone(),
            task_id: "exp-1".to_string(),
            branch_name: "hence/exp-v1".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: passing_eval_result("hence/exp-v1"),
            threshold: 0.7,
        })
        .unwrap();
        assert_eq!(result1.status, MergeStatus::Merged);

        // ── Experiment 2: DISCARD (failed) ──
        // Branch from the integration branch tip so it's a realistic scenario.
        let integ_tip = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap();
        repo.branch("hence/exp-v2", &integ_tip, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/exp-v2", "discarded_2.rs", "fn bad() {}");

        let mut eval_fail = passing_eval_result("hence/exp-v2");
        eval_fail.recommended_status = "failed".to_string();
        eval_fail.confidence = 0.2;

        let result2 = merge_task_branch(&MergeConfig {
            project_root: dir.clone(),
            task_id: "exp-2".to_string(),
            branch_name: "hence/exp-v2".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: eval_fail,
            threshold: 0.7,
        })
        .unwrap();
        assert_eq!(result2.status, MergeStatus::Skipped);

        // ── Experiment 3: KEEP (completed) ──
        let integ_tip2 = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap();
        repo.branch("hence/exp-v3", &integ_tip2, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/exp-v3", "kept_3.rs", "fn v3() {}");

        let result3 = merge_task_branch(&MergeConfig {
            project_root: dir.clone(),
            task_id: "exp-3".to_string(),
            branch_name: "hence/exp-v3".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: passing_eval_result("hence/exp-v3"),
            threshold: 0.7,
        })
        .unwrap();
        assert_eq!(result3.status, MergeStatus::Merged);

        // ── Verify cumulative state ──
        let final_tree = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .tree()
            .unwrap();

        assert!(
            final_tree.get_name("kept_1.rs").is_some(),
            "kept experiment 1 must be in integration branch"
        );
        assert!(
            final_tree.get_name("discarded_2.rs").is_none(),
            "discarded experiment 2 must NOT be in integration branch"
        );
        assert!(
            final_tree.get_name("kept_3.rs").is_some(),
            "kept experiment 3 must be in integration branch"
        );
    }

    #[test]
    fn test_integration_branch_unchanged_with_low_confidence_discard() {
        // Confidence below threshold is another discard path — integration
        // branch must remain untouched.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("myrepo");
        fs::create_dir_all(&dir).unwrap();
        let repo = init_test_repo(&dir);

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/plan-EXP", &main_commit, false)
            .unwrap();

        let integ_oid_before = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();

        repo.branch("hence/exp-v1", &main_commit, false).unwrap();
        add_commit_on_branch(&repo, &dir, "hence/exp-v1", "low_conf.rs", "fn maybe() {}");

        // Evaluator says completed but with low confidence.
        let mut eval = passing_eval_result("hence/exp-v1");
        eval.confidence = 0.4;

        let result = merge_task_branch(&MergeConfig {
            project_root: dir.clone(),
            task_id: "exp-low".to_string(),
            branch_name: "hence/exp-v1".to_string(),
            integration_branch: "hence/plan-EXP".to_string(),
            eval_result: eval,
            threshold: 0.7,
        })
        .unwrap();
        assert_eq!(result.status, MergeStatus::Skipped);

        let integ_oid_after = repo
            .find_branch("hence/plan-EXP", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();
        assert_eq!(
            integ_oid_before, integ_oid_after,
            "integration branch must not change when confidence is below threshold"
        );
    }
}
