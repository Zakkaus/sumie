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
