use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::{fs::MetadataExt, net::UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use super::{
    BUSY, DENIED, GONE, INVALID, SIZE,
    endpoint::{self, Endpoint},
    peer::{Peer, State},
};
use crate::{Result, pane::LocalPane};
use nix::libc::{EAGAIN, ECONNABORTED, EINTR, EMFILE, ENFILE, ENOBUFS, ENOMEM};
use rustix::event::{PollFd, PollFlags as F, poll};
use sumie_config::{Access, Config, Watch};
use sumie_ipc::{BULK, FRAME_TIME, Kind};
use sumie_pty::{INPUT_LIMIT, Pty};

const PARTIAL: usize = 16 << 20;
const DISCONNECT: F = F::RDHUP.union(F::HUP).union(F::ERR);

#[derive(Clone, Copy)]
enum Source {
    Config,
    Listener(bool),
    Peer(u64),
    Output(u64),
    Input(u64),
    Exit(u64),
    Spawn,
}

struct Spawn {
    peer: u64,
    pane: u64,
    wake: UnixStream,
    result: Receiver<Option<(Pty, OsString)>>,
}

pub(super) struct Owner {
    private: Endpoint,
    public: Option<Endpoint>,
    path: PathBuf,
    runtime: String,
    identity: String,
    watch: Option<Watch>,
    config: Config,
    access: Access,
    peers: BTreeMap<u64, Peer>,
    panes: BTreeMap<u64, (LocalPane, bool)>,
    closing: Vec<Pty>,
    worker: Option<Spawn>,
    next: u64,
    cursor: u64,
    // Release the lock after both socket paths have been retired.
    _lock: File,
    accept_after: Option<Instant>,
}

impl Owner {
    pub fn open(dir: &Path) -> Result<Option<Self>> {
        let lock = endpoint::lock(dir)?;
        match lock.try_lock() {
            Ok(()) => (),
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        let config = sumie_config::user_config_path().ok_or("missing config path")?;
        Self::bind(dir, lock, super::public_path()?, config).map(Some)
    }

    fn bind(dir: &Path, lock: File, path: PathBuf, config: PathBuf) -> Result<Self> {
        let runtime = path
            .parent()
            .and_then(Path::parent)
            .ok_or("missing runtime")?
            .symlink_metadata()?;
        let identity = fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim_end()
            .to_owned();
        let mut owner = Self {
            private: Endpoint::bind(&dir.join("gui.sock"))?,
            public: None,
            path,
            runtime: format!("{}:{}:1", runtime.dev(), runtime.ino()),
            identity,
            _lock: lock,
            accept_after: None,
            watch: Some(Watch::new(config)?),
            config: Config::default(),
            access: Access::Off,
            peers: BTreeMap::new(),
            panes: BTreeMap::new(),
            closing: Vec::new(),
            worker: None,
            next: 0,
            cursor: 0,
        };
        owner.reload(true);
        Ok(owner)
    }

    fn reload(&mut self, first: bool) {
        // Only called on open, or when this watch appeared in the poll set.
        let watch = self.watch.as_mut().expect("registered settings watch");
        let result = watch
            .changed()
            .and_then(|changed| (first || changed).then(|| watch.load()).transpose());
        self.access = match result {
            Ok(None) => return,
            Ok(Some(Ok(config))) => {
                self.config = config;
                self.config.cli_access()
            }
            Ok(Some(Err(_))) => {
                tracing::warn!("invalid resident settings; retaining access policy");
                return;
            }
            Err(_) => {
                tracing::error!("resident settings watcher failed; disabling public access");
                self.watch = None;
                Access::Off
            }
        };
        self.publish_access();
    }

    fn publish_access(&mut self) {
        if self.access != Access::Full {
            self.peers.retain(|_, peer| !peer.public);
        }
        if self.access == Access::Off {
            self.public = None;
        } else if self.public.is_none() {
            self.public = Endpoint::bind(&self.path).ok();
            if self.public.is_none() {
                tracing::warn!("could not publish resident socket");
            }
        }
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn accept(&mut self, public: bool) -> io::Result<()> {
        let count = self.peers.values().filter(|p| p.public == public).count();
        let endpoint = if public {
            self.public.as_ref()
        } else {
            Some(&self.private)
        };
        let Some(endpoint) = endpoint else {
            return Ok(());
        };
        match endpoint.accept(rustix::process::getuid()) {
            Ok(Some(socket)) if self.peers.len() < 32 && count < 31 => {
                let id = self.id();
                self.peers.insert(id, Peer::new(socket, public));
            }
            Err(e) if matches!(e.raw_os_error(), Some(EMFILE | ENFILE | ENOBUFS | ENOMEM)) => {
                self.accept_after = Some(Instant::now() + std::time::Duration::from_millis(100));
            }
            Err(e) if matches!(e.raw_os_error(), Some(EAGAIN | EINTR | ECONNABORTED)) => (),
            Err(e) => {
                tracing::warn!(public, %e, "retiring resident listener after accept failed");
                if !public {
                    return Err(e);
                }
                self.public = None;
            }
            Ok(_) => (),
        }
        Ok(())
    }

    fn events(&self, deadline: Option<Instant>) -> Result<Vec<(Source, F)>> {
        let mut fds = Vec::new();
        let mut keys = Vec::new();
        let mut add = |key, fd, flags| {
            keys.push((key, F::empty()));
            fds.push(PollFd::from_borrowed_fd(fd, flags));
        };
        if let Some(watch) = &self.watch {
            add(Source::Config, watch.as_fd(), F::IN);
        }
        if self.accept_after.is_none() {
            add(
                Source::Listener(false),
                self.private.listener.as_fd(),
                F::IN,
            );
            if let Some(endpoint) = &self.public {
                add(Source::Listener(true), endpoint.listener.as_fd(), F::IN);
            }
        }
        for (&id, peer) in self
            .peers
            .range(self.cursor..)
            .chain(self.peers.range(..self.cursor))
        {
            add(Source::Peer(id), peer.socket.as_fd(), peer.interest());
        }
        for (&id, (pane, eof)) in &self.panes {
            if !eof {
                add(Source::Output(id), pane.pty.output_fd(), F::IN);
                if let Some(fd) = pane.pty.input_fd() {
                    add(Source::Input(id), fd, F::OUT);
                }
            }
            if let Some(fd) = pane.pty.exit_fd() {
                add(Source::Exit(id), fd, F::IN);
            }
        }
        if let Some(worker) = &self.worker {
            add(Source::Spawn, worker.wake.as_fd(), F::IN);
        }
        for pty in &self.closing {
            if let Some(fd) = pty.exit_fd() {
                add(Source::Exit(0), fd, F::IN);
            }
        }
        let timeout = deadline
            .map(|at| at.saturating_duration_since(Instant::now()).try_into())
            .transpose()?;
        if let Err(err) = poll(&mut fds, timeout.as_ref())
            && err != rustix::io::Errno::INTR
        {
            return Err(err.into());
        }
        for ((_, flags), fd) in keys.iter_mut().zip(fds) {
            *flags = fd.revents();
        }
        keys.retain(|(_, flags)| !flags.is_empty());
        Ok(keys)
    }

    pub fn serve(&mut self) -> Result<()> {
        let mut empty_since = None;
        loop {
            let now = Instant::now();
            let empty = self.panes.is_empty()
                && self.peers.is_empty()
                && self.worker.is_none()
                && self.closing.is_empty();
            let idle_due = if empty {
                Some(*empty_since.get_or_insert(now) + FRAME_TIME)
            } else {
                empty_since = None;
                None
            };
            if idle_due.is_some_and(|due| now >= due) {
                return Ok(());
            }
            if self.accept_after.is_some_and(|due| now >= due) {
                self.accept_after = None;
            }
            let due = self
                .peers
                .values()
                .map(Peer::deadline)
                .chain(self.closing.iter().filter_map(Pty::close_deadline))
                .chain(idle_due)
                .chain(self.accept_after)
                .min();
            let events = self.events(due)?;
            if events
                .iter()
                .any(|(source, _)| matches!(source, Source::Config))
            {
                self.reload(false);
            }
            self.peers.retain(|_, p| p.deadline() > Instant::now());
            for &(source, flags) in &events {
                if let Source::Peer(id) = source
                    && flags.intersects(DISCONNECT)
                {
                    self.peers.remove(&id);
                }
            }
            for &(source, _) in &events {
                self.service(source)?;
            }
            self.closing.retain_mut(|pty| {
                if pty.service_child().is_ok() {
                    pty.exit_fd().is_some()
                } else {
                    tracing::warn!("failed to reap closing pane; handing off cleanup");
                    false
                }
            });
            let mut budget = BULK;
            let until = Instant::now() + std::time::Duration::from_millis(2);
            for (source, flags) in events {
                if let Source::Peer(id) = source
                    && self.peers.contains_key(&id)
                    && budget >= 8
                    && Instant::now() < until
                {
                    self.advance(id, flags, &mut budget);
                    self.cursor = id + 1;
                }
            }
        }
    }

    fn service(&mut self, source: Source) -> io::Result<()> {
        match source {
            Source::Listener(public) => return self.accept(public),
            Source::Spawn => self.complete(),
            Source::Output(id) | Source::Input(id) | Source::Exit(id) => {
                let Some((pane, eof)) = self.panes.get_mut(&id) else {
                    return Ok(());
                };
                let keep = match source {
                    Source::Output(_) => pane.drain_output().map(|(_, ended)| {
                        *eof = ended;
                        pane.terminal.drain_events().for_each(drop);
                        true
                    }),
                    Source::Input(_) => pane.pty.flush_input().map_err(Into::into),
                    _ => pane
                        .pty
                        .service_child()
                        .map(|_| pane.pty.exit_fd().is_some())
                        .map_err(Into::into),
                };
                if !keep.unwrap_or_else(|_| {
                    tracing::warn!("resident pane I/O failed; closing pane");
                    false
                }) {
                    self.panes.remove(&id);
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn advance(&mut self, id: u64, flags: F, budget: &mut usize) {
        let mut peer = self.peers.remove(&id).expect("ready peer");
        let free = PARTIAL
            .saturating_sub(self.peers.values().map(Peer::memory).sum::<usize>() + peer.memory());
        let keep = if flags.contains(F::OUT) {
            peer.flush()
        } else {
            peer.read(free, budget).map(|frame| {
                if let Some((kind, body)) = frame
                    && let Err(code) = self.frame(id, &mut peer, kind, body, free)
                {
                    peer.reply(Kind::Error, &[code]);
                }
                true
            })
        };
        if keep.unwrap_or_else(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            )
        }) {
            self.peers.insert(id, peer);
        }
    }

    fn frame(
        &mut self,
        id: u64,
        peer: &mut Peer,
        kind: Kind,
        body: Vec<u8>,
        free: usize,
    ) -> Result<(), u8> {
        match kind {
            Kind::Hello => {
                peer.state = State::Create;
                peer.reply(Kind::Policy, &[u8::from(self.config.shell.integration())]);
            }
            Kind::Create => {
                self.launch(id, body)?;
                peer.state = State::Spawning;
            }
            Kind::Send => {
                if self.access != Access::Full {
                    return Err(DENIED);
                }
                let (size, target) = body.split_at_checked(4).ok_or(INVALID)?;
                let size = u32::from_be_bytes(size.try_into().map_err(|_| INVALID)?) as usize;
                let (target, runtime) = str::from_utf8(target)
                    .map_err(|_| INVALID)?
                    .split_once('\0')
                    .ok_or(INVALID)?;
                let (owner, local) = target.split_once(':').ok_or(GONE)?;
                let pane = local.parse().map_err(|_| GONE)?;
                if owner != self.identity
                    || (!runtime.is_empty() && runtime != self.runtime)
                    || !self.panes.contains_key(&pane)
                {
                    return Err(GONE);
                }
                if size > INPUT_LIMIT || size > free {
                    return Err(BUSY);
                }
                peer.state = State::Text {
                    pane,
                    size,
                    bytes: Vec::with_capacity(size),
                    valid: 0,
                };
            }
            Kind::End => {
                let State::Text {
                    pane,
                    size,
                    bytes,
                    valid,
                } = std::mem::replace(&mut peer.state, State::Send)
                else {
                    return Err(INVALID);
                };
                if bytes.len() != size || valid != size {
                    return Err(INVALID);
                }
                if self.access != Access::Full {
                    return Err(DENIED);
                }
                let (pane, false) = self.panes.get_mut(&pane).ok_or(GONE)? else {
                    return Err(GONE);
                };
                pane.pty.enqueue_owned(bytes).map_err(|_| BUSY)?;
                if pane.follow_input().is_err() {
                    tracing::warn!("could not follow committed input");
                }
                peer.reply(Kind::End, &[]);
            }
            _ => return Err(INVALID),
        }
        Ok(())
    }

    fn has_spawn_room(&self) -> bool {
        // Six MiB per pane covers its reader, FIFO segments and spawn scratch.
        PARTIAL + (64 << 20) + (self.panes.len() + self.closing.len() + 1) * 6 * INPUT_LIMIT
            <= 256 << 20
    }

    fn launch(&mut self, peer: u64, bytes: Vec<u8>) -> Result<(), u8> {
        if self.worker.is_some() || !self.has_spawn_room() {
            return Err(BUSY);
        }
        let pane = self.id();
        let id = format!("{}:{pane}", self.identity);
        let path = self.path.clone();
        let runtime = self.runtime.clone();
        let (wake, mut notify) = UnixStream::pair().map_err(|_| BUSY)?;
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("sumie-spawn".into())
            .spawn(move || {
                let result = super::spawn(&bytes, &id, &path, &runtime).ok();
                let _ = tx.send(result);
                let _ = notify.write_all(&[1]);
            })
            .map_err(|_| BUSY)?;
        self.worker = Some(Spawn {
            peer,
            pane,
            wake,
            result,
        });
        Ok(())
    }

    fn complete(&mut self) {
        let job = self.worker.take().expect("spawn wake");
        let result = job.result.try_recv().ok().flatten();
        let Some(peer) = self.peers.get_mut(&job.peer) else {
            if let Some((mut pty, _)) = result {
                if pty.close().is_ok() {
                    self.closing.push(pty);
                } else {
                    tracing::warn!("could not close cancelled pane; handing off cleanup");
                }
            }
            return;
        };
        let Some((pty, term)) = result else {
            peer.reply(Kind::Error, &[INVALID]);
            return;
        };
        let Ok(pane) = LocalPane::build(SIZE, Some(&term), [8, 16], &self.config, || Ok(pty))
        else {
            peer.reply(Kind::Error, &[INVALID]);
            return;
        };
        self.panes.insert(job.pane, (pane, false));
        peer.state = State::Create;
        peer.reply(
            Kind::Created,
            format!("{}:{}", self.identity, job.pane).as_bytes(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixListener;

    #[test]
    fn accept_retires_only_a_broken_listener() {
        let dir = std::env::temp_dir().join(format!("a{}", std::process::id()));
        let private = dir.join("p");
        let public = dir.join("r/s");
        fs::create_dir(&dir).unwrap();
        let lock = endpoint::lock(&private).unwrap();
        lock.try_lock().unwrap();
        let mut owner = Owner::bind(&private, lock, public.clone(), dir.join("config")).unwrap();
        let endpoint = owner.public.as_mut().unwrap();
        let _client = UnixStream::connect(&public).unwrap();
        let foreign = rustix::process::Uid::from_raw(rustix::process::getuid().as_raw() ^ 1);
        let rejected = endpoint.accept(foreign).unwrap().is_none();

        // accept4 on a connected socket fails permanently, not with WouldBlock.
        let (a, b) = UnixStream::pair().unwrap();
        endpoint.listener = UnixListener::from(OwnedFd::from(a));
        owner.accept(true).unwrap();
        assert!(!public.exists());
        assert!(UnixStream::connect(private.join("gui.sock")).is_ok());
        owner.publish_access();
        assert!(UnixStream::connect(&public).is_ok());
        owner.private.listener = UnixListener::from(OwnedFd::from(b));
        assert!(owner.accept(false).is_err());
        drop(owner);
        fs::remove_dir_all(dir).unwrap();
        assert!(rejected, "foreign peer accepted");
    }
}
