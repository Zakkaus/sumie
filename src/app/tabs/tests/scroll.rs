//! Smooth scrolling against new output.

use sumie_core::mouse::MousePhase;

use super::*;

#[test]
fn output_at_the_bottom_ends_the_scroll_offset_but_not_in_history() {
    let mut window = TestWindow::default();
    let mut session = session(&mut window, &sumie_config::Config::default());
    let pane = session.active_mut();
    pane.pane.terminal.write("\r\n".repeat(40).as_bytes());
    for (history, pending) in [(false, false), (true, true)] {
        if history {
            pane.pane.terminal.scroll_rows(-3).unwrap();
        }
        let wheel = MousePhase::Wheel(-120.0);
        assert!(
            pane.scroll
                .wheel(wheel, 120, pane.cell[1], 3, Duration::ZERO, || true)
        );
        pane.follow_output().unwrap();
        assert_eq!(pane.scroll.pending(), pending, "history={history}");
    }
}

#[test]
fn pointer_hits_use_the_old_scroll_offset_until_presented() {
    let mut session = session(&mut TestWindow::default(), &sumie_config::Config::default());
    let rect = session.active().rect;
    let row_height = session.view.cell[1];
    let [pad_x, pad_y] = session.view.pane_padding();
    let near_row_end = Position::DevicePx(
        f64::from(rect.x + pad_x + 1),
        f64::from(rect.y + pad_y + row_height - 1),
    );
    let terminal = &mut session.active_mut().pane.terminal;
    terminal.write(b"one\r\n".repeat(40).as_slice());
    terminal.scroll_rows(-2).unwrap();
    let pane = session.active_mut();
    pane.scroll.wheel(
        MousePhase::Touch(24.0),
        120,
        pane.cell[1],
        3,
        Duration::ZERO,
        || true,
    );
    session.step_scroll(Instant::now(), || false).unwrap();
    for (frame, row) in [(SurfaceFrame::Timeout, 0), (PRESENTED, 1)] {
        session.present_pointer_hits(frame);
        let (cell, _, _) =
            session
                .view
                .pointer_position(near_row_end, rect, session.active().scroll.shown());
        assert_eq!(cell.row, row);
    }
}
