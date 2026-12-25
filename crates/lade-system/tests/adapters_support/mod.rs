#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lade_system::adapters::sandbox::{SandboxTools, sandbox_available};

/// Reports a test skipped because a sandbox prerequisite (bubblewrap, prlimit, working user
/// namespaces, or a program the test runs: node, python3 or openssl) is missing. With
/// `LADE_REQUIRE_SANDBOX=1`, as CI sets it, the missing prerequisite fails the test instead of
/// skipping it.
pub fn skip_without_sandbox(why: impl std::fmt::Display) {
    assert!(
        std::env::var_os("LADE_REQUIRE_SANDBOX").is_none_or(|v| v != "1"),
        "LADE_REQUIRE_SANDBOX=1, but the sandbox prerequisites are missing: {why}"
    );
    eprintln!("skipping: sandbox prerequisites missing ({why})");
}

/// The sandbox tools when a sandbox starts here; otherwise reports the skipped test.
pub fn sandbox_tools() -> Option<SandboxTools> {
    match SandboxTools::locate().and_then(|tools| sandbox_available(&tools).map(|()| tools)) {
        Ok(tools) => Some(tools),
        Err(e) => {
            skip_without_sandbox(e);
            None
        }
    }
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "lade-test-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path.canonicalize().expect("canonical temp dir"))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `cmd` as a shell command line with every word quoted, for a supervisor shell to run.
pub fn shell_line(cmd: &Command) -> String {
    let quote = |arg: &OsStr| {
        format!(
            "'{}'",
            arg.to_str().expect("utf-8 argument").replace('\'', "'\\''")
        )
    };
    std::iter::once(quote(cmd.get_program()))
        .chain(cmd.get_args().map(quote))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn git_cmd(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("LC_ALL", "C")
        .current_dir(dir);
    cmd
}

pub fn git_os<S: AsRef<OsStr>>(dir: &Path, args: &[S]) -> Vec<u8> {
    let out = git_cmd(dir).args(args).output().expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git_os(dir, args))
        .expect("utf-8 git output")
        .trim_end()
        .to_owned()
}

pub fn status(dir: &Path) -> Vec<u8> {
    git_os(
        dir,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
        ],
    )
}

pub fn init_repo(root: &Path, format: &str) -> PathBuf {
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("mkdir repo");
    git(
        &repo,
        &[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--object-format={format}"),
        ],
    );
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    fs::write(repo.join("README"), "hello\n").expect("write README");
    commit_all(&repo, "initial");
    repo
}

pub fn commit_all(repo: &Path, message: &str) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "--no-verify", "-m", message]);
    git(repo, &["rev-parse", "HEAD"])
}

/// How many live processes run `sleep` with `marker` as their last argument.
pub fn sleepers(marker: &str) -> usize {
    let expected = format!("sleep\0{marker}\0").into_bytes();
    fs::read_dir("/proc")
        .expect("read /proc")
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let live = fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|s| s.rsplit(") ").next().is_some_and(|r| !r.starts_with('Z')));
            live && fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c == "sleep\n")
                && fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.ends_with(&expected))
        })
        .count()
}

/// Polls `condition` until it holds or `timeout` passes, and returns whether it held.
pub fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    condition()
}

pub fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

/// Writes `text` with `mode` to the credentials file in `tmp`.
pub fn private_file(tmp: &TempDir, text: &str, mode: u32) -> PathBuf {
    let path = tmp.path().join("credentials.env");
    fs::write(&path, text).expect("write credentials");
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("chmod credentials");
    path
}

/// The first file named `program` in a `PATH` directory.
pub fn on_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}
