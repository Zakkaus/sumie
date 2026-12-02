#![forbid(unsafe_code)]

//! Assembles the crates, parses the command line, and owns the platform traits.
//! Converts settings to core options and passes font atlas data to rendering.
//! Keep business logic in the library crates.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod app;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod capture;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod config_import;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod frame_window;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod gpu;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod input;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod login;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod pane;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod platform;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod reload;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod view;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod grid_tests;

// PTY-driven tests; Darwin PTY behaviour is checked with the login shell.
#[cfg(all(test, target_os = "linux"))]
mod tests;

type Error = Box<dyn std::error::Error>;
type Result<T, E = Error> = std::result::Result<T, E>;

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sumie: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    use std::io::Write as _;

    let mut args = std::env::args_os().skip(1).peekable();
    #[cfg(target_os = "linux")]
    if args
        .next_if(|arg| arg == "--internal-link-opener")
        .is_some()
    {
        let uri = args
            .next()
            .filter(|_| args.next().is_none())
            .ok_or("link opener requires one URI")?;
        return run_link_opener(&uri);
    }
    #[cfg(target_os = "macos")]
    if args.next_if(|arg| arg == macos::CONFIG_WATCH_ARG).is_some() {
        if args.next().is_some() {
            return Err("the configuration watcher takes no arguments".into());
        }
        log_to_stderr();
        return macos::run_config_watch();
    }
    #[cfg(target_os = "macos")]
    if args.next_if(|arg| arg == macos::PASTEBOARD_ARG).is_some() {
        if args.next().is_some() {
            return Err("the pasteboard helper takes no arguments".into());
        }
        return macos::run_pasteboard();
    }

    if args.next_if(|arg| arg == "--version").is_some() {
        if args.next().is_some() {
            return Err("--version takes no arguments".into());
        }
        return Ok(writeln!(
            std::io::stdout().lock(),
            "sumie {}",
            env!("CARGO_PKG_VERSION")
        )?);
    }

    if args.next_if(|arg| arg == "config").is_some() {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if args.peek().is_none() {
            return sumie_settings::run();
        }
        let mut stdout = std::io::stdout().lock();
        return match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
            Some("schema") if args.next().is_none() => {
                Ok(writeln!(stdout, "{}", sumie_config::schema_json()?)?)
            }
            Some("show")
                if args.next().is_some_and(|arg| arg == "--defaults") && args.next().is_none() =>
            {
                Ok(write!(stdout, "{}", sumie_config::defaults_toml())?)
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Some("import") => config_import::run(args),
            _ => Err(usage(
                "sumie config [schema | show --defaults | import ghostty]",
            )),
        };
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return run_app(args);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Ok(())
}

fn usage(command: &str) -> Error {
    let language = sumie_config::user_config_path()
        .and_then(|path| sumie_config::load(&path).ok())
        .map(|config| config.language())
        .unwrap_or_default();
    sumie_locale::Locale::from_language(language)
        .text("cli.usage")
        .replace("{command}", command)
        .into()
}

#[cfg(target_os = "linux")]
fn run_link_opener(raw: &std::ffi::OsStr) -> Result<()> {
    use std::ffi::CString;

    use nix::errno::Errno;
    use nix::unistd::execv;

    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")?;
    let uri = raw
        .to_str()
        .and_then(|raw| sumie_core::LinkUri::parse(raw, host.trim_end()))
        .ok_or("invalid link URI")?;
    let uri = CString::new(uri.as_str())?;
    let argv = [c"xdg-open", uri.as_c_str()];
    close_link_opener_fds()?;

    // execvp can run a shell for an executable without a recognized format.
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    let mut lookup_error = Errno::ENOENT;
    for dir in std::env::split_paths(&path) {
        let candidate = CString::new(dir.join("xdg-open").into_os_string().into_encoded_bytes())?;
        match execv(&candidate, &argv) {
            Ok(never) => match never {},
            Err(Errno::ENOENT | Errno::ENOTDIR) => (),
            Err(Errno::EACCES) => lookup_error = Errno::EACCES,
            Err(error) => return Err(error.into()),
        }
    }
    Err(lookup_error.into())
}

#[cfg(target_os = "linux")]
fn close_link_opener_fds() -> Result<()> {
    use std::os::fd::{AsRawFd, RawFd};

    use nix::dir::Dir;
    use nix::fcntl::OFlag;
    use nix::sys::stat::Mode;

    // Only the freshly exec'd opener mode calls this, before it starts threads.
    let mut dir = Dir::open(
        c"/proc/self/fd",
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
        Mode::empty(),
    )?;
    let dir_fd = dir.as_raw_fd();
    let mut inherited = Vec::new();
    for entry in dir.iter() {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        let fd: RawFd = std::str::from_utf8(name)?.parse()?;
        if fd > 2 && fd != dir_fd {
            inherited.push(fd);
        }
    }
    drop(dir);
    for fd in inherited {
        nix::unistd::close(fd)?;
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_app(args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let capture = capture::Options::parse(args)?;
    log_to_stderr();
    app::write_starter();

    #[cfg(target_os = "linux")]
    return linux::run(capture);
    #[cfg(target_os = "macos")]
    return macos::run(capture);
}

/// Log at `RUST_LOG`'s level, or info, to stderr; the settings watcher child shares it.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn log_to_stderr() {
    use tracing_subscriber::filter::LevelFilter;

    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(LevelFilter::INFO);
    // A closed stderr, as after the terminal that started sumie closed, must not end it: the
    // subscriber would report the failed write with `eprintln!`, which panics.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .log_internal_errors(false)
        .with_max_level(level)
        .init();
}
