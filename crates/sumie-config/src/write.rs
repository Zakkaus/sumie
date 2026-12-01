//! Replace one settings file by rename without losing a save made since it was read.
//!
//! The target directory's lock serializes sumie saves where supported. Without it, another
//! writer can still save between the last identity check and the rename.

use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Write as _},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, fchown},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use rustix::{
    fs::{Mode, OFlags, open},
    io::Errno,
};

use crate::{WriteError, load::resolve_path};

/// A settings file as read, with the identity a later write compares against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Path as the loader names it.
    pub path: PathBuf,
    /// Resolved file a write replaces, so symlinks along `path` stay links.
    pub real_path: PathBuf,
    /// Contents; empty when the file does not exist.
    pub bytes: Vec<u8>,
    pub(crate) stat: Option<Stat>,
}

/// Identity and content markers of a file. Any difference means another program wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    pub(crate) uid: u32,
    pub(crate) gid: u32,
    pub(crate) nlink: u64,
    mode: u32,
}

impl Stat {
    fn of(metadata: &fs::Metadata) -> Self {
        Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
            len: metadata.len(),
            mtime: (metadata.mtime(), metadata.mtime_nsec()),
            ctime: (metadata.ctime(), metadata.ctime_nsec()),
            uid: metadata.uid(),
            gid: metadata.gid(),
            nlink: metadata.nlink(),
            mode: metadata.mode() & 0o7777,
        }
    }
}

impl Snapshot {
    /// Read `path`, which may not exist yet.
    ///
    /// # Errors
    /// Returns an error if the file or its directory cannot be read.
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::read_resolved(path, resolve_path(path)?)
    }

    pub(crate) fn read_resolved(path: &Path, real_path: PathBuf) -> io::Result<Self> {
        // Opened non-blocking and read only if regular, so a FIFO include cannot block here.
        #[cfg(target_os = "linux")]
        let nonblock = rustix::fs::OFlags::NONBLOCK.bits().cast_signed();
        #[cfg(target_os = "macos")]
        let nonblock = nix::fcntl::OFlag::O_NONBLOCK.bits();
        let opened = OpenOptions::new()
            .read(true)
            .custom_flags(nonblock)
            .open(&real_path);
        let (bytes, stat) = match opened {
            // Stat before reading: a save during the read then changes the stat a write compares.
            Ok(mut file) => {
                let metadata = file.metadata()?;
                if !metadata.is_file() {
                    return Err(io::Error::other("not a regular file"));
                }
                let stat = Stat::of(&metadata);
                let mut bytes = Vec::new();
                io::Read::read_to_end(&mut file, &mut bytes)?;
                (bytes, Some(stat))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), None),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path: path.to_owned(),
            real_path,
            bytes,
            stat,
        })
    }
}

pub(crate) enum Replaced {
    Done(Snapshot),
    /// The file changed after `current` was read; nothing was written.
    Changed,
}

#[cfg(test)]
thread_local! {
    /// Runs between staging and the identity check, where a foreign save is hardest to see.
    pub(crate) static BEFORE_COMPARE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    pub(crate) static LOCK_ERROR: std::cell::Cell<Option<Errno>> =
        const { std::cell::Cell::new(None) };
}

/// Another sumie writer holds the lock only for one save, and a child forked while it was
/// held keeps a copy until it execs; wait that out before reporting the file busy.
fn wait(file: &File) -> Result<(), fs::TryLockError> {
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match file.try_lock() {
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

pub(crate) fn lock(snapshot: &Snapshot) -> Result<Option<File>, WriteError> {
    let failed = |error| {
        refusal(error).map_or_else(
            |source| WriteError::Io {
                path: snapshot.path.clone(),
                source,
            },
            |reason| WriteError::Refused {
                path: snapshot.path.clone(),
                reason,
            },
        )
    };
    let dir = snapshot
        .real_path
        .parent()
        .ok_or_else(|| failed(io::ErrorKind::InvalidInput.into()))?;
    if snapshot.stat.is_none() {
        fs::create_dir_all(dir).map_err(failed)?;
    }
    // The directory inode survives replacement and aliases of the target share it.
    let file = File::from(
        open(dir, OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())
            .map_err(|error| failed(error.into()))?,
    );
    #[cfg(not(test))]
    let result = wait(&file);
    #[cfg(test)]
    let result = LOCK_ERROR.take().map_or_else(
        || wait(&file),
        |error| Err(fs::TryLockError::Error(error.into())),
    );
    match result {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Err(WriteError::Busy {
            path: snapshot.path.clone(),
        }),
        Err(fs::TryLockError::Error(error)) => {
            if error.raw_os_error().is_some_and(|code| {
                [Errno::BADF, Errno::NOLCK, Errno::NOTSUP, Errno::OPNOTSUPP]
                    .contains(&Errno::from_raw_os_error(code))
            }) {
                Ok(None)
            } else {
                Err(failed(error))
            }
        }
    }
}

/// Stage `text` beside `current.real_path`, then rename it over the file unless the file changed.
pub(crate) fn replace(current: &Snapshot, text: &[u8]) -> Result<Replaced, WriteError> {
    let path = &current.real_path;
    let failed = |source| WriteError::Io {
        path: current.path.clone(),
        source,
    };
    let refused = |reason| WriteError::Refused {
        path: current.path.clone(),
        reason,
    };
    if current.stat.is_some_and(|stat| stat.nlink > 1) {
        return Err(refused(Refusal::HardLink));
    }
    let dir = path
        .parent()
        .ok_or_else(|| failed(io::ErrorKind::InvalidInput.into()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let staged = dir.join(format!(".{name}.sumie-{}", std::process::id()));
    let mode = if current.stat.is_some() { 0o600 } else { 0o666 };
    let file =
        create(&staged, mode).map_err(|error| refusal(error).map_or_else(failed, refused))?;
    let discard = |error| {
        let _ = fs::remove_file(&staged);
        error
    };
    if let Some(original) = current.stat {
        let metadata = file.metadata().map_err(|error| discard(failed(error)))?;
        if original.uid != metadata.uid() {
            return Err(discard(refused(Refusal::Owner)));
        }
        if original.gid != metadata.gid() {
            fchown(&file, None, Some(original.gid))
                .map_err(|error| discard(refusal(error).map_or_else(failed, refused)))?;
        }
    }
    stage(file, current.stat, text)
        .map_err(|error| discard(refusal(error).map_or_else(failed, refused)))?;
    #[cfg(test)]
    if let Some(hook) = BEFORE_COMPARE.take() {
        hook();
    }
    if stat(path).map_err(|error| discard(failed(error)))? != current.stat
        || resolve_path(&current.path).map_err(|error| discard(failed(error)))? != *path
    {
        let _ = fs::remove_file(&staged);
        return Ok(Replaced::Changed);
    }
    fs::rename(&staged, path).map_err(|error| discard(failed(error)))?;
    confirm(current, dir, text)
        .map(Replaced::Done)
        .map_err(|source| WriteError::Unconfirmed {
            path: current.path.clone(),
            source,
        })
}

/// Make the rename durable and read the file back.
fn confirm(current: &Snapshot, dir: &Path, text: &[u8]) -> io::Result<Snapshot> {
    File::open(dir)?.sync_all()?;
    let written = Snapshot::read(&current.path)?;
    if written.bytes != text {
        return Err(io::Error::other(
            "it reads back differently from what was written",
        ));
    }
    Ok(written)
}

/// Write [`crate::starter_toml`] to `path` if nothing is there, not even a dangling link.
/// Returns whether it wrote the file. The file appears whole: it is staged beside `path` and
/// hard-linked into place, which fails instead of replacing a file another process created
/// meanwhile, such as a second sumie starting at the same time.
///
/// # Errors
/// Returns an error if the directory cannot be created or the file cannot be written.
pub fn create_starter(path: &Path) -> io::Result<bool> {
    if fs::symlink_metadata(path).is_ok() {
        return Ok(false);
    }
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let staged = dir.join(format!(".{name}.sumie-{}", std::process::id()));
    let linked = create(&staged, 0o666)
        .and_then(|file| stage(file, None, crate::starter_toml().as_bytes()))
        .and_then(|()| fs::hard_link(&staged, path));
    let _ = fs::remove_file(&staged);
    match linked {
        Ok(()) => File::open(dir)?.sync_all().map(|()| true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

fn create(staged: &Path, mode: u32) -> io::Result<File> {
    let open = || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(staged)
    };
    match open() {
        // Only this process uses its own name, so the file is left from an earlier crash.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            fs::remove_file(staged)?;
            open()
        }
        result => result,
    }
}

fn stage(mut file: File, original: Option<Stat>, text: &[u8]) -> io::Result<()> {
    file.write_all(text)?;
    if let Some(stat) = original {
        file.set_permissions(Permissions::from_mode(stat.mode))?;
        if file.metadata()?.mode() & 0o7777 != stat.mode {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    file.sync_all()
}

fn stat(path: &Path) -> io::Result<Option<Stat>> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(Stat::of(&metadata))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Why a file is left alone even though the edit itself is valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the file belongs to another user")]
    Owner,
    #[error("the file has other hard links")]
    HardLink,
    #[error("no write permission")]
    Permission,
    #[error("read-only file system")]
    ReadOnly,
}

fn refusal(error: io::Error) -> Result<Refusal, io::Error> {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Ok(Refusal::Permission),
        io::ErrorKind::ReadOnlyFilesystem => Ok(Refusal::ReadOnly),
        _ => Err(error),
    }
}
