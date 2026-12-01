use sumie_config::PaddingColor;
use sumie_core::splits::Rect;
use sumie_core::{CellPosition, CellRange};
use sumie_vt::Terminal;

use super::{LinkHighlight, PaneFocus, View, focus, view};
use crate::platform::Position;

#[test]
fn background_padding_records_no_edges_until_a_reload_extends_it() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut terminal = Terminal::new(size.cols, size.rows).unwrap();
    terminal.write(b"\x1b[41m\x1b[2J");
    let snapshot = terminal.render_snapshot().unwrap();
    let build = |view: &mut View, dirty| {
        view.begin_frame([], snapshot.background);
        let focus = PaneFocus {
            dirty,
            ..focus(1, true)
        };
        view.build_pane(rect, &snapshot, None, LinkHighlight::default(), None, focus);
        view.end_frame(false);
        let edges = view.frame(false, |_| None).panes.next().unwrap().draw.edges;
        [edges.left, edges.right, edges.top, edges.bottom].map(<[_]>::len)
    };
    assert_eq!(build(&mut view, true), [0; 4]);
    // A reload repaints the clean pane with the new setting.
    assert!(view.set_padding_color(PaddingColor::Extend));
    let (columns, rows) = (usize::from(size.cols), usize::from(size.rows));
    assert_eq!(build(&mut view, false), [rows, rows, columns, columns]);
    assert!(!view.set_padding_color(PaddingColor::Extend));
}

#[test]
fn leftover_pixels_are_split_around_the_grid() {
    let mut view = view();
    let [pad_x, pad_y] = view.pane_padding();
    let [width, height] = view.cell;
    // 7 px left over across and 5 px down, after 10 columns and 4 rows.
    let rect = Rect {
        x: 0,
        y: view.content_rect().y,
        width: 2 * pad_x + 10 * width + 7,
        height: 2 * pad_y + 4 * height + 5,
    };
    let grid = view.pane_grid(rect);
    assert_eq!([grid.x, grid.y], [pad_x + 3, rect.y + pad_y + 2]);
    assert_eq!([grid.width, grid.height], [10 * width, 4 * height]);
    let size = view.pane_size(rect);
    assert_eq!([size.cols, size.rows], [10, 4]);
    assert_eq!(
        [size.width_px, size.height_px].map(u32::from),
        [10 * width, 4 * height]
    );

    let mut terminal = Terminal::new(size.cols, size.rows).unwrap();
    let snapshot = terminal.render_snapshot().unwrap();
    view.begin_frame([], snapshot.background);
    view.build_pane(
        rect,
        &snapshot,
        None,
        LinkHighlight::default(),
        None,
        focus(1, true),
    );
    view.end_frame(false);
    let origin = view
        .frame(false, |_| None)
        .panes
        .next()
        .unwrap()
        .draw
        .origin;
    assert_eq!(origin, [grid.x, grid.y].map(u32::cast_signed));

    let point = |x: u32, y: u32| {
        let (cell, _, over) =
            view.pointer_position(Position::DevicePx(f64::from(x), f64::from(y)), rect, 0);
        ([cell.column, cell.row], over)
    };
    let [right, bottom] = [grid.x + grid.width, grid.y + grid.height];
    assert_eq!(point(grid.x, grid.y), ([0, 0], true));
    assert_eq!(point(grid.x - 1, grid.y), ([0, 0], false));
    assert_eq!(point(right - 1, bottom - 1), ([9, 3], true));
    assert_eq!(point(right, bottom - 1), ([9, 3], false));
    assert_eq!(point(grid.x + width, grid.y + height), ([1, 1], true));
}

#[test]
fn padding_takes_edge_cells_own_backgrounds_under_overlays() {
    let mut view = view();
    view.set_padding_color(PaddingColor::Extend);
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut terminal = Terminal::new(size.cols, size.rows).unwrap();
    terminal.write(b"\x1b[41m\x1b[2J\x1b[1;1H\x1b[44m \x1b[0m");
    let snapshot = terminal.render_snapshot().unwrap();
    let build = |view: &mut View, selection, banner| {
        view.begin_frame([], snapshot.background);
        view.build_pane(
            rect,
            &snapshot,
            selection,
            LinkHighlight::default(),
            banner,
            focus(1, true),
        );
        view.end_frame(false);
        let draw = view.frame(false, |_| None).panes.next().unwrap().draw;
        let edges = draw.edges;
        let edges = [edges.left, edges.right, edges.top, edges.bottom].map(<[_]>::to_vec);
        (draw.backgrounds.to_vec(), edges)
    };
    let (backgrounds, edges) = build(&mut view, None, None);
    let (columns, rows) = (usize::from(size.cols), usize::from(size.rows));
    assert_eq!(
        edges.each_ref().map(Vec::len),
        [rows, rows, columns, columns]
    );
    assert_eq!(edges[2][..], backgrounds[..columns]);
    assert_eq!(edges[3][..], backgrounds[backgrounds.len() - columns..]);
    assert_ne!(edges[2][0], edges[2][1], "the blue corner cell");

    // A full selection, the search panel and the banner repaint every edge cell.
    view.search_bar = Some(String::from("Search: query\t0/0"));
    let selection = CellRange {
        start: CellPosition { row: 0, column: 0 }.into(),
        end: CellPosition {
            row: size.rows - 1,
            column: size.cols - 1,
        }
        .into(),
    };
    let (overlaid, overlaid_edges) = build(&mut view, Some(selection), Some("banner"));
    assert_ne!(overlaid[0], backgrounds[0]);
    assert_ne!(overlaid[columns - 1], backgrounds[columns - 1]);
    assert_ne!(overlaid[columns], backgrounds[columns]);
    assert_eq!(overlaid_edges, edges);
}

#[test]
fn prompt_and_powerline_rows_keep_the_default_padding() {
    let mut view = view();
    view.set_padding_color(PaddingColor::Extend);
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut terminal = Terminal::new(size.cols, size.rows).unwrap();
    // A red screen; row 1 is a prompt that ends in default cells, row 2 holds a Powerline arrow.
    terminal.write(b"\x1b[41m\x1b[2J\x1b[0m\x1b[1;1H\x1b[2K\x1b[45m user \x1b[0m");
    terminal.write("\x1b[2;3H\x1b[41m\u{e0b0}".as_bytes());
    let snapshot = terminal.render_snapshot().unwrap();
    view.begin_frame([], snapshot.background);
    view.build_pane(
        rect,
        &snapshot,
        None,
        LinkHighlight::default(),
        None,
        focus(1, true),
    );
    view.end_frame(false);
    let draw = view.frame(false, |_| None).panes.next().unwrap().draw;
    let (default, edges) = (draw.default_background, draw.edges);
    assert!(
        edges.top.iter().all(|&color| color == default),
        "prompt row"
    );
    assert_eq!(
        [edges.left[0], edges.left[1]],
        [default; 2],
        "prompt and arrow rows"
    );
    assert_ne!(edges.left[2], default, "a plain red row still extends");
    assert!(edges.bottom.iter().all(|&color| color != default));
}

#[test]
fn default_backgrounds_under_the_window_backdrop_stay_clear() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut terminal = Terminal::new(size.cols, size.rows).unwrap();
    terminal.write(b"\x1b[41mR\x1b[0m");
    let snapshot = terminal.render_snapshot().unwrap();
    // A macOS window paints the backdrop behind the surface at the same opacity; another
    // color, as after OSC 11, keeps the opacity.
    for (backdrop, alpha) in [(snapshot.background, 0), ([1, 2, 3], 128)] {
        assert!(view.set_background(128, Some(backdrop)));
        view.begin_frame([], snapshot.background);
        view.build_pane(
            rect,
            &snapshot,
            None,
            LinkHighlight::default(),
            None,
            focus(1, true),
        );
        view.end_frame(false);
        let mut frame = view.frame(false, |_| None);
        assert_eq!(frame.background[3], alpha);
        let draw = frame.panes.next().unwrap().draw;
        assert_eq!(draw.default_background[3], alpha);
        assert_eq!(
            [draw.backgrounds[0][3], draw.backgrounds[1][3]],
            [255, alpha]
        );
    }
}
