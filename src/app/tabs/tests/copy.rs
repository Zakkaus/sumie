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

/// Select "keep" at the start of the visible row that shows it.
fn select_keep(pane: &mut PaneState) {
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    let row = keep_row(pane).expect("the kept row is shown");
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
}

fn keep_row(pane: &PaneState) -> Option<usize> {
    let rows = &pane.snapshot.as_ref().unwrap().rows;
    (0..rows.len()).find(|&row| rows[row][0].text == "k")
}

/// The highlight sits on the row that shows "keep".
fn assert_highlight_on_keep(pane: &mut PaneState) {
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    let range = pane.selection.range().expect("the selection is kept");
    let row = keep_row(pane).map(|row| i64::try_from(row).unwrap());
    assert_eq!((Some(range.start.row), range.start.column), (row, 0));
    assert_eq!((Some(range.end.row), range.end.column), (row, 3));
}

/// Cap the history, write rows until Ghostty has pruned its oldest page twice, and
/// return the rows written between the two prunes.
fn fill_capped_history(pane: &mut PaneState) -> u32 {
    let terminal = &mut pane.pane.terminal;
    terminal.set_scrollback_bytes(1).unwrap();
    let mut line = 0;
    while !write_until_eviction(terminal, &mut line) {}
    line = 0;
    while !write_until_eviction(terminal, &mut line) {}
    line
}

/// Write one numbered row and report whether history eviction moved the bottom view up.
fn write_until_eviction(terminal: &mut sumie_vt::Terminal, line: &mut u32) -> bool {
    let before = terminal.viewport_top().unwrap();
    *line += 1;
    terminal.write(format!("x{line}\r\n").as_bytes());
    terminal.viewport_top().unwrap() < before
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
    select_keep(pane);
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

#[test]
fn a_selection_stays_on_its_text_when_output_evicts_history_at_the_bottom() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    let period = fill_capped_history(pane);
    // Leave the kept row two rows above the bottom when the next page is pruned.
    let mut line = 0;
    for _ in 0..period - 3 {
        assert!(!write_until_eviction(&mut pane.pane.terminal, &mut line));
    }
    pane.pane.terminal.write(b"keep me\r\n");
    select_keep(pane);
    while !write_until_eviction(&mut pane.pane.terminal, &mut line) {}
    assert_highlight_on_keep(pane);
    session.input(copy(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, ["keep"]);
}

#[test]
fn a_selection_stays_on_its_text_when_output_evicts_history_above_the_view() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    let rows = pane.pane.terminal.snapshot().unwrap().len();
    fill_capped_history(pane);
    pane.pane.terminal.write(b"keep me\r\n");
    pane.pane
        .terminal
        .write("x\r\n".repeat(rows + 5).as_bytes());
    pane.pane
        .terminal
        .scroll_rows(-i32::try_from(rows).unwrap())
        .unwrap();
    select_keep(pane);
    let mut line = 0;
    while !write_until_eviction(&mut pane.pane.terminal, &mut line) {}
    assert_highlight_on_keep(pane);
    session.input(copy(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, ["keep"]);
}

#[test]
fn a_selection_waits_on_its_screen_while_the_alternate_screen_is_shown() {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    let rows = pane.pane.terminal.snapshot().unwrap().len();
    pane.pane
        .terminal
        .write("x\r\n".repeat(rows + 5).as_bytes());
    pane.pane.terminal.write(b"keep me\r\n");
    select_keep(pane);
    // A full-screen program opens over the shell and draws its own text.
    pane.pane.terminal.write(b"\x1b[?1049hkeep out\r\n");
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    assert_eq!(pane.selection.range(), None);
    session.input(copy(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, Vec::<String>::new());
    let pane = session.active_mut();
    pane.pane.terminal.write(b"\x1b[?1049l");
    assert_highlight_on_keep(pane);
    session.input(copy(), &mut window, false, None).unwrap();
    assert_eq!(window.copied, ["keep"]);
}

/// Drag upwards from "keep" on row 5 to "top" on row 3, redrawing with `output` on the way.
fn drag_across(output: &[u8]) -> String {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    pane.pane
        .terminal
        .write(b"\x1b[?1049h\x1b[4;1Htop\x1b[5;1Hbusy 1\x1b[6;1Hkeep");
    pane.snapshot_dirty = true;
    let cell = |row, column| CellPosition { row, column };
    pane.select(SelectStep::DragFrom(cell(5, 3)), cell(4, 0))
        .unwrap();
    pane.pane.terminal.write(output);
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    assert!(pane.selection.range().is_some(), "the drag was dropped");
    pane.select(SelectStep::Drag(SelectionUnit::Cell), cell(3, 0))
        .unwrap();
    let finish = SelectStep::Finish {
        unit: SelectionUnit::Cell,
        copy: true,
    };
    assert!(pane.select(finish, cell(3, 0)).unwrap());
    pane.selected_text().unwrap().unwrap()
}

#[test]
fn a_drag_survives_a_redraw_of_its_text() {
    assert_eq!(drag_across(b"\x1b[5;1Hbusy 2"), "top\nbusy 2\nkeep");
}

#[test]
fn a_drag_survives_output_that_scrolls_its_text() {
    let scrolled = drag_across(b"\x1b[24;1H\n");
    assert!(scrolled.ends_with("busy 1\nkeep"), "{scrolled:?}");
}

/// Press on a numbered line, move one row, scroll the press out of the view, then drag on to
/// the far edge of the view. Returns the copied lines' numbers.
fn drag_while_scrolling(unit: SelectionUnit, up: bool) -> Vec<usize> {
    let config = sumie_config::Config::default();
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &config);
    let pane = session.active_mut();
    let rows = pane.pane.terminal.snapshot().unwrap().len();
    let lines: Vec<_> = (0..rows * 2).map(|line| format!("{line:03}")).collect();
    pane.pane.terminal.write(lines.join("\r\n").as_bytes());
    let distance = i32::try_from(rows / 2).unwrap();
    if !up {
        pane.pane.terminal.scroll_rows(-distance).unwrap();
    }
    pane.snapshot_dirty = true;
    let last = u16::try_from(rows - 1).unwrap();
    // The press takes the line's outer end, the moves its other end.
    let (press, next, edge, scroll) = if up {
        ([last, 2], [last - 1, 0], [0, 0], -distance)
    } else {
        ([0, 0], [1, 2], [last, 2], distance)
    };
    let cell = |[row, column]: [u16; 2]| CellPosition { row, column };
    pane.select(SelectStep::Begin(unit), cell(press)).unwrap();
    pane.select(SelectStep::Drag(unit), cell(next)).unwrap();
    pane.pane.terminal.scroll_rows(scroll).unwrap();
    pane.snapshot_dirty = true;
    pane.update_snapshot().unwrap();
    pane.select(SelectStep::Drag(unit), cell(edge)).unwrap();
    let finish = SelectStep::Finish { unit, copy: true };
    assert!(pane.select(finish, cell(edge)).unwrap());
    let text = pane.selected_text().unwrap().unwrap();
    let copied: Vec<_> = text.lines().map(|line| line.parse().unwrap()).collect();
    assert_eq!(copied.len(), rows + rows / 2, "{unit:?} up={up}: {text:?}");
    copied
}

#[test]
fn a_drag_goes_on_after_its_press_scrolls_out_of_the_view() {
    for unit in [
        SelectionUnit::Cell,
        SelectionUnit::Word,
        SelectionUnit::Line,
    ] {
        for up in [true, false] {
            let copied = drag_while_scrolling(unit, up);
            assert!(copied.is_sorted_by(|a, b| a + 1 == *b), "{copied:?}");
        }
    }
}
