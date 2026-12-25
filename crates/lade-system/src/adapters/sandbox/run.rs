use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::{SandboxCommand, find_program};
use crate::support::process::wait_until;

const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// How often a run checks whether it was asked to stop.
const STOP_POLL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutcome {
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub timed_out: bool,
    pub output_tail: Vec<u8>,
    pub total_bytes: u64,
    pub truncated: bool,
    pub elapsed: Duration,
}

struct Tail {
    bytes: VecDeque<u8>,
    total: u64,
    cap: usize,
}

impl Tail {
    fn push(&mut self, chunk: &[u8]) {
        self.total += chunk.len() as u64;
        let chunk = &chunk[chunk.len().saturating_sub(self.cap)..];
        self.bytes.extend(chunk);
        let excess = self.bytes.len().saturating_sub(self.cap);
        self.bytes.drain(..excess);
    }
}

/// Runs `cmd` with its output merged and bounded to the last `max_output` bytes, killing
/// its process group after `timeout`.
///
/// # Errors
///
/// Fails as [`run_bounded_with`] does.
pub fn run_bounded(
    cmd: impl Into<SandboxCommand>,
    timeout: Duration,
    max_output: usize,
) -> io::Result<RunOutcome> {
    run_bounded_with(
        cmd,
        timeout,
        max_output,
        &AtomicBool::new(false),
        |_| Ok(()),
    )
}

/// [`run_bounded`], calling `place` with the child's process-group id before its gate
/// opens, so the caller can place it in a cgroup first, and killing its process group as soon as
/// `stop` is set.
///
/// # Errors
///
/// Returns the operating system's error when the output pipe cannot be created, the command cannot
/// be spawned or waited on, or `place` or opening the gate fails (the child is killed then).
pub fn run_bounded_with(
    cmd: impl Into<SandboxCommand>,
    timeout: Duration,
    max_output: usize,
    stop: &AtomicBool,
    place: impl FnOnce(u32) -> io::Result<()>,
) -> io::Result<RunOutcome> {
    let mut cmd = cmd.into();
    let (mut reader, writer) = io::pipe()?;
    let writer_err = writer.try_clone()?;
    cmd.command_mut()
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(writer_err)
        .process_group(0);
    let start = Instant::now();
    let (mut child, mut gate) = cmd.spawn()?;
    let pgid = child.id();
    if let Err(e) = place(pgid).and_then(|()| gate.open()) {
        kill_group(pgid);
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    let tail = Arc::new(Mutex::new(Tail {
        bytes: VecDeque::new(),
        total: 0,
        cap: max_output,
    }));
    let (done_tx, done_rx) = mpsc::channel();
    let sink = Arc::clone(&tail);
    thread::spawn(move || {
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done_tx.send(());
    });
    let deadline = start + timeout;
    let mut timed_out = false;
    let status = loop {
        let slice = deadline.min(Instant::now() + STOP_POLL);
        if let Some(status) = wait_until(&mut child, slice)? {
            break status;
        }
        timed_out = slice == deadline;
        if timed_out || stop.load(Ordering::Relaxed) {
            kill_group(pgid);
            let _ = child.kill();
            break child.wait()?;
        }
    };
    let elapsed = start.elapsed();
    if done_rx.recv_timeout(DRAIN_GRACE).is_err() {
        kill_group(pgid);
        let _ = done_rx.recv_timeout(DRAIN_GRACE);
    }
    let tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(RunOutcome {
        exit_code: status.code(),
        signal: status.signal(),
        timed_out,
        output_tail: tail.bytes.iter().copied().collect(),
        total_bytes: tail.total,
        truncated: tail.total > max_output as u64,
        elapsed,
    })
}

fn kill_group(pgid: u32) {
    if let Some(kill) = find_program("kill") {
        let _ = Command::new(kill)
            .env_clear()
            .args(["-s", "KILL", "--", &format!("-{pgid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn the_tail_keeps_the_last_bytes_and_counts_them_all() {
        let mut tail = Tail {
            bytes: VecDeque::new(),
            total: 0,
            cap: 4,
        };
        tail.push(b"ab");
        tail.push(b"cdef");
        assert_eq!(tail.bytes.iter().copied().collect::<Vec<_>>(), b"cdef");
        tail.push(b"0123456789");
        assert_eq!(tail.bytes.iter().copied().collect::<Vec<_>>(), b"6789");
        assert_eq!(tail.total, 16);
    }

    #[test]
    fn output_is_merged_and_the_exit_status_reported() {
        let outcome = run_bounded(
            sh("printf out; printf err >&2; exit 7"),
            Duration::from_secs(10),
            1024,
        )
        .expect("run");
        assert_eq!(outcome.exit_code, Some(7));
        assert_eq!(outcome.signal, None);
        assert!(!outcome.timed_out && !outcome.truncated);
        assert_eq!(outcome.total_bytes, 6);
        let text = String::from_utf8(outcome.output_tail).expect("utf-8");
        assert!(text.contains("out") && text.contains("err"), "{text}");
    }

    #[test]
    fn long_output_keeps_only_its_tail() {
        let outcome = run_bounded(
            sh("i=0; while [ $i -lt 2000 ]; do printf 0123456789; i=$((i+1)); done; printf END"),
            Duration::from_secs(30),
            100,
        )
        .expect("run");
        assert_eq!(outcome.exit_code, Some(0));
        assert!(outcome.truncated);
        assert_eq!(outcome.total_bytes, 20_003);
        assert_eq!(outcome.output_tail.len(), 100);
        assert!(outcome.output_tail.ends_with(b"789END"));
    }

    #[test]
    fn a_run_past_its_timeout_is_killed_with_its_process_group() {
        let start = Instant::now();
        let outcome = run_bounded(
            sh("sleep 30 & sleep 30; wait"),
            Duration::from_millis(200),
            1024,
        )
        .expect("run");
        assert!(outcome.timed_out);
        assert_eq!(outcome.signal, Some(9));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the background sleep was killed too"
        );
    }

    #[test]
    fn a_failed_placement_kills_the_child_and_reports_the_error() {
        let start = Instant::now();
        let error = run_bounded_with(
            sh("sleep 30"),
            Duration::from_secs(30),
            16,
            &AtomicBool::new(false),
            |pgid| {
                assert!(pgid > 0);
                Err(io::Error::other("no cgroup"))
            },
        )
        .expect_err("placement fails");
        assert_eq!(error.to_string(), "no cgroup");
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
