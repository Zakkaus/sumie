use std::ffi::{c_int, c_void};
use std::ptr::{from_mut, from_ref, null, null_mut};
use std::sync::LazyLock;

use sumie_core::{CellPosition, CellRange, LinkUri, SelectionPoint, mouse::SelectionUnit};

use crate::{Error, Terminal, check, ffi};

/// Width of a Unicode codepoint, before any grapheme clustering.
#[must_use]
pub fn codepoint_width(ch: char) -> u8 {
    // SAFETY: Any Rust char is a valid Unicode scalar value.
    unsafe { ffi::ghostty_unicode_codepoint_width(u32::from(ch)) }
}

/// Number of codepoints and cell width of the first grapheme, as in mode 2027.
#[must_use]
pub fn grapheme_width(codepoints: &[u32]) -> (usize, u8) {
    let mut width = 0;
    // SAFETY: The slice provides len readable codepoints and width is a writable byte.
    let count = unsafe {
        ffi::ghostty_unicode_grapheme_width(codepoints.as_ptr(), codepoints.len(), &raw mut width)
    };
    (count, width)
}

static LINKS_READY: LazyLock<bool> = LazyLock::new(|| {
    // SAFETY: LazyLock initializes the process-wide native matcher once.
    unsafe { ffi::sumie_selection_init_links() }
});

struct LinkOutput<'a> {
    uri: Option<LinkUri>,
    host: &'a str,
    ranges: &'a mut Vec<CellRange>,
}

unsafe extern "C" fn read_uri(data: *mut c_void, bytes: *const u8, len: usize) -> bool {
    // SAFETY: The bridge borrows initialized URI bytes and the caller's output for this call.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    // SAFETY: Both callbacks borrow the caller's LinkOutput only during link_at.
    let output = unsafe { &mut *data.cast::<LinkOutput<'_>>() };
    output.uri = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| LinkUri::parse(s, output.host).or_else(|| LinkUri::local_path(s)));
    output.uri.is_some()
}

unsafe extern "C" fn append_span(data: *mut c_void, row: u16, left: u16, right: u16) {
    // SAFETY: link_at supplies an exclusive LinkOutput to this synchronous callback.
    let output = unsafe { &mut *data.cast::<LinkOutput<'_>>() };
    let point = |column| SelectionPoint {
        row: row.into(),
        column,
    };
    output.ranges.push(CellRange {
        start: point(left),
        end: point(right),
    });
}

struct Formatter(ffi::Formatter);

impl Drop for Formatter {
    fn drop(&mut self) {
        // SAFETY: This guard uniquely owns the formatter and drops before its terminal.
        unsafe { ffi::ghostty_formatter_free(self.0) };
    }
}

unsafe extern "C" fn append(data: *mut c_void, bytes: *const u8, len: usize) -> bool {
    // SAFETY: The synchronous formatter supplies a non-null initialized chunk. Its
    // userdata is the exclusively borrowed Vec for this call, not the Vec's buffer.
    unsafe { (*data.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len)) };
    true
}

unsafe extern "C" fn compare(data: *mut c_void, bytes: *const u8, len: usize) -> bool {
    // SAFETY: The synchronous formatter owns the live chunk and exclusively borrows
    // the remaining slice reference for this call.
    unsafe {
        let remaining = &mut *data.cast::<Option<&[u8]>>();
        *remaining = remaining.and_then(|s| s.strip_prefix(std::slice::from_raw_parts(bytes, len)));
    }
    true
}

fn grid_cell(reference: &ffi::GridRef) -> Result<ffi::Cell, Error> {
    let mut cell = 0;
    // SAFETY: The reference was returned by Ghostty and the terminal has not been mutated.
    check(unsafe { ffi::ghostty_grid_ref_cell(reference, &raw mut cell) })?;
    Ok(cell)
}

fn cell_wide(cell: ffi::Cell) -> Result<c_int, Error> {
    let mut wide = 0;
    // SAFETY: CELL_DATA_WIDE writes a C enum and the cell came from this terminal.
    unsafe {
        check(ffi::ghostty_cell_get(
            cell,
            ffi::CELL_DATA_WIDE,
            from_mut(&mut wide).cast(),
        ))?;
    }
    Ok(wide)
}

impl Terminal {
    fn grid_ref(&self, tag: c_int, x: u16, y: u32) -> Result<ffi::GridRef, Error> {
        let point = ffi::Point {
            tag,
            value: ffi::PointValue {
                coordinate: ffi::PointCoordinate { x, y },
            },
        };
        let mut cell = ffi::GridRef::default();
        // SAFETY: The point contains the coordinate variant; the terminal and output are live.
        check(unsafe { ffi::ghostty_terminal_grid_ref(self.raw, point, &raw mut cell) })?;
        Ok(cell)
    }

    fn point(&self, reference: &ffi::GridRef, tag: c_int) -> Result<ffi::PointCoordinate, Error> {
        let mut coord = ffi::PointCoordinate { x: 0, y: 0 };
        // SAFETY: The reference belongs to the live, immutably borrowed terminal.
        check(unsafe {
            ffi::ghostty_terminal_point_from_grid_ref(self.raw, reference, tag, &raw mut coord)
        })?;
        Ok(coord)
    }

    fn selection_point(&self, reference: &ffi::GridRef) -> Result<SelectionPoint, Error> {
        match self.point(reference, ffi::POINT_TAG_VIEWPORT) {
            Ok(point) => Ok(SelectionPoint {
                row: point.y.into(),
                column: point.x,
            }),
            Err(Error(ffi::NO_VALUE)) => {
                let point = self.point(reference, ffi::POINT_TAG_SCREEN)?;
                Ok(SelectionPoint {
                    row: i64::from(point.y) - i64::from(self.viewport_top()?),
                    column: point.x,
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Resolve a word or logical line with Ghostty's default boundaries.
    /// A word press prefers a full Ghostty URL or path match under `hit`.
    /// Word resolution starts at `hit` and searches towards `toward` through unwritten cells.
    /// `Cell` returns no native range.
    ///
    /// # Errors
    /// Returns an error for an invalid hit or a native selection failure.
    pub fn selection_group(
        &self,
        hit: CellPosition,
        toward: CellPosition,
        unit: SelectionUnit,
    ) -> Result<Option<CellRange>, Error> {
        if unit == SelectionUnit::Cell {
            return Ok(None);
        }
        let start = self.grid_ref(ffi::POINT_TAG_VIEWPORT, hit.column, hit.row.into())?;
        let mut selection = ffi::Selection {
            start: ffi::GridRef::default(),
            end: ffi::GridRef::default(),
            rectangle: false,
        };
        let result = if unit == SelectionUnit::Line {
            self.select_line(start, &mut selection)
        } else if toward == hit && self.select_link(&start, &mut selection) {
            ffi::SUCCESS
        } else {
            let end = if toward == hit {
                start
            } else {
                self.grid_ref(ffi::POINT_TAG_VIEWPORT, toward.column, toward.row.into())?
            };
            // SAFETY: The sized options match the pinned C header and both references
            // belong to this terminal. The output is written synchronously.
            unsafe {
                ffi::ghostty_terminal_select_word_between(
                    self.raw,
                    &ffi::SelectWordBetweenOptions {
                        size: size_of::<ffi::SelectWordBetweenOptions>(),
                        start,
                        end,
                        boundary_codepoints: null(),
                        boundary_codepoints_len: 0,
                    },
                    &raw mut selection,
                )
            }
        };
        if result == ffi::NO_VALUE {
            return Ok(None);
        }
        check(result)?;
        self.cell_range(&selection).map(Some)
    }

    fn cell_range(&self, selection: &ffi::Selection) -> Result<CellRange, Error> {
        let mut start = self.selection_point(&selection.start)?;
        let mut end = self.selection_point(&selection.end)?;
        if cell_wide(grid_cell(&selection.start)?)? == ffi::CELL_WIDE_SPACER_TAIL {
            start.column -= 1;
        }
        if cell_wide(grid_cell(&selection.end)?)? == ffi::CELL_WIDE_WIDE {
            end.column += 1;
        }
        Ok(CellRange { start, end })
    }

    /// Row identity stamp and pending content damage for the hovered link's dependencies.
    /// Check before rendering a snapshot, which consumes the VT's dirty flags.
    #[must_use]
    pub fn link_stamp(&self, hit: CellPosition) -> (u64, bool) {
        let mut stamp = 0;
        // SAFETY: The bridge borrows the live terminal and writes only the supplied stamp.
        let dirty = unsafe {
            ffi::sumie_selection_link_stamp(self.raw, hit.column, hit.row, &raw mut stamp)
        };
        (stamp, dirty)
    }

    /// Whether a cell can reuse a detected URL, without overriding an OSC 8 link.
    ///
    /// # Errors
    /// Returns an error for an invalid hit or a native cell lookup failure.
    pub fn plain_link_cell(&self, hit: CellPosition) -> Result<bool, Error> {
        let row = hit.row.into();
        let cell = grid_cell(&self.grid_ref(ffi::POINT_TAG_VIEWPORT, hit.column, row)?)?;
        let cell = match cell_wide(cell)? {
            ffi::CELL_WIDE_SPACER_HEAD => return Ok(false),
            ffi::CELL_WIDE_SPACER_TAIL => {
                grid_cell(&self.grid_ref(ffi::POINT_TAG_VIEWPORT, hit.column - 1, row)?)?
            }
            _ => cell,
        };
        Ok(!crate::style::has_hyperlink(cell)?)
    }

    /// Find an OSC 8 or detected URI and its label at a viewport cell, including soft wraps.
    /// `ranges` receives every visible span to highlight, including other uses of an OSC 8 ID.
    ///
    /// # Errors
    /// Returns an error for an invalid hit or a native lookup failure.
    pub fn link_at(
        &self,
        hit: CellPosition,
        host: &str,
        ranges: &mut Vec<CellRange>,
    ) -> Result<Option<(LinkUri, CellRange)>, Error> {
        ranges.clear();
        if !*LINKS_READY {
            return Ok(None);
        }
        let reference = self.grid_ref(ffi::POINT_TAG_VIEWPORT, hit.column, hit.row.into())?;
        let mut selection = ffi::Selection {
            start: ffi::GridRef::default(),
            end: ffi::GridRef::default(),
            rectangle: false,
        };
        let mut output = LinkOutput {
            uri: None,
            host,
            ranges,
        };
        let writer = ffi::LinkSink {
            uri: ffi::Writer {
                write: read_uri,
                userdata: from_mut(&mut output).cast(),
            },
            span: append_span,
        };
        // SAFETY: The reference belongs to this terminal; the selection and writer are live
        // for the synchronous lookup. The matcher was initialized before use.
        let result = unsafe {
            ffi::sumie_selection_link_at(
                self.raw,
                &raw const reference,
                &raw mut selection,
                &raw const writer,
            )
        };
        if result == ffi::NO_VALUE {
            return Ok(None);
        }
        check(result)?;
        let label = self.cell_range(&selection)?;
        if output.ranges.is_empty() {
            output.ranges.push(label);
        }
        Ok(output.uri.map(|uri| (uri, label)))
    }

    fn select_link(&self, reference: &ffi::GridRef, selection: &mut ffi::Selection) -> bool {
        // SAFETY: The matcher is initialized, and the grid reference and output stay live.
        *LINKS_READY
            && unsafe { ffi::sumie_selection_link_at(self.raw, reference, selection, null()) }
                == ffi::SUCCESS
    }

    fn select_line(&self, reference: ffi::GridRef, selection: &mut ffi::Selection) -> c_int {
        let mut options = ffi::SelectLineOptions {
            size: size_of::<ffi::SelectLineOptions>(),
            reference,
            whitespace: null(),
            whitespace_len: 0,
            semantic_prompt_boundary: false,
        };
        // SAFETY: The sized options match the pinned C header. The reference and
        // output stay live for each call. A non-null pointer with zero length
        // tells Ghostty to use an empty whitespace set, without reading it.
        unsafe {
            let result = ffi::ghostty_terminal_select_line(self.raw, from_ref(&options), selection);
            if result != ffi::NO_VALUE {
                return result;
            }
            // A line of written spaces can itself wrap.
            options.whitespace = from_ref(&0);
            ffi::ghostty_terminal_select_line(self.raw, from_ref(&options), selection)
        }
    }

    /// Resolve a point in screen coordinates, so it may lie above or below the viewport.
    fn selection_ref(&self, point: SelectionPoint) -> Result<ffi::GridRef, Error> {
        let row = i64::from(self.viewport_top()?) + point.row;
        let row = u32::try_from(row).map_err(|_| Error(ffi::INVALID_VALUE))?;
        self.grid_ref(ffi::POINT_TAG_SCREEN, point.column, row)
    }

    /// Format an inclusive selection as plain UTF-8, joining soft-wrapped rows.
    ///
    /// # Errors
    /// Returns an error for invalid endpoints or a native formatter failure.
    pub fn selection_text(&self, range: CellRange) -> Result<String, Error> {
        let mut text = String::new();
        self.write_selection_text(range, &mut text)?;
        Ok(text)
    }

    /// Replace `text` with the selected UTF-8, reusing its buffer.
    ///
    /// # Errors
    /// Returns an error for invalid endpoints or a native formatter failure.
    pub fn write_selection_text(&self, range: CellRange, text: &mut String) -> Result<(), Error> {
        let selection = self.selection_refs(range)?;
        let mut bytes = std::mem::take(text).into_bytes();
        bytes.clear();
        self.format_selection(
            &selection,
            ffi::Writer {
                write: append,
                userdata: from_mut(&mut bytes).cast(),
            },
        )?;
        *text = String::from_utf8(bytes).map_err(|_| Error(ffi::INVALID_VALUE))?;
        Ok(())
    }

    /// Compare selected UTF-8 without allocating another copy. Missing endpoints never match.
    ///
    /// # Errors
    /// Returns a native formatter error.
    pub fn selection_text_matches(&self, range: CellRange, text: &str) -> Result<bool, Error> {
        let selection = match self.selection_refs(range) {
            Ok(selection) => selection,
            Err(Error(ffi::INVALID_VALUE)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let mut remaining = Some(text.as_bytes());
        self.format_selection(
            &selection,
            ffi::Writer {
                write: compare,
                userdata: from_mut(&mut remaining).cast(),
            },
        )?;
        Ok(remaining == Some(&[]))
    }

    fn selection_refs(&self, range: CellRange) -> Result<ffi::Selection, Error> {
        Ok(ffi::Selection {
            start: self.selection_ref(range.start)?,
            end: self.selection_ref(range.end)?,
            rectangle: false,
        })
    }

    fn format_selection(
        &self,
        selection: &ffi::Selection,
        writer: ffi::Writer,
    ) -> Result<(), Error> {
        let mut raw = null_mut();
        // SAFETY: The formatter borrows this terminal until the guard drops.
        check(unsafe { ffi::ghostty_formatter_terminal_new(null(), &raw mut raw, self.raw) })?;
        let formatter = Formatter(raw);
        // SAFETY: Option values have their documented types. Neither the grid refs nor
        // the writer escape this immutable borrow. Plain output and trimming are defaults.
        unsafe {
            check(ffi::ghostty_formatter_set(
                formatter.0,
                ffi::FORMATTER_OPT_SELECTION,
                from_ref(selection).cast(),
            ))?;
            check(ffi::ghostty_formatter_set(
                formatter.0,
                ffi::FORMATTER_OPT_UNWRAP,
                from_ref(&true).cast(),
            ))?;
            check(ffi::ghostty_formatter_format(formatter.0, writer))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_selected_viewport_text() {
        let mut terminal = Terminal::new(5, 3).unwrap();
        terminal.write("0界abcd\r\nxy\r\nnext".as_bytes());
        terminal.restore_viewport(1).unwrap();
        let range = CellRange {
            start: SelectionPoint { row: -1, column: 1 },
            end: SelectionPoint { row: 1, column: 4 },
        };
        let text = terminal.selection_text(range).unwrap();
        assert_eq!(text, "界abcd\nxy");
        for (output, expected) in [(b"\x1b[?25l".as_slice(), true), (b"\x1b[2;1HZ", false)] {
            terminal.write(output);
            assert_eq!(
                terminal.selection_text_matches(range, &text).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn copies_wrapped_wide_and_blank_cells_on_and_off_screen() {
        // Five columns: "ab界cd" wraps after "界", and "xy" has trailing blanks.
        let mut terminal = Terminal::new(5, 2).unwrap();
        terminal.write("ab界cdef\r\nxy   \r\n1\r\n2\r\n3".as_bytes());
        let point = |row, column| SelectionPoint { row, column };
        let at_bottom = terminal.viewport_top().unwrap();
        // Rows above the viewport: the wrapped line joins, the blanks are trimmed.
        let range = CellRange {
            start: point(-4, 0),
            end: point(-2, 4),
        };
        assert_eq!(terminal.selection_text(range).unwrap(), "ab界cdef\nxy");
        // The same text below the viewport after scrolling to the top.
        terminal.restore_viewport(0).unwrap();
        let moved = i64::from(at_bottom);
        let below = CellRange {
            start: point(range.start.row + moved, 0),
            end: point(range.end.row + moved, 4),
        };
        assert_eq!((below.start.row, below.end.row), (0, 2));
        assert_eq!(terminal.selection_text(below).unwrap(), "ab界cdef\nxy");
    }

    #[test]
    fn selects_words_and_wrapped_lines() {
        use SelectionUnit::{Line, Word};

        let mut terminal = Terminal::new(24, 2).unwrap();
        let line = "tag: 中文 https://ex.io/a?q=1 終";
        terminal.write(line.as_bytes());
        terminal.write(b"\r\nnext");
        let cell = |(row, column)| CellPosition { row, column };
        for (top, hit, toward, unit, end_column, expected) in [
            (0, (0, 6), None, Word, 8, "中文"),
            (0, (0, 12), None, Word, 4, "https://ex.io/a?q=1"),
            (0, (1, 2), None, Word, 4, "https://ex.io/a?q=1"),
            (0, (1, 22), Some((1, 2)), Word, 7, "終"),
            (1, (0, 1), None, Line, 7, line),
        ] {
            terminal.restore_viewport(top).unwrap();
            let range = terminal
                .selection_group(cell(hit), cell(toward.unwrap_or(hit)), unit)
                .unwrap()
                .unwrap();
            assert_eq!(range.end.column, end_column);
            assert_eq!(terminal.selection_text(range).unwrap(), expected);
        }
    }

    #[test]
    fn a_vs16_emoji_keeps_its_two_cells_after_grapheme_mode_ends() {
        let mut terminal = Terminal::new(8, 1).unwrap();
        terminal.write("\x1b[?2027ha \u{2764}\u{fe0f} b\x1b[?2027l".as_bytes());
        let row = &terminal.snapshot().unwrap()[0];
        let cells: Vec<_> = row[1..5]
            .iter()
            .map(|c| (c.text.as_str(), c.width))
            .collect();
        assert_eq!(
            cells,
            [(" ", 1), ("\u{2764}\u{fe0f}", 2), ("", 0), (" ", 1)]
        );
        for column in [2, 3] {
            let hit = CellPosition { row: 0, column };
            // A drag by cells groups the press as the app does, from the snapshot width.
            let cells = CellRange::group(hit, row[usize::from(column)].width);
            assert_eq!(terminal.selection_text(cells).unwrap(), "\u{2764}\u{fe0f}");
            let word = terminal
                .selection_group(hit, hit, SelectionUnit::Word)
                .unwrap()
                .unwrap();
            assert_eq!((word.start.column, word.end.column), (2, 3));
            assert_eq!(terminal.selection_text(word).unwrap(), "\u{2764}\u{fe0f}");
        }
        let drag = CellRange {
            start: SelectionPoint { row: 0, column: 0 },
            end: SelectionPoint { row: 0, column: 3 },
        };
        assert_eq!(terminal.selection_text(drag).unwrap(), "a \u{2764}\u{fe0f}");
    }

    #[test]
    fn finds_openable_links_at_grid_boundaries() {
        let parens = "(https://ex.io/a(b)),";
        let ftp = "ftp://ex.io/file,";
        let cjk = "前文https://ex.io/頁面，後文";
        let osc = "\x1b]8;;file:///tmp/a\x1b\\標abcde\x1b]8;;\x1b\\z";
        let blocked = "\x1b]8;;javascript:alert(1)\x1b\\blocked\x1b]8;;\x1b\\";
        for (columns, text, (row, column), expected) in [
            (40, parens, (0, 18), Some("https://ex.io/a(b)")),
            (40, parens, (0, 19), None),
            (40, ftp, (0, 15), Some("ftp://ex.io/file")),
            (40, ftp, (0, 16), None),
            (40, "mailto:me@ex.io.", (0, 7), Some("mailto:me@ex.io")),
            (12, "https://ex.io/abc", (1, 2), Some("https://ex.io/abc")),
            (40, cjk, (0, 21), Some("https://ex.io/頁面")),
            (40, cjk, (0, 22), None),
            (5, osc, (1, 0), Some("file:///tmp/a")),
            (40, blocked, (0, 1), None),
        ] {
            let mut terminal = Terminal::new(columns, 3).unwrap();
            terminal.write(text.as_bytes());
            let mut ranges = Vec::new();
            let found = terminal
                .link_at(CellPosition { row, column }, "host", &mut ranges)
                .unwrap();
            assert_eq!(
                found.as_ref().map(|(uri, _)| uri.as_str()),
                expected,
                "hit={row}:{column}, text={text:?}"
            );
            if let Some((uri, span)) = found {
                let label = if text == osc {
                    "標abcde"
                } else {
                    uri.as_str()
                };
                assert_eq!(terminal.selection_text(span).unwrap(), label);
            }
        }
    }

    #[test]
    fn explicit_id_groups_only_visible_runs_with_the_same_uri() {
        let mut vt = Terminal::new(24, 2).unwrap();
        vt.write(b"\x1b]8;id=a;https://x\x1b\\old\r\nA\x1b]8;;\x1b\\..\x1b]8;id=a;https://x\x1b\\B\r\n\x1b]8;id=b;https://x\x1b\\C\x1b]8;id=a;https://y\x1b\\D");
        let mut ranges = Vec::new();
        let (uri, label) = vt
            .link_at(CellPosition { row: 0, column: 3 }, "", &mut ranges)
            .unwrap()
            .unwrap();
        assert_eq!(uri.as_str(), "https://x");
        assert_eq!(vt.selection_text(label).unwrap(), "B");
        let spans: Vec<_> = ranges
            .iter()
            .map(|range| (range.start.row, range.start.column, range.end.column))
            .collect();
        assert_eq!(spans, [(0, 0, 0), (0, 3, 3)]);
    }

    #[test]
    fn wrapped_link_stamp_ignores_output_on_an_unrelated_row() {
        let mut vt = Terminal::new(12, 4).unwrap();
        vt.write(b"https://ex.io/abc\r\nlog");
        vt.render_snapshot().unwrap();
        let hit = CellPosition { row: 0, column: 1 };
        let stamp = vt.link_stamp(hit);
        vt.write(b"ging");
        assert_eq!(vt.link_stamp(hit), stamp);
        assert!(!stamp.1);
        vt.write(b"\x1b[2;1H!");
        assert_ne!(vt.link_stamp(hit), stamp);
    }
}
