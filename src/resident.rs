//! Linux headless session entry points. Desktop windows still create local panes.
mod endpoint;
mod owner;
mod peer;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::{Result, login::Environment};
use sumie_ipc::{BULK, CONTROL, Client, FRAME_TIME, Kind, REQUEST_TIME};
use sumie_pty::{INPUT_LIMIT, Pty, Size, SpawnOptions};

const OWNER: &str = "--internal-session-owner";
const CREATE: &str = "--internal-session-create";
const SIZE: Size = Size {
    cols: 80,
    rows: 24,
    width_px: 640,
    height_px: 384,
};
const GONE: u8 = 1;
const DENIED: u8 = 2;
const BUSY: u8 = 3;
const INVALID: u8 = 4;

pub(crate) fn handles(arg: &OsStr) -> bool {
    arg == OWNER || arg == CREATE || arg == "cli"
}

pub(crate) fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let command = args.next().ok_or("missing session command")?;
    if command == "cli" {
        return cli(&args.collect::<Vec<_>>());
    }
    let dir = args.next().map_or_else(
        || PathBuf::from(format!("/tmp/sumie-{}", rustix::process::getuid().as_raw())),
        PathBuf::from,
    );
    if args.next().is_some() {
        return Err("unexpected session arguments".into());
    }
    if command == CREATE {
        return create(&dir);
    }
    crate::close_inherited_fds()?;
    rustix::process::setsid()?;
    crate::log_to_stderr();
    let mut reply = Client::new(
        UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?),
        Instant::now() + FRAME_TIME,
    );
    rustix::stdio::dup2_stdin(std::fs::File::open("/dev/null")?)?;
    let session = owner::Owner::open(&dir);
    let kind = match session {
        Ok(Some(_)) => Kind::Ready,
        Ok(None) => Kind::Running,
        Err(_) => Kind::Error,
    };
    reply.send(kind, if kind == Kind::Error { &[INVALID] } else { &[] })?;
    reply.socket.shutdown(std::net::Shutdown::Both)?;
    drop(reply);
    if let Some(mut session) = session? {
        session.serve()?;
    }
    Ok(())
}

fn public_path() -> Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("missing runtime directory")?;
    Ok(PathBuf::from(runtime).join("sumie/sumie.sock"))
}

fn error(code: u8) -> &'static str {
    match code {
        GONE => "gone",
        DENIED => "access-denied",
        BUSY => "busy",
        INVALID => "invalid request",
        _ => "unknown-result",
    }
}

fn cli(args: &[OsString]) -> Result<()> {
    let (explicit, args) = match args {
        [flag, path, rest @ ..] if flag == "--socket" => (Some(path.clone()), rest),
        rest => (None, rest),
    };
    let [cmd, flag, pane] = args else {
        return Err("usage: sumie cli [--socket PATH] send-text --pane ID".into());
    };
    let id = pane.to_str().ok_or("invalid pane ID")?;
    if cmd != "send-text"
        || flag != "--pane"
        || !id
            .split_once(':')
            .is_some_and(|(owner, local)| !owner.is_empty() && local.parse::<u64>().is_ok())
    {
        return Err("expected send-text --pane OWNER:ID".into());
    }
    let path = explicit
        .or_else(|| std::env::var_os("SUMIE_SOCKET"))
        .map_or_else(public_path, |p| Ok(p.into()))?;
    let mut data = Vec::new();
    io::stdin()
        .lock()
        .take(INPUT_LIMIT as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > INPUT_LIMIT || str::from_utf8(&data).is_err() {
        return Err("invalid text or input too large".into());
    }
    let mut target = u32::try_from(data.len())?.to_be_bytes().to_vec();
    field(&mut target, pane);
    if let Some(runtime) = std::env::var_os("SUMIE_RUNTIME") {
        target.extend(runtime.as_bytes());
    }
    let deadline = Instant::now() + REQUEST_TIME;
    let mut client = Client::new(endpoint::connect(&path)?, deadline);
    client.send(Kind::Send, &target)?;
    for chunk in data.chunks(BULK) {
        client.send(Kind::Data, chunk)?;
    }
    client.send(Kind::End, &[])?;
    match client.receive(&[Kind::End, Kind::Error]) {
        Ok((Kind::End, _)) => Ok(()),
        Ok((Kind::Error, code)) => Err(error(code[0]).into()),
        _ => Err("unknown-result".into()),
    }
}

fn start(dir: &Path) -> Result<()> {
    let (local, remote) = UnixStream::pair()?;
    let deadline = Instant::now() + FRAME_TIME;
    let mut cmd = Command::new("/proc/self/exe");
    cmd.arg(OWNER)
        .arg(dir)
        .env_clear()
        .stdin(Stdio::from(OwnedFd::from(remote)))
        .stdout(Stdio::null())
        .stderr(endpoint::owner_log(&public_path()?)?);
    // Config lookup, the public socket and the owner's tracing level.
    for key in ["HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR", "RUST_LOG"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let _owner = sumie_pty::spawn(&mut cmd)?;
    let mut client = Client::new(local, deadline);
    client.receive(&[Kind::Ready, Kind::Running])?;
    if client.socket.read(&mut [0])? != 0 {
        return Err("invalid startup reply".into());
    }
    Ok(())
}

fn field(out: &mut Vec<u8>, s: &OsStr) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn create(dir: &Path) -> Result<()> {
    let path = dir.join("gui.sock");
    let sock = match endpoint::connect(&path) {
        Err(e)
            if e.downcast_ref::<io::Error>().is_some_and(|e| {
                matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                )
            }) =>
        {
            start(dir)?;
            endpoint::connect(&path)?
        }
        result => result?,
    };
    let mut client = Client::new(sock, Instant::now() + REQUEST_TIME);
    client.send(Kind::Hello, &[])?;
    let (_, policy) = client.receive(&[Kind::Policy])?;
    let login = Environment::new(std::env::vars_os())?.login(policy[0] == 1);
    let args = match login.command() {
        sumie_pty::Command::LoginShell => &[][..],
        sumie_pty::Command::Argv { args, .. } => args,
    };
    let mut bytes = u32::try_from(args.len())?.to_be_bytes().to_vec();
    field(&mut bytes, std::env::current_dir()?.as_os_str());
    for arg in args {
        field(&mut bytes, arg);
    }
    for (key, value) in &login.env {
        bytes.extend(key.as_bytes());
        bytes.push(b'=');
        field(&mut bytes, value);
    }
    client.send(Kind::Create, &bytes)?;
    let (kind, id) = client.receive(&[Kind::Created, Kind::Error])?;
    if kind == Kind::Error {
        return Err(error(id[0]).into());
    }
    writeln!(io::stdout().lock(), "{}", str::from_utf8(&id)?)?;
    Ok(())
}

fn spawn(body: &[u8], id: &str, path: &Path, runtime: &str) -> Result<(Pty, OsString)> {
    let (count, bytes) = body.split_at_checked(4).ok_or("invalid create")?;
    let count = u32::from_be_bytes(count.try_into()?) as usize;
    let mut fields = bytes
        .strip_suffix(&[0])
        .ok_or("unterminated create")?
        .split(|&b| b == 0);
    let cwd = Path::new(OsStr::from_bytes(fields.next().ok_or("missing cwd")?));
    if !cwd.is_absolute() {
        return Err("invalid cwd".into());
    }
    let mut args = Vec::new();
    let mut env = BTreeMap::new();
    let mut cost = bytes.len() + 3 * size_of::<usize>(); // argv[0] and both null pointers
    for entry in fields {
        cost += size_of::<usize>();
        if cost > CONTROL {
            return Err("arguments too large".into());
        }
        if args.len() < count {
            args.push(OsString::from_vec(entry.to_vec()));
            continue;
        }
        let at = entry
            .iter()
            .position(|&b| b == b'=')
            .ok_or("invalid environment")?;
        if at == 0
            || env
                .insert(
                    OsString::from_vec(entry[..at].to_vec()),
                    OsString::from_vec(entry[at + 1..].to_vec()),
                )
                .is_some()
        {
            return Err("invalid environment".into());
        }
    }
    if args.len() != count {
        return Err("invalid arguments".into());
    }
    env.insert("SUMIE_PANE".into(), id.into());
    env.insert("SUMIE_SOCKET".into(), path.into());
    env.insert("SUMIE_RUNTIME".into(), runtime.into());
    env.remove(OsStr::new("SUMIE_WINDOW"));
    let term = if env.contains_key(OsStr::new("TERMINFO")) {
        "xterm-sumie"
    } else {
        "xterm-256color"
    };
    env.insert("TERM".into(), term.into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "sumie".into());
    env.insert(
        "TERM_PROGRAM_VERSION".into(),
        env!("CARGO_PKG_VERSION").into(),
    );
    let program = env.get(OsStr::new("SHELL")).ok_or("missing shell")?;
    let command = if args.is_empty() {
        sumie_pty::Command::LoginShell
    } else {
        sumie_pty::Command::Argv {
            program,
            args: &args,
        }
    };
    let mut options = SpawnOptions::new(command, &env, SIZE);
    options.cwd = Some(cwd);
    Ok((Pty::spawn(options)?, term.into()))
}
