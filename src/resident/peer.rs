use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Instant;

use rustix::event::PollFlags;
use sumie_ipc::{FRAME_TIME, Kind, REQUEST_TIME, decode};

pub(super) enum State {
    Hello,
    Create,
    Spawning,
    Send,
    Text {
        pane: u64,
        size: usize,
        bytes: Vec<u8>,
        valid: usize,
    },
}

pub(super) struct Peer {
    pub socket: UnixStream,
    pub state: State,
    pub public: bool,
    header: [u8; 6],
    used: usize,
    frame: Option<(Kind, usize)>,
    body: Vec<u8>,
    reply: Vec<u8>,
    sent: usize,
    finishing: bool,
    frame_due: Option<Instant>,
    total_due: Option<Instant>,
}

impl Peer {
    pub fn new(socket: UnixStream, public: bool) -> Self {
        let now = Instant::now();
        Self {
            socket,
            public,
            state: if public { State::Send } else { State::Hello },
            header: [0; 6],
            used: 0,
            body: Vec::new(),
            frame: None,
            reply: Vec::new(),
            sent: 0,
            finishing: false,
            frame_due: Some(now + FRAME_TIME),
            total_due: public.then_some(now + REQUEST_TIME),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.frame_due.into_iter().chain(self.total_due).min()
    }

    pub fn memory(&self) -> usize {
        self.body.capacity()
            + match &self.state {
                State::Text { bytes, .. } => bytes.capacity(),
                _ => 0,
            }
    }

    pub fn interest(&self) -> PollFlags {
        PollFlags::RDHUP
            | if self.reply.is_empty() {
                PollFlags::IN
            } else {
                PollFlags::OUT
            }
    }

    pub fn reply(&mut self, kind: Kind, bytes: &[u8]) {
        self.reply.clear();
        self.reply
            .extend(kind.header(bytes.len()).expect("owner reply fits kind"));
        self.reply.extend(bytes);
        self.sent = 0;
        self.finishing = self.public || kind == Kind::Error;
        self.frame_due = Some(Instant::now() + FRAME_TIME);
    }

    pub fn flush(&mut self) -> io::Result<bool> {
        let n = self.socket.write(&self.reply[self.sent..])?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.sent += n;
        self.frame_due = Some(Instant::now() + FRAME_TIME);
        if self.sent == self.reply.len() {
            self.reply.clear();
            self.frame_due = None;
            return Ok(!self.finishing);
        }
        Ok(true)
    }

    fn allowed(&self) -> &'static [Kind] {
        match self.state {
            State::Hello => &[Kind::Hello],
            State::Create => &[Kind::Create],
            State::Spawning => &[],
            State::Send => &[Kind::Send],
            State::Text { .. } => &[Kind::Data, Kind::End],
        }
    }

    pub fn read(&mut self, free: usize, budget: &mut usize) -> io::Result<Option<(Kind, Vec<u8>)>> {
        if self.frame.is_none() {
            let end = 6.min(self.used + *budget);
            let n = self.socket.read(&mut self.header[self.used..end])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.frame_due
                .get_or_insert_with(|| Instant::now() + FRAME_TIME);
            *budget -= n;
            self.used += n;
            if self.used != 6 {
                return Ok(None);
            }
            let (kind, len) = decode(self.header, self.allowed())?;
            if kind == Kind::Data {
                let State::Text { bytes, size, .. } = &self.state else {
                    unreachable!()
                };
                if len > size - bytes.len() {
                    return Err(io::Error::other("excess text"));
                }
            } else {
                if len > free {
                    return Err(io::ErrorKind::OutOfMemory.into());
                }
                self.body = Vec::with_capacity(len);
            }
            self.frame = Some((kind, len));
        }
        let (kind, len) = self.frame.expect("validated header");
        if len != 0 {
            // Charge the read, copy and UTF-8 validation to this turn.
            let mut buf = [0; 4096];
            let take = len.min(buf.len()).min(*budget / 4);
            if take == 0 {
                return Ok(None);
            }
            let n = self.socket.read(&mut buf[..take])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if kind == Kind::Data {
                let State::Text { bytes, valid, .. } = &mut self.state else {
                    unreachable!()
                };
                bytes.extend_from_slice(&buf[..n]);
                match str::from_utf8(&bytes[*valid..]) {
                    Ok(_) => *valid = bytes.len(),
                    Err(e) if e.error_len().is_none() => *valid += e.valid_up_to(),
                    Err(_) => return Err(io::Error::other("invalid text")),
                }
            } else {
                self.body.extend_from_slice(&buf[..n]);
            }
            *budget -= n * 4;
            if n < len {
                self.frame = Some((kind, len - n));
                return Ok(None);
            }
        }
        self.frame = None;
        self.used = 0;
        self.frame_due = None;
        Ok(Some((kind, std::mem::take(&mut self.body))))
    }
}
