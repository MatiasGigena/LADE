//! A spawnable sandbox command, the pipes its program inherits, and its start gate.

use std::io::{self, PipeReader, PipeWriter, Write};
use std::process::{Child, Command};
use std::sync::{Mutex, PoisonError};

static SPAWN: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub struct SandboxCommand {
    pub(super) command: Command,
    pub(super) inherit: Vec<PipeReader>,
    pub(super) gate: Option<PipeWriter>,
}

impl From<Command> for SandboxCommand {
    fn from(command: Command) -> Self {
        Self {
            command,
            inherit: Vec::new(),
            gate: None,
        }
    }
}

impl SandboxCommand {
    pub fn command_mut(&mut self) -> &mut Command {
        &mut self.command
    }

    /// Spawns the sandbox; its program waits until the returned gate is opened.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when the descriptors cannot be passed on or the process
    /// cannot be spawned.
    pub fn spawn(self) -> io::Result<(Child, Gate)> {
        let Self {
            mut command,
            inherit,
            gate,
        } = self;
        let _serial = SPAWN.lock().unwrap_or_else(PoisonError::into_inner);
        for fd in &inherit {
            rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::empty())?;
        }
        let spawned = command.spawn();
        for fd in &inherit {
            let _ = rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC);
        }
        spawned.map(|child| (child, Gate(gate)))
    }
}

#[derive(Debug)]
pub struct Gate(Option<PipeWriter>);

impl Gate {
    /// Lets the sandboxed program start. Opening a gate twice does nothing.
    ///
    /// # Errors
    ///
    /// Returns the error from writing to the gate pipe, for example when the sandbox already exited.
    pub fn open(&mut self) -> io::Result<()> {
        match self.0.take() {
            Some(mut writer) => writer.write_all(b"go\n"),
            None => Ok(()),
        }
    }
}
