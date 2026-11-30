use sumie_core::{CellPosition, CellRange};
use sumie_vt::Terminal;

use super::{LinkHighlight, View, focus, view};

#[test]
fn padding_takes_edge_cells_own_backgrounds_under_overlays() {
    let mut view = view();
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
