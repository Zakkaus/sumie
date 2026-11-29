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

#[test]
fn scrollbar_readback_shows_motion_only_on_the_primary_screen() {
    use sumie_core::{Pane, PaneCommand};
    use sumie_render::{Renderer, backends};

    use crate::grid_tests::{gpu_device, readback};

    let Some((device, queue)) = gpu_device(backends()) else {
        return;
    };
    let mut window = TestWindow::default();
    let config = sumie_config::Config::default();
    let mut session = session(&mut window, &config);
    let size = session.view.size();
    let [width, height] = session.view.device;
    let mut renderer = Renderer::new(&device, &queue);
    let target = renderer.create_offscreen([width, height]);
    let mut render = |session: &mut Session, now| {
        session.step_scroll(now, || false).unwrap();
        session.refresh_visible(None, &mut window).unwrap();
        session
            .rebuild(None, None, true, config.language())
            .unwrap();
        renderer.upload_atlas(&session.view.atlas());
        {
            let frame = session.view.frame(true, |_| None);
            let grid = frame.panes.clone().next().unwrap().draw.grid_size;
            assert_eq!(grid, [u32::from(size.cols), u32::from(size.rows)]);
            renderer.draw_frame(&frame, &target);
        }
        session.present_pointer_hits(PRESENTED);
        readback(&device, &queue, target.texture())
    };
    let scroll_page = |session: &mut Session, up| {
        let pane = session.active_mut();
        pane.pane.command(PaneCommand::ScrollPage { up }).unwrap();
        pane.scroll.reset();
        pane.snapshot_dirty = true;
    };
    let pixel = |frame: &[u8], x, y| {
        let offset = ((y * width + x) * 4) as usize;
        <[u8; 4]>::try_from(&frame[offset..offset + 4]).unwrap()
    };
    session
        .active_mut()
        .pane
        .terminal
        .write("\r\n".repeat(3 * usize::from(size.rows)).as_bytes());
    let idle = render(&mut session, Instant::now());
    scroll_page(&mut session, false);
    assert!(render(&mut session, Instant::now()) == idle, "clamped page");
    scroll_page(&mut session, true);
    let now = Instant::now();
    let shown = render(&mut session, now);
    assert!(session.frame_deadline().is_some());
    let y = (0..height)
        .find(|&y| pixel(&shown, width - 1, y) != pixel(&idle, width - 1, y))
        .expect("scrollback thumb on the right edge");
    assert!(y > 0 && y < height - 1);
    for row in 0..height {
        let start = (row * width * 4) as usize;
        let end = start + ((width - 2) * 4) as usize;
        assert_eq!(&shown[start..end], &idle[start..end]);
    }
    let faded = render(&mut session, now + Duration::from_millis(600));
    let red = |frame: &[u8]| pixel(frame, width - 1, y)[0];
    assert!(red(&idle) < red(&faded) && red(&faded) < red(&shown));
    assert!(render(&mut session, now + Duration::from_millis(700)) == idle);
    assert!(!session.scroll_pending());
    assert!(session.frame_deadline().is_none());

    let pane = session.active_mut();
    let phase = MousePhase::Touch(48.0);
    pane.scroll
        .wheel(phase, 120, pane.cell[1], 3, Duration::ZERO, || true);
    let now = Instant::now();
    assert!(
        render(&mut session, now) != idle,
        "sub-row scrolling also shows the thumb"
    );
    let pane = session.active_mut();
    pane.pane.terminal.write(b"\x1b[?1049h");
    pane.snapshot_dirty = true;
    assert!(render(&mut session, now) == idle, "alternate screen");
}
