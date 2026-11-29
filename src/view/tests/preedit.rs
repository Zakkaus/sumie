use sumie_render::{CursorShape, PixelRect};
use sumie_vt::Terminal;

use super::{LinkHighlight, focus, view};

#[test]
fn the_preedit_underline_spans_the_selected_clause() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let snapshot = Terminal::new(size.cols, size.rows)
        .unwrap()
        .render_snapshot()
        .unwrap();
    let cell = view.cell;
    // Two wide characters and a narrow one: ㄅ, ㄆ and a span cells 0-1, 2-3 and 4.
    view.preedit = String::from("ㄅㄆa");
    let mut underline = |cursor| {
        view.preedit_cursor = cursor;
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
        let draw = frame.panes.next().unwrap().draw;
        let PixelRect { origin, size } = draw.cursor.unwrap().rect;
        (origin[0], size, draw.glyphs.len())
    };
    let (start, whole, glyphs) = underline(None);
    assert_eq!(whole, [5 * cell[0], 2]);
    let offset = cell[0].cast_signed();
    // A collapsed caret moves through the preedit, which keeps one underline mark per cell.
    let caret = [cell[0].min(2), cell[1]];
    for (byte, column) in [(0, 0), (3, 2), (6, 4), (7, 5)] {
        assert_eq!(
            underline(Some((byte, byte))),
            (start + column * offset, caret, glyphs + 5),
            "caret at byte {byte}"
        );
    }
    assert_eq!(
        underline(Some((3, 6))),
        (start + 2 * offset, [2 * cell[0], 2], glyphs)
    );
    assert_eq!(
        underline(Some((6, 7))),
        (start + 4 * offset, [cell[0], 2], glyphs)
    );
}

#[test]
fn terminal_ime_rectangle_follows_preedit_offsets() {
    let mut view = view();
    let rect = view.content_rect();
    let snapshot = super::snapshot(&view, rect);
    let grid = view.pane_grid(rect);
    view.preedit = "中文".into();
    for (cursor, columns) in [
        (None, 0),
        (Some((3, 3)), 2),
        (Some((3, 6)), 2),
        (Some((6, 3)), 4),
    ] {
        view.preedit_cursor = cursor;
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
        let mut x = None;
        view.ime_rectangle(snapshot.cursor, rect, |bounds| {
            x = Some(bounds.start[0]);
            None
        });
        assert_eq!(x, Some((grid.x + columns * view.cell[0]).cast_signed()));
    }
}

#[test]
fn terminal_preedit_fits_the_whole_emoji_in_grapheme_mode() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    vt.write(format!("\x1b[1;{}H", size.cols - 2).as_bytes());
    view.preedit = "👩‍💻a".into();
    view.preedit_cursor = Some((11, 12));
    let first = view.pane_grid(rect).x + u32::from(size.cols - 3) * view.cell[0];
    for (mode, width) in [(b"\x1b[?2027l", 0), (b"\x1b[?2027h", 1)] {
        vt.write(mode);
        let snapshot = vt.render_snapshot().unwrap();
        view.preedit_graphemes = vt.grapheme_clustering().unwrap();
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
        let underline = view.draw_list(false).cursor.unwrap().rect;
        assert_eq!(
            underline.origin[0],
            (first + 2 * view.cell[0]).cast_signed()
        );
        assert_eq!(underline.size, [width * view.cell[0], 2]);
    }
}

#[test]
fn preedit_selection_inside_a_grapheme_underlines_only_that_cluster() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    vt.write(b"\x1b[?2027h");
    let snapshot = vt.render_snapshot().unwrap();
    view.preedit_graphemes = vt.grapheme_clustering().unwrap();
    view.preedit = "xe\u{301}y".into();
    view.preedit_cursor = Some((2, 4));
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
    let underline = view.draw_list(false).cursor.unwrap().rect;
    assert_eq!(
        underline.origin[0],
        (view.pane_grid(rect).x + view.cell[0]).cast_signed()
    );
    assert_eq!(underline.size, [view.cell[0], 2]);
}

#[test]
fn the_search_caret_follows_a_collapsed_input_method_caret() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let snapshot = Terminal::new(size.cols, size.rows)
        .unwrap()
        .render_snapshot()
        .unwrap();
    let cell = view.cell[0].cast_signed();
    view.search_bar = Some(String::from("Search: \t0/0"));
    view.search_selection = 8..8;
    // ㄅ spans two cells and a one.
    view.preedit = String::from("ㄅa");
    let mut caret = |cursor| {
        view.preedit_cursor = cursor;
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
        frame.panes.next().unwrap().draw.cursor.unwrap().rect.origin[0]
    };
    let end = caret(None);
    assert_eq!(caret(Some((4, 4))), end);
    assert_eq!(caret(Some((3, 3))), end - cell);
    assert_eq!(caret(Some((0, 0))), end - 3 * cell);
    // A selected clause leaves the caret after the preedit.
    assert_eq!(caret(Some((0, 3))), end);
}

#[test]
fn a_block_cursor_on_either_half_of_a_wide_glyph_covers_both_cells() {
    let mut view = view();
    let size = view.size();
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    vt.write("a中".as_bytes());
    // Column 3 is the glyph's trailing spacer cell.
    for column in [3, 2] {
        vt.write(format!("\x1b[{column}G").as_bytes());
        view.build(&vt.render_snapshot().unwrap(), None, &[], None, true);
        let shape = view.draw_list(false).cursor.unwrap().shape;
        assert_eq!(
            shape,
            CursorShape::Block {
                cell: [1, 0],
                columns: 2
            }
        );
    }
}
