use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lade_core::domain::ids::{GitAlgorithm, GitId};
use lade_core::domain::review::VerificationEnd;
use lade_protocol::client::ErrorCode;

use super::pool::Pool;
use super::verify::{resolve_program, tail_text};
use super::*;
use crate::adapters::artifacts::ArtifactStore;
use crate::adapters::git::{ChangeStatus, ChangedFile, RepoPath, Repository};
use crate::adapters::sandbox::{SandboxTools, sandbox_available};
use crate::adapters_support::{TempDir, commit_all, git as run_git, init_repo};
use crate::support::fs::ensure_private_dir;

fn repo(root: &TempDir) -> (PathBuf, Repository) {
    let path = init_repo(root.path(), "sha1");
    let repo = open_repository(&path).expect("open");
    (path, repo)
}

fn head(repo: &Repository) -> GitId {
    target_commit(repo, "main").expect("main")
}

fn tree_of(path: &Path, rev: &str) -> GitId {
    GitId::new(
        GitAlgorithm::Sha1,
        run_git(path, &["rev-parse", &format!("{rev}^{{tree}}")]).trim(),
    )
    .expect("tree")
}

fn changed(path: &[u8], added: u64, removed: u64) -> ChangedFile {
    ChangedFile {
        path: RepoPath::new(path.to_vec()).expect("path"),
        old_path: None,
        status: ChangeStatus::Modified,
        old_mode: 0o100_644,
        new_mode: 0o100_755,
        old_id: None,
        new_id: None,
        added,
        removed,
        binary: false,
    }
}

#[test]
fn a_pool_runs_every_task_submitted_before_shutdown() {
    let pool = Pool::new(3).expect("pool");
    let ran = Arc::new(AtomicUsize::new(0));
    for _ in 0..50 {
        let ran = Arc::clone(&ran);
        pool.submit(move || {
            std::thread::sleep(Duration::from_millis(1));
            ran.fetch_add(1, Ordering::SeqCst);
        });
    }
    pool.shutdown();
    assert_eq!(ran.load(Ordering::SeqCst), 50);
}

#[test]
fn verification_runs_have_their_own_pool_and_absent_pools_drop_work() {
    let (tx, rx) = mpsc::channel();
    let mut pools = Pools {
        general: None,
        verify: Some(Pool::new(1).expect("pool")),
        reaper: None,
        stop_checks: Arc::default(),
    };
    let general = tx.clone();
    pools.submit(
        false,
        Box::new(move || general.send("general").expect("send")),
    );
    pools.submit(true, Box::new(move || tx.send("verify").expect("send")));
    pools.shutdown();
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["verify"]);
    assert!(pools.verify.is_none(), "shutdown takes the pools");
}

#[test]
fn shutdown_kills_the_running_check_and_starts_no_queued_one() {
    let Some(tools) = SandboxTools::locate()
        .ok()
        .filter(|tools| sandbox_available(tools).is_ok())
    else {
        eprintln!("skipped: the verification sandbox is unavailable");
        return;
    };
    let root = TempDir::new("jobs-stop");
    let (path, repo) = repo(&root);
    let state = root.path().join("state");
    ensure_private_dir(&state).expect("state");
    let artifacts =
        Arc::new(ArtifactStore::open(&state.join("artifacts"), &state).expect("artifacts"));
    let mut pools = Pools {
        verify: Some(Pool::new(1).expect("pool")),
        ..Pools::default()
    };
    let (tx, rx) = mpsc::channel();
    for name in ["running", "queued"] {
        let input = VerifyInput {
            repo: repo.clone(),
            artifacts: Arc::clone(&artifacts),
            tools: Some(tools.clone()),
            copy_dir: root.path().join(name),
            branch: format!("lade/verify/{name}"),
            tree: tree_of(&path, "HEAD"),
            base_target: head(&repo),
            argv: vec!["sleep".into(), "60".into()],
            objective: "objective".into(),
            marker: "LADE_JOBS_STOP".into(),
            cgroups: None,
            stop: Arc::clone(&pools.stop_checks),
        };
        let tx = tx.clone();
        pools.submit(
            true,
            Box::new(move || tx.send(verify(&input).end).expect("send")),
        );
    }
    let started = Instant::now();
    while !root.path().join("running").exists() {
        assert!(started.elapsed() < Duration::from_secs(20), "never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    pools.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "shutdown waited for a check"
    );
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [VerificationEnd::Interrupted, VerificationEnd::Interrupted]
    );
}

#[test]
fn change_counts_sum_the_files_and_saturate_the_file_count() {
    let files = [changed(b"a", 3, 1), changed(b"b", 4, 0)];
    let total = counts(&files);
    assert_eq!((total.files, total.added, total.removed), (2, 7, 1));
    assert_eq!(counts(&[]).files, 0);
}

#[test]
fn the_manifest_names_the_target_tree_and_every_file_exactly() {
    let target = GitId::new(GitAlgorithm::Sha1, &"a".repeat(40)).expect("target");
    let tree = GitId::new(GitAlgorithm::Sha1, &"b".repeat(40)).expect("tree");
    let mut renamed = changed(b"new \xff", 1, 2);
    renamed.old_path = Some(RepoPath::new(b"old".to_vec()).expect("old"));
    renamed.status = ChangeStatus::Renamed { similarity: 90 };
    renamed.new_id = Some(GitId::new(GitAlgorithm::Sha1, &"c".repeat(40)).expect("id"));
    let files = [changed(b"plain.rs", 5, 0), renamed];
    let manifest =
        String::from_utf8(super::candidate::manifest(&target, &tree, &files)).expect("ascii");
    let lines: Vec<&str> = manifest.lines().collect();
    assert_eq!(lines[0], "lade-manifest 1");
    assert_eq!(lines[1], format!("target {}", "a".repeat(40)));
    assert_eq!(lines[2], format!("tree {}", "b".repeat(40)));
    assert_eq!(lines.len(), 5);
    let fields: Vec<&str> = lines[4].split('\t').collect();
    assert_eq!(fields[1..3], ["100644", "100755"]);
    assert_eq!(fields[3], "-", "a missing id is a dash");
    assert_eq!(fields[4], "c".repeat(40));
    assert_eq!(fields[5..7], ["1", "2"]);
    assert_ne!(fields[7], "-", "the old path of a rename is listed");
    assert!(
        fields[8].bytes().all(|b| b.is_ascii_graphic()),
        "paths are encoded, never raw bytes"
    );
}

#[test]
fn whole_reads_return_regular_files_and_refuse_directories() {
    let root = TempDir::new("jobs-read");
    let (path, repo) = repo(&root);
    fs::create_dir(path.join("dir")).expect("dir");
    fs::write(path.join("dir/file"), "content\n").expect("file");
    commit_all(&path, "dir");
    let tree = tree_of(&path, "HEAD");
    let read = |name: &str| {
        read_whole(
            &repo,
            &tree,
            &RepoPath::new(name.as_bytes().to_vec()).expect("path"),
        )
    };
    assert_eq!(read("dir/file").expect("read"), Some(b"content\n".to_vec()));
    assert_eq!(read("missing").expect("read"), None);
    assert_eq!(
        read("dir").expect_err("a tree").code,
        ErrorCode::UnsupportedContent
    );
    let bytes = read_file_bytes(
        &repo,
        &tree,
        &RepoPath::new(b"dir/file".to_vec()).expect("path"),
    )
    .expect("read")
    .expect("present");
    assert!(matches!(bytes, FileBytes::Whole(ref b) if b == b"content\n"));
    assert_eq!(
        target_commit(&repo, "no-such-branch")
            .expect_err("unknown")
            .code,
        ErrorCode::NotFound
    );
}

#[test]
fn verification_tails_keep_the_last_characters_of_lossy_output() {
    assert_eq!(tail_text(b"short"), "short");
    assert_eq!(tail_text(b"a\xffb"), "a\u{fffd}b");
    let long = "x".repeat(5000) + "end";
    let tail = tail_text(long.as_bytes());
    assert_eq!(tail.chars().count(), 4096);
    assert!(tail.ends_with("xend"));
}

#[test]
fn verification_programs_resolve_to_absolute_paths_only() {
    assert_eq!(
        resolve_program("/opt/tool"),
        Some(PathBuf::from("/opt/tool"))
    );
    assert_eq!(
        resolve_program("./tool"),
        None,
        "relative paths are refused"
    );
    assert_eq!(resolve_program("bin/tool"), None);
    let sh = resolve_program("sh").expect("sh is installed");
    assert!(
        sh == Path::new("/usr/bin/sh") || sh == Path::new("/bin/sh"),
        "{sh:?}"
    );
    assert_eq!(resolve_program("lade-no-such-program"), None);
}

#[test]
fn disk_usage_counts_nested_files_and_skips_missing_roots() {
    let root = TempDir::new("jobs-usage");
    let nested = root.path().join("a/b");
    fs::create_dir_all(&nested).expect("dirs");
    let empty = disk_usage(&[root.path().to_path_buf()]);
    fs::write(nested.join("big"), vec![1u8; 256 << 10]).expect("file");
    let used = disk_usage(&[root.path().to_path_buf(), root.path().join("missing")]);
    assert!(used >= empty + (256 << 10), "{used} vs {empty}");
    assert_eq!(disk_usage(&[root.path().join("missing")]), 0);
}

fn worktree(path: &Path, branch: &str) -> PathBuf {
    let worktree = path.with_file_name(format!("wt-{branch}"));
    run_git(
        path,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            worktree.to_str().expect("utf-8"),
            "main",
        ],
    );
    worktree
}

#[test]
fn a_change_set_is_empty_until_the_worktree_differs_from_the_target() {
    let root = TempDir::new("jobs-empty");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let start = head(&repo);
    assert!(change_set_empty(&repo, None, &scratch, "main", &start).expect("no worktree"));
    let wt = worktree(&path, "lade/empty");
    assert!(change_set_empty(&repo, Some(&wt), &scratch, "main", &start).expect("clean"));
    fs::write(wt.join("new.txt"), "new\n").expect("write");
    assert!(!change_set_empty(&repo, Some(&wt), &scratch, "main", &start).expect("changed"));
}

#[test]
fn cleanup_keeps_unsaved_work_unless_forced_then_removes_worktree_and_branch() {
    let root = TempDir::new("jobs-cleanup");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/cleanup");
    fs::write(wt.join("unsaved.txt"), "work\n").expect("write");
    let kept =
        cleanup(&repo, Some(&wt), Some("lade/cleanup"), &scratch, false).expect_err("unsaved work");
    assert_eq!(kept.code, ErrorCode::Conflict);
    assert!(wt.exists());
    cleanup(&repo, Some(&wt), Some("lade/cleanup"), &scratch, true).expect("forced");
    assert!(!wt.exists());
    assert!(
        repo.resolve_ref("refs/heads/lade/cleanup")
            .expect("resolve")
            .is_none()
    );

    let clean = worktree(&path, "lade/clean");
    cleanup(&repo, Some(&clean), Some("lade/clean"), &scratch, false)
        .expect("a worktree matching its branch needs no confirmation");
    assert!(!clean.exists());
    let deleted = worktree(&path, "lade/deleted");
    let users = worktree(&path, "users");
    for dir in [&deleted, &users] {
        fs::remove_dir_all(dir).expect("delete by hand");
    }
    cleanup(&repo, Some(&deleted), Some("lade/deleted"), &scratch, false).expect("already gone");
    let listed = run_git(&path, &["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("deleted"), "{listed}");
    assert!(listed.contains("users"), "only its own record: {listed}");
    let stray = root.path().join("not-a-worktree");
    fs::create_dir(&stray).expect("stray");
    cleanup(&repo, Some(&stray), None, &scratch, false).expect("a stray directory is removed");
    assert!(!stray.exists());
}

#[test]
fn cleanup_keeps_the_files_of_a_worktree_git_no_longer_knows_unless_forced() {
    let root = TempDir::new("jobs-cleanup-lost");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/lost");
    fs::write(wt.join("unsaved.txt"), "work\n").expect("write");
    fs::remove_dir_all(path.join(".git/worktrees")).expect("lose the record");
    let kept = cleanup(&repo, Some(&wt), Some("lade/lost"), &scratch, false)
        .expect_err("its files may be unsaved work");
    assert_eq!(kept.code, ErrorCode::Conflict);
    assert!(wt.join("unsaved.txt").exists());
    cleanup(&repo, Some(&wt), Some("lade/lost"), &scratch, true).expect("forced");
    assert!(!wt.exists());
    cleanup(&repo, Some(&wt), Some("lade/lost"), &scratch, false).expect("already gone");
}

#[test]
fn a_nested_repository_no_capture_records_blocks_completion_and_unconfirmed_cleanup() {
    let root = TempDir::new("jobs-nested");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/nested");
    let nested = wt.join("nested");
    fs::create_dir(&nested).expect("nested");
    run_git(&nested, &["init", "-q"]);
    fs::write(nested.join("notes.txt"), "work\n").expect("write");

    let refused = change_set_empty(&repo, Some(&wt), &scratch, "main", &head(&repo))
        .expect_err("the nested repository is not in the change set");
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.detail.contains("nested"), "{}", refused.detail);

    let kept = cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false)
        .expect_err("the nested repository is unsaved work");
    assert_eq!(kept.code, ErrorCode::Conflict);
    assert!(nested.join("notes.txt").exists());
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, true).expect("forced");
    assert!(!wt.exists());
}

/// A repository whose target tracks the submodule `lib`, and the Objective worktree
/// `lade/nested` with `lib` checked out, as `git submodule update` leaves it.
fn submodule_worktree(root: &TempDir) -> (Repository, PathBuf, PathBuf) {
    let (path, repo) = repo(root);
    let upstream = init_repo(&root.path().join("scratch"), "sha1");
    let file = ["-c", "protocol.file.allow=always", "submodule", "--quiet"];
    let upstream = upstream.to_str().expect("utf-8");
    run_git(&path, &[&file[..], &["add", upstream, "lib"]].concat());
    commit_all(&path, "submodule");
    let wt = worktree(&path, "lade/nested");
    run_git(&wt, &[&file[..], &["update", "--init"]].concat());
    let lib = wt.join("lib");
    run_git(&lib, &["config", "user.name", "Test"]);
    run_git(&lib, &["config", "user.email", "test@example.invalid"]);
    (repo, wt, lib)
}

#[test]
fn a_submodule_whose_commits_are_on_its_remote_needs_no_confirmation() {
    let root = TempDir::new("jobs-submodule-clean");
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let (repo, wt, _) = submodule_worktree(&root);
    assert!(change_set_empty(&repo, Some(&wt), &scratch, "main", &head(&repo)).expect("clean"));
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false).expect("nothing to lose");
    assert!(!wt.exists());
}

#[test]
fn cleanup_keeps_a_submodule_with_work_of_its_own_unless_forced() {
    type Work = fn(&Path);
    let cases: [(&str, bool, Work); 7] = [
        ("modified", false, |lib| {
            fs::write(lib.join("README"), "changed\n").expect("write");
        }),
        ("hidden", false, |lib| {
            fs::write(lib.join("README"), "changed\n").expect("write");
            run_git(lib, &["update-index", "--assume-unchanged", "README"]);
        }),
        ("untracked", false, |lib| {
            fs::write(lib.join("new.txt"), "new\n").expect("write");
        }),
        ("stash", true, |lib| {
            fs::write(lib.join("README"), "changed\n").expect("write");
            run_git(lib, &["stash", "-q"]);
        }),
        ("branch", true, |lib| {
            run_git(lib, &["checkout", "-q", "-b", "topic"]);
            fs::write(lib.join("new.txt"), "new\n").expect("write");
            commit_all(lib, "topic");
            run_git(lib, &["checkout", "-q", "main"]);
        }),
        ("no longer checked out", true, |lib| {
            fs::write(lib.join("README"), "changed\n").expect("write");
            run_git(lib, &["stash", "-q"]);
            fs::remove_dir_all(lib).expect("remove");
            fs::create_dir(lib).expect("empty");
        }),
        ("files without a repository", false, |lib| {
            fs::remove_file(lib.join(".git")).expect("remove");
        }),
    ];
    for (name, completes, work) in cases {
        let root = TempDir::new("jobs-submodule");
        let scratch = root.path().join("scratch");
        fs::create_dir(&scratch).expect("scratch");
        let (repo, wt, lib) = submodule_worktree(&root);
        work(&lib);
        let complete = change_set_empty(&repo, Some(&wt), &scratch, "main", &head(&repo));
        match complete {
            Ok(empty) => assert!(empty && completes, "{name}"),
            Err(refused) => {
                assert!(!completes, "{name}: {refused:?}");
                assert_eq!(refused.code, ErrorCode::Conflict, "{name}");
                assert!(refused.detail.ends_with(": lib"), "{}", refused.detail);
            }
        }
        let kept = cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false)
            .expect_err("work of the submodule");
        assert_eq!(kept.code, ErrorCode::Conflict, "{name}");
        assert!(kept.detail.contains("nested repository"), "{}", kept.detail);
        assert!(wt.exists(), "{name}");
        cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, true).expect("forced");
        assert!(!wt.exists(), "{name}");
    }
}

#[test]
fn cleanup_keeps_a_committed_nested_repository_until_its_commits_are_on_a_remote() {
    let root = TempDir::new("jobs-nested-commits");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/nested");
    fs::write(wt.join(".gitignore"), "/deps/\n").expect("write");
    fs::create_dir(wt.join("deps")).expect("deps");
    let ignored = init_repo(&wt.join("deps"), "sha1");
    let recorded = init_repo(&wt, "sha1");
    commit_all(&wt, "the branch records only the commit of one of them");
    for (nested, name) in [(&recorded, "recorded"), (&ignored, "ignored")] {
        let kept = cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false)
            .expect_err("the commits exist nowhere else");
        assert_eq!(kept.code, ErrorCode::Conflict);
        assert!(nested.join("README").exists());
        let remote = root.path().join(name);
        run_git(
            &path,
            &["init", "-q", "--bare", remote.to_str().expect("utf-8")],
        );
        run_git(
            nested,
            &["remote", "add", "origin", remote.to_str().expect("utf-8")],
        );
        run_git(nested, &["push", "-q", "origin", "main"]);
    }
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false).expect("all pushed");
    assert!(!wt.exists());
}

#[test]
fn cleanup_keeps_a_bare_repository_that_the_capture_does_not_record() {
    let root = TempDir::new("jobs-nested-bare");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/nested");
    let nested = init_repo(&wt, "sha1");
    run_git(&wt, &["init", "-q", "--bare", "remote"]);
    run_git(&nested, &["remote", "add", "origin", "../remote"]);
    run_git(&nested, &["push", "-q", "origin", "main"]);
    fs::write(wt.join(".gitignore"), "/remote/\n").expect("write");
    commit_all(&wt, "ignore the remote");
    let kept = cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false)
        .expect_err("the only remote goes too");
    assert!(kept.detail.ends_with(": remote"), "{}", kept.detail);

    fs::remove_file(wt.join(".gitignore")).expect("remove");
    commit_all(&wt, "record the files of the remote");
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false).expect("the branch has them");
    assert!(!wt.exists());
}

#[test]
fn cleanup_keeps_the_submodule_commits_of_a_worktree_deleted_by_hand_unless_forced() {
    let root = TempDir::new("jobs-submodule-deleted");
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let (repo, wt, lib) = submodule_worktree(&root);
    let git_dir = repo.common_dir().join("worktrees/nested/modules/lib");
    fs::write(lib.join("new.txt"), "new\n").expect("write");
    commit_all(&lib, "unpushed");
    fs::remove_dir_all(&wt).expect("delete by hand");
    let kept = cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false)
        .expect_err("the commit is only in the record of the worktree");
    assert_eq!(kept.code, ErrorCode::Conflict);
    assert!(git_dir.exists());
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, true).expect("forced");
    assert!(!git_dir.exists());
}

#[test]
fn cleanup_checks_only_the_files_of_a_submodule_kept_by_the_main_repository() {
    let root = TempDir::new("jobs-nested-kept");
    let (path, repo) = repo(&root);
    let scratch = root.path().join("scratch");
    fs::create_dir(&scratch).expect("scratch");
    let wt = worktree(&path, "lade/nested");
    let lib = init_repo(&wt, "sha1");
    let modules = path.join(".git/modules");
    fs::create_dir(&modules).expect("modules");
    let kept = modules.join("lib");
    run_git(
        &lib,
        &[
            "init",
            "-q",
            "--separate-git-dir",
            kept.to_str().expect("utf-8"),
        ],
    );
    commit_all(&wt, "submodule");
    fs::write(lib.join("new.txt"), "new\n").expect("write");
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false).expect_err("a new file");
    fs::remove_file(lib.join("new.txt")).expect("remove");
    cleanup(&repo, Some(&wt), Some("lade/nested"), &scratch, false).expect("the commits stay");
    assert!(kept.join("HEAD").exists());

    let other = worktree(&path, "lade/other");
    fs::write(other.join(".gitignore"), "/link/\n").expect("write");
    commit_all(&other, "ignore the link");
    let elsewhere = init_repo(&scratch, "sha1");
    let link = other.join("link");
    fs::create_dir(&link).expect("link");
    let gitfile = format!("gitdir: {}/.git\n", elsewhere.display());
    fs::write(link.join(".git"), gitfile).expect("gitfile");
    fs::write(link.join("README"), "hello\n").expect("write");
    cleanup(&repo, Some(&other), Some("lade/other"), &scratch, false)
        .expect_err("a Git directory in an unknown place");
    fs::remove_dir_all(&link).expect("remove");
    cleanup(&repo, Some(&other), Some("lade/other"), &scratch, false).expect("nothing else");
}

#[test]
fn deleting_refs_skips_the_ones_already_gone() {
    let root = TempDir::new("jobs-refs");
    let (path, repo) = repo(&root);
    run_git(&path, &["update-ref", "refs/lade/keep/one", "main"]);
    delete_refs(
        &repo,
        &["refs/lade/keep/one".into(), "refs/lade/keep/missing".into()],
    )
    .expect("delete");
    assert!(
        repo.resolve_ref("refs/lade/keep/one")
            .expect("resolve")
            .is_none()
    );
    assert_eq!(
        repo.resolve_ref("refs/heads/main")
            .expect("main")
            .expect("main"),
        head(&repo)
    );
}
