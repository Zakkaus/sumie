//! Close and paste confirmations, and a copy with no selection.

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

#[cfg(target_os = "linux")]
#[test]
fn file_drop_uses_focus_at_delivery_before_the_read_completes() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    session
        .apply(Action::Key(TabAction::Open), &mut window, &config)
        .unwrap();
    let target = session.active().id;
    session
        .dispatch_input(Event::FileDrop, &mut window, false, &config)
        .unwrap();
    session
        .apply(Action::Key(TabAction::Cycle(-1)), &mut window, &config)
        .unwrap();
    assert_ne!(session.active().id, target);
    session
        .dispatch_input(
            Event::FileUriList {
                data: b"file:///target".to_vec(),
                generation: window.paste_request.take().unwrap(),
            },
            &mut window,
            false,
            &config,
        )
        .unwrap();
    assert!(session.active().pane.pty.input_fd().is_none());
    assert!(
        session.tabs.as_slice()[1]
            .focused()
            .pane
            .pty
            .input_fd()
            .is_some()
    );
}

#[test]
fn file_drop_search_neither_pastes_nor_confirms() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let id = session.active().id;
    let pane = session.tabs.as_mut_slice()[0].get_mut(id);
    pane.search_action(crate::input::SearchAction::Open, &mut session.view)
        .unwrap();
    let generation = pane.text_recipient.unwrap();
    #[cfg(target_os = "linux")]
    {
        session
            .dispatch_input(Event::FileDrop, &mut window, false, &config)
            .unwrap();
        assert_eq!(window.paste_request, None);
    }
    for bytes in [b"'/a'".as_slice(), b"'/a\nb'"] {
        let event = Event::FilePaste {
            bytes: bytes.to_vec(),
            generation,
        };
        session
            .dispatch_input(event, &mut window, false, &config)
            .unwrap();
        assert!(session.confirmation.is_none());
        assert!(session.active().pane.pty.input_fd().is_none());
    }
}

#[test]
fn file_drop_with_tab_requires_bracketed_paste() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let generation = session.active().text_recipient.unwrap();
    let event = || Event::FilePaste {
        bytes: b"'/a\tb\nc'".to_vec(),
        generation,
    };
    session
        .dispatch_input(event(), &mut window, false, &config)
        .unwrap();
    assert!(session.confirmation.is_none());
    assert!(session.active().pane.pty.input_fd().is_none());
    session.active_mut().pane.terminal.write(b"\x1b[?2004h");
    session
        .dispatch_input(event(), &mut window, false, &config)
        .unwrap();
    assert!(session.confirmation.is_none());
    assert!(session.active().pane.pty.input_fd().is_some());
}

#[cfg(target_os = "linux")]
#[test]
fn file_drop_pastes_once_into_its_original_pane() {
    for (bracketed, expected) in [
        (
            true,
            "1b5b3230307e272f6109622720272f63275c2727640a65ff271b5b3230317e21",
        ),
        (false, "272f6120622720272f63275c2727640d65ff2721"),
    ] {
        let config = sumie_config::Config::default();
        let mut window = TestWindow::default();
        let mut session = session(&mut window, &config);
        let capture = format!(
            "stty raw -echo; printf 'READY\\r\\n'; dd bs=1 count={} 2>/dev/null | \
             od -An -v -tx1 | tr -d ' \\n'; printf '\\r\\n'; read -r _",
            expected.len() / 2
        );
        let pane = &mut session.active_mut().pane;
        *pane = crate::tests::ready_pane(&capture, &std::collections::BTreeMap::new());
        if bracketed {
            pane.terminal.write(b"\x1b[?2004h");
        }
        let generation = session.active().text_recipient.unwrap();
        let original = session.active().id;
        session
            .apply(Action::Key(TabAction::Open), &mut window, &config)
            .unwrap();

        let drop = Event::FileUriList {
            data: if bracketed {
                b"file:///a%09b\r\nfile://localhost/c%27d%0Ae%ff\r\n".to_vec()
            } else {
                b"file:///a%20b\r\nfile://localhost/c%27d%0Ae%ff\r\n".to_vec()
            },
            generation,
        };
        session
            .dispatch_input(drop, &mut window, false, &config)
            .unwrap();
        assert!(session.active().pane.pty.input_fd().is_none());
        if !bracketed {
            let pane = &mut session.tabs.as_mut_slice()[0].get_mut(original).pane;
            assert!(pane.pty.input_fd().is_none());
            session.confirmation_presented = true;
            let confirm = confirmation_key(KeyCode::Enter, LogicalKey::Enter);
            session
                .dispatch_input(confirm, &mut window, true, &config)
                .unwrap();
        }
        let pane = &mut session.tabs.as_mut_slice()[0].get_mut(original).pane;
        pane.terminal.resize(80, 10).unwrap();
        assert!(pane.pty.input_fd().is_some());
        pane.command(PaneCommand::Text(b"!")).unwrap();
        assert!(pane.pty.flush_input().unwrap());
        crate::tests::wait_for_line(pane, expected);
    }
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

#[test]
fn copy_without_a_selection_is_swallowed_and_writes_nothing() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let macos = cfg!(target_os = "macos");
    let copy = || Event::Key {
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
    };
    let pane = &mut session.active_mut().pane;
    let mut routing = crate::input::Routing::default();
    let scope = crate::input::Scope::Single;
    let effect = crate::input::route((0, 0), pane, &mut routing, false, copy(), scope);
    assert_eq!(effect.unwrap(), crate::input::Effect::Copy);
    assert!(
        pane.pty.input_fd().is_none(),
        "the copy chord reached the PTY"
    );
    session.input(copy(), &mut window, false, None).unwrap();
    assert!(
        window.copied.is_empty(),
        "a copy without a selection wrote the clipboard"
    );
}
