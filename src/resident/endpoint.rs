use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io;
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

pub(super) fn mkdir(path: &Path) -> Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => (),
    }
    directory(path)?;
    Ok(())
}

pub(super) fn lock(dir: &Path) -> Result<File> {
    mkdir(dir)?;
    let path = dir.join("owner.lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK)
                .bits()
                .cast_signed(),
        )
        .open(&path)?;
    let meta = checked(&path, 0o600)?;
    if !meta.is_file() || !same(&meta, &file.metadata()?) {
        return Err("invalid owner lock".into());
    }
    Ok(file)
}

fn dial(path: &Path) -> io::Result<UnixStream> {
    let fd = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    )?;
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
    if socket_peercred(&stream)?.uid != getuid()
        || !same(&before, &directory(dir)?)
        || !same(&node, &socket(path)?)
    {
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
        mkdir(parent)?;
        let dir = directory(parent)?;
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
        let fd = socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
            None,
        )?;
        rustix::fs::fchmod(&fd, rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR)?;
        rustix::net::bind(&fd, &SocketAddrUnix::new(path)?)?;
        let node = socket(path)?;
        rustix::net::listen(&fd, 32)?;
        if !same(&dir, &directory(parent)?) || !same(&node, &socket(path)?) {
            return Err("socket replaced".into());
        }
        let listener = UnixListener::from(fd);
        Ok(Self {
            listener,
            path: path.into(),
            node,
            dir,
        })
    }

    // TODO(Darwin): register the fork-lock wake before trying a nonblocking accept.
    pub fn accept(&self) -> io::Result<UnixStream> {
        let fd = accept_with(&self.listener, SocketFlags::NONBLOCK | SocketFlags::CLOEXEC)?;
        check_peer(socket_peercred(&fd)?.uid)?;
        Ok(UnixStream::from(fd))
    }
}

fn check_peer(uid: rustix::process::Uid) -> io::Result<()> {
    if uid != getuid() {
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
            check_peer(other).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
