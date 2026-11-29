use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use sumie_render::{Renderer, Rgba, wgpu};
use sumie_ui::TabHit;
use sumie_vt::Terminal;

use crate::platform::Position;
use crate::view::{FontSettings, View};

/// Read actual chrome pixels at fractional scale, including a hover before and after present.
pub(super) fn assert_tab_bar(renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue) {
    const DEVICE: [u32; 2] = [600, 160];
    const LONG_TITLE: &str = "a long title that will not fit into its tab";
    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(150, [480, 128], DEVICE, font, &config.colors, [0; 2]).unwrap();
    let target = renderer.create_offscreen(DEVICE);
    let size = view.size();
    let now = Instant::now();
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    let mut close = None;
    let mut new = None;
    for (count, light, hover, title) in [
        (1, false, None, LONG_TITLE),
        (2, false, None, LONG_TITLE),
        (2, true, None, LONG_TITLE),
        (2, true, Some(TabHit::New), LONG_TITLE),
        (2, false, Some(TabHit::Close(0)), LONG_TITLE),
        (2, false, Some(TabHit::Close(0)), ""),
        (1, true, None, LONG_TITLE),
    ] {
        view.set_tab_count(count).unwrap();
        let shrinking = title.is_empty();
        if !shrinking {
            view.set_tab_pointer(match hover {
                Some(TabHit::Close(0)) => close,
                Some(TabHit::New) => new,
                None => None,
                _ => unreachable!(),
            });
        }
        let size = view.size();
        vt.resize(size.cols, size.rows).unwrap();
        let bg = if light { [236, 231, 228] } else { [27, 24, 34] };
        let mut ansi = [[0; 3]; 16];
        ansi[3] = [255, 198, 0];
        vt.set_colors([100; 3], bg, None, &ansi).unwrap();
        let snapshot = vt.render_snapshot().unwrap();
        let labels = [(title, true, None), ("shell", true, None)];
        view.build(&snapshot, None, &[], None, true);
        view.draw_tabs(labels.into_iter().take(count), count - 1, &snapshot, now);
        if hover == Some(TabHit::Close(0)) {
            assert_eq!(
                view.tab_hit(close.unwrap()),
                Some(if shrinking {
                    TabHit::Close(0)
                } else {
                    TabHit::Tab(0)
                }),
                "clicks still use the presented strip"
            );
        }
        renderer.upload_atlas(&view.atlas());
        view.atlas_uploaded();
        renderer.draw(&view.draw_list(true), &target);
        view.frame_presented();
        let frame = super::readback(device, queue, target.texture());
        let pixel = |x: u32, y: u32| -> Rgba {
            let at = (y * DEVICE[0] + x) as usize * 4;
            frame[at..at + 4].try_into().unwrap()
        };
        let top = DEVICE[1] - u32::from(size.height_px);
        assert_eq!(top > 0, count > 1, "only multiple tabs displace the grid");
        let background = [bg[0], bg[1], bg[2], 255];
        assert_eq!(pixel(590, top + 10), background);
        assert_eq!(
            view.tab_hit(Position::SurfaceLogical(475.0, 16.0)),
            None,
            "empty strip after +"
        );
        if count > 1 {
            let hits = presented_buttons(&view, hover == Some(TabHit::Close(0)));
            close = Some(hits[0]);
            new = Some(hits[1]);
            assert_colors(pixel, top, background, light);
            assert_grid_origin(&view, &snapshot, top);
        }
    }
}

#[test]
fn truncated_tab_tooltip_shows_after_delay_and_hides_on_leave() {
    let Some((device, queue)) = super::gpu_device(sumie_render::backends()) else {
        return;
    };
    let mut renderer = Renderer::new(&device, &queue);
    let ascii = "A long title with several words. ".repeat(5);
    let ascii_alt = ascii.clone() + &"A long title with several sword. ".repeat(5);
    let ascii = ascii.repeat(2);
    let cjk = "編譯器建置記錄：京都、日本語、繁體中文。 ".repeat(5);
    let cjk_alt = cjk.clone() + &"編譯器建置記錄：東京、日語本、中文繁體。 ".repeat(5);
    let cjk = cjk.repeat(2);
    for (name, bg, titles) in [
        ("dark", [27, 24, 34], (&*ascii, &*ascii_alt)),
        ("light", [236, 231, 228], (&*ascii, &*ascii_alt)),
        ("cjk", [27, 24, 34], (&*cjk, &*cjk_alt)),
    ] {
        check_tooltip(&mut renderer, &device, &queue, name, bg, titles);
    }
}

fn check_tooltip(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    bg: [u8; 3],
    titles: (&str, &str),
) {
    const DEVICE: [u32; 2] = [600, 220];
    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(150, [480, 176], DEVICE, font, &config.colors, [0; 2]).unwrap();
    view.set_tab_count(2).unwrap();
    let target = renderer.create_offscreen(DEVICE);
    let size = view.size();
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    vt.set_colors([100; 3], bg, None, &[[0; 3]; 16]).unwrap();
    let snapshot = vt.render_snapshot().unwrap();
    view.build(&snapshot, None, &[], None, true);
    let draw = |view: &mut View, now, title: &str| {
        view.draw_tabs(
            [(title, false, None), ("sh", false, None)].into_iter(),
            1,
            &snapshot,
            now,
        );
        renderer.upload_atlas(&view.atlas());
        view.atlas_uploaded();
        renderer.draw(&view.draw_list(true), &target);
        view.frame_presented();
        super::readback(device, queue, target.texture())
    };
    let shown = tooltip_frames(&mut view, draw, DEVICE[0], titles);
    if let Some(dir) = std::env::var_os("SUMIE_RENDER_ARTIFACT_DIR") {
        let path = PathBuf::from(dir).join(format!("tooltip-{name}.png"));
        super::save_pixels(&path, DEVICE, &shown);
    }
}

fn tooltip_frames(
    view: &mut View,
    mut draw: impl FnMut(&mut View, Instant, &str) -> Vec<u8>,
    width: u32,
    (title, alt): (&str, &str),
) -> Vec<u8> {
    let body = (width * 53 * 4) as usize;
    let normal = draw(view, Instant::now(), title);
    let long_tab = Some(Position::SurfaceLogical(40.0, 16.0));
    view.set_tab_pointer(long_tab);
    let started = Instant::now();
    let hovered = draw(view, started, title);
    assert_eq!(hovered[body..], normal[body..]);
    let deadline = view
        .tab_tooltip_deadline()
        .expect("long title arms hover deadline");
    assert!(deadline >= started + sumie_ui::TAB_TOOLTIP_DELAY);
    view.set_tab_pointer(None);
    assert!(
        view.tab_tooltip_deadline().is_none(),
        "leave cancels pending tooltip"
    );
    assert_eq!(draw(view, deadline, title)[body..], normal[body..]);

    view.set_tab_pointer(long_tab);
    draw(view, Instant::now(), title);
    let deadline = view.tab_tooltip_deadline().unwrap();
    let before = deadline.checked_sub(Duration::from_nanos(1)).unwrap();
    let early = draw(view, before, title);
    assert_eq!(early[body..], normal[body..], "tooltip appeared early");
    let shown = draw(view, deadline, title);
    assert!(
        view.tab_tooltip_deadline().is_none(),
        "shown tooltip stops timer"
    );
    let lower = (width * 100 * 4) as usize;
    assert_ne!(shown[lower..], normal[lower..], "long title did not wrap");
    let bounds = |view: &View| {
        view.draw_list(true)
            .chrome
            .unwrap()
            .fills
            .last()
            .unwrap()
            .rect
    };
    let shown_bounds = bounds(view);
    let different = draw(view, deadline, alt);
    assert_eq!(
        bounds(view),
        shown_bounds,
        "only text may change the tooltip pixels"
    );
    let bottom = shown_bounds.origin[1].cast_unsigned() + shown_bounds.size[1];
    let last_line = (width * bottom.saturating_sub(24) * 4) as usize;
    assert!(
        different[last_line..] != shown[last_line..],
        "last line has no distinct ink"
    );
    view.set_tab_pointer(None);
    assert_eq!(
        draw(view, deadline, title)[body..],
        normal[body..],
        "tooltip stayed after leave"
    );
    view.set_tab_pointer(Some(Position::SurfaceLogical(240.0, 16.0)));
    assert_eq!(draw(view, deadline, title)[body..], normal[body..]);
    assert!(
        view.tab_tooltip_deadline().is_none(),
        "short title armed tooltip"
    );
    shown
}

fn presented_buttons(view: &View, close_visible: bool) -> [Position; 2] {
    let positions = || (0..480).map(|x| Position::SurfaceLogical(f64::from(x), 16.0));
    let close = positions()
        .find(|&p| view.tab_hover_hit(p) == Some(TabHit::Close(0)))
        .unwrap();
    let expected = if close_visible {
        TabHit::Close(0)
    } else {
        TabHit::Tab(0)
    };
    assert_eq!(
        view.tab_hit(close),
        Some(expected),
        "close visibility follows the pointer after layout"
    );
    let new = positions()
        .find(|&p| view.tab_hit(p) == Some(TabHit::New))
        .unwrap();
    [close, new]
}

fn assert_grid_origin(view: &View, snapshot: &sumie_vt::Snapshot, top: u32) {
    use crate::{linux::LinuxWindow, platform::WindowOps as _};
    let logical_top = f64::from(top) / 1.25;
    assert!(
        view.pointer_position(
            Position::SurfaceLogical(0.0, logical_top),
            view.content_rect(),
            0
        )
        .1[1]
            .abs()
            < f32::EPSILON
    );
    assert_eq!(
        view.ime_rectangle(
            snapshot.cursor,
            view.content_rect(),
            LinuxWindow::logical_rect
        )
        .unwrap()
        .y,
        top.cast_signed() * 120 / 150
    );
}

fn assert_colors(pixel: impl Fn(u32, u32) -> Rgba, top: u32, background: Rgba, light: bool) {
    assert_ne!(
        pixel(590, 5),
        background,
        "chrome follows the terminal theme"
    );
    assert_ne!(
        pixel(590, top),
        pixel(590, top + 10),
        "shadow below the bar"
    );
    let has_yellow = (0..top).any(|y| (0..600).any(|x| pixel(x, y) == [255, 198, 0, 255]));
    assert_eq!(has_yellow, !light, "low-contrast yellow yields to Astryx");
}
