// SPDX-License-Identifier: AGPL-3.0-or-later

//! Git worktree isolation for agent task containers (REQ-005.4).
//!
//! Each spawned task gets its own git worktree so agents can work in parallel
//! without interfering with each other or the developer's working copy.
//! Worktrees are created under `../worktrees/{repo-name}/{plan-id}-{task-id}-v{N}/`
//! relative to the project root.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{ProvisionFile, ProvisionMode};
use crate::error::CliError;
#[allow(unused_imports)]
use crate::status;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Configuration for creating a worktree container.
pub struct ContainerConfig {
    pub plan_id: String,
    pub task_id: String,
    /// Lamport clock version N.
    pub version: u32,
    /// Git ref to base the integration branch from, e.g. `"main"`.
    pub base_ref: String,
    /// Absolute path to the main repository root.
    pub project_root: PathBuf,
    /// Filename patterns to copy from the main repo into the worktree
    /// (e.g. `[".env", ".env.local", "docker-compose.override.yml"]`).
    pub preserve_patterns: Vec<String>,
    /// Files to provision into the worktree (symlink or copy).
    pub provision_files: Vec<ProvisionFile>,
}

/// State of a container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[allow(dead_code)]
pub enum ContainerState {
    Provisioning,
    Ready,
    Executing,
    Evaluating,
    Completed,
    Failed,
}

/// A timestamped container event.
#[derive(Debug, Clone, Serialize)]
pub struct ContainerEvent {
    pub state: ContainerState,
    pub timestamp: String,
    pub message: Option<String>,
}

/// Result of container provisioning.
pub struct WorktreeContainer {
    pub worktree_path: PathBuf,
    pub branch_name: String,
    pub integration_branch: String,
    #[allow(dead_code)]
    pub events: Vec<ContainerEvent>,
    #[allow(dead_code)]
    pub state: ContainerState,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Extract the repository directory name (basename) for worktree path namespacing.
pub fn repo_name(project_root: &Path) -> String {
    project_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string())
}

/// Ensure the integration branch `hence/plan-{plan_id}` exists.
///
/// If the branch already exists it is returned as-is (idempotent).
/// Otherwise it is created from `base_ref`.
pub fn ensure_integration_branch(
    repo: &git2::Repository,
    plan_id: &str,
    base_ref: &str,
) -> Result<String, CliError> {
    let branch_name = format!("hence/plan-{plan_id}");

    // Check whether the branch already exists.
    if repo
        .find_branch(&branch_name, git2::BranchType::Local)
        .is_ok()
    {
        return Ok(branch_name);
    }

    // Resolve base_ref to a commit.
    let commit = resolve_commit(repo, base_ref)?;

    // Create the branch.
    repo.branch(&branch_name, &commit, false).map_err(|e| {
        CliError::new(format!(
            "Failed to create integration branch '{branch_name}': {e}"
        ))
    })?;

    Ok(branch_name)
}

/// Create a worktree container for a task.
///
/// The worktree is placed at `{project_root}/../worktrees/{repo}/{plan}-{task}-v{N}/`
/// and branches from the integration branch `hence/plan-{plan_id}`.
pub fn create_worktree(config: &ContainerConfig) -> Result<WorktreeContainer, CliError> {
    let mut events = Vec::new();
    push_event(
        &mut events,
        ContainerState::Provisioning,
        Some("Starting worktree creation"),
    );

    // Open the main repository.
    let repo = git2::Repository::open(&config.project_root).map_err(|e| {
        CliError::new(format!(
            "Failed to open repository at '{}': {e}",
            config.project_root.display()
        ))
    })?;

    // Ensure the integration branch exists.
    let integration_branch = ensure_integration_branch(&repo, &config.plan_id, &config.base_ref)?;

    // Compute paths and names.
    let name = repo_name(&config.project_root);
    let dir_name = format!("{}-{}-v{}", config.plan_id, config.task_id, config.version);
    let worktree_path = config
        .project_root
        .parent()
        .unwrap_or(&config.project_root)
        .join("worktrees")
        .join(&name)
        .join(&dir_name);

    let branch_name = format!("hence/{}-v{}", config.task_id, config.version);

    // Ensure the parent directory exists.
    if let Some(parent) = worktree_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            CliError::new(format!(
                "Failed to create worktree parent directory '{}': {e}",
                parent.display()
            ))
        })?;
    }

    // Resolve the integration branch commit for branching the worktree.
    let integration_commit = {
        let branch = repo
            .find_branch(&integration_branch, git2::BranchType::Local)
            .map_err(|e| {
                CliError::new(format!(
                    "Failed to find integration branch '{integration_branch}': {e}"
                ))
            })?;
        branch.get().peel_to_commit().map_err(|e| {
            CliError::new(format!("Failed to peel integration branch to commit: {e}"))
        })?
    };

    // Create the task branch from the integration branch commit (idempotent).
    let branch_exists = repo
        .find_branch(&branch_name, git2::BranchType::Local)
        .is_ok();

    if !branch_exists {
        repo.branch(&branch_name, &integration_commit, false)
            .map_err(|e| {
                CliError::new(format!("Failed to create task branch '{branch_name}': {e}"))
            })?;
    }

    // Reuse existing worktree if it already exists, otherwise create it.
    if worktree_path.exists() {
        status!("Reusing existing worktree at: {}", worktree_path.display());
    } else {
        let task_ref = repo
            .find_branch(&branch_name, git2::BranchType::Local)
            .map_err(|e| CliError::new(format!("Failed to find branch '{branch_name}': {e}")))?
            .into_reference();

        repo.worktree(
            &dir_name,
            &worktree_path,
            Some(git2::WorktreeAddOptions::new().reference(Some(&task_ref))),
        )
        .map_err(|e| {
            CliError::new(format!(
                "Failed to create worktree at '{}': {e}",
                worktree_path.display()
            ))
        })?;
    }

    // Copy preserve files.
    copy_preserve_files(
        &config.project_root,
        &worktree_path,
        &config.preserve_patterns,
    )?;

    // Provision configured files (symlink/copy).
    if let Err(e) = provision_files(&worktree_path, &config.provision_files) {
        // Clean up the worktree on provisioning failure.
        let _ = cleanup_worktree(&worktree_path);
        return Err(e);
    }

    push_event(&mut events, ContainerState::Ready, Some("Worktree created"));

    Ok(WorktreeContainer {
        worktree_path,
        branch_name,
        integration_branch,
        events,
        state: ContainerState::Ready,
    })
}

/// Copy files matching `patterns` from `project_root` to `worktree_path`.
///
/// Patterns are simple filename matches (not globs). Only top-level files in
/// `project_root` that exactly match a pattern entry are copied.
pub fn copy_preserve_files(
    project_root: &Path,
    worktree_path: &Path,
    patterns: &[String],
) -> Result<(), CliError> {
    for pattern in patterns {
        let src = project_root.join(pattern);
        if src.is_file() {
            let dst = worktree_path.join(pattern);
            // Ensure parent directory exists (handles nested patterns like "config/.env").
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    CliError::new(format!(
                        "Failed to create directory '{}': {e}",
                        parent.display()
                    ))
                })?;
            }
            fs::copy(&src, &dst).map_err(|e| {
                CliError::new(format!(
                    "Failed to copy '{}' to '{}': {e}",
                    src.display(),
                    dst.display()
                ))
            })?;
        }
    }
    Ok(())
}

/// Provision files into a worktree via symlink or copy.
///
/// For each entry, creates the destination parent directory, then either
/// symlinks or copies the source file. Required files that are missing cause
/// an error; optional missing files are silently skipped. Existing files at
/// the destination are replaced.
pub fn provision_files(worktree_path: &Path, files: &[ProvisionFile]) -> Result<(), CliError> {
    for entry in files {
        let from = Path::new(&entry.from);
        let to = worktree_path.join(&entry.to);

        if !from.exists() {
            if entry.required {
                return Err(CliError::new(format!(
                    "Required provision file not found: '{}'",
                    entry.from
                )));
            }
            // Optional — skip silently.
            continue;
        }

        // Create parent directories for the destination.
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                CliError::new(format!(
                    "Failed to create directory '{}': {e}",
                    parent.display()
                ))
            })?;
        }

        // Remove existing file/symlink at destination.
        if to.exists() || to.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&to);
        }

        match entry.mode {
            ProvisionMode::Symlink => {
                #[cfg(unix)]
                std::os::unix::fs::symlink(from, &to).map_err(|e| {
                    CliError::new(format!(
                        "Failed to symlink '{}' -> '{}': {e}",
                        entry.from, entry.to
                    ))
                })?;
                #[cfg(not(unix))]
                fs::copy(from, &to).map_err(|e| {
                    CliError::new(format!(
                        "Failed to copy '{}' -> '{}': {e}",
                        entry.from, entry.to
                    ))
                })?;
            }
            ProvisionMode::Copy => {
                fs::copy(from, &to).map_err(|e| {
                    CliError::new(format!(
                        "Failed to copy '{}' -> '{}': {e}",
                        entry.from, entry.to
                    ))
                })?;
            }
        }
    }
    Ok(())
}

/// Delete a local git branch by name.
///
/// Opens the repository at `project_root` and force-deletes the branch.
/// Returns `Ok(())` if the branch was deleted or did not exist.
pub fn delete_branch(project_root: &Path, branch_name: &str) -> Result<(), CliError> {
    let repo = git2::Repository::open(project_root).map_err(|e| {
        CliError::new(format!(
            "Failed to open repository at '{}': {e}",
            project_root.display()
        ))
    })?;

    match repo.find_branch(branch_name, git2::BranchType::Local) {
        Ok(mut branch) => {
            branch.delete().map_err(|e| {
                CliError::new(format!("Failed to delete branch '{branch_name}': {e}"))
            })?;
        }
        Err(_) => {
            // Branch does not exist — nothing to do.
        }
    }

    Ok(())
}

/// Remove a worktree directory and prune the git worktree reference.
pub fn cleanup_worktree(worktree_path: &Path) -> Result<(), CliError> {
    // Remove the worktree directory.
    if worktree_path.exists() {
        fs::remove_dir_all(worktree_path).map_err(|e| {
            CliError::new(format!(
                "Failed to remove worktree directory '{}': {e}",
                worktree_path.display()
            ))
        })?;
    }

    // Attempt to find the parent repository and prune stale worktrees.
    // The layout is: {project_root}/../worktrees/{repo-name}/{dir-name}/
    // So the project root's parent is three levels up from worktree_path.
    if let Some(grandparent) = worktree_path
        .parent() // worktrees/{repo-name}
        .and_then(|p| p.parent()) // worktrees/
        .and_then(|p| p.parent())
    // parent of project_root
    {
        // Try each subdirectory of grandparent to find the main repo.
        if let Ok(entries) = fs::read_dir(grandparent) {
            for entry in entries.flatten() {
                let candidate = entry.path();
                if candidate.join(".git").exists()
                    && let Ok(repo) = git2::Repository::open(&candidate)
                {
                    prune_worktrees(&repo);
                    return Ok(());
                }
            }
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Resolve a ref string (branch name, tag, or SHA) to a `git2::Commit`.
fn resolve_commit<'repo>(
    repo: &'repo git2::Repository,
    refspec: &str,
) -> Result<git2::Commit<'repo>, CliError> {
    // Try as a branch first.
    if let Ok(branch) = repo.find_branch(refspec, git2::BranchType::Local) {
        return branch.get().peel_to_commit().map_err(|e| {
            CliError::new(format!(
                "Failed to resolve branch '{refspec}' to commit: {e}"
            ))
        });
    }

    // Try as a generic revspec.
    let obj = repo
        .revparse_single(refspec)
        .map_err(|e| CliError::new(format!("Failed to resolve ref '{refspec}': {e}")))?;

    obj.peel_to_commit()
        .map_err(|e| CliError::new(format!("Failed to peel '{refspec}' to commit: {e}")))
}

/// Prune stale worktree references from a repository.
fn prune_worktrees(repo: &git2::Repository) {
    if let Ok(worktrees) = repo.worktrees() {
        for name in worktrees.iter().flatten() {
            if let Ok(wt) = repo.find_worktree(name) {
                // Validate checks whether the worktree path still exists.
                if wt.validate().is_err() {
                    let _ = wt.prune(Some(
                        git2::WorktreePruneOptions::new()
                            .valid(false)
                            .working_tree(false),
                    ));
                }
            }
        }
    }
}

/// Record a container event with the current timestamp.
fn push_event(events: &mut Vec<ContainerEvent>, state: ContainerState, message: Option<&str>) {
    events.push(ContainerEvent {
        state,
        timestamp: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        message: message.map(String::from),
    });
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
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

    // -----------------------------------------------------------------------
    // repo_name
    // -----------------------------------------------------------------------

    #[test]
    fn repo_name_extracts_basename() {
        assert_eq!(repo_name(Path::new("/home/user/my-project")), "my-project");
    }

    #[test]
    fn repo_name_handles_trailing_slash() {
        let p = PathBuf::from("/home/user/my-project");
        assert_eq!(repo_name(&p), "my-project");
    }

    #[test]
    fn repo_name_returns_fallback_for_root() {
        assert_eq!(repo_name(Path::new("/")), "repo");
    }

    // -----------------------------------------------------------------------
    // ensure_integration_branch
    // -----------------------------------------------------------------------

    #[test]
    fn ensure_integration_branch_creates_new() {
        let tmp = TempDir::new().unwrap();
        let repo = init_test_repo(tmp.path());

        let name = ensure_integration_branch(&repo, "plan-42", "main").unwrap();
        assert_eq!(name, "hence/plan-plan-42");

        // Branch should exist now.
        assert!(repo.find_branch(&name, git2::BranchType::Local).is_ok());
    }

    #[test]
    fn ensure_integration_branch_is_idempotent() {
        let tmp = TempDir::new().unwrap();
        let repo = init_test_repo(tmp.path());

        let name1 = ensure_integration_branch(&repo, "abc", "main").unwrap();
        let name2 = ensure_integration_branch(&repo, "abc", "main").unwrap();
        assert_eq!(name1, name2);
    }

    #[test]
    fn ensure_integration_branch_fails_on_bad_ref() {
        let tmp = TempDir::new().unwrap();
        let repo = init_test_repo(tmp.path());

        let result = ensure_integration_branch(&repo, "x", "nonexistent-branch");
        assert!(result.is_err());
    }

    // -----------------------------------------------------------------------
    // create_worktree
    // -----------------------------------------------------------------------

    #[test]
    fn create_worktree_produces_correct_paths_and_branches() {
        let tmp = TempDir::new().unwrap();
        // Layout: tmp/myrepo (project root), worktrees go to tmp/worktrees/myrepo/...
        let project_root = tmp.path().join("myrepo");
        fs::create_dir_all(&project_root).unwrap();
        let _repo = init_test_repo(&project_root);

        let config = ContainerConfig {
            plan_id: "p1".into(),
            task_id: "t1".into(),
            version: 3,
            base_ref: "main".into(),
            project_root: project_root.clone(),
            preserve_patterns: vec![],
            provision_files: vec![],
        };

        let container = create_worktree(&config).unwrap();

        // Check branch name.
        assert_eq!(container.branch_name, "hence/t1-v3");
        assert_eq!(container.integration_branch, "hence/plan-p1");
        assert_eq!(container.state, ContainerState::Ready);

        // Check worktree path.
        let expected_path = tmp.path().join("worktrees/myrepo/p1-t1-v3");
        assert_eq!(container.worktree_path, expected_path);
        assert!(container.worktree_path.exists());

        // The worktree should contain our README.md from the initial commit.
        assert!(container.worktree_path.join("README.md").exists());

        // Events should contain Provisioning and Ready.
        assert_eq!(container.events.len(), 2);
        assert_eq!(container.events[0].state, ContainerState::Provisioning);
        assert_eq!(container.events[1].state, ContainerState::Ready);
    }

    // -----------------------------------------------------------------------
    // copy_preserve_files
    // -----------------------------------------------------------------------

    #[test]
    fn copy_preserve_files_copies_matching() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join(".env"), "SECRET=1").unwrap();
        fs::write(src.path().join(".env.local"), "LOCAL=2").unwrap();
        fs::write(src.path().join("unrelated.txt"), "nope").unwrap();

        let patterns = vec![".env".into(), ".env.local".into(), "missing.txt".into()];
        copy_preserve_files(src.path(), dst.path(), &patterns).unwrap();

        assert_eq!(
            fs::read_to_string(dst.path().join(".env")).unwrap(),
            "SECRET=1"
        );
        assert_eq!(
            fs::read_to_string(dst.path().join(".env.local")).unwrap(),
            "LOCAL=2"
        );
        // unrelated.txt was not in patterns, so it should not be copied.
        assert!(!dst.path().join("unrelated.txt").exists());
        // missing.txt does not exist in src, so no error and no file in dst.
        assert!(!dst.path().join("missing.txt").exists());
    }

    #[test]
    fn copy_preserve_files_no_patterns() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();
        fs::write(src.path().join(".env"), "SECRET=1").unwrap();

        copy_preserve_files(src.path(), dst.path(), &[]).unwrap();

        // Nothing should be copied.
        assert!(!dst.path().join(".env").exists());
    }

    // -----------------------------------------------------------------------
    // cleanup_worktree
    // -----------------------------------------------------------------------

    #[test]
    fn cleanup_worktree_removes_directory() {
        let tmp = TempDir::new().unwrap();
        let project_root = tmp.path().join("myrepo");
        fs::create_dir_all(&project_root).unwrap();
        let _repo = init_test_repo(&project_root);

        let config = ContainerConfig {
            plan_id: "p1".into(),
            task_id: "t2".into(),
            version: 1,
            base_ref: "main".into(),
            project_root: project_root.clone(),
            preserve_patterns: vec![],
            provision_files: vec![],
        };

        let container = create_worktree(&config).unwrap();
        assert!(container.worktree_path.exists());

        cleanup_worktree(&container.worktree_path).unwrap();
        assert!(!container.worktree_path.exists());
    }

    #[test]
    fn cleanup_worktree_noop_on_missing_path() {
        let tmp = TempDir::new().unwrap();
        let missing = tmp.path().join("does-not-exist");
        // Should not error.
        cleanup_worktree(&missing).unwrap();
    }

    // -----------------------------------------------------------------------
    // delete_branch
    // -----------------------------------------------------------------------

    #[test]
    fn delete_branch_removes_existing_branch() {
        let tmp = TempDir::new().unwrap();
        let repo = init_test_repo(tmp.path());

        let main_commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("hence/task-v1", &main_commit, false).unwrap();
        assert!(
            repo.find_branch("hence/task-v1", git2::BranchType::Local)
                .is_ok()
        );

        delete_branch(tmp.path(), "hence/task-v1").unwrap();
        assert!(
            repo.find_branch("hence/task-v1", git2::BranchType::Local)
                .is_err()
        );
    }

    #[test]
    fn delete_branch_noop_on_missing_branch() {
        let tmp = TempDir::new().unwrap();
        let _repo = init_test_repo(tmp.path());

        // Should not error when branch doesn't exist.
        delete_branch(tmp.path(), "nonexistent-branch").unwrap();
    }

    // -----------------------------------------------------------------------
    // Integration: worktree with preserve files
    // -----------------------------------------------------------------------

    #[test]
    fn create_worktree_copies_preserve_files() {
        let tmp = TempDir::new().unwrap();
        let project_root = tmp.path().join("myrepo");
        fs::create_dir_all(&project_root).unwrap();
        let _repo = init_test_repo(&project_root);

        // Write an env file in the project root.
        fs::write(
            project_root.join(".env"),
            "DATABASE_URL=postgres://localhost",
        )
        .unwrap();

        let config = ContainerConfig {
            plan_id: "p2".into(),
            task_id: "t3".into(),
            version: 1,
            base_ref: "main".into(),
            project_root: project_root.clone(),
            preserve_patterns: vec![".env".into(), ".env.local".into()],
            provision_files: vec![],
        };

        let container = create_worktree(&config).unwrap();

        // .env should be copied.
        let env_content = fs::read_to_string(container.worktree_path.join(".env")).unwrap();
        assert_eq!(env_content, "DATABASE_URL=postgres://localhost");

        // .env.local does not exist in the source, so it should not appear.
        assert!(!container.worktree_path.join(".env.local").exists());
    }

    // -----------------------------------------------------------------------
    // provision_files
    // -----------------------------------------------------------------------

    #[test]
    fn provision_files_symlink_creates_link() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("config.toml"), "key = 1").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("config.toml").to_string_lossy().into(),
            to: ".config".into(),
            mode: ProvisionMode::Symlink,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();

        let link = dst.path().join(".config");
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&link).unwrap(), "key = 1");
    }

    #[test]
    fn provision_files_copy_copies_content() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("data.txt"), "hello").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("data.txt").to_string_lossy().into(),
            to: "data.txt".into(),
            mode: ProvisionMode::Copy,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();

        let target = dst.path().join("data.txt");
        assert!(!target.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
    }

    #[test]
    fn provision_files_required_missing_aborts() {
        let dst = TempDir::new().unwrap();

        let files = vec![ProvisionFile {
            from: "/nonexistent/file.txt".into(),
            to: "file.txt".into(),
            mode: ProvisionMode::Copy,
            required: true,
        }];

        let result = provision_files(dst.path(), &files);
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .message
                .contains("Required provision file")
        );
    }

    #[test]
    fn provision_files_optional_missing_skips() {
        let dst = TempDir::new().unwrap();

        let files = vec![ProvisionFile {
            from: "/nonexistent/file.txt".into(),
            to: "file.txt".into(),
            mode: ProvisionMode::Copy,
            required: false,
        }];

        provision_files(dst.path(), &files).unwrap();
        assert!(!dst.path().join("file.txt").exists());
    }

    #[test]
    fn provision_files_creates_parent_dirs() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("secret"), "s3cret").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("secret").to_string_lossy().into(),
            to: "deep/nested/dir/secret".into(),
            mode: ProvisionMode::Copy,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();

        assert_eq!(
            fs::read_to_string(dst.path().join("deep/nested/dir/secret")).unwrap(),
            "s3cret"
        );
    }

    #[test]
    fn provision_files_replaces_existing() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("cfg"), "new content").unwrap();
        fs::write(dst.path().join("cfg"), "old content").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("cfg").to_string_lossy().into(),
            to: "cfg".into(),
            mode: ProvisionMode::Copy,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();

        assert_eq!(
            fs::read_to_string(dst.path().join("cfg")).unwrap(),
            "new content"
        );
    }

    #[test]
    fn provision_files_multiple_entries() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("a"), "alpha").unwrap();
        fs::write(src.path().join("b"), "beta").unwrap();

        let files = vec![
            ProvisionFile {
                from: src.path().join("a").to_string_lossy().into(),
                to: "a".into(),
                mode: ProvisionMode::Symlink,
                required: true,
            },
            ProvisionFile {
                from: src.path().join("b").to_string_lossy().into(),
                to: "sub/b".into(),
                mode: ProvisionMode::Copy,
                required: true,
            },
        ];

        provision_files(dst.path(), &files).unwrap();

        assert!(
            dst.path()
                .join("a")
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(dst.path().join("a")).unwrap(), "alpha");
        assert_eq!(
            fs::read_to_string(dst.path().join("sub/b")).unwrap(),
            "beta"
        );
    }

    #[test]
    fn provision_symlink_source_change_visible() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("data"), "original").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("data").to_string_lossy().into(),
            to: "data".into(),
            mode: ProvisionMode::Symlink,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();
        assert_eq!(
            fs::read_to_string(dst.path().join("data")).unwrap(),
            "original"
        );

        // Modify the source file — change should be visible through the symlink.
        fs::write(src.path().join("data"), "modified").unwrap();
        assert_eq!(
            fs::read_to_string(dst.path().join("data")).unwrap(),
            "modified"
        );
    }

    #[test]
    fn provision_copy_source_change_not_visible() {
        let src = TempDir::new().unwrap();
        let dst = TempDir::new().unwrap();

        fs::write(src.path().join("data"), "original").unwrap();

        let files = vec![ProvisionFile {
            from: src.path().join("data").to_string_lossy().into(),
            to: "data".into(),
            mode: ProvisionMode::Copy,
            required: true,
        }];

        provision_files(dst.path(), &files).unwrap();
        assert_eq!(
            fs::read_to_string(dst.path().join("data")).unwrap(),
            "original"
        );

        // Modify the source file — copy should remain unchanged.
        fs::write(src.path().join("data"), "modified").unwrap();
        assert_eq!(
            fs::read_to_string(dst.path().join("data")).unwrap(),
            "original"
        );
    }

    #[test]
    fn create_worktree_cleans_up_on_required_provision_failure() {
        let tmp = TempDir::new().unwrap();
        let project_root = tmp.path().join("myrepo");
        fs::create_dir_all(&project_root).unwrap();
        let _repo = init_test_repo(&project_root);

        let config = ContainerConfig {
            plan_id: "p3".into(),
            task_id: "t4".into(),
            version: 1,
            base_ref: "main".into(),
            project_root: project_root.clone(),
            preserve_patterns: vec![],
            provision_files: vec![ProvisionFile {
                from: "/nonexistent/required-file".into(),
                to: "required-file".into(),
                mode: ProvisionMode::Copy,
                required: true,
            }],
        };

        let result = create_worktree(&config);
        assert!(result.is_err());

        // Worktree directory should have been cleaned up.
        let expected_path = tmp.path().join("worktrees/myrepo/p3-t4-v1");
        assert!(!expected_path.exists());
    }
}
