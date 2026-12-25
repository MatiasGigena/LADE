use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::{
    ChangeStatus, ChangedFile, CommitSpec, Diagnostics, GitError, GitId, InProgress,
    MIN_MERGE_TREE_VERSION, RepoPath, Repository, Result, TargetBusyReason, Worktree,
    validate_branch_name,
};
use crate::fault;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Clean { tree: GitId },
    Conflict { tree: GitId, paths: Vec<RepoPath> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutInfo {
    pub path: PathBuf,
    pub worktree: Option<Worktree>,
    pub dirty: bool,
    pub untracked: bool,
    pub in_progress: Vec<InProgress>,
    pub index_locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetCheckout {
    pub branch: String,
    pub commit: Option<GitId>,
    pub checkouts: Vec<CheckoutInfo>,
}

#[derive(Clone, Debug)]
pub struct SquashRequest {
    pub target_branch: String,
    pub expected_target: GitId,
    pub candidate_tree: GitId,
    pub message: String,
    pub timestamp: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SquashOutcome {
    pub commit: GitId,
    pub updated_worktree: Option<PathBuf>,
}

impl Repository {
    /// Merges `candidate` into `target` without touching any work tree, reporting either the
    /// clean result tree or the conflicting paths.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::UnsupportedVersion`] when the installed Git has no `merge-tree
    /// --write-tree`, a command error when it fails, or [`GitError::Parse`] when its output is
    /// malformed.
    pub fn merge_tree(&self, target: &GitId, candidate: &GitId) -> Result<MergeOutcome> {
        if self.git_version() < MIN_MERGE_TREE_VERSION {
            return Err(GitError::UnsupportedVersion {
                found: self.git_version(),
                required: MIN_MERGE_TREE_VERSION,
            });
        }
        let out = self
            .git("merge-tree")
            .args([
                "merge-tree",
                "--write-tree",
                "-z",
                "--name-only",
                "--no-messages",
                target.hex(),
                candidate.hex(),
            ])
            .output()?;
        let code = out.status.code();
        if !matches!(code, Some(0 | 1)) {
            return Err(GitError::Failed {
                op: "merge-tree",
                exit_code: code,
                stderr: out.stderr,
            });
        }
        let mut fields = out.stdout.split(|b| *b == 0);
        let tree = self.parse_id("merge-tree", fields.next().unwrap_or_default())?;
        if code == Some(0) {
            return Ok(MergeOutcome::Clean { tree });
        }
        let mut paths = Vec::new();
        for field in fields.take_while(|f| !f.is_empty()) {
            let path = RepoPath::from_git("merge-tree", field)?;
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        Ok(MergeOutcome::Conflict { tree, paths })
    }

    /// Where `branch` points and which work trees have it checked out, or go back to it after a
    /// rebase or bisect in progress, with their state.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::InvalidRefName`] for an invalid branch name, or a command error when the ref
    /// or the work tree list cannot be read.
    pub fn target_checkout_state(&self, branch: &str) -> Result<TargetCheckout> {
        validate_branch_name(branch)?;
        let refname = format!("refs/heads/{branch}");
        let commit = self.resolve_ref(&refname)?;
        let entries = self.worktree_entries()?;
        let mut checkouts = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let on_branch = entry.branch.as_deref() == Some(refname.as_bytes());
            if entry.bare {
                continue;
            }
            let worktree = match entry.path.canonicalize() {
                Ok(path) if !entry.prunable => {
                    let admin = if index == 0 {
                        Some(self.common_dir().to_path_buf())
                    } else {
                        self.linked_admin_dir(&path)
                    };
                    admin.map(|admin_dir| Worktree {
                        path: path.clone(),
                        admin_dir,
                    })
                }
                _ => None,
            };
            if !on_branch
                && !worktree
                    .as_ref()
                    .is_some_and(|wt| returns_to(wt.admin_dir(), branch))
            {
                continue;
            }
            let mut info = CheckoutInfo {
                path: entry.path.clone(),
                worktree: worktree.clone(),
                dirty: false,
                untracked: false,
                in_progress: Vec::new(),
                index_locked: false,
            };
            if let Some(wt) = &worktree {
                info.in_progress = in_progress(wt.admin_dir());
                info.index_locked = wt.admin_dir().join("index.lock").exists();
                (info.dirty, info.untracked) = worktree_status(wt)?;
            }
            checkouts.push(info);
        }
        Ok(TargetCheckout {
            branch: branch.to_owned(),
            commit,
            checkouts,
        })
    }

    /// Squash-commits the candidate tree onto the target branch and updates the one work tree
    /// that has it checked out.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::TargetMoved`] when the branch no longer points at the expected commit,
    /// [`GitError::TargetBusy`], [`GitError::TargetDirty`] or [`GitError::TargetUntracked`] when the
    /// checked-out work tree cannot take the update, [`GitError::CheckoutFailed`] (with whether the ref
    /// was moved back) when updating it fails after the ref moved, or a command error.
    pub fn integrate_squash(&self, request: &SquashRequest) -> Result<SquashOutcome> {
        let state = self.target_checkout_state(&request.target_branch)?;
        let refname = format!("refs/heads/{}", request.target_branch);
        if state.commit.as_ref() != Some(&request.expected_target) {
            return Err(GitError::TargetMoved {
                current: state.commit,
            });
        }
        let worktree = match state.checkouts.as_slice() {
            [] => None,
            [only] => Some(checked_out_worktree(only)?),
            [first, ..] => {
                return Err(GitError::TargetBusy {
                    worktree: first.path.clone(),
                    reason: TargetBusyReason::MultipleCheckouts,
                });
            }
        };
        if let Some(worktree) = &worktree {
            self.preflight_checkout(worktree, request)?;
        }
        let commit = self.commit_tree(&CommitSpec {
            tree: request.candidate_tree.clone(),
            parents: vec![request.expected_target.clone()],
            message: request.message.clone(),
            timestamp: request.timestamp,
        })?;
        self.update_ref_cas(&refname, &commit, Some(&request.expected_target))
            .map_err(|e| match e {
                GitError::StaleRef { current, .. } => GitError::TargetMoved { current },
                other => other,
            })?;
        fault::point("integrate.ref_moved");
        let Some(worktree) = worktree else {
            return Ok(SquashOutcome {
                commit,
                updated_worktree: None,
            });
        };
        let checkout = worktree
            .git("read-tree")
            .args([
                "read-tree",
                "-m",
                "-u",
                request.expected_target.hex(),
                commit.hex(),
            ])
            .output();
        match checkout {
            Ok(out) if out.status.success() => Ok(SquashOutcome {
                commit,
                updated_worktree: Some(worktree.path().to_path_buf()),
            }),
            failed => {
                let reverted = self
                    .update_ref_cas(&refname, &request.expected_target, Some(&commit))
                    .is_ok();
                Err(GitError::CheckoutFailed {
                    worktree: worktree.path().to_path_buf(),
                    reverted,
                    stderr: match failed {
                        Ok(out) => out.stderr,
                        Err(e) => e.stderr().cloned().unwrap_or_default(),
                    },
                })
            }
        }
    }

    /// Updates the work tree that has `branch` checked out from `expected_target` to
    /// `commit`, for an integration whose ref moved before a restart.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::TargetMoved`] when `branch` is not at `commit`,
    /// [`GitError::TargetBusy`], [`GitError::TargetUntracked`] or
    /// [`GitError::TargetWorktreeUnavailable`] when the work tree cannot be updated,
    /// [`GitError::CheckoutFailed`] when `git read-tree` fails, or a command error.
    pub fn finish_integration_checkout(
        &self,
        branch: &str,
        expected_target: &GitId,
        commit: &GitId,
    ) -> Result<Option<PathBuf>> {
        let state = self.target_checkout_state(branch)?;
        if state.commit.as_ref() != Some(commit) {
            return Err(GitError::TargetMoved {
                current: state.commit,
            });
        }
        let info = match state.checkouts.as_slice() {
            [] => return Ok(None),
            [only] => only,
            [first, ..] => {
                return Err(GitError::TargetBusy {
                    worktree: first.path.clone(),
                    reason: TargetBusyReason::MultipleCheckouts,
                });
            }
        };
        let worktree =
            info.worktree
                .clone()
                .ok_or_else(|| GitError::TargetWorktreeUnavailable {
                    worktree: info.path.clone(),
                })?;
        if !info.in_progress.is_empty() || info.index_locked {
            return Err(GitError::TargetBusy {
                worktree: info.path.clone(),
                reason: if info.index_locked {
                    TargetBusyReason::IndexLocked
                } else {
                    TargetBusyReason::InProgress(info.in_progress.clone())
                },
            });
        }
        self.refuse_untracked_collisions(&worktree, expected_target, commit)?;
        let out = worktree
            .git("read-tree")
            .args(["read-tree", "-m", "-u", expected_target.hex(), commit.hex()])
            .output()?;
        if out.status.success() {
            Ok(Some(worktree.path().to_path_buf()))
        } else {
            Err(GitError::CheckoutFailed {
                worktree: worktree.path().to_path_buf(),
                reverted: false,
                stderr: out.stderr,
            })
        }
    }
}

impl Repository {
    fn preflight_checkout(&self, worktree: &Worktree, request: &SquashRequest) -> Result<()> {
        self.refuse_untracked_collisions(
            worktree,
            &request.expected_target,
            &request.candidate_tree,
        )?;
        let out = worktree
            .git("read-tree-preflight")
            .args([
                "read-tree",
                "-m",
                "-u",
                "-n",
                request.expected_target.hex(),
                request.candidate_tree.hex(),
            ])
            .output()?;
        if out.status.success() {
            return Ok(());
        }
        Err(GitError::TargetUntracked {
            worktree: worktree.path().to_path_buf(),
            paths: Vec::new(),
            stderr: out.stderr,
        })
    }

    /// Refuses an update of `worktree` from tree `old` to `new` that would replace files its
    /// index does not track. `git read-tree` itself silently overwrites the ignored ones.
    fn refuse_untracked_collisions(
        &self,
        worktree: &Worktree,
        old: &GitId,
        new: &GitId,
    ) -> Result<()> {
        let mut occupied = Vec::new();
        for file in self.diff_numstat(old, new)? {
            if matches!(
                file.status,
                ChangeStatus::Added
                    | ChangeStatus::Renamed { .. }
                    | ChangeStatus::Copied { .. }
                    | ChangeStatus::TypeChanged
            ) {
                files_in_the_way(worktree.path(), &file, &mut occupied)?;
            }
        }
        if occupied.is_empty() {
            return Ok(());
        }
        let index = worktree
            .git("ls-files")
            .read_only()
            .args(["ls-files", "-z"])
            .run()?;
        let tracked: HashSet<&[u8]> = index.split(|b| *b == 0).collect();
        occupied.retain(|path| !tracked.contains(path.as_bytes()));
        if occupied.is_empty() {
            return Ok(());
        }
        occupied.sort();
        occupied.dedup();
        occupied.truncate(MAX_REPORTED_PATHS);
        Err(GitError::TargetUntracked {
            worktree: worktree.path().to_path_buf(),
            paths: occupied,
            stderr: Diagnostics::default(),
        })
    }
}

const MAX_REPORTED_PATHS: usize = 32;
const GITLINK_MODE: u32 = 0o160_000;

/// Appends the files under `root` that checking out the added `file` would replace: one at its
/// path or at a parent directory's, or everything in a directory (or submodule) at its path.
fn files_in_the_way(root: &Path, file: &ChangedFile, found: &mut Vec<RepoPath>) -> Result<()> {
    let path = file.path.as_bytes();
    let parents = path.iter().enumerate().filter(|(_, b)| **b == b'/');
    for end in parents.map(|(at, _)| at).chain([path.len()]) {
        let prefix = &path[..end];
        match fs::symlink_metadata(root.join(OsStr::from_bytes(prefix))) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                found.push(RepoPath::new(prefix)?);
                return Ok(());
            }
            Err(_) => return Ok(()),
        }
    }
    if file.new_mode == GITLINK_MODE {
        return Ok(());
    }
    files_below(root, path, found).map_err(|e| GitError::Io {
        op: "read-target-directory",
        kind: e.kind(),
    })
}

fn files_below(root: &Path, dir: &[u8], found: &mut Vec<RepoPath>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(OsStr::from_bytes(dir)))? {
        let entry = entry?;
        let path = [dir, b"/", entry.file_name().as_bytes()].concat();
        if entry.file_type()?.is_dir() {
            files_below(root, &path, found)?;
        } else {
            found.extend(RepoPath::new(path));
        }
    }
    Ok(())
}

fn checked_out_worktree(info: &CheckoutInfo) -> Result<Worktree> {
    let worktree = info
        .worktree
        .clone()
        .ok_or_else(|| GitError::TargetWorktreeUnavailable {
            worktree: info.path.clone(),
        })?;
    let busy = |reason| GitError::TargetBusy {
        worktree: info.path.clone(),
        reason,
    };
    if !info.in_progress.is_empty() {
        return Err(busy(TargetBusyReason::InProgress(info.in_progress.clone())));
    }
    if info.index_locked {
        return Err(busy(TargetBusyReason::IndexLocked));
    }
    if info.dirty {
        return Err(GitError::TargetDirty {
            worktree: info.path.clone(),
        });
    }
    Ok(worktree)
}

/// Whether a rebase or bisect in progress in this work tree goes back to `branch`.
fn returns_to(admin_dir: &Path, branch: &str) -> bool {
    [
        "rebase-merge/head-name",
        "rebase-apply/head-name",
        "BISECT_START",
    ]
    .into_iter()
    .filter_map(|name| fs::read(admin_dir.join(name)).ok())
    .any(|content| {
        let name = content.trim_ascii_end();
        name.strip_prefix(b"refs/heads/").unwrap_or(name) == branch.as_bytes()
    })
}

fn in_progress(admin_dir: &Path) -> Vec<InProgress> {
    [
        ("MERGE_HEAD", InProgress::Merge),
        ("rebase-merge", InProgress::Rebase),
        ("rebase-apply", InProgress::Rebase),
        ("CHERRY_PICK_HEAD", InProgress::CherryPick),
        ("REVERT_HEAD", InProgress::Revert),
        ("BISECT_LOG", InProgress::Bisect),
        ("sequencer", InProgress::Sequencer),
    ]
    .into_iter()
    .filter(|(name, _)| admin_dir.join(name).exists())
    .fold(Vec::new(), |mut acc, (_, state)| {
        if !acc.contains(&state) {
            acc.push(state);
        }
        acc
    })
}

/// Whether `worktree` has tracked changes and whether it has untracked files.
fn worktree_status(worktree: &Worktree) -> Result<(bool, bool)> {
    let out = worktree
        .git("status")
        .read_only()
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=none",
            "--no-renames",
        ])
        .run()?;
    let mut dirty = false;
    let mut untracked = false;
    for record in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        if record.starts_with(b"?? ") {
            untracked = true;
        } else {
            dirty = true;
        }
    }
    Ok((dirty, untracked))
}

#[cfg(test)]
mod tests;
