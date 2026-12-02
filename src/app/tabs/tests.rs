use std::{ffi::OsStr, os::fd::BorrowedFd, time::Duration};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use sumie_core::notify::Notification;
use sumie_core::{KeyAction, KeyCode, KeyModifiers, PhysicalKey};
use sumie_pty::{Command, Size, SpawnOptions};
use sumie_render::SurfaceFrame;

use super::*;
use crate::{
    frame_window::FrameWindow,
    login::Environment,
    pane::LocalPane,
    platform::{CaretBounds, CursorIcon, ExitWatches, LogicalKey, LogicalRect, PaneWatches, Ready},
};

#[test]
fn middle_click_on_a_tab_closes_it_and_captures_release() {
    let mut pointer = BarPointer::default();
    assert!(matches!(
        pointer.route(Some(TabHit::Tab(1)), true, Phase::Press(Button::Middle, 0)),
        Break(Some(Action::Close(1)))
    ));
    assert!(matches!(
        pointer.route(None, false, Phase::Release(Button::Middle)),
        Break(None)
    ));
}

#[test]
fn wheel_counts_whole_notches_and_keeps_the_remainder() {
    let mut pointer = BarPointer::default();
    for (delta, expected) in [(375., 3), (105., 1), (-90., 0), (-150., -2)] {
        let steps = match pointer.route(None, true, Phase::Wheel(delta)) {
            Break(Some(Action::Key(TabAction::Cycle(steps)))) => steps,
            Break(None) => 0,
            _ => panic!("wheel did not stay on the tab bar"),
        };
        assert_eq!(steps, expected);
    }
}

#[derive(Default)]
struct TestWindow {
    ready: Ready,
    clipboard: Vec<Option<Vec<u8>>>,
    copied: Vec<String>,
    paste_request: Option<u64>,
    menus: Vec<Option<String>>,
    notifications: Vec<Notification>,
    ime_rects: Vec<LogicalRect>,
    new_windows: Vec<std::path::PathBuf>,
    #[cfg(target_os = "macos")]
    quits: usize,
}

impl FrameWindow for TestWindow {
    fn frame_slot_available(&self) -> bool {
        true
    }
    fn arm_frame_callback(&mut self) {}
}

impl ExitWatches for TestWindow {
    fn take_exit_ready(&mut self, _: u64) -> bool {
        false
    }
    fn unregister(&mut self, _: u64) {}
}

impl PaneWatches for TestWindow {
    fn register_pane(&mut self, _: u64, _: BorrowedFd<'_>, _: BorrowedFd<'_>) -> Result<()> {
        Ok(())
    }
    fn take_ready(&mut self, _: u64) -> Ready {
        std::mem::take(&mut self.ready)
    }
    fn watch_input(&mut self, _: u64, _: Option<BorrowedFd<'_>>) -> Result<()> {
        Ok(())
    }
    fn stop_output(&mut self, _: u64) {}
    fn stop_exit(&mut self, _: u64) {}
    fn watch_blink(&mut self, _: u64, _: bool) -> Result<()> {
        Ok(())
    }
    fn reset_blink(&mut self, _: u64) {}
    fn cursor_hidden(&self, _: u64) -> bool {
        false
    }
    fn retire_pane(&mut self, _: u64) {}
}

impl WindowOps for TestWindow {
    fn click_interval() -> Option<u32> {
        None
    }
    fn hostname() -> Result<String> {
        Ok(String::new())
    }
    fn logical_rect(bounds: CaretBounds) -> Option<LogicalRect> {
        crate::view::surface_logical_rect(bounds)
    }
    fn recover_frame_slot(&mut self) {}
    fn set_cursor_rectangle(&mut self, rect: LogicalRect) {
        self.ime_rects.push(rect);
    }
    fn set_pointer_icon(&mut self, _: CursorIcon) {}
    fn set_input_generation(&mut self, _: u64, _: u64) {}
    fn read_clipboard(&mut self, recipient: u64) {
        self.paste_request = Some(recipient);
    }
    fn read_primary(&mut self, _: u64) {}
    fn write_clipboard(&mut self, text: String, _: bool) {
        self.copied.push(text);
    }
    fn show_context_menu(&mut self, selection: Option<String>) {
        self.menus.push(selection);
    }
    fn write_terminal_clipboard(&mut self, bytes: Option<Vec<u8>>) {
        self.clipboard.push(bytes);
    }
    fn queue_title(&mut self, _: String) {}
    fn open_window(&mut self, cwd: &std::path::Path) {
        self.new_windows.push(cwd.to_owned());
    }
    #[cfg(target_os = "macos")]
    fn quit(&mut self) {
        self.quits += 1;
    }
    fn notify(&mut self, request: Notification) {
        self.notifications.push(request);
    }
    fn set_background_effects(&mut self, _: Option<[u8; 4]>, _: crate::platform::Effects) -> bool {
        false
    }
    fn background_commit_needed(&self) -> bool {
        false
    }
}

fn session(window: &mut TestWindow, config: &sumie_config::Config) -> Session {
    let environment = Environment::new([("SHELL".into(), "/bin/cat".into())]).unwrap();
    Session::new(
        (120, [640, 320], [640, 320]),
        None,
        window,
        PaneHost::new(environment, 4096, None, false),
        String::new(),
        config,
    )
    .unwrap()
}

fn wait_ready(fd: BorrowedFd<'_>) {
    let timeout = Timespec::try_from(Duration::from_secs(5)).unwrap();
    assert_eq!(
        poll(
            &mut [PollFd::from_borrowed_fd(fd, PollFlags::IN)],
            Some(&timeout)
        )
        .unwrap(),
        1
    );
}

#[cfg(target_os = "linux")]
#[test]
fn paste_shortcut_restores_a_missing_recipient() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    session.active_mut().text_recipient = None;
    let macos = cfg!(target_os = "macos");
    let event = Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyV),
        logical: LogicalKey::Character('v'),
        utf8: None,
        modifiers: KeyModifiers {
            super_key: macos,
            control: !macos,
            shift: !macos,
            ..KeyModifiers::default()
        },
        action: KeyAction::Press,
    };
    session.input(event, &mut window, false, None).unwrap();
    session
        .input(
            Event::ClipboardText {
                text: "paste".into(),
                generation: window.paste_request.unwrap(),
            },
            &mut window,
            false,
            None,
        )
        .unwrap();
    let pane = &mut session.active_mut().pane;
    pane.command(PaneCommand::Text(b"\n")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    crate::tests::wait_for_line(pane, "paste");
}

#[test]
fn rejected_key_and_ime_commit_ring_the_input_bell() {
    use sumie_pty::INPUT_LIMIT;

    let mut window = TestWindow::default();
    let config = sumie_config::Config::default();
    let generation = session(&mut window, &config)
        .active()
        .text_recipient
        .unwrap();
    let draws_flash = |view: &mut View| {
        view.begin_frame([], [0; 3]);
        view.end_frame(false);
        view.frame(true, |_| None)
            .fills
            .iter()
            .any(|fill| fill.color[3] != 0)
    };
    let key = Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyA),
        logical: LogicalKey::Character('a'),
        utf8: Some("a".into()),
        modifiers: KeyModifiers::default(),
        action: KeyAction::Press,
    };
    let commit = Event::ImeCommit {
        text: "水".into(),
        recipient: generation,
    };
    for (event, rejected) in [(key, "rejected key"), (commit, "rejected IME commit")] {
        let mut session = session(&mut window, &config);
        session
            .active_mut()
            .pane
            .pty
            .enqueue_input(&vec![b'x'; INPUT_LIMIT])
            .unwrap();
        session.input(event, &mut window, false, None).unwrap();
        assert!(draws_flash(&mut session.view), "{rejected}");
    }
}

#[test]
fn a_query_reply_over_the_input_limit_is_dropped_whole() {
    use sumie_pty::INPUT_LIMIT;

    let mut window = TestWindow::default();
    for queued in [0, INPUT_LIMIT - 1] {
        let mut session = session(&mut window, &sumie_config::Config::default());
        let pane = &mut session.active_mut().pane;
        pane.pty.enqueue_input(&vec![b'x'; queued]).unwrap();
        // Primary device attributes, whose reply needs more than the one free byte.
        pane.terminal.write(b"\x1b[c");
        pane.drain_output().unwrap();
        let room = INPUT_LIMIT - queued;
        assert_eq!(
            pane.pty.enqueue_input(&vec![b'!'; room]).is_ok(),
            queued > 0
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn queued_ime_commit_reaches_the_original_pane() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let original = session.active().id;
    let commit = Event::ImeCommit {
        text: "original".into(),
        recipient: session.active().text_recipient.unwrap(),
    };
    session
        .apply(Action::Key(TabAction::Open), &mut window, &config)
        .unwrap();
    assert_ne!(session.active().id, original);
    session.input(commit, &mut window, false, None).unwrap();
    assert!(session.active().pane.pty.input_fd().is_none());

    let pane = &mut session.tabs.as_mut_slice()[0].get_mut(original).pane;
    assert!(pane.pty.input_fd().is_some());
    pane.command(PaneCommand::Text(b"\n")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    crate::tests::wait_for_line(pane, "original");
}

#[test]
fn the_search_prompt_is_in_the_interface_language() {
    let mut session = session(&mut TestWindow::default(), &sumie_config::Config::default());
    let id = session.active().id;
    let pane = session.tabs.as_mut_slice()[0].get_mut(id);
    pane.search_action(crate::input::SearchAction::Open, &mut session.view)
        .unwrap();
    pane.prepare_search_view(&mut session.view, sumie_config::Language::ZhTw)
        .unwrap();
    assert_eq!(session.view.search_bar.as_deref(), Some("搜尋：\t0/0"));
    let end = "搜尋：".len();
    assert_eq!(session.view.search_selection, end..end);
}

#[test]
fn an_ime_commit_for_a_closed_recipient_is_logged_once() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut window = TestWindow::default();
    let mut session = session(&mut window, &sumie_config::Config::default());
    let commit = Event::ImeCommit {
        text: "水".into(),
        recipient: session.active().text_recipient.unwrap() + 1,
    };
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        session.input(commit, &mut window, false, None).unwrap();
    });
    assert!(session.active().pane.pty.input_fd().is_none());
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert_eq!(
        log.matches("IME commit for a closed recipient").count(),
        1,
        "{log}"
    );
}

fn draw_surface(session: &mut Session, window: &mut TestWindow, frame: SurfaceFrame) {
    session.refresh_visible(None, window).unwrap();
    let target = super::super::DrawTarget::Frame(frame);
    let options = crate::capture::Options::default();
    session
        .draw(
            target,
            window,
            &options,
            None,
            true,
            sumie_config::Language::default(),
        )
        .unwrap();
}

const PRESENTED: SurfaceFrame = SurfaceFrame::Presented { suboptimal: false };

#[test]
fn ime_rectangle_waits_for_presentation() {
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &sumie_config::Config::default());
    session.view.preedit = "中文".into();
    for (offset, frame, updates) in [
        (0, PRESENTED, 1),
        (3, SurfaceFrame::Timeout, 1),
        (3, PRESENTED, 2),
    ] {
        session.view.preedit_cursor = Some((offset, offset));
        session.active_mut().frame_dirty = true;
        draw_surface(&mut session, &mut window, frame);
        assert_eq!(window.ime_rects.len(), updates);
    }
    assert_eq!(
        window.ime_rects[1].x - window.ime_rects[0].x,
        2 * session.view.cell[0].cast_signed()
    );
}

#[test]
fn zoomed_out_pane_can_notify_from_the_active_tab() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let first = session.active().id;
    session
        .apply(
            Action::Pane(PaneAction::Split(sumie_core::splits::Axis::Horizontal)),
            &mut window,
            &config,
        )
        .unwrap();
    let focused = session.active().id;
    assert_ne!(first, focused);
    let now = Instant::now();
    for (i, (frame, count)) in [
        (PRESENTED, 0),
        (PRESENTED, 1),
        (SurfaceFrame::Timeout, 2),
        (PRESENTED, 2),
    ]
    .into_iter()
    .enumerate()
    {
        if matches!(i, 1 | 2) {
            session
                .pane_action(PaneAction::Zoom, focused, &mut window, &config)
                .unwrap();
        }
        draw_surface(&mut session, &mut window, frame);
        session
            .tabs
            .active_mut()
            .unwrap()
            .get_mut(first)
            .pane
            .terminal
            .write(b"\x1b]9;hidden pane\x07");
        window.ready.output = true;
        session
            .service_pty(now + Duration::from_secs(6 * i as u64), true, &mut window)
            .unwrap();
        assert_eq!(window.notifications.len(), count);
    }
}

fn shell_pane(script: &str, config: &sumie_config::Config) -> LocalPane {
    let args = ["-c".into(), script.into()];
    LocalPane::spawn(
        SpawnOptions::new(
            Command::Argv {
                program: OsStr::new("/bin/sh"),
                args: &args,
            },
            &std::collections::BTreeMap::new(),
            Size {
                cols: 40,
                rows: 10,
                width_px: 480,
                height_px: 240,
            },
        ),
        [12, 24],
        config,
    )
    .unwrap()
}

#[test]
fn tracked_thumbnail_click_survives_motion_within_the_cell() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    pane.pane = shell_pane("printf '\\033[?1002;1006h'; exec cat", &config);
    wait_ready(pane.pane.pty.output_fd());
    pane.pane.drain_output().unwrap();
    assert!(pane.pane.terminal.mouse_modes().unwrap().0);
    let pixels = "AAAA".repeat(12 * 80);
    pane.pane
        .terminal
        .write(format!("\x1b_Ga=T,i=7,f=24,s=12,v=80,q=2;{pixels}\x1b\\").as_bytes());
    let rect = pane.rect;
    draw_surface(&mut session, &mut window, PRESENTED);
    let grid = session.view.pane_grid(rect);
    let [x, y] = [grid.x, grid.y];
    let bounds = sumie_render::PixelRect {
        origin: [x.cast_signed(), y.cast_signed()],
        size: [6, 72],
    };
    session.view.images_presented([(0, 0, bounds)].into_iter());
    for (phase, dx) in [
        (Phase::Press(Button::Left, 0), 1),
        (Phase::Motion, 2),
        (Phase::Release(Button::Left), 2),
    ] {
        let pointer = PointerEvent {
            phase,
            position: Position::DevicePx(f64::from(x + dx), f64::from(y + 1)),
            modifiers: KeyModifiers::default(),
        };
        session
            .input(Event::Pointer(pointer), &mut window, false, None)
            .unwrap();
        assert!(session.active().pane.pty.input_fd().is_none());
    }
    assert!(session.active().viewer.is_some());
}

#[test]
fn exit_readiness_keeps_final_terminal_clipboard_write() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = &mut session.active_mut().pane;
    *pane = shell_pane("read -r line; printf '\\033]52;c;ZmluYWw=\\007'", &config);
    pane.command(PaneCommand::Text(b"\x04")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    // The exit report can come before the reader has delivered the last output.
    wait_ready(pane.pty.exit_fd().unwrap());
    window.ready = Ready {
        output: false,
        exit: true,
        input: false,
    };

    let now = Instant::now();
    while !session.service_pty(now, true, &mut window).unwrap() {
        wait_ready(session.active().pane.pty.output_fd());
        window.ready.output = true;
    }
    assert_eq!(window.clipboard, [Some(b"final".to_vec())]);
    assert!(session.close_exited(&mut window).unwrap());
}

#[test]
fn settings_recording_takes_shortcuts_only_while_its_child_reports_keys() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let state = session.active_mut();
    state.launch = Launch::Settings;
    // The settings TUI's entry and recorder modes.
    state.pane.terminal.write(b"\x1b[?1049h\x1b[>0u\x1b[=3u");
    let macos = cfg!(target_os = "macos");
    // The new-tab shortcut: Ctrl+Shift+T on Linux, Cmd+T on macOS.
    let new_tab = |action| Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyT),
        logical: LogicalKey::Character(if macos { 't' } else { 'T' }),
        utf8: None,
        modifiers: KeyModifiers {
            super_key: macos,
            control: !macos,
            shift: !macos,
            ..KeyModifiers::default()
        },
        action,
    };
    let press = |session: &mut Session, window: &mut TestWindow| {
        let action = session.input(new_tab(KeyAction::Press), window, false, None);
        session
            .input(new_tab(KeyAction::Release), window, false, None)
            .unwrap();
        matches!(action.unwrap(), Some(Action::Key(TabAction::Open)))
    };

    assert!(!press(&mut session, &mut window), "recording");
    assert!(session.active().pane.pty.input_fd().is_some());

    let pane = &mut session.active_mut().pane;
    pane.terminal.write(b"\x1b[=0u");
    assert!(press(&mut session, &mut window), "after recording");

    // The child exits while recording, and its pane waits for retirement.
    let pane = &mut session.active_mut().pane;
    pane.terminal.write(b"\x1b[=3u");
    pane.command(PaneCommand::Text(b"\n\x04")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    wait_ready(pane.pty.exit_fd().unwrap());
    window.ready = Ready {
        output: true,
        exit: true,
        input: false,
    };
    session
        .service_pty(Instant::now(), true, &mut window)
        .unwrap();
    assert!(press(&mut session, &mut window), "after the child exited");
}

#[test]
fn exit_drain_waits_for_the_end_of_output() {
    let mut pane = shell_pane("sleep 0.05; printf final", &sumie_config::Config::default());
    let mut bytes = 0;
    loop {
        wait_ready(pane.pty.output_fd());
        let (drained, eof) = pane.drain_output().unwrap();
        bytes += drained;
        if eof {
            break;
        }
    }
    assert_eq!(bytes, 5);
}

mod confirm;
mod copy;
mod menu;
mod scroll;
mod window;
