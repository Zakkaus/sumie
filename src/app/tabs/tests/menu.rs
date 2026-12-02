//! The context menu: its own items follow the selection, a right press opens it with the
//! selected text unless the program tracks the mouse, and its choices act as the shortcuts do.

use sumie_core::{
    CellPosition,
    mouse::{SelectStep, SelectionUnit},
};

use super::*;
use crate::platform::MenuItem;

#[test]
fn context_menu_items_follow_the_selection() {
    assert_eq!(MenuItem::for_selection(false), [MenuItem::Paste]);
    assert_eq!(
        MenuItem::for_selection(true),
        [MenuItem::Copy, MenuItem::Paste]
    );
}

fn select_hello(session: &mut Session) {
    let pane = session.active_mut();
    pane.pane.terminal.write(b"hello world");
    let cell = |column| CellPosition { row: 0, column };
    pane.select(SelectStep::Begin(SelectionUnit::Cell), cell(0))
        .unwrap();
    pane.select(SelectStep::Drag(SelectionUnit::Cell), cell(4))
        .unwrap();
}

#[test]
fn context_menu_choices_copy_and_paste_as_the_shortcuts_do() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let mut choose = |session: &mut Session, item| {
        session
            .input(Event::ContextMenuItem(item), &mut window, false, None)
            .unwrap();
    };
    choose(&mut session, MenuItem::Copy);
    select_hello(&mut session);
    choose(&mut session, MenuItem::Copy);
    choose(&mut session, MenuItem::Paste);
    assert_eq!(window.copied, ["hello"]);
    assert!(window.paste_request.is_some());
    assert!(session.active().pane.pty.input_fd().is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn a_right_press_opens_the_menu_with_the_selected_text_unless_tracked() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    draw_surface(&mut session, &mut window, PRESENTED);
    let grid = session.view.pane_grid(session.active().rect);
    let press = |session: &mut Session, window: &mut TestWindow, button, modifiers| {
        let pointer = PointerEvent {
            phase: Phase::Press(button, 0),
            position: Position::DevicePx(f64::from(grid.x + 1), f64::from(grid.y + 1)),
            modifiers,
        };
        session
            .input(Event::Pointer(pointer), window, false, None)
            .unwrap();
    };
    let control = KeyModifiers {
        control: true,
        ..KeyModifiers::default()
    };
    press(
        &mut session,
        &mut window,
        Button::Right,
        KeyModifiers::default(),
    );
    select_hello(&mut session);
    press(&mut session, &mut window, Button::Left, control);
    assert_eq!(window.menus, [None, Some("hello".to_owned())]);
    // A program that tracks the mouse gets the press instead.
    let pane = session.active_mut();
    pane.pane = shell_pane("printf '\\033[?1000h'; exec cat", &config);
    wait_ready(pane.pane.pty.output_fd());
    pane.pane.drain_output().unwrap();
    assert!(pane.pane.terminal.mouse_modes().unwrap().0);
    press(
        &mut session,
        &mut window,
        Button::Right,
        KeyModifiers::default(),
    );
    assert_eq!(window.menus.len(), 2);
}
