//! Opens a new Linux window as its own sumie process. Each Linux process keeps one window; macOS
//! keeps every window in one process.

use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::capture::WORKING_DIRECTORY_ARG;

/// Start a new window whose first shell starts in `cwd`. A detached worker spawns the
/// process and reaps it when it exits, so the caller never waits and no zombie remains.
pub(crate) fn open(cwd: &Path) {
    if let Err(error) = start(cwd) {
        tracing::warn!(%error, "could not open a new window");
    }
}

fn start(cwd: &Path) -> std::io::Result<()> {
    let mut command = command(&std::env::current_exe()?, cwd);
    std::thread::Builder::new()
        .name("sumie-new-window".into())
        .spawn(move || {
            let exit = sumie_pty::spawn(&mut command).and_then(|mut child| child.wait());
            if let Err(error) = exit {
                tracing::warn!(%error, "could not start or reap a new window");
            }
        })?;
    Ok(())
}

/// Runner modes, and launch tokens that were spent on this window and would cost the new one
/// its focus.
const DROPPED: [&str; 5] = [
    "SUMIE_MACOS_CI_RUNNER",
    "SUMIE_MACOS_CI_READBACK",
    "SUMIE_MACOS_CI_PASTEBOARD",
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
];

/// This executable with only the directory: frame limits, screenshots and runner modes stay
/// with this process. The child inherits this process's environment, which no pane changes,
/// and gets its own process group, so a signal for this process's group, such as Ctrl+C in
/// the shell that started it, does not reach it.
fn command(exe: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .arg(WORKING_DIRECTORY_ARG)
        .arg(cwd)
        .stdin(Stdio::null())
        .process_group(0);
    for key in DROPPED {
        command.env_remove(key);
    }
    command
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::capture;

    #[test]
    fn new_window_command_carries_only_the_directory() {
        let command = command(Path::new("/opt/sumie"), Path::new("/work/a b"));
        assert_eq!(command.get_program(), "/opt/sumie");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            [OsStr::new("--working-directory"), OsStr::new("/work/a b")]
        );
        for runner in DROPPED {
            assert!(
                command
                    .get_envs()
                    .any(|(key, value)| key == runner && value.is_none()),
                "{runner}"
            );
        }
        let options = capture::Options::parse(args.into_iter().map(Into::into)).unwrap();
        assert_eq!(options.directory.as_deref(), Some(Path::new("/work/a b")));
        assert_eq!((options.frames, options.screenshot), (None, None));
    }
}
