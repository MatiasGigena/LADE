//! Repositories inside a worktree: whether they hold work that a capture of the worktree does
//! not record and that removing the worktree would lose. What cannot be checked counts as work.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::command::GitCommand;
use super::{RepoPath, Repository, Result, WorkingCapture, Worktree};

/// The error is the path that holds the work.
type Checked<T> = std::result::Result<T, PathBuf>;

impl Repository {
    /// Checks that removing `worktree`, of which `capture` is a capture, loses nothing in the
    /// repositories inside it: their files equal their `HEAD`, and a remote-tracking ref reaches
    /// every commit and stash unless the Git directory is among the modules of the main
    /// repository, which stay. A bare repository counts unless `capture` records its files.
    ///
    /// # Errors
    ///
    /// Returns the path of the first repository that holds work or cannot be checked.
    pub fn check_nested_saved(
        &self,
        worktree: &Worktree,
        capture: &WorkingCapture,
        scratch_dir: &Path,
    ) -> Checked<()> {
        for dir in submodule_dirs(worktree, capture) {
            check_no_stray_files(&dir)?;
        }
        let kept = self.common_dir().join("modules");
        let mut git_dirs = BTreeSet::new();
        add_modules(&worktree.admin_dir().join("modules"), &mut git_dirs)?;
        for path in directories(worktree.path(), is_work_tree)? {
            if path == worktree.path() {
                continue;
            }
            let git_dir = self.check_committed(worktree, &path, scratch_dir)?;
            if !git_dir.starts_with(&kept) {
                add_modules(&git_dir.join("modules"), &mut git_dirs)?;
                git_dirs.insert(git_dir);
            }
        }
        for path in directories(worktree.path(), is_git_dir)? {
            let recorded = path
                .strip_prefix(worktree.path())
                .ok()
                .and_then(|dir| RepoPath::new(dir.join("HEAD").as_os_str().as_bytes()).ok())
                .is_some_and(|head| matches!(self.tree_entry(&capture.tree, &head), Ok(Some(_))));
            if !recorded {
                git_dirs.insert(path);
            }
        }
        check_pushed(git_dirs)
    }

    /// Checks that the record of the linked worktree at `path`, whose directory is gone, holds no
    /// submodule with commits that no remote-tracking ref reaches.
    ///
    /// # Errors
    ///
    /// Returns the Git directory of the first submodule that has such commits or cannot be
    /// checked.
    pub fn check_missing_worktree_saved(&self, path: &Path) -> Checked<()> {
        let mut git_dirs = BTreeSet::new();
        let parent = path.parent().and_then(|dir| dir.canonicalize().ok());
        let path = match (parent, path.file_name()) {
            (Some(parent), Some(name)) => parent.join(name),
            _ => path.to_path_buf(),
        };
        if let Some(admin_dir) = self.linked_admin_dir(&path) {
            add_modules(&admin_dir.join("modules"), &mut git_dirs)?;
        }
        check_pushed(git_dirs)
    }

    /// Checks that the submodules in `capture`, a capture of `worktree`, have no files that
    /// differ from their `HEAD`: the capture does not show those.
    ///
    /// # Errors
    ///
    /// Returns the path of the first repository that has such files or cannot be checked.
    pub fn check_submodules_committed(
        &self,
        worktree: &Worktree,
        capture: &WorkingCapture,
        scratch_dir: &Path,
    ) -> Checked<()> {
        for dir in submodule_dirs(worktree, capture) {
            check_no_stray_files(&dir)?;
            for path in directories(&dir, is_work_tree)? {
                self.check_committed(worktree, &path, scratch_dir)?;
            }
        }
        Ok(())
    }

    /// Checks that the files of the repository at `path` equal its `HEAD`, and returns its Git
    /// directory.
    fn check_committed(
        &self,
        worktree: &Worktree,
        path: &Path,
        scratch_dir: &Path,
    ) -> Checked<PathBuf> {
        let check = || -> Result<Option<PathBuf>> {
            let nested = Self::open(path)?.with_excludes_file(self.excludes_file.clone());
            // The capture writes objects, so a `.git` file must not lead it to another repository.
            let known = [
                worktree.path(),
                worktree.admin_dir(),
                &self.common_dir().join("modules"),
            ];
            if nested.common_dir != nested.git_dir
                || !known.iter().any(|dir| nested.git_dir.starts_with(dir))
            {
                return Ok(None);
            }
            let files = Worktree {
                path: nested.work_tree.clone(),
                admin_dir: nested.git_dir.clone(),
            };
            let capture = nested.capture_working_tree(&files, scratch_dir)?;
            let head = nested
                .git("rev-parse")
                .read_only()
                .args(["rev-parse", "--verify", "--quiet", "HEAD^{tree}"])
                .run()?;
            let committed = capture.tree == nested.parse_id("rev-parse", &head)?
                && submodule_dirs(&files, &capture).all(|dir| check_no_stray_files(&dir).is_ok());
            Ok(committed.then_some(nested.git_dir))
        };
        check().ok().flatten().ok_or_else(|| path.to_path_buf())
    }
}

/// The directories at the submodule entries of `capture`, checked out or not.
fn submodule_dirs(worktree: &Worktree, capture: &WorkingCapture) -> impl Iterator<Item = PathBuf> {
    capture
        .gitlinks
        .iter()
        .map(|link| worktree.path().join(link.as_os_str()))
        .filter(|dir| dir.is_dir() && dir.canonicalize().is_ok_and(|real| real == *dir))
}

/// Git does not list files in the directory of a submodule that is not checked out.
fn check_no_stray_files(submodule: &Path) -> Checked<()> {
    let empty = || fs::read_dir(submodule).is_ok_and(|mut entries| entries.next().is_none());
    if submodule.join(".git").exists() || empty() {
        Ok(())
    } else {
        Err(submodule.to_path_buf())
    }
}

fn is_work_tree(dir: &Path) -> bool {
    dir.join(".git").symlink_metadata().is_ok()
}

fn is_git_dir(dir: &Path) -> bool {
    dir.join("HEAD").exists() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// The directories at and below `root` that `matches` accepts, those Git ignores included and
/// `.git` directories left out.
fn directories(root: &Path, matches: fn(&Path) -> bool) -> Checked<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(|_| dir.clone())? {
            let entry = entry.map_err(|_| dir.clone())?;
            if entry.file_name() != ".git" && entry.file_type().map_err(|_| dir.clone())?.is_dir() {
                pending.push(entry.path());
            }
        }
        if matches(&dir) {
            found.push(dir);
        }
    }
    Ok(found)
}

/// Adds the Git directories below `modules`, whose submodules may no longer be checked out.
fn add_modules(modules: &Path, git_dirs: &mut BTreeSet<PathBuf>) -> Checked<()> {
    let unreadable = |_| modules.to_path_buf();
    let entries = match fs::read_dir(modules) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries.map_err(unreadable)?,
    };
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        if !entry.file_type().map_err(unreadable)?.is_dir() {
            continue;
        }
        let dir = entry.path();
        if dir.join("HEAD").exists() {
            add_modules(&dir.join("modules"), git_dirs)?;
            git_dirs.insert(dir);
        } else {
            add_modules(&dir, git_dirs)?;
        }
    }
    Ok(())
}

fn check_pushed(git_dirs: BTreeSet<PathBuf>) -> Checked<()> {
    match git_dirs.into_iter().find(|dir| !is_pushed(dir)) {
        Some(git_dir) => Err(git_dir),
        None => Ok(()),
    }
}

/// Whether a remote-tracking ref reaches every commit that a ref, `HEAD` or a reflog of the
/// repository at `git_dir` names.
fn is_pushed(git_dir: &Path) -> bool {
    if git_dir.join("commondir").exists() || git_dir.join("worktrees").exists() {
        return false;
    }
    GitCommand::new("rev-list")
        .git_dir(git_dir)
        .read_only()
        .args(["rev-list", "--max-count=1", "--all", "--reflog"])
        .args(["--not", "--remotes"])
        .run()
        .is_ok_and(|unpushed| unpushed.is_empty())
}
