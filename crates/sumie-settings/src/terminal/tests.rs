use std::{
    os::fd::OwnedFd,
    process::{self, Child, Command, Stdio},
    sync::{PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use nix::{
    pty::openpty,
    sys::termios::{LocalFlags, tcgetattr},
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process, waitid},
    termios::{Winsize, tcsetwinsize},
};

use super::{ENTER, LEAVE, Terminal, run};
use crate::model::Model;

const CASE: &str = "SUMIE_TEST_TERMINAL_EXIT";
const PANIC: &str = "settings terminal panic probe";

#[test]
#[ignore = "run by the PTY exit tests"]
fn child_session() {
    match std::env::var(CASE).as_deref() {
        Ok("panic") => {
            let _terminal = Terminal::enter().unwrap();
            panic!("{PANIC}");
        }
        Ok("signal") => {
            let path = std::env::temp_dir().join(format!("sumie-pty-{}.toml", process::id()));
            run(&mut Model::new(path)).unwrap();
        }
        Ok("save") => {
            let dir = crate::tests::Scratch::new();
            let path = dir.file("sumie.toml", "language = 'en'\n");
            let lock = std::fs::File::open(path.parent().unwrap()).unwrap();
            lock.try_lock().unwrap();
            run(&mut Model::new(path)).unwrap();
        }
        _ => panic!("missing PTY test case"),
    }
}

struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn spawn(case: &str, slave: &OwnedFd) -> Session {
    let duplicate = || Stdio::from(fcntl_dupfd_cloexec(slave, 0).unwrap());
    let _spawning = crate::tests::SPAWN
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    Session(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "terminal::tests::child_session",
                "--ignored",
                "--nocapture",
            ])
            .env(CASE, case)
            .stdin(duplicate())
            .stdout(duplicate())
            .stderr(duplicate())
            .spawn()
            .unwrap(),
    )
}

fn read_until(master: &OwnedFd, output: &mut Vec<u8>, marker: &[u8]) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut buf = [0; 4096];
    while !output.windows(marker.len()).any(|bytes| bytes == marker) {
        let timeout =
            Timespec::try_from(deadline.saturating_duration_since(Instant::now())).unwrap();
        let mut fds = [PollFd::new(master, PollFlags::IN)];
        assert!(
            poll(&mut fds, Some(&timeout)).unwrap() > 0,
            "missing {:?} in {:?}",
            String::from_utf8_lossy(marker),
            String::from_utf8_lossy(output),
        );
        let n = rustix::io::read(master, &mut buf).unwrap();
        assert_ne!(n, 0, "PTY closed before marker");
        output.extend_from_slice(&buf[..n]);
    }
}

/// The slave's settings, without `PENDIN`: XNU sets it when a write turns canonical mode back
/// on, to rescan pending input at the next read, so a restored terminal can show it.
fn settings(pty: &nix::pty::OpenptyResult) -> impl PartialEq + std::fmt::Debug {
    let termios = tcgetattr(&pty.slave).unwrap();
    (
        termios.input_flags,
        termios.output_flags,
        termios.control_flags,
        termios.local_flags - LocalFlags::PENDIN,
        termios.control_chars,
    )
}

fn pty() -> nix::pty::OpenptyResult {
    let pty = openpty(None, None).unwrap();
    fcntl_setfd(&pty.master, FdFlags::CLOEXEC).unwrap();
    fcntl_setfd(&pty.slave, FdFlags::CLOEXEC).unwrap();
    pty
}

#[test]
fn restores_before_panic_diagnostic() {
    let pty = pty();
    let original = settings(&pty);
    let mut child = spawn("panic", &pty.slave);
    let mut output = Vec::new();
    read_until(&pty.master, &mut output, PANIC.as_bytes());
    assert!(!child.0.wait().unwrap().success());
    let diagnostic_at = output
        .windows(PANIC.len())
        .position(|bytes| bytes == PANIC.as_bytes())
        .unwrap();
    assert!(
        output[..diagnostic_at]
            .windows(LEAVE.len())
            .any(|bytes| bytes == LEAVE)
    );
    assert_eq!(settings(&pty), original);
}

#[test]
fn restores_after_signal() {
    for signal in [Signal::INT, Signal::TERM, Signal::HUP] {
        let pty = pty();
        let original = settings(&pty);
        let mut child = spawn("signal", &pty.slave);
        let mut output = Vec::new();
        read_until(&pty.master, &mut output, ENTER);
        assert_ne!(settings(&pty), original);
        kill_process(Pid::from_child(&child.0), signal).unwrap();
        read_until(&pty.master, &mut output, LEAVE);
        assert!(child.0.wait().unwrap().success());
        assert_eq!(settings(&pty), original);
    }
}

#[test]
fn scheme_save_leaves_terminal_responsive() {
    let pty = pty();
    let original = settings(&pty);
    let mut child = spawn("save", &pty.slave);
    let mut output = Vec::new();
    read_until(&pty.master, &mut output, ENTER);
    let start = Instant::now();
    rustix::io::write(&pty.master, b"3\x1b[C").unwrap();
    read_until(&pty.master, &mut output, "Saving colors…".as_bytes());
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "the directory lock delayed repaint"
    );
    kill_process(Pid::from_child(&child.0), Signal::TERM).unwrap();
    read_until(&pty.master, &mut output, LEAVE);
    assert_eq!(settings(&pty), original);
    assert!(child.0.wait().unwrap().success());
}

#[test]
fn restores_keyboard_protocol_after_cancelling_recording() {
    let pty = pty();
    let mut child = spawn("signal", &pty.slave);
    let mut output = Vec::new();
    read_until(&pty.master, &mut output, ENTER);
    rustix::io::write(&pty.master, b"5\r").unwrap();
    read_until(&pty.master, &mut output, b"\x1b[=3u");
    rustix::io::write(&pty.master, b"\x1b[27u").unwrap();
    read_until(&pty.master, &mut output, b"\x1b[=0u");
    rustix::io::write(&pty.master, b"q").unwrap();
    read_until(&pty.master, &mut output, b"\x1b[<u");
    assert!(child.0.wait().unwrap().success());
}

#[test]
fn suspend_restores_terminal_and_resume_repaints_recording() {
    let pty = pty();
    let original = settings(&pty);
    let mut child = spawn("signal", &pty.slave);
    let pid = Pid::from_child(&child.0);
    let mut output = Vec::new();
    read_until(&pty.master, &mut output, ENTER);
    rustix::io::write(&pty.master, b"5\r").unwrap();
    read_until(&pty.master, &mut output, b"\x1b[=3u");

    kill_process(pid, Signal::TSTP).unwrap();
    read_until(&pty.master, &mut output, LEAVE);
    let (send, receive) = mpsc::channel();
    let wait = thread::spawn(move || {
        let status = waitid(WaitId::Pid(pid), WaitIdOptions::STOPPED)
            .unwrap()
            .unwrap();
        let _ = send.send(status.stopped());
    });
    assert!(receive.recv_timeout(Duration::from_secs(5)).unwrap());
    wait.join().unwrap();
    assert_eq!(settings(&pty), original);

    tcsetwinsize(
        &pty.slave,
        Winsize {
            ws_row: 1,
            ws_col: 1,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )
    .unwrap();
    kill_process(pid, Signal::CONT).unwrap();
    output.clear();
    read_until(&pty.master, &mut output, ENTER);
    read_until(
        &pty.master,
        &mut output,
        "\x1b[=3u\x1b[?25l\x1b[H\x1b[K…".as_bytes(),
    );
    assert_ne!(settings(&pty), original);

    kill_process(pid, Signal::TERM).unwrap();
    output.clear();
    read_until(&pty.master, &mut output, LEAVE);
    assert!(child.0.wait().unwrap().success());
    assert_eq!(settings(&pty), original);
}
