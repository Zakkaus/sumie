//! Close and paste confirmations, and clipboard shortcuts.

use super::*;

fn confirmation_key(physical: KeyCode, logical: LogicalKey) -> Event {
    Event::Key {
        physical: PhysicalKey::Code(physical),
        logical,
        utf8: None,
        modifiers: KeyModifiers::default(),
        action: KeyAction::Press,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn window_close_uses_osc133_before_foreground_group() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    session.active_mut().pane = crate::tests::ready_pane(
        "set -m; /bin/sh -c 'printf \"READY\\n\"; read -r line'; :",
        &std::collections::BTreeMap::from([("SHELL".into(), "/bin/sh".into())]),
    );
    assert!(!session.request_window_close(&config).unwrap());
    assert!(matches!(
        session.confirmation,
        Some((Confirmation::Window, _))
    ));

    let confirm = || confirmation_key(KeyCode::KeyY, LogicalKey::Character('y'));
    assert!(
        !session
            .dispatch_input(confirm(), &mut window, true, &config)
            .unwrap()
    );
    session.confirmation_presented = true;
    let cancel = confirmation_key(KeyCode::Enter, LogicalKey::Enter);
    assert!(
        !session
            .dispatch_input(cancel, &mut window, true, &config)
            .unwrap()
    );
    assert!(session.confirmation.is_none());

    let terminal = &mut session.active_mut().pane.terminal;
    terminal.write(b"\x1b]133;A\x07$ \x1b]133;B\x07");
    assert!(session.request_window_close(&config).unwrap());
    assert!(session.confirmation.is_none());

    session
        .active_mut()
        .pane
        .terminal
        .write(b"\x1b]133;C\x07running\r\n");
    let disabled =
        sumie_config::Config::from_json(br#"[{"window":{"confirm-close":false}},null]"#).unwrap();
    assert!(session.request_window_close(&disabled).unwrap());
    assert!(!session.request_window_close(&config).unwrap());
    session.confirmation_presented = true;
    assert!(
        session
            .dispatch_input(confirm(), &mut window, true, &config)
            .unwrap()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn exited_pane_does_not_block_window_close() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = &mut session.active_mut().pane;
    *pane = crate::tests::ready_pane(
        "trap '' HUP; sleep 2 & printf 'READY\\n'; read -r line",
        &std::collections::BTreeMap::new(),
    );
    pane.command(PaneCommand::Text(b"\x04")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    wait_ready(pane.pty.exit_fd().unwrap());
    window.ready.exit = true;

    let now = Instant::now();
    let retired = session.service_pty(now, true, &mut window).unwrap();
    assert!(now.elapsed() < EXIT_DRAIN, "exit stalled the event loop");
    assert!(!retired, "retired before the descendant closed the slave");
    assert!(session.request_window_close(&config).unwrap());
    assert!(
        session
            .service_pty(now + EXIT_DRAIN, true, &mut window)
            .unwrap()
    );
    assert!(session.close_exited(&mut window).unwrap());
}

#[test]
fn exit_drain_deadline_keeps_queued_output_without_a_wake() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let state = session.active_mut();
    state.pane = shell_pane("printf final", &config);
    wait_ready(state.pane.pty.output_fd());
    let now = Instant::now();
    state.drain_deadline = Some(now);

    assert!(session.service_pty(now, true, &mut window).unwrap());
    let snapshot = session.active_mut().pane.snapshot().unwrap();
    let text: String = snapshot.rows[0][..5]
        .iter()
        .flat_map(|cell| cell.text.chars())
        .collect();
    assert_eq!(text, "final");
}

#[test]
fn tab_and_pane_close_wait_for_confirmation() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    session
        .apply(Action::Key(TabAction::Open), &mut window, &config)
        .unwrap();
    session
        .apply(
            Action::Pane(PaneAction::Split(sumie_core::splits::Axis::Horizontal)),
            &mut window,
            &config,
        )
        .unwrap();
    session
        .active_mut()
        .pane
        .terminal
        .write(b"\x1b]133;A\x07$ \x1b]133;C\x07running\r\n");
    let index = session.tabs.active_index().unwrap();
    let running = session.active().id;
    session
        .apply(Action::Close(index), &mut window, &config)
        .unwrap();
    assert_eq!(session.tabs.as_slice().len(), 2);
    session.confirmation_presented = true;
    let cancel = || confirmation_key(KeyCode::Enter, LogicalKey::Enter);
    assert!(
        !session
            .dispatch_input(cancel(), &mut window, true, &config)
            .unwrap()
    );
    assert_eq!(session.tabs.as_slice().len(), 2);
    session
        .apply(Action::Key(TabAction::Close), &mut window, &config)
        .unwrap();
    assert_eq!(session.active().id, running);
    session.confirmation_presented = true;
    assert!(
        !session
            .dispatch_input(cancel(), &mut window, true, &config)
            .unwrap()
    );
    assert_eq!(session.active().id, running);
    session
        .apply(Action::Key(TabAction::Close), &mut window, &config)
        .unwrap();
    session.confirmation_presented = true;
    let confirm = confirmation_key(KeyCode::KeyY, LogicalKey::Character('y'));
    assert!(
        !session
            .dispatch_input(confirm, &mut window, true, &config)
            .unwrap()
    );
    assert_ne!(session.active().id, running);
    assert_eq!(session.tabs.as_slice().len(), 2);
    assert_eq!(session.tabs.as_slice()[index].panes.len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn shell_exit_retires_busy_pane_without_confirmation() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = &mut session.active_mut().pane;
    *pane = crate::tests::ready_pane(
        "printf '\\033]133;A\\007\\033]133;C\\007READY\\n'; read -r line",
        &std::collections::BTreeMap::new(),
    );
    assert_eq!(pane.terminal.semantic_prompt().unwrap(), Some(false));
    pane.command(PaneCommand::Text(b"\n")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    wait_ready(pane.pty.exit_fd().unwrap());
    window.ready.exit = true;
    // The reader may not have seen EOF yet when the child is reaped; the drain deadline ends it.
    let now = Instant::now();
    session.service_pty(now, true, &mut window).unwrap();
    assert!(
        session
            .service_pty(now + EXIT_DRAIN, true, &mut window)
            .unwrap()
    );
    assert!(session.close_exited(&mut window).unwrap());
    assert!(session.confirmation.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn multiline_paste_waits_unless_bracketed() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    session.active_mut().pane = crate::tests::ready_pane(
        "stty -echo; printf 'READY\\n'; read -r a; read -r b; printf 'INPUT:%s,%s\\n' \"$a\" \"$b\"; read -r c",
        &std::collections::BTreeMap::new(),
    );
    let generation = session.routing.generation;
    let paste = |text: &str| Event::ClipboardText {
        text: text.into(),
        generation,
    };
    session
        .dispatch_input(paste("cancel\rthis\r"), &mut window, false, &config)
        .unwrap();
    assert!(session.active().pane.pty.input_fd().is_none());
    let cancel = confirmation_key(KeyCode::Escape, LogicalKey::Escape);
    session
        .dispatch_input(cancel, &mut window, true, &config)
        .unwrap();
    assert!(session.active().pane.pty.input_fd().is_none());

    session
        .dispatch_input(paste("first\nsecond\n"), &mut window, false, &config)
        .unwrap();
    assert!(session.active().pane.pty.input_fd().is_none());
    session.confirmation_presented = true;
    let confirm = confirmation_key(KeyCode::Enter, LogicalKey::Enter);
    session
        .dispatch_input(confirm, &mut window, true, &config)
        .unwrap();
    let pane = &mut session.active_mut().pane;
    assert!(pane.pty.flush_input().unwrap());
    crate::tests::wait_for_line(pane, "INPUT:first,second");

    pane.terminal.write(b"\x1b[?2004h");
    session
        .dispatch_input(paste("bracketed\npaste"), &mut window, false, &config)
        .unwrap();
    assert!(session.active().pane.pty.input_fd().is_some());
}

#[test]
fn rejected_paste_shows_a_localized_banner_without_the_clipboard_payload() {
    let mut window = TestWindow::default();
    let config = sumie_config::Config::from_json(br#"[{"language":"zh-TW"},null]"#).unwrap();
    let mut app = crate::app::App::new(
        PRESENTED,
        crate::capture::Options::default(),
        config,
        None,
        Environment::new([]).unwrap(),
    );
    app.session = Some(session(&mut window, &app.config));
    let mut wake = crate::app::Wake::new(crate::app::animation::tests::Clock::default());
    let session = app.session.as_mut().unwrap();
    let pane = session.active_mut();
    let (id, generation) = (pane.id, pane.text_recipient.unwrap());
    pane.pane.terminal.write(b"\x1b[?2004h");
    // The rejection reaches the first pane after focus moved to a new split.
    let split = Action::Pane(PaneAction::Split(sumie_core::splits::Axis::Horizontal));
    session.apply(split, &mut window, &app.config).unwrap();
    let paste = Event::ClipboardText {
        text: "x".repeat(sumie_pty::INPUT_LIMIT - 1),
        generation,
    };
    session
        .dispatch_input(paste, &mut window, false, &app.config)
        .unwrap();
    app.frame(&mut window, &mut wake).unwrap();
    let session = app.session.as_mut().unwrap();
    assert!(
        session
            .view
            .frame(false, |_| None)
            .panes
            .all(|pane| pane.draw.image_exclusions[0].is_none())
    );
    assert!(session.focus_pane(id, &mut window).unwrap());
    assert!(session.active().pane.pty.input_fd().is_none());
    app.frame(&mut window, &mut wake).unwrap();
    let session = app.session.as_mut().unwrap();
    let painted = session.view.draw_list(false).glyphs.to_vec();
    let snapshot = session
        .active_mut()
        .pane
        .terminal
        .render_snapshot()
        .unwrap();
    session
        .view
        .build(&snapshot, None, &[], Some("輸入佇列已滿，未貼上"), false);
    assert_eq!(painted, session.view.draw_list(false).glyphs);
    session.paste_notice.as_mut().unwrap().1 = Instant::now();
    app.frame(&mut window, &mut wake).unwrap();
    let view = &app.session.as_ref().unwrap().view;
    assert!(view.draw_list(false).image_exclusions[0].is_none());
}

fn copy_key() -> Event {
    let macos = cfg!(target_os = "macos");
    Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyC),
        logical: LogicalKey::Character('c'),
        utf8: None,
        modifiers: KeyModifiers {
            super_key: macos,
            control: !macos,
            shift: !macos,
            ..KeyModifiers::default()
        },
        action: KeyAction::Press,
    }
}

#[test]
fn copy_without_a_selection_is_swallowed_and_writes_nothing() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = &mut session.active_mut().pane;
    let mut routing = crate::input::Routing::default();
    let scope = crate::input::Scope::Single;
    let effect = crate::input::route((0, 0), pane, &mut routing, false, copy_key(), scope);
    assert_eq!(effect.unwrap(), crate::input::Effect::Copy);
    assert!(
        pane.pty.input_fd().is_none(),
        "the copy chord reached the PTY"
    );
    session.input(copy_key(), &mut window, false, None).unwrap();
    assert!(
        window.copied.is_empty(),
        "a copy without a selection wrote the clipboard"
    );
}

#[test]
fn rectangular_drag_highlights_and_copies_whole_cells() {
    use crate::platform::{PointerEvent, PointerPhase};

    let mut window = TestWindow::default();
    let config = sumie_config::Config::from_json(
        br##"[{"colors":{"background":"#000000","selection-background":"#ffffff"}},null]"##,
    )
    .unwrap();
    let mut session = session(&mut window, &config);
    let [width, height] = session.view.cell;
    let [pad_x, pad_y] = session.view.pane_padding();
    let rect = session.active().rect;
    let cols = session.view.pane_size(rect).cols;
    let terminal = &mut session.active_mut().pane.terminal;
    terminal.write(&b"history\r\n".repeat(512));
    terminal.write(b"\x1b[2J\x1b[H");
    let text = format!("\x1b[?7hab中  \x1b[1;{cols}Hxa文B界z\r\nab   q\r\nz");
    terminal.write(text.as_bytes());
    draw_surface(&mut session, &mut window, PRESENTED);

    for (phase, column, row) in [
        (PointerPhase::Press(Button::Left, 1), 2, 3),
        (PointerPhase::Motion, 4, 0),
        (PointerPhase::Release(Button::Left), 4, 0),
    ] {
        let event = Event::Pointer(PointerEvent {
            phase,
            position: Position::DevicePx(
                f64::from(rect.x + pad_x + column * width + 1),
                f64::from(rect.y + pad_y + row * height + 1),
            ),
            modifiers: KeyModifiers {
                control: true,
                alt: true,
                ..KeyModifiers::default()
            },
        });
        session.input(event, &mut window, false, None).unwrap();
    }

    draw_surface(&mut session, &mut window, PRESENTED);
    let backgrounds = session
        .view
        .frame(false, |_| None)
        .panes
        .next()
        .unwrap()
        .draw
        .backgrounds;
    for (row, selected) in [2..=4, 1..=5, 2..=4, 2..=4, 7..=7].into_iter().enumerate() {
        for column in 0..7 {
            let shade = if selected.contains(&column) { 255 } else { 0 };
            assert_eq!(
                backgrounds[row * usize::from(cols) + column],
                [shade, shade, shade, 255],
                "row {row}, column {column}"
            );
        }
    }
    let text = "中\n文B界\n\n";
    if cfg!(target_os = "linux") {
        assert_eq!(std::mem::take(&mut window.copied), [text]);
    } else {
        assert_eq!(window.copied, [] as [&str; 0]);
    }
    session.input(copy_key(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, [text]);
    assert!(session.active().pane.pty.input_fd().is_none());
}

#[test]
fn rectangle_modifiers_hide_link_actions() {
    let uri = "https://ex.io/actual";
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &sumie_config::Config::default());
    session
        .active_mut()
        .pane
        .terminal
        .write(format!("\x1b]8;;{uri}\x1b\\label\x1b]8;;\x1b\\").as_bytes());
    draw_surface(&mut session, &mut window, PRESENTED);
    let rect = session.active().rect;
    let [pad_x, pad_y] = session.view.pane_padding();
    let position = Position::DevicePx(f64::from(rect.x + pad_x + 1), f64::from(rect.y + pad_y + 1));
    let mac = cfg!(target_os = "macos");
    let link = KeyModifiers {
        control: !mac,
        super_key: mac,
        ..KeyModifiers::default()
    };
    session
        .input(
            Event::PointerEntered {
                position,
                modifiers: link,
            },
            &mut window,
            false,
            None,
        )
        .unwrap();
    let rectangle = KeyModifiers {
        control: true,
        alt: true,
        ..link
    };
    for (modifiers, preview) in [(link, Some(uri)), (rectangle, None), (link, Some(uri))] {
        session
            .input(Event::ModifiersChanged(modifiers), &mut window, false, None)
            .unwrap();
        session.update_link_hover(&mut window, false, true).unwrap();
        assert_eq!(session.active().hover.highlight().target, preview);
        assert!(matches!(
            (&window.pointer_icon, preview),
            (Some(CursorIcon::Pointer), Some(_)) | (Some(CursorIcon::Text), None)
        ));
    }
}
