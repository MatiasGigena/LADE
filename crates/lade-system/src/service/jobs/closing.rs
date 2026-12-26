//! The end of an Objective in the repository: whether it changed anything, removing its
//! worktree and branch, and deleting its retained refs.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use lade_core::domain::ids::GitId;
use lade_protocol::client::Rejection;

use crate::adapters::git::{GitError, Repository, Worktree};

use crate::service::convert::{conflict, git_rejection, io_rejection};

use super::read::target_commit;

pub fn change_set_empty(
    repo: &Repository,
    worktree: Option<&Path>,
    scratch: &Path,
    target_branch: &str,
    start_commit: &GitId,
) -> Result<bool, Rejection> {
    let target = target_commit(repo, target_branch)?;
    let tree = match worktree {
        Some(path) => {
            let wt = repo.open_worktree(path).map_err(git_rejection)?;
            let captured = repo
                .capture_working_tree(&wt, scratch)
                .map_err(git_rejection)?;
            if let Some(nested) = captured.skipped_nested.first() {
                return Err(conflict(&format!(
                    "A nested repository without a commit is not part of the changes. Commit inside it or move it out: {}",
                    nested.display()
                )));
            }
            if let Err(nested) = repo.check_submodules_committed(&wt, &captured, scratch) {
                return Err(conflict(&format!(
                    "A nested repository has files that are not part of the changes. Commit them inside it or undo them: {}",
                    within(&wt, &nested)
                )));
            }
            captured.tree
        }
        None => start_commit.clone(),
    };
    let files = repo.diff_numstat(&target, &tree).map_err(git_rejection)?;
    Ok(files.is_empty())
}

pub fn cleanup(
    repo: &Repository,
    worktree: Option<&Path>,
    git_branch: Option<&str>,
    scratch: &Path,
    force: bool,
) -> Result<(), Rejection> {
    if let Some(path) = worktree {
        match repo.open_worktree(path) {
            Ok(wt) => {
                let mut force = force;
                if !force {
                    let captured = repo
                        .capture_working_tree(&wt, scratch)
                        .map_err(git_rejection)?;
                    repo.check_nested_saved(&wt, &captured, scratch)
                        .map_err(|nested| unsaved_nested(&within(&wt, &nested)))?;
                    let head = match git_branch {
                        Some(branch) => repo
                            .resolve_ref(&format!("refs/heads/{branch}"))
                            .map_err(git_rejection)?,
                        None => None,
                    };
                    if let Some(head) = head {
                        force = repo
                            .diff_numstat(&head, &captured.tree)
                            .map_err(git_rejection)?
                            .is_empty();
                    }
                }
                match repo.worktree_remove(&wt, force) {
                    Ok(()) => {}
                    Err(GitError::WorktreeDirty) => {
                        return Err(conflict(
                            "worktree has changes not in any candidate; confirm data loss to remove it",
                        ));
                    }
                    Err(e) => return Err(git_rejection(e)),
                }
            }
            Err(GitError::WorktreeNotFound) => {
                if !force && fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some()) {
                    return Err(conflict(
                        "Git no longer knows this worktree, so its files can't be checked; confirm data loss to remove them",
                    ));
                }
                if !force {
                    repo.check_missing_worktree_saved(path)
                        .map_err(|nested| unsaved_nested(&nested.display().to_string()))?;
                }
                if let Err(e) = fs::remove_dir_all(path)
                    && e.kind() != ErrorKind::NotFound
                {
                    return Err(io_rejection("The worktree could not be removed")(e));
                }
                let _ = repo.worktree_forget(path);
            }
            Err(e) => return Err(git_rejection(e)),
        }
    }
    if let Some(branch) = git_branch {
        let refname = format!("refs/heads/{branch}");
        if let Some(current) = repo.resolve_ref(&refname).map_err(git_rejection)? {
            repo.delete_ref_cas(&refname, &current)
                .map_err(git_rejection)?;
        }
    }
    Ok(())
}

fn unsaved_nested(path: &str) -> Rejection {
    conflict(&format!(
        "A nested repository has work that may exist nowhere else; confirm data loss to remove it: {path}"
    ))
}

fn within(worktree: &Worktree, path: &Path) -> String {
    path.strip_prefix(worktree.path())
        .unwrap_or(path)
        .display()
        .to_string()
}

pub fn delete_refs(repo: &Repository, refs: &[String]) -> Result<(), Rejection> {
    for refname in refs {
        if let Some(current) = repo.resolve_ref(refname).map_err(git_rejection)? {
            repo.delete_ref_cas(refname, &current)
                .map_err(git_rejection)?;
        }
    }
    Ok(())
}
