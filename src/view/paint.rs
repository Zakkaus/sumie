//! Compose one owned viewport snapshot into a reusable, pane-local grid.

use std::borrow::Cow;
use std::sync::Arc;

use sumie_core::CellRange;
use sumie_core::graphics::Placement;
use sumie_core::splits::Rect;
use sumie_font::{Decoration, FontStyle, FontSystem};
use sumie_render::{Cursor, CursorShape, DrawList, EdgeBackgrounds, PixelRect, Rgba, Scroll};
use sumie_ui::Palette;
use sumie_vt::{Cell, CursorStyle, Rgb, Snapshot, codepoint_width, grapheme_width};

use super::attributes::{Decorations, Ink, LinkHighlight};
use super::overlays::{Glyphs, SearchBox, link_banner_host};
use super::{FontErrors, Line, View, ViewerPaint, rgba};

#[derive(Clone, Copy)]
pub(crate) struct PaneFocus<'a> {
    pub(crate) active: bool,
    pub(crate) window_focused: bool,
    pub(crate) id: u64,
    pub(crate) dirty: bool,
    pub(crate) viewer: Option<&'a Placement>,
    /// Device pixels the content is scrolled up from its row boundary.
    pub(crate) scroll: u32,
}

pub(super) struct PanePaint {
    pub(super) id: Option<u64>,
    /// The view's frame serial when this paint was last rebuilt rather than reused.
    pub(super) painted: u64,
    pub(super) active: bool,
    pub(super) rect: Rect,
    pub(super) grid: [u32; 2],
    pub(super) focused: bool,
    pub(super) backgrounds: Vec<Rgba>,
    pub(super) default_background: Rgba,
    pub(super) default_backgrounds: Vec<bool>,
    /// Edge cells' own backgrounds: left, right, top and bottom, as in `EdgeBackgrounds`.
    pub(super) edges: [Vec<Rgba>; 4],
    pub(super) images: Option<Arc<Vec<Placement>>>,
    pub(super) viewer: Option<ViewerPaint>,
    pub(super) image_exclusions: [Option<PixelRect>; 2],
    pub(super) glyphs: Glyphs,
    pub(super) scroll: Scroll,
    pub(super) cursor: Option<Cursor>,
    pub(super) search_box: Option<SearchBox>,
    /// The input-method caret's cell inside the drawn preedit, when the method gives one.
    pub(super) preedit_caret: Option<[u32; 2]>,
}

impl View {
    /// IDs of the panes the last built frame repainted instead of reusing their paint.
    pub(crate) fn repainted_panes(&self) -> impl Iterator<Item = u64> + '_ {
        self.panes[..self.pane_count]
            .iter()
            .filter(|pane| pane.painted == self.frame_serial)
            .filter_map(|pane| pane.id)
    }
}

impl PanePaint {
    pub(super) fn new(rect: Rect) -> Self {
        Self {
            id: None,
            painted: 0,
            active: false,
            rect,
            grid: [0; 2],
            focused: false,
            backgrounds: Vec::new(),
            default_background: [0, 0, 0, 255],
            default_backgrounds: Vec::new(),
            edges: Default::default(),
            images: None,
            viewer: None,
            image_exclusions: [None; 2],
            glyphs: Glyphs::default(),
            scroll: Scroll::default(),
            cursor: None,
            search_box: None,
            preedit_caret: None,
        }
    }

    pub(super) fn draw_list(&self, cell_size: [u32; 2], cursor_hidden: bool) -> DrawList<'_> {
        DrawList {
            grid_size: self.grid,
            cell_size,
            origin: self.glyphs.offset,
            scroll: self.scroll,
            backgrounds: &self.backgrounds,
            images: self.images.as_ref().map_or(&[], |images| images.as_slice()),
            image_source: None,
            default_background: self.default_background,
            default_backgrounds: &self.default_backgrounds,
            edges: EdgeBackgrounds {
                left: &self.edges[0],
                right: &self.edges[1],
                top: &self.edges[2],
                bottom: &self.edges[3],
            },
            image_exclusions: self.image_exclusions,
            glyphs: &self.glyphs.quads,
            cursor: self.cursor.filter(|_| !cursor_hidden || !self.focused),
            chrome: None,
        }
    }
}

pub(super) struct PanePainter<'a> {
    pub(super) pane: &'a mut PanePaint,
    pub(super) font: &'a mut FontSystem,
    pub(super) font_errors: &'a mut FontErrors,
    pub(super) line: &'a mut Line,
    pub(super) composition: &'a mut Vec<(Piece, Line)>,
    pub(super) cell: [u32; 2],
    pub(super) background_alpha: u8,
    pub(super) backdrop: Option<Rgb>,
    pub(super) extend_padding: bool,
    pub(super) link_hint: Rgba,
    pub(super) selection_foreground: Option<Rgb>,
    pub(super) selection_background: Option<Rgb>,
    pub(super) search_bar: Option<&'a str>,
    pub(super) search_selection: std::ops::Range<usize>,
    pub(super) search_highlights: &'a [(u16, u16, u16, bool)],
    pub(super) preedit: &'a str,
    pub(super) preedit_codepoints: &'a mut Vec<u32>,
    pub(super) preedit_graphemes: bool,
    pub(super) preedit_cursor: Option<(usize, usize)>,
}

/// The cells of one row that one run of the preedit takes: before, within or after the
/// selected clause.
#[derive(Clone, Copy, Default)]
pub(super) struct Piece {
    row: u32,
    column: u32,
    cells: u32,
    run: usize,
}

/// The preedit drawn from the cursor and wrapped at the right edge, as the text it becomes
/// wraps: the first `pieces` of the composition, the cells on the cursor's row, and the
/// input-method caret's cell.
#[derive(Clone, Copy)]
struct Composed {
    row: u32,
    pieces: usize,
    cells: u32,
    caret: Option<[u32; 2]>,
}

impl PanePainter<'_> {
    pub(super) fn build(
        &mut self,
        snapshot: &Snapshot,
        selection: Option<CellRange>,
        hovered_link: LinkHighlight<'_>,
        banner: Option<&str>,
    ) {
        let banner = hovered_link.target.or(banner);
        self.pane.backgrounds.clear();
        self.pane.images = (!snapshot.images.is_empty()).then(|| Arc::clone(&snapshot.images));
        self.pane.default_background = rgba(snapshot.background);
        self.pane.default_background[3] =
            default_alpha(snapshot.background, self.background_alpha, self.backdrop);
        self.pane.default_backgrounds.clear();
        self.pane.edges.iter_mut().for_each(Vec::clear);
        self.pane.glyphs.quads.clear();
        self.set_overlay_bounds(banner.is_some());
        let composed = (self.pane.search_box.is_none() && !self.preedit.is_empty())
            .then(|| self.composition(snapshot))
            .flatten()
            .filter(|composed| composed.row != 0 || banner.is_none());
        self.pane.preedit_caret = composed.and_then(|c| c.caret);
        if let Some(message) = banner {
            let columns = self.pane.grid[0];
            let shown: Cow<str> = hovered_link
                .target
                .and_then(|uri| link_banner_host(uri, columns))
                .map_or(message.into(), |host| format!("…{host}").into());
            self.draw_banner(snapshot, &shown);
            if self.pane.images.is_some() {
                self.pane
                    .default_backgrounds
                    .resize(self.pane.grid[0] as usize, false);
            }
        }
        let composition = std::mem::take(self.composition);
        let pieces = composed.map_or(0, |c| c.pieces);
        self.draw_terminal(
            snapshot,
            selection,
            hovered_link,
            &composition[..pieces],
            usize::from(banner.is_some()),
        );
        *self.composition = composition;
        if let Some(composed) = composed {
            self.draw_composition(snapshot, composed);
        }
        self.tint_matches(snapshot, banner.is_some());
        if let Some(search_box) = self.pane.search_box {
            self.pane.glyphs.cover = None;
            self.draw_search(snapshot, search_box);
        } else {
            self.set_cursor(snapshot, composed, banner.is_some());
        }
    }

    /// Draw the preedit over the cells `draw_terminal` cleared for it.
    fn draw_composition(&mut self, snapshot: &Snapshot, composed: Composed) {
        let [color, background] = [rgba(snapshot.foreground), rgba(snapshot.background)];
        let mut marks = Decorations::default();
        for i in 0..composed.pieces {
            let Piece {
                row,
                column,
                cells,
                run,
            } = self.composition[i].0;
            let selected = run == 1 && cells > 0;
            if selected {
                let first = (row * self.pane.grid[0] + column) as usize;
                self.pane.backgrounds[first..first + cells as usize].fill(color);
                let mut origin = self.origin([column, row]);
                origin[1] -= self.pane.scroll.offset.cast_signed();
                self.pane.image_exclusions[1].get_or_insert(PixelRect {
                    origin,
                    size: [cells * self.cell[0], self.cell[1]],
                });
            }
            self.composition[i].1.draw(
                self.font,
                self.font_errors,
                &mut self.pane.glyphs,
                [column, row],
                if selected { background } else { color },
                FontStyle::default(),
            );
            // An input-method cursor takes the cursor, so the underline is a text decoration;
            // without one, the cursor underlines only the cursor's row.
            if !selected && (self.preedit_cursor.is_some() || row != composed.row) {
                for column in column..column + cells {
                    marks.draw_mark(self, [column, row], 1, Decoration::Single, color);
                }
            }
        }
    }

    /// Record the edge cells' own backgrounds before selection, search, the banner and the
    /// preedit repaint `backgrounds`, so the padding never takes an overlay color.
    fn record_edges<'s>(&mut self, rows: impl Iterator<Item = (u32, &'s Vec<Cell>)>) {
        let alpha = self.pane.default_background[3];
        let own = |cell: &Cell| {
            let mut color = rgba(cell.background);
            if cell.default_background {
                color[3] = alpha;
            }
            color
        };
        // As in Ghostty, a row with a default-background cell or a Powerline glyph, such as a
        // prompt or a status line, keeps the default padding: its colors would draw bars there.
        let extends = |cells: &[Cell]| {
            !cells.iter().any(|cell| {
                cell.default_background
                    || cell
                        .text
                        .chars()
                        .any(|ch| ('\u{e0a0}'..='\u{e0d7}').contains(&ch))
            })
        };
        let default = self.pane.default_background;
        let last = (self.pane.grid[1] + self.pane.scroll.extra_rows).saturating_sub(1);
        let [left, right, top, bottom] = &mut self.pane.edges;
        for (row, cells) in rows {
            let (Some(first), Some(end)) = (cells.first(), cells.last()) else {
                continue;
            };
            let pick = |cell| if extends(cells) { own(cell) } else { default };
            left.push(pick(first));
            right.push(pick(end));
            if row == 0 {
                top.extend(cells.iter().map(pick));
            }
            if row == last {
                bottom.extend(cells.iter().map(pick));
            }
        }
    }

    fn draw_terminal(
        &mut self,
        snapshot: &Snapshot,
        selection: Option<CellRange>,
        mut hovered_link: LinkHighlight<'_>,
        overlay: &[(Piece, Line)],
        first_row: usize,
    ) {
        let mut decorations = Decorations::default();
        let rows = (0..).zip(snapshot.rows.iter().take(self.pane.grid[1] as usize));
        // The row below the viewport is only painted while a scroll offset reveals it.
        let below = snapshot
            .below
            .as_ref()
            .filter(|_| self.pane.scroll.extra_rows != 0)
            .map(|cells| (self.pane.grid[1], cells));
        if self.extend_padding {
            self.record_edges(rows.clone().chain(below));
        }
        for (row, cells) in rows.skip(first_row).chain(below) {
            let selected = selection.and_then(|range| range.columns(row));
            let columns = overlay
                .iter()
                .filter(|(piece, _)| piece.row == row)
                .map(|(piece, _)| piece.column..piece.column + piece.cells)
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end));
            self.line.clear();
            let mut start = 0;
            let mut run = None;
            for (column, cell) in (0..).zip(cells) {
                let highlighted = selected.as_ref().is_some_and(|cols| cols.contains(&column));
                let covered = columns
                    .as_ref()
                    .is_some_and(|range| range.contains(&column));
                let (foreground, background) = if highlighted {
                    (
                        self.selection_foreground.unwrap_or(cell.background),
                        self.selection_background.unwrap_or(cell.foreground),
                    )
                } else {
                    (cell.foreground, cell.background)
                };
                let default = cell.default_background && !highlighted && !covered;
                let mut color = rgba(if covered {
                    snapshot.background
                } else {
                    background
                });
                if default {
                    color[3] = self.pane.default_background[3];
                }
                self.pane.backgrounds.push(color);
                if self.pane.images.is_some() {
                    self.pane.default_backgrounds.push(default);
                }
                if cell.width == 0 {
                    continue;
                }
                let ink = Ink::new(foreground, cell.style);
                if run != Some((highlighted, ink)) {
                    if let Some((_, previous)) = run {
                        self.finish_run([start, row], previous);
                    }
                    start = column;
                    run = Some((highlighted, ink));
                }
                let intersects = columns.as_ref().is_some_and(|columns| {
                    columns.start < column + u32::from(cell.width) && column < columns.end
                });
                if !intersects {
                    let hovered = hovered_link.at(row, column);
                    decorations.draw(self, [column, row], cell, ink.color, hovered);
                }
                self.line
                    .push(if intersects { "" } else { &cell.text }, cell.width);
            }
            if let Some((_, ink)) = run {
                self.finish_run([start, row], ink);
            }
        }
    }

    fn set_cursor(&mut self, snapshot: &Snapshot, overlay: Option<Composed>, banner: bool) {
        self.pane.cursor = snapshot.cursor.and_then(|cursor| {
            if (banner && cursor.row == 0) || (!cursor.visible && overlay.is_none()) {
                return None;
            }
            let [mut column, row] = [u32::from(cursor.column), u32::from(cursor.row)];
            let (origin, size, shape) = if let Some(Composed {
                caret: Some(caret), ..
            }) = overlay
                && self.preedit_cursor.is_some_and(|(begin, end)| begin == end)
            {
                (
                    self.origin(caret),
                    [self.cell[0].min(2), self.cell[1]],
                    CursorShape::Solid,
                )
            } else if let Some(Composed { cells, .. }) = overlay {
                if self.preedit_cursor.is_some() || cells == 0 {
                    return None;
                }
                let [x, y] = self.origin([column, row]);
                (
                    [x, y + self.cell[1].cast_signed() - 2],
                    [cells * self.cell[0], 2],
                    CursorShape::Solid,
                )
            } else {
                let cells = &snapshot.rows[row as usize];
                if self.pane.focused
                    && cursor.style == CursorStyle::Block
                    && column > 0
                    && cells[column as usize - 1].width == 2
                {
                    column -= 1;
                }
                let width = cells[column as usize].width.max(1);
                let shape = match (self.pane.focused, cursor.style) {
                    (true, CursorStyle::Block) => CursorShape::Block {
                        cell: [column, row],
                        columns: width,
                    },
                    (true, CursorStyle::Bar) => CursorShape::Bar,
                    (true, CursorStyle::Underline) => CursorShape::Underline,
                    _ => CursorShape::Hollow,
                };
                (
                    self.origin([column, row]),
                    [u32::from(width) * self.cell[0], self.cell[1]],
                    shape,
                )
            };
            Some(Cursor {
                rect: PixelRect { origin, size },
                color: rgba(cursor.color),
                shape,
            })
        });
    }

    fn composition(&mut self, snapshot: &Snapshot) -> Option<Composed> {
        let cursor = snapshot.cursor?;
        let [columns, rows] = self.pane.grid;
        let [mut column, mut row] = [u32::from(cursor.column), u32::from(cursor.row)];
        let selected = self
            .preedit_cursor
            .filter(|(begin, end)| begin != end)
            .map(|(begin, end)| (begin.min(end), begin.max(end)));
        let mut run = 0;
        let mut caret = [column, row];
        let (mut pieces, mut cells, mut first) = (0, 0, 0);
        let chars = self
            .preedit
            .char_indices()
            .filter(|(_, ch)| !ch.is_control());
        let mut remaining = chars.clone().peekable();
        self.preedit_codepoints.clear();
        if self.preedit_graphemes {
            self.preedit_codepoints
                .extend(chars.map(|(_, ch)| u32::from(ch)));
        }
        let mut codepoints = self.preedit_codepoints.as_slice();
        while let Some(&(offset, ch)) = remaining.peek() {
            let (len, width) = if codepoints.is_empty() {
                (1, codepoint_width(ch))
            } else {
                let measure = grapheme_width(codepoints);
                codepoints = &codepoints[measure.0..];
                measure
            };
            let span = u32::from(width);
            if column + span > columns {
                // The last row has no row below to wrap to.
                if row + 1 >= rows || span > columns {
                    break;
                }
                (row, column) = (row + 1, 0);
            }
            if let Some((start, end)) = selected
                && width != 0
            {
                // Zero-width codepoints share their preceding cell even with mode 2027 off.
                run = if offset >= end {
                    2
                } else {
                    let mut tail = remaining.clone();
                    usize::from(
                        tail.nth(len - 1).is_some_and(|(i, _)| i >= start)
                            || (!self.preedit_graphemes
                                && tail
                                    .take_while(|&(_, ch)| codepoint_width(ch) == 0)
                                    .any(|(i, _)| i >= start)),
                    )
                };
            }
            if width == 0 && cells == 0 {
                remaining.by_ref().take(len).for_each(drop);
                continue;
            }
            let (piece, line) = piece(self.composition, &mut pieces, [column, row], run);
            for (i, (_, ch)) in remaining.by_ref().take(len).enumerate() {
                line.text.push(ch);
                line.widths.push(if i == 0 { width } else { 0 });
            }
            piece.cells += span;
            cells += span;
            column += span;
            if row == u32::from(cursor.row) {
                first += span;
            }
            if self.preedit_cursor.is_some_and(|(begin, _)| offset < begin) {
                caret = [column.min(columns.saturating_sub(1)), row];
            }
        }
        (cells > 0).then_some(Composed {
            row: u32::from(cursor.row),
            pieces,
            cells: first,
            caret: self.preedit_cursor.map(|_| caret),
        })
    }

    pub(super) fn origin(&self, [column, row]: [u32; 2]) -> [i32; 2] {
        [
            self.pane.glyphs.offset[0] + (column * self.cell[0]).cast_signed(),
            self.pane.glyphs.offset[1] + (row * self.cell[1]).cast_signed(),
        ]
    }
}

/// The piece for the cell at `[column, row]` in `run`: the last of the first `pieces`, or a new
/// one after it.
fn piece<'a>(
    composition: &'a mut Vec<(Piece, Line)>,
    pieces: &mut usize,
    [column, row]: [u32; 2],
    run: usize,
) -> &'a mut (Piece, Line) {
    if *pieces == 0 || {
        let last = composition[*pieces - 1].0;
        (last.row, last.run) != (row, run)
    } {
        if *pieces == composition.len() {
            composition.push(Default::default());
        }
        let (piece, line) = &mut composition[*pieces];
        *piece = Piece {
            row,
            column,
            cells: 0,
            run,
        };
        line.clear();
        *pieces += 1;
    }
    &mut composition[*pieces - 1]
}

pub(super) fn palette_for_background(background: Rgb) -> Palette {
    let c = super::clear_color(background);
    Palette::for_luminance(0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b)
}

/// Whether chrome on `background` takes the light palette; a translucent macOS window gives
/// its title bar the matching appearance.
pub(crate) fn is_light(background: Rgb) -> bool {
    palette_for_background(background) == Palette::for_luminance(1.0)
}

/// Default backgrounds are clear where the window paints the same color behind the surface,
/// so the color is not composited twice.
pub(super) fn default_alpha(background: Rgb, alpha: u8, backdrop: Option<Rgb>) -> u8 {
    if backdrop == Some(background) {
        0
    } else {
        alpha
    }
}
