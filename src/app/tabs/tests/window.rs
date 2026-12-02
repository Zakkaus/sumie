//! The new-window shortcut and the directory the new window's first shell starts in.

use super::*;

#[test]
fn new_window_shortcut_starts_in_the_focused_pane_directory() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let macos = cfg!(target_os = "macos");
    // Ctrl+Shift+N on Linux, Cmd+N on macOS.
    let new_window = |action| Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyN),
        logical: LogicalKey::Character(if macos { 'n' } else { 'N' }),
        utf8: None,
        modifiers: KeyModifiers {
            super_key: macos,
            control: !macos,
            shift: !macos,
            ..KeyModifiers::default()
        },
        action,
    };
    let action = session.input(new_window(KeyAction::Press), &mut window, false, None);
    session
        .input(new_window(KeyAction::Release), &mut window, false, None)
        .unwrap();
    assert!(matches!(action.unwrap(), Some(Action::NewWindow)));

    let home = std::env::home_dir().unwrap();
    assert_eq!(session.inherited_cwd(), home);
    session
        .apply(Action::NewWindow, &mut window, &config)
        .unwrap();
    assert_eq!(window.new_windows, std::slice::from_ref(&home));
    let first = session.active().id;
    session
        .apply(
            Action::Pane(PaneAction::Split(sumie_core::splits::Axis::Horizontal)),
            &mut window,
            &config,
        )
        .unwrap();
    let tab = session.tabs.active_mut().unwrap();
    tab.get_mut(first).directory.path = Some("/".into());
    let reported = std::env::temp_dir();
    session.active_mut().directory.path = Some(reported.clone());
    assert_eq!(session.inherited_cwd(), reported);
    // A reported directory that no longer exists falls back to $HOME.
    session.active_mut().directory.path = Some(reported.join("sumie-no-such-directory"));
    assert_eq!(session.inherited_cwd(), home);
}

#[test]
fn a_new_window_first_shell_starts_in_the_passed_directory() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let environment = Environment::new([("SHELL".into(), "/bin/cat".into())]).unwrap();
    let cwd = std::env::temp_dir();
    let session = Session::new(
        (120, [640, 320], [640, 320]),
        Some(&cwd),
        &mut window,
        PaneHost::new(environment, 4096, None, false),
        String::new(),
        &config,
    )
    .unwrap();
    let label = cwd.file_name().unwrap().to_string_lossy();
    assert_eq!(session.active().directory.label, label);
}
