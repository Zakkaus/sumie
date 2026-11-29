use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::Result;
use rustix::net::{
    AddressFamily, SocketAddrUnix, SocketFlags, SocketType, accept_with, socket_with,
    sockopt::socket_peercred,
};
use rustix::process::getuid;

fn checked(path: &Path, mode: u32) -> Result<Metadata> {
    let meta = path.symlink_metadata()?;
    if !path.is_absolute()
        || path.canonicalize()? != path
        || meta.uid() != getuid().as_raw()
        || meta.mode() & 0o7777 != mode
    {
        return Err("invalid endpoint owner, path or permissions".into());
    }
    Ok(meta)
}

fn directory(path: &Path) -> Result<Metadata> {
    let meta = checked(path, 0o700)?;
    if !meta.is_dir() {
        return Err("invalid socket directory".into());
    }
    Ok(meta)
}

fn socket(path: &Path) -> Result<Metadata> {
    let meta = checked(path, 0o600)?;
    if !meta.file_type().is_socket() {
        return Err("invalid socket type".into());
    }
    Ok(meta)
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

fn parent(path: &Path) -> Result<&Path> {
    path.parent()
        .ok_or_else(|| "missing socket directory".into())
}

fn mkdir(path: &Path) -> Result<Metadata> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e.into()),
        _ => directory(path),
    }
}

pub(super) fn lock(dir: &Path) -> Result<File> {
    mkdir(dir)?;
    private_file(&dir.join("owner.lock"), false)
}

pub(super) fn owner_log(socket: &Path) -> Result<File> {
    let dir = parent(socket)?;
    mkdir(dir)?;
    private_file(&dir.join("owner.log"), true)
}

fn private_file(path: &Path, append: bool) -> Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .append(append)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK)
                .bits()
                .cast_signed(),
        )
        .open(path)?;
    let meta = checked(path, 0o600)?;
    if !meta.is_file() || !same(&meta, &file.metadata()?) {
        return Err("invalid resident file".into());
    }
    Ok(file)
}

fn stream() -> io::Result<OwnedFd> {
    let flags = SocketFlags::NONBLOCK | SocketFlags::CLOEXEC;
    Ok(socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        flags,
        None,
    )?)
}

fn dial(path: &Path) -> io::Result<UnixStream> {
    let fd = stream()?;
    rustix::net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

pub(super) fn connect(path: &Path) -> Result<UnixStream> {
    let dir = parent(path)?;
    let before = directory(dir)?;
    let node = socket(path)?;
    let stream = dial(path)?;
    check_peer(socket_peercred(&stream)?.uid, getuid())?;
    if !same(&before, &directory(dir)?) || !same(&node, &socket(path)?) {
        return Err("socket identity changed".into());
    }
    Ok(stream)
}

pub(super) struct Endpoint {
    pub listener: UnixListener,
    path: PathBuf,
    node: Metadata,
    dir: Metadata,
}

impl Endpoint {
    pub fn bind(path: &Path) -> Result<Self> {
        let parent = parent(path)?;
        let dir = mkdir(parent)?;
        match path.symlink_metadata() {
            Ok(_) => {
                let node = socket(path)?;
                if !dial(path).is_err_and(|e| e.kind() == io::ErrorKind::ConnectionRefused)
                    || !same(&dir, &directory(parent)?)
                    || !same(&node, &socket(path)?)
                {
                    return Err("socket already in use".into());
                }
                fs::remove_file(path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let fd = stream()?;
        rustix::fs::fchmod(&fd, rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR)?;
        rustix::net::bind(&fd, &SocketAddrUnix::new(path)?)?;
        let node = socket(path)?;
        rustix::net::listen(&fd, 32)?;
        if !same(&dir, &directory(parent)?) || !same(&node, &socket(path)?) {
            return Err("socket replaced".into());
        }
        Ok(Self {
            listener: UnixListener::from(fd),
            path: path.into(),
            node,
            dir,
        })
    }

    // TODO(Darwin): register the fork-lock wake before trying a nonblocking accept.
    pub fn accept(&self, owner: rustix::process::Uid) -> io::Result<Option<UnixStream>> {
        let fd = accept_with(&self.listener, SocketFlags::NONBLOCK | SocketFlags::CLOEXEC)?;
        // Once accepted, a credential failure rejects only this connection.
        if !socket_peercred(&fd).is_ok_and(|cred| check_peer(cred.uid, owner).is_ok()) {
            return Ok(None);
        }
        Ok(Some(UnixStream::from(fd)))
    }
}

fn check_peer(uid: rustix::process::Uid, owner: rustix::process::Uid) -> io::Result<()> {
    if uid != owner {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if self
            .path
            .parent()
            .and_then(|p| directory(p).ok())
            .is_some_and(|dir| same(&dir, &self.dir))
            && socket(&self.path).is_ok_and(|node| same(&node, &self.node))
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_foreign_peer_uid() {
        let other = rustix::process::Uid::from_raw(getuid().as_raw() ^ 1);
        assert_eq!(
            check_peer(other, getuid()).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
