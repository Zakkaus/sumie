#![forbid(unsafe_code)]
//! Local session wire format. Lengths exclude the six-byte header.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

pub const CONTROL: usize = 2 << 20;
pub const BULK: usize = 64 << 10;
pub const FRAME_TIME: Duration = Duration::from_secs(5);
pub const REQUEST_TIME: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Hello = 1,
    Policy,
    Create,
    Created,
    Send,
    Data,
    End,
    Error,
    Ready,
    Running,
}

pub const INVALID: &str = "invalid session frame";

impl Kind {
    fn valid(self, length: usize) -> bool {
        match self {
            Self::Data => (1..=BULK).contains(&length),
            Self::Create => (1..=CONTROL).contains(&length),
            Self::Created | Self::Send => (1..=128).contains(&length),
            Self::Error | Self::Policy => length == 1,
            _ => length == 0,
        }
    }

    /// # Errors
    /// Rejects an illegal size for this kind.
    pub fn header(self, length: usize) -> io::Result<[u8; 6]> {
        if !self.valid(length) {
            return Err(io::Error::other(INVALID));
        }
        #[allow(clippy::cast_possible_truncation)] // valid lengths are at most CONTROL
        let [a, b, c, d] = (length as u32).to_be_bytes();
        Ok([a, b, c, d, 1, self as u8])
    }
}

/// # Errors
/// Rejects unsupported versions, unexpected directions and invalid lengths before allocation.
pub fn decode(header: [u8; 6], allowed: &[Kind]) -> io::Result<(Kind, usize)> {
    let [a, b, c, d, version, tag] = header;
    let len = u32::from_be_bytes([a, b, c, d]) as usize;
    allowed
        .iter()
        .copied()
        .find(|kind| version == 1 && *kind as u8 == tag && kind.valid(len))
        .map(|kind| (kind, len))
        .ok_or_else(|| io::Error::other(INVALID))
}

/// One blocking requester. Recompute the remaining deadline even across short syscalls.
pub struct Client {
    pub socket: UnixStream,
    deadline: Instant,
}

impl Client {
    #[must_use]
    pub const fn new(socket: UnixStream, deadline: Instant) -> Self {
        Self { socket, deadline }
    }

    /// # Errors
    /// Returns framing, socket and deadline errors; never retries a request.
    pub fn send(&mut self, kind: Kind, body: &[u8]) -> io::Result<()> {
        for mut bytes in [&kind.header(body.len())?[..], body] {
            while !bytes.is_empty() {
                self.socket.set_write_timeout(Some(self.remaining()?))?;
                let n = self.socket.write(bytes)?;
                if n == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                bytes = &bytes[n..];
            }
        }
        Ok(())
    }

    /// # Errors
    /// Rejects short or unexpected frames, timeouts and socket errors.
    pub fn receive(&mut self, allowed: &[Kind]) -> io::Result<(Kind, Vec<u8>)> {
        let mut header = [0; 6];
        self.fill(&mut header)?;
        let (kind, len) = decode(header, allowed)?;
        let mut body = vec![0; len];
        self.fill(&mut body)?;
        Ok((kind, body))
    }

    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    fn fill(&mut self, mut bytes: &mut [u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            self.socket.set_read_timeout(Some(self.remaining()?))?;
            let n = self.socket.read(bytes)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            bytes = &mut bytes[n..];
        }
        Ok(())
    }
}
