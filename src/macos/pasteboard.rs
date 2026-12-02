//! Serves the shared clipboard operations from the pasteboard through helper children, so no
//! pasteboard call can block the main thread.
//!
//! Each request runs in its own child: this executable in [`CHILD_ARG`] mode, its stdin one
//! end of a socket pair, as for the configuration child (`macos::reload`). The app writes one
//! request frame (`reload::frame`) without blocking and reads one reply. Requests of every
//! window wait in one [`Queue`], in the order of the inputs that made them, and start at the end
//! of a turn, one at a time: a paste after a copy reads that copy, in any window. A child that
//! has not replied within [`TIMEOUT`] is cancelled: the app closes its end, the child exits on
//! that EOF even while a lazy provider blocks it, and SIGKILL follows at a deadline. The next
//! request starts once that window's children are reaped, so no two children touch the board at
//! once. The app reaps every child on exit readiness with `try_wait` and never waits or joins.
//!
//! A read's reply carries the recipient generation of its request, and the session drops it
//! when that recipient is gone; a read for a recipient that already has one pending joins it.
//! Contents never reach argv or the logs.
//!
//! Release builds serve the general board. A `macos-ci` build serves only the board that
//! `SUMIE_MACOS_CI_PASTEBOARD` names and refuses every request without one, so no check
//! touches the user's pasteboard.

use std::{
    cell::RefCell,
    collections::VecDeque,
    io::{self, ErrorKind, Read as _, Write as _},
    os::{
        fd::{AsFd as _, OwnedFd},
        unix::net::UnixStream,
    },
    process::{Child, Command, ExitStatus, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

use sumie_macos::{
    exit::ExitWatch,
    readiness::{Interest, Key},
};

pub(crate) use child::run_child;

use super::sources::{Timers, Watches};
use crate::{
    Result,
    platform::TimerSource as _,
    reload::frame::{self, Decoder, Frame, Kind},
};

/// Selects the child mode on the command line.
pub(crate) const CHILD_ARG: &str = "--internal-pasteboard";
/// Names the check's board for a `macos-ci` build's helpers.
#[cfg(any(test, feature = "macos-ci"))]
const BOARD_ENV: &str = "SUMIE_MACOS_CI_PASTEBOARD";
const TIMEOUT: Duration = Duration::from_secs(5);
/// A cancelled child exits on EOF at once unless it is stopped; then SIGKILL ends it.
const KILL_AFTER: Duration = Duration::from_millis(500);
/// Requests beyond this many waiting in the process are dropped, so a stalled board cannot
/// queue without bound.
const QUEUE: usize = 16;
/// The longest string a read delivers or a copy sends: the PTY's whole input FIFO.
const LIMIT: usize = sumie_pty::INPUT_LIMIT;
const _: () = assert!(LIMIT <= frame::MAX_BODY);

pub(super) enum Request {
    /// A paste for the recipient generation the session stamped.
    Read { recipient: u64 },
    /// Replace the string, or clear the board for `None`.
    Write(Option<String>),
}

/// A finished read for the session.
pub(super) struct Pasted {
    pub(super) text: String,
    pub(super) recipient: u64,
}

type Launch = Box<dyn Fn() -> io::Result<Command>>;

/// Every window's waiting requests, in the order of their inputs' stamps, and the window that
/// holds the board: from its helper's start until its children are reaped.
#[derive(Clone, Default)]
pub(super) struct Queue(Rc<RefCell<Fifo>>);

#[derive(Default)]
struct Fifo {
    waiting: VecDeque<Waiting>,
    holder: Option<u64>,
    /// The latest stamp, of an input or a window.
    stamp: u64,
}

struct Waiting {
    window: u64,
    input: u64,
    request: Request,
}

impl Queue {
    /// A stamp for an input; requests start in the order of their inputs' stamps.
    pub(super) fn stamp(&self) -> u64 {
        let fifo = &mut *self.0.borrow_mut();
        fifo.stamp += 1;
        fifo.stamp
    }
}

/// The stamp a request waits under: the delivered input's. The PTY output a turn reads before
/// its batch takes the first queued input's, so its OSC 52 write starts ahead of a paste that
/// input asks for; with nothing queued, a new stamp.
pub(super) fn request_stamp<T>(input: Option<u64>, batch: &VecDeque<(u64, T)>) -> Option<u64> {
    input.or_else(|| batch.front().map(|&(stamp, _)| stamp))
}

/// A window's side of the helper children. Call [`Pasteboard::service`] every turn and
/// [`Pasteboard::start_next`] at its end.
pub(super) struct Pasteboard {
    launch: Launch,
    timeout: Duration,
    timers: Timers,
    pub(super) queue: Queue,
    /// This window's stamp in the queue.
    window: u64,
    running: Option<Running>,
    /// Finished or cancelled children that are not yet reaped.
    closing: Vec<Helper>,
    next_id: u64,
    closed: bool,
}

/// The request in flight.
struct Running {
    helper: Helper,
    /// The paste's recipient; `None` for a copy.
    recipient: Option<u64>,
    output: Vec<u8>,
    written: usize,
    decoder: Decoder,
    deadline: (Instant, Key),
}

/// One child. Its socket stays open until the reply or a cancel.
struct Helper {
    id: u64,
    child: Child,
    /// `None` only for a helper whose watch could not be attached; it is reaped by polling.
    exit: Option<ExitWatch>,
    socket: Option<UnixStream>,
    kill: Option<(Instant, Key)>,
    reaped: bool,
}

enum Outcome {
    Pending,
    Reply(Frame),
    Failed(String),
}

const fn socket_key(id: u64) -> Key {
    Key::new(id * 2, Interest::Pasteboard)
}

const fn exit_key(id: u64) -> Key {
    Key::new(id * 2 + 1, Interest::Pasteboard)
}

const fn write_key(id: u64) -> Key {
    Key::new(id, Interest::PasteboardWrite)
}

impl Pasteboard {
    /// The production helpers: this executable in [`CHILD_ARG`] mode.
    pub(super) fn new(watches: &Watches, queue: Queue) -> Result<Self> {
        let program = std::env::current_exe()?;
        let launch = move || {
            let mut command = Command::new(&program);
            command.arg(CHILD_ARG);
            Ok(command)
        };
        Ok(Self::with_launch(Box::new(launch), TIMEOUT, watches, queue))
    }

    fn with_launch(launch: Launch, timeout: Duration, watches: &Watches, queue: Queue) -> Self {
        Self {
            launch,
            timeout,
            timers: watches.animation_timer(),
            window: queue.stamp(),
            queue,
            running: None,
            closing: Vec::new(),
            next_id: 0,
            closed: false,
        }
    }

    /// Queue a request made by the input with the `input` stamp, or by none, such as a
    /// terminal's own write. Never blocks on the board.
    pub(super) fn request(&mut self, request: Request, input: Option<u64>) {
        if self.closed {
            return;
        }
        if let Request::Write(Some(text)) = &request
            && text.len() > LIMIT
        {
            tracing::warn!(
                bytes = text.len(),
                limit = LIMIT,
                "the copy exceeds the pasteboard limit; the pasteboard is unchanged"
            );
            return;
        }
        if let Request::Read { recipient } = request
            && self.reading(recipient)
        {
            tracing::debug!("a paste for this recipient is already pending");
            return;
        }
        let input = input.unwrap_or_else(|| self.queue.stamp());
        let fifo = &mut *self.queue.0.borrow_mut();
        if fifo.waiting.len() >= QUEUE {
            tracing::warn!("too many pasteboard requests are waiting; dropped one");
            return;
        }
        let waiting = &fifo.waiting;
        let at = waiting.iter().rposition(|earlier| earlier.input <= input);
        let window = self.window;
        let entry = Waiting {
            window,
            input,
            request,
        };
        fifo.waiting.insert(at.map_or(0, |at| at + 1), entry);
    }

    /// Free the board once this window holds it and its children are reaped.
    fn release(&self) {
        let fifo = &mut *self.queue.0.borrow_mut();
        if fifo.holder == Some(self.window) && self.children() == 0 {
            fifo.holder = None;
        }
    }

    /// Take a finished read, enforce the deadlines and reap children. Never blocks.
    pub(super) fn service(&mut self, watches: &mut Watches) -> Result<Vec<Pasted>> {
        watches.take_pasteboard_ready()?;
        let mut pasted = Vec::new();
        if let Some(running) = &mut self.running {
            let outcome = match running.progress(watches, ExitWatch::try_reap)? {
                Outcome::Pending if running.deadline.0 <= Instant::now() => {
                    Outcome::Failed(format!("no reply within {:?}", self.timeout))
                }
                outcome => outcome,
            };
            if !matches!(outcome, Outcome::Pending) {
                let running = self.running.take().expect("a running request");
                self.timers.cancel(running.deadline.1);
                if let Some(text) = finish(running.recipient, outcome) {
                    pasted.push(text);
                }
                self.retire(running.helper, watches)?;
            }
        }
        let mut index = 0;
        while index < self.closing.len() {
            if self.closing[index].service(&self.timers)? {
                let helper = self.closing.swap_remove(index);
                watches.stop_pasteboard(exit_key(helper.id));
            } else {
                index += 1;
            }
        }
        self.release();
        Ok(pasted)
    }

    /// Cancel the request in flight and drop the waiting ones; keep calling `service` until
    /// [`Pasteboard::children`] is zero.
    pub(super) fn close(&mut self, watches: &mut Watches) -> Result<()> {
        self.closed = true;
        let window = self.window;
        self.queue
            .0
            .borrow_mut()
            .waiting
            .retain(|waiting| waiting.window != window);
        if let Some(running) = self.running.take() {
            self.timers.cancel(running.deadline.1);
            self.retire(running.helper, watches)?;
        }
        self.release();
        Ok(())
    }

    /// Children not yet reaped.
    pub(super) fn children(&self) -> usize {
        self.closing.len() + usize::from(self.running.is_some())
    }

    /// Whether a read for `recipient` is in flight or waiting.
    fn reading(&self, recipient: u64) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.recipient == Some(recipient))
            || self.queue.0.borrow().waiting.iter().any(|waiting| {
                waiting.window == self.window
                    && matches!(waiting.request, Request::Read { recipient: r } if r == recipient)
            })
    }

    /// Start this window's requests at the head of the queue while no helper holds the board.
    pub(super) fn start_next(&mut self, watches: &mut Watches) {
        while self.running.is_none() && !self.closed {
            let request = {
                let fifo = &mut *self.queue.0.borrow_mut();
                if fifo.holder.is_some()
                    || fifo
                        .waiting
                        .front()
                        .is_none_or(|head| head.window != self.window)
                {
                    return;
                }
                fifo.holder = Some(self.window);
                fifo.waiting.pop_front().expect("a waiting request").request
            };
            match self.spawn(request, watches) {
                Ok(running) => self.running = Some(running),
                Err(error) => {
                    self.release();
                    tracing::warn!(%error, "could not start the pasteboard helper; dropped a request");
                }
            }
        }
    }

    fn spawn(&mut self, request: Request, watches: &mut Watches) -> Result<Running> {
        let (kind, body, recipient) = match request {
            Request::Read { recipient } => (Kind::Read, Vec::new(), Some(recipient)),
            Request::Write(Some(text)) => (Kind::Write, text.into_bytes(), None),
            Request::Write(None) => (Kind::Clear, Vec::new(), None),
        };
        self.next_id += 1;
        let id = self.next_id;
        let (socket, remote) = sumie_pty::socket_pair()?;
        socket.set_nonblocking(true)?;
        let mut command = (self.launch)()?;
        let mut child =
            sumie_pty::spawn(command.stdin(OwnedFd::from(remote)).stdout(Stdio::null()))?;
        // The command holds the child's end; the child alone must keep it open.
        drop(command);
        let mut exit = None;
        let registered = (|| -> Result<(Instant, Key)> {
            let exit = exit.insert(ExitWatch::attach(&child)?);
            watches.watch_pasteboard(exit_key(id), exit.as_fd())?;
            watches.watch_pasteboard(socket_key(id), socket.as_fd())?;
            watches.watch_pasteboard(write_key(id), socket.as_fd())?;
            let at = Instant::now() + self.timeout;
            Ok((at, self.timers.register(at)?))
        })();
        let deadline = match registered {
            Ok(deadline) => deadline,
            Err(error) => {
                // Never wait: kill it now and reap it like a cancelled helper, by its kill
                // deadline at the latest, since its exit watch may be missing.
                let _ = child.kill();
                let helper = Helper {
                    id,
                    child,
                    exit,
                    socket: None,
                    kill: None,
                    reaped: false,
                };
                return self.retire(helper, watches).and(Err(error));
            }
        };
        Ok(Running {
            helper: Helper {
                id,
                child,
                exit,
                socket: Some(socket),
                kill: None,
                reaped: false,
            },
            recipient,
            output: frame::encode(kind, &body),
            written: 0,
            decoder: Decoder::default(),
            deadline,
        })
    }

    /// Close the helper's socket, so it exits on EOF, and keep its exit watch until it is
    /// reaped; SIGKILL follows at [`KILL_AFTER`].
    fn retire(&mut self, mut helper: Helper, watches: &mut Watches) -> Result<()> {
        watches.stop_pasteboard(socket_key(helper.id));
        watches.stop_pasteboard(write_key(helper.id));
        helper.socket = None;
        if helper.reaped {
            watches.stop_pasteboard(exit_key(helper.id));
            return Ok(());
        }
        let at = Instant::now() + KILL_AFTER;
        let result = self
            .timers
            .register(at)
            .map(|key| helper.kill = Some((at, key)));
        if result.is_err() {
            // No deadline would kill it: kill it now and reap it on its exit watch.
            let _ = helper.child.kill();
        }
        self.closing.push(helper);
        result
    }
}

impl Drop for Pasteboard {
    fn drop(&mut self) {
        let fifo = &mut *self.queue.0.borrow_mut();
        fifo.waiting.retain(|waiting| waiting.window != self.window);
        // Every child is killed below.
        if fifo.holder == Some(self.window) {
            fifo.holder = None;
        }
        let running = self.running.take().map(|running| {
            self.timers.cancel(running.deadline.1);
            running.helper
        });
        for mut helper in self.closing.drain(..).chain(running) {
            if let Some((_, key)) = helper.kill.take() {
                self.timers.cancel(key);
            }
            // Never wait here: an unreaped child is killed and becomes the OS's to reap.
            if helper.child.kill().is_ok() {
                let _ = helper.child.try_wait();
            }
        }
    }
}

impl Running {
    /// Write what is left of the request and read the reply, without blocking.
    fn progress(
        &mut self,
        watches: &mut Watches,
        mut reap: impl FnMut(&ExitWatch, &mut Child) -> io::Result<Option<ExitStatus>>,
    ) -> Result<Outcome> {
        let socket = self
            .helper
            .socket
            .as_mut()
            .expect("a running helper's socket");
        while self.written < self.output.len() {
            match socket.write(&self.output[self.written..]) {
                Ok(written) => self.written += written,
                Err(error) if error.kind() == ErrorKind::Interrupted => (),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Ok(Outcome::Failed(error.to_string())),
            }
        }
        if self.written == self.output.len() {
            watches.stop_pasteboard(write_key(self.helper.id));
        }
        let mut buffer = [0; 16 * 1024];
        let mut frames = Vec::new();
        loop {
            match socket.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if let Err(error) = self.decoder.feed(&buffer[..count], &mut frames) {
                        return Ok(Outcome::Failed(error.to_string()));
                    }
                    if let Some(reply) = frames.pop() {
                        return Ok(Outcome::Reply(reply));
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => (),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if self.helper.reaped {
                        break;
                    }
                    let exit = self
                        .helper
                        .exit
                        .as_ref()
                        .expect("a running helper's exit watch");
                    self.helper.reaped = reap(exit, &mut self.helper.child)?.is_some();
                    if !self.helper.reaped {
                        return Ok(Outcome::Pending);
                    }
                    // A helper can write its reply between WouldBlock and the reap.
                }
                Err(error) => return Ok(Outcome::Failed(error.to_string())),
            }
        }
        let reason = self.decoder.finish().err().map_or_else(
            || "the helper exited without a reply".to_owned(),
            |error| error.to_string(),
        );
        Ok(Outcome::Failed(reason))
    }
}

impl Helper {
    /// Reap the child or kill it at its deadline; returns whether it is reaped.
    fn service(&mut self, timers: &Timers) -> Result<bool> {
        let status = match &self.exit {
            Some(exit) => exit.try_reap(&mut self.child)?,
            None => self.child.try_wait()?,
        };
        if status.is_some() {
            if let Some((_, key)) = self.kill.take() {
                timers.cancel(key);
            }
            return Ok(true);
        }
        if let Some((at, _)) = self.kill
            && at <= Instant::now()
        {
            self.kill = None;
            self.child.kill()?;
        }
        Ok(false)
    }
}

/// Log the outcome without its contents; returns a paste for the session.
fn finish(recipient: Option<u64>, outcome: Outcome) -> Option<Pasted> {
    let frame = match outcome {
        Outcome::Pending => unreachable!("only a finished request ends"),
        Outcome::Failed(reason) => {
            tracing::warn!(%reason, "the pasteboard request failed");
            return None;
        }
        Outcome::Reply(frame) => frame,
    };
    match (recipient, frame.kind) {
        (Some(recipient), Kind::Text) => match String::from_utf8(frame.body) {
            Ok(text) if !text.is_empty() => return Some(Pasted { text, recipient }),
            Ok(_) => tracing::debug!("the pasteboard holds an empty string"),
            Err(_) => tracing::warn!("the pasteboard helper replied with malformed text"),
        },
        (Some(_), Kind::Empty) => tracing::debug!("the pasteboard holds no text"),
        (Some(_), Kind::TooLarge) => {
            tracing::warn!(
                limit = LIMIT,
                "the pasteboard text exceeds the limit; pasted nothing"
            );
        }
        (None, Kind::Written) => (),
        (None, Kind::Refused) => tracing::warn!("the pasteboard refused the copy"),
        (_, kind) => tracing::warn!(?kind, "unexpected pasteboard reply"),
    }
    None
}

mod child;
#[cfg(test)]
mod tests;
