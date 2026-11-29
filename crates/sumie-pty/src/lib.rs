#![deny(unsafe_code)]

//! Owns the shared Unix PTY, child processes, and reader threads for Linux and
//! macOS. Does not touch windows or render.

mod child;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod opener;
mod reader;
mod spawn;
mod wake;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::process::ExitStatus;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::Errno;
use rustix::process::Pid;
use rustix::termios::{Winsize, tcgetpgrp, tcsetwinsize};

use child::{Child, Cleanup, ExitWatch};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use opener::open_url;
pub use reader::OUTPUT_SLOTS;
use reader::Reader;
pub use spawn::{socket_pair, spawn};

pub const INPUT_LIMIT: usize = 1024 * 1024;
const MAX_CLOSE_GRACE: Duration = Duration::from_secs(5);

/// Child command. Login shells use the caller's `SHELL` and a login `argv[0]`.
#[derive(Clone, Copy, Debug)]
pub enum Command<'a> {
    LoginShell,
    Argv {
        program: &'a OsStr,
        args: &'a [OsString],
    },
}

/// Terminal dimensions in character cells and pixels.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u16,
    pub height_px: u16,
}

impl From<Size> for Winsize {
    fn from(size: Size) -> Self {
        Self {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: size.width_px,
            ws_ypixel: size.height_px,
        }
    }
}

/// All spawn inputs come from the requester, not the process environment.
#[derive(Clone, Copy)]
pub struct SpawnOptions<'a> {
    pub command: Command<'a>,
    /// Complete child environment, including any `TERM` and `COLORTERM` values.
    pub env: &'a BTreeMap<OsString, OsString>,
    pub size: Size,
    /// Initial child working directory; `None` inherits the caller's directory.
    pub cwd: Option<&'a Path>,
    /// Time between SIGHUP and SIGKILL. Must not exceed five seconds.
    pub close_grace: Duration,
}

impl<'a> SpawnOptions<'a> {
    #[must_use]
    pub const fn new(
        command: Command<'a>,
        env: &'a BTreeMap<OsString, OsString>,
        size: Size,
    ) -> Self {
        Self {
            command,
            env,
            size,
            cwd: None,
            close_grace: Duration::from_secs(3),
        }
    }

    fn command(self) -> Result<pty_process::blocking::Command, SpawnError> {
        use pty_process::blocking::Command as PtyCommand;

        let command = match self.command {
            Command::Argv { program, args } => PtyCommand::new(program).args(args),
            Command::LoginShell => {
                let shell = self.env.get(OsStr::new("SHELL")).ok_or(SpawnError::Shell)?;
                let name = Path::new(shell).file_name().ok_or(SpawnError::Shell)?;
                let mut arg0 = OsString::from("-");
                arg0.push(name);
                PtyCommand::new(shell).arg0(arg0)
            }
        };
        let command = if let Some(cwd) = self.cwd {
            command.current_dir(cwd)
        } else {
            command
        };
        Ok(command.env_clear().envs(self.env))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("login shell requires a valid SHELL in the supplied environment")]
    Shell,
    #[error("close grace period exceeds five seconds")]
    CloseGrace,
    #[error("could not allocate a PTY or exec the child: {0}")]
    Spawn(#[from] pty_process::Error),
    #[error("could not set up PTY I/O or child monitoring: {0}")]
    Io(#[from] io::Error),
}

/// A live PTY and its child. Drive readiness and close deadlines from one event loop.
/// Do not wait on the child elsewhere or enable automatic SIGCHLD reaping.
pub struct Pty {
    master: Option<OwnedFd>,
    pending: VecDeque<Vec<u8>>,
    pending_len: usize,
    written: usize,
    reader: Reader,
    child: Option<Child>,
    is_shell: bool,
    close_grace: Duration,
}

impl Pty {
    /// Spawn the child with the PTY slave as its controlling terminal and stdio.
    /// This may wait for exec; live-pane operations do not wait for the child.
    ///
    /// # Errors
    /// Returns an error for invalid options or failed PTY, spawn, or watcher setup.
    pub fn spawn(options: SpawnOptions<'_>) -> Result<Self, SpawnError> {
        if options.close_grace > MAX_CLOSE_GRACE {
            return Err(SpawnError::CloseGrace);
        }
        let command = options.command()?;
        let is_shell = match options.command {
            Command::LoginShell => true,
            Command::Argv { program, .. } => options
                .env
                .get(OsStr::new("SHELL"))
                .is_some_and(|shell| shell.as_os_str() == program),
        };
        let (master, slave) = {
            let _creating = spawn::creating();
            pty_process::blocking::open()?
        };
        let master: OwnedFd = master.into();
        setup_master(&master, options.size)?;
        let reader = Reader::start(master.try_clone()?)?;
        let mut pty = Self {
            master: Some(master),
            pending: VecDeque::new(),
            pending_len: 0,
            written: 0,
            reader,
            child: None,
            is_shell,
            close_grace: options.close_grace,
        };

        let spawned = {
            let _spawning = spawn::spawning();
            command.spawn(slave)?
        };
        let pid = Pid::from_child(&spawned);
        pty.child = match ExitWatch::attach(pid) {
            Ok(watch) => Some(Child::new(pid, watch)),
            Err(err) => {
                pty.reader.handoff(Cleanup::Unwatched(pid));
                return Err(SpawnError::Io(err.into()));
            }
        };
        Ok(pty)
    }

    /// The readable output wake descriptor. Unregister it on channel disconnection.
    #[must_use]
    pub fn output_fd(&self) -> BorrowedFd<'_> {
        self.reader.output_fd()
    }

    /// Reset the output wake before draining the channel, not after.
    ///
    /// # Errors
    /// Returns an error if reading the wake descriptor fails.
    pub fn clear_output_wake(&self) -> io::Result<()> {
        self.reader.clear_wake()
    }

    /// Take a chunk without waiting. `Disconnected` marks the end of output.
    ///
    /// # Errors
    /// Returns `Empty` if no chunk is available, or `Disconnected` at end of output.
    pub fn try_recv_output(&self) -> Result<Vec<u8>, TryRecvError> {
        self.reader.try_recv()
    }

    /// Enqueue a complete message without writing to or waiting for the PTY.
    ///
    /// # Errors
    /// Returns `WouldBlock` without accepting any bytes if the FIFO would exceed
    /// 1 MiB, or `BrokenPipe` after close.
    pub fn enqueue_input(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.reserve_input(bytes.len())?;
        if !bytes.is_empty() {
            if let Some(tail) = self.pending.back_mut()
                && (tail.is_empty()
                    || bytes.len() <= tail.capacity() - tail.len()
                    || tail.len() + bytes.len() <= 4096)
            {
                tail.extend_from_slice(bytes);
            } else {
                self.pending.push_back(bytes.to_vec());
            }
        }
        Ok(())
    }

    /// Upper bound for input storage after one more owned admission, including the
    /// consumed prefix of the first segment and spare capacity in borrowed segments.
    /// Allow two doublings of the descriptor table: one at admission, one for trailing
    /// VT replies. Borrowed-only runs coalesce up to 4096 bytes (at most 1024 slots).
    #[must_use]
    pub fn input_reservation(&self) -> usize {
        4 * INPUT_LIMIT + 4 * self.pending.capacity().max(1024) * size_of::<Vec<u8>>()
    }

    /// Move a complete request into the same FIFO without copying its payload.
    ///
    /// # Errors
    /// Returns the same admission errors as [`Self::enqueue_input`].
    pub fn enqueue_owned(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        self.reserve_input(bytes.len())?;
        if !bytes.is_empty() {
            if self.pending.front().is_some_and(Vec::is_empty) {
                self.pending.pop_front();
            }
            self.pending.push_back(bytes);
        }
        Ok(())
    }

    fn reserve_input(&mut self, len: usize) -> io::Result<()> {
        self.master()?;
        if len > INPUT_LIMIT - self.pending_len {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.pending_len += len;
        Ok(())
    }

    /// Watch this descriptor for write readiness only while input is queued.
    #[must_use]
    pub fn input_fd(&self) -> Option<BorrowedFd<'_>> {
        self.master
            .as_ref()
            .filter(|_| self.pending_len != 0)
            .map(AsFd::as_fd)
    }

    /// Attempt one nonblocking write, keeping the unwritten suffix in the FIFO.
    /// Returns `false` if the PTY is closed or its peer no longer accepts writes.
    ///
    /// # Errors
    /// Returns an error on other permanent write failures.
    pub fn flush_input(&mut self) -> io::Result<bool> {
        let Some(master) = &self.master else {
            return Ok(false);
        };
        let Some(front) = self.pending.front_mut().filter(|front| !front.is_empty()) else {
            return Ok(true);
        };
        match rustix::io::write(master, &front[self.written..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => {
                self.pending_len -= count;
                self.written += count;
                if self.written == front.len() {
                    self.written = 0;
                    if self.pending_len == 0 && front.capacity() <= 4096 {
                        front.clear();
                    } else {
                        self.pending.pop_front();
                    }
                    if self.pending_len == 0 && self.pending.capacity() > 1024 {
                        self.pending = VecDeque::new();
                    }
                }
            }
            Err(Errno::AGAIN | Errno::INTR) => (),
            Err(Errno::IO | Errno::PIPE) => return Ok(false),
            Err(err) => return Err(err.into()),
        }
        Ok(true)
    }

    /// Apply cell and pixel dimensions to the PTY.
    ///
    /// # Errors
    /// Returns an error if `TIOCSWINSZ` fails or the master is closed.
    pub fn resize(&self, size: Size) -> io::Result<()> {
        Ok(tcsetwinsize(self.master()?, size.into())?)
    }

    /// The child PID while it is still owned by this handle.
    #[must_use]
    pub fn child_pid(&self) -> Option<Pid> {
        self.child.as_ref().map(Child::pid)
    }

    /// Whether a live child started as a non-shell or its shell group may not own the foreground.
    #[must_use]
    pub fn has_foreground_job(&self) -> bool {
        self.child_pid().is_some_and(|child| {
            // The PTY child calls setsid before exec, so its original group ID is its PID.
            !self.is_shell
                || self
                    .master
                    .as_ref()
                    .and_then(|master| tcgetpgrp(master).ok())
                    .is_none_or(|group| group != child)
        })
    }

    /// The readable pidfd on Linux or kqueue on macOS, until the child is reaped.
    #[must_use]
    pub fn exit_fd(&self) -> Option<BorrowedFd<'_>> {
        self.child.as_ref().map(Child::fd)
    }

    /// The event loop should call `service_child()` at this deadline, if present.
    #[must_use]
    pub fn close_deadline(&self) -> Option<Instant> {
        self.child.as_ref().and_then(Child::deadline)
    }

    /// On exit readiness or timer expiry, reap the child or escalate a pending close.
    /// A completed reap removes `exit_fd()`. An externally reaped child has no status.
    ///
    /// # Errors
    /// Returns an error if the wait, the exit event, or the signal fails.
    pub fn service_child(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(child) = &mut self.child else {
            return Ok(None);
        };
        let status = match child.service() {
            Ok(None) => return Ok(None),
            Ok(status) => status,
            Err(Errno::CHILD) => None,
            Err(err) => return Err(err.into()),
        };
        self.child = None;
        self.reader.release_cleanup();
        Ok(status)
    }

    /// Send SIGHUP, stop I/O, and schedule escalation. Does not wait or join.
    /// Retain the handle to receive the exit status, or drop it to detach cleanup.
    ///
    /// # Errors
    /// Returns an error if sending SIGHUP or waking the reader fails.
    pub fn close(&mut self) -> io::Result<()> {
        if self.master.is_none() {
            return Ok(());
        }
        let signal = self
            .child
            .as_mut()
            .map_or(Ok(()), |child| child.close(self.close_grace));
        self.master = None;
        self.pending = VecDeque::new();
        self.pending_len = 0;
        self.written = 0;
        let stop = self.reader.stop();
        signal?;
        stop
    }

    fn master(&self) -> io::Result<&OwnedFd> {
        self.master
            .as_ref()
            .ok_or_else(|| io::ErrorKind::BrokenPipe.into())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if let Err(err) = self.close() {
            tracing::error!(%err, "PTY close failed during drop");
        }
        if let Some(child) = self.child.take() {
            self.reader.handoff(Cleanup::Watched(child));
        }
    }
}

fn setup_master(master: &OwnedFd, size: Size) -> io::Result<()> {
    fcntl_setfl(master, fcntl_getfl(master)? | OFlags::NONBLOCK)?;
    Ok(tcsetwinsize(master, size.into())?)
}
