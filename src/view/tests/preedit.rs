use sumie_render::{CursorShape, PixelRect};
use sumie_vt::Terminal;

use super::super::rgba;
use super::{LinkHighlight, focus, view};

#[test]
fn preedit_reverses_only_the_selected_clause() {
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
        let cursor = draw.cursor.map(|c| (c.rect.origin[0], c.rect.size));
        (cursor, draw.glyphs.len())
    };
    let (whole, glyphs) = underline(None);
    let (start, size) = whole.unwrap();
    assert_eq!(size, [5 * cell[0], 2]);
    let offset = cell[0].cast_signed();
    // A collapsed caret moves through the preedit, which keeps one underline mark per cell.
    let caret = [cell[0].min(2), cell[1]];
    for (byte, column) in [(0, 0), (3, 2), (6, 4), (7, 5)] {
        assert_eq!(
            underline(Some((byte, byte))),
            (Some((start + column * offset, caret)), glyphs + 5),
            "caret at byte {byte}"
        );
    }
    assert_eq!(underline(Some((6, 3))), (None, glyphs + 3));
    let draw = view.draw_list(false);
    let [ink, paper] = [rgba(snapshot.foreground), rgba(snapshot.background)];
    assert_eq!(draw.backgrounds[..5], [paper, paper, ink, ink, paper]);
    assert!(
        draw.glyphs
            .iter()
            .any(|glyph| glyph.cell == [2, 0] && glyph.color == paper)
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
    let last = usize::from(size.cols) - 1;
    for (mode, selected) in [(b"\x1b[?2027l", false), (b"\x1b[?2027h", true)] {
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
        let draw = view.draw_list(false);
        assert_eq!(draw.backgrounds[last - 1], rgba(snapshot.background));
        assert_eq!(
            draw.backgrounds[last] == rgba(snapshot.foreground),
            selected
        );
    }
}

#[test]
fn preedit_selection_inside_a_grapheme_reverses_only_that_cluster() {
    let mut view = view();
    let size = view.pane_size(view.content_rect());
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    view.preedit = "xe\u{301}y".into();
    view.preedit_cursor = Some((2, 4));
    for mode in [b"\x1b[?2027l", b"\x1b[?2027h"] {
        vt.write(mode);
        let snapshot = vt.render_snapshot().unwrap();
        view.preedit_graphemes = vt.grapheme_clustering().unwrap();
        view.build(&snapshot, None, &[], None, true);
        let draw = view.draw_list(false);
        let bg = rgba(snapshot.background);
        assert_eq!(draw.backgrounds[..3], [bg, rgba(snapshot.foreground), bg]);
        assert_eq!(
            draw.image_exclusions[1],
            Some(PixelRect {
                origin: [draw.origin[0] + view.cell[0].cast_signed(), draw.origin[1]],
                size: view.cell,
            }),
        );
    }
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

#[test]
fn the_preedit_wraps_at_the_right_edge_like_the_text_it_becomes() {
    let mut view = view();
    let rect = view.content_rect();
    let size = view.pane_size(rect);
    let grid = view.pane_grid(rect);
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    // Three free cells: 中 fits, 文 does not and starts the next row, as the shell would put it.
    vt.write(format!("\x1b[1;{}H", size.cols - 2).as_bytes());
    let snapshot = vt.render_snapshot().unwrap();
    view.preedit = "中文字".into();
    view.preedit_cursor = Some((9, 9));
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
    let last = u32::from(size.cols) - 1;
    let draw = view.draw_list(false);
    let cells: Vec<_> = draw.glyphs.iter().map(|glyph| glyph.cell).collect();
    for cell in [[last - 2, 0], [0, 1], [2, 1]] {
        assert!(cells.contains(&cell), "{cell:?} in {cells:?}");
    }
    assert!(!cells.contains(&[last, 0]), "{cells:?}");
    let mut start = None;
    view.ime_rectangle(snapshot.cursor, rect, |bounds| {
        start = Some(bounds.start);
        None
    });
    let cell = view.cell.map(u32::cast_signed);
    assert_eq!(
        start,
        Some([
            grid.x.cast_signed() + 4 * cell[0],
            grid.y.cast_signed() + cell[1]
        ])
    );
}
