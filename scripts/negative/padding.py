"""Pane padding shows the background by default and, with `padding-color = "extend"`, the edge
cells' own backgrounds, never an overlay color. The leftover is split around the grid,
and a floating window holds whole cells."""
import sys

from negative.probe import probe, replace_once


def padding_controls():
    grid = "crates/sumie-render/src/grid.rs"
    marker = "test grid::tests::padding_takes_edge_colors_and_skips_default_backgrounds ... FAILED"
    probe("padding keeps the pane background", "test", grid,
          replace_once("if color == self.default_background || x0 >= x1 || y0 >= y1 {", "if true {"),
          marker)
    probe("padding takes the overlaid cell color", "test", grid,
          replace_once("write(self.place(strip([left, y0, x, y0 + height], first)));",
                       "let _ = first;\n"
                       "            let first = self.backgrounds[(row * columns).cast_unsigned() as usize];\n"
                       "            write(self.place(strip([left, y0, x, y0 + height], first)));"),
          marker)
    probe("edges copied from the overlaid backgrounds", "test", "src/view/paint.rs",
          lambda source: replace_once("        if self.extend_padding {\n"
                                      "            self.record_edges(rows.clone().chain(below));\n"
                                      "        }\n", "")(
              replace_once("            self.set_cursor(snapshot, composed, banner.is_some());\n        }\n",
                           "            self.set_cursor(snapshot, composed, banner.is_some());\n        }\n"
                           "        let (columns, cells) = (self.pane.grid[0] as usize, &self.pane.backgrounds);\n"
                           "        let [left, right, top, bottom] = &mut self.pane.edges;\n"
                           "        for row in cells.chunks(columns) {\n"
                           "            left.push(row[0]);\n"
                           "            right.push(row[columns - 1]);\n"
                           "        }\n"
                           "        top.extend_from_slice(&cells[..columns]);\n"
                           "        bottom.extend_from_slice(&cells[cells.len() - columns..]);\n")(source)),
          "test view::tests::padding::padding_takes_edge_cells_own_backgrounds_under_overlays ... FAILED")
    probe("cell grid ignores the tab bar", "test", "src/view/tabs.rs",
          replace_once("base: [2 * x, 2 * y + self.bar_height()],", "base: [2 * x, 2 * y],"),
          "test view::tests::cell_grid::a_window_fitted_to_the_cell_grid_leaves_whole_cells_with_and_without_"
          "the_tab_bar ... FAILED")
    if sys.platform.startswith("linux"):
        probe("a tiled window snaps to cells", "test", "crates/sumie-wayland/src/platform/cell_grid.rs",
              replace_once("WindowState::MAXIMIZED | WindowState::FULLSCREEN | WindowState::TILED",
                           "WindowState::MAXIMIZED | WindowState::FULLSCREEN"),
              "test platform::cell_grid::tests::only_a_window_free_on_every_edge_floats ... FAILED")
    probe("prompt rows extend into the padding", "test", "src/view/paint.rs",
          replace_once("let pick = |cell| if extends(cells) {", "let pick = |cell| if !cells.is_empty() {"),
          "test view::tests::padding::prompt_and_powerline_rows_keep_the_default_padding ... FAILED")
    default = "test view::tests::padding::background_padding_records_no_edges_until_a_reload_extends_it ... FAILED"
    probe("padding extends by default", "test", "src/view/paint.rs",
          replace_once("if self.extend_padding {", "if true {"), default)
    probe("a padding color reload keeps the clean paint", "test", "src/view/geometry.rs",
          replace_once("        self.padding_color = color;\n        self.repaint_all = true;\n",
                       "        self.padding_color = color;\n"), default)
    probe("leftover stays at the right and bottom", "test", "src/view/geometry.rs",
          replace_once("x: inner.x + spare[0] / 2,", "x: inner.x,"),
          "test view::tests::padding::leftover_pixels_are_split_around_the_grid ... FAILED")
    probe("Ghostty extend-always is skipped", "test", "src/config_import/ghostty.rs",
          replace_once('"extend" | "extend-always" => "extend",', '"extend" => "extend",'),
          "test translates_ghostty_config_and_keybinds ... FAILED")
