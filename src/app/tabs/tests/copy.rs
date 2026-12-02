//! A selection stays on its text while the view moves, so Copy still copies it.

use sumie_core::{
    CellPosition,
    mouse::{SelectStep, SelectionUnit},
};

use super::*;

fn key(physical: KeyCode, logical: LogicalKey, modifiers: KeyModifiers) -> Event {
    Event::Key {
        physical: PhysicalKey::Code(physical),
        logical,
        utf8: None,
        modifiers,
        action: KeyAction::Press,
    }
}

fn copy() -> Event {
    let macos = cfg!(target_os = "macos");
    let modifiers = KeyModifiers {
        super_key: macos,
        control: !macos,
        shift: !macos,
        ..KeyModifiers::default()
    };
    key(KeyCode::KeyC, LogicalKey::Character('c'), modifiers)
}

#[test]
fn a_selection_survives_scrolling_and_new_output() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    let rows = pane.pane.terminal.snapshot().unwrap().len();
    pane.pane.terminal.write(b"keep me\r\n");
    pane.pane
        .terminal
        .write("x\r\n".repeat(rows + 5).as_bytes());
    // Select "keep" in the history, then return to the bottom.
    pane.pane
        .terminal
        .scroll_rows(-i32::try_from(rows).unwrap())
        .unwrap();
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    let row = (0..rows)
        .find(|&row| pane.snapshot.as_ref().unwrap().rows[row][0].text == "k")
        .expect("the history row is shown");
    let cell = |column| CellPosition {
        row: u16::try_from(row).unwrap(),
        column,
    };
    pane.select(SelectStep::Begin(SelectionUnit::Cell), cell(0))
        .unwrap();
    pane.select(SelectStep::Drag(SelectionUnit::Cell), cell(3))
        .unwrap();
    let finish = SelectStep::Finish {
        unit: SelectionUnit::Cell,
        copy: false,
    };
    pane.select(finish, cell(3)).unwrap();
    let shift = KeyModifiers {
        shift: true,
        ..KeyModifiers::default()
    };
    let page_down = key(KeyCode::PageDown, LogicalKey::Other(None), shift);
    session.input(page_down, &mut window, false, None).unwrap();
    session.input(copy(), &mut window, false, None).unwrap();
    // New output at the bottom pushes the selected row further into the history.
    let pane = session.active_mut();
    pane.pane.terminal.write(b"more\r\nmore\r\n");
    pane.snapshot_dirty = true;
    session.input(copy(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, ["keep", "keep"]);
}
