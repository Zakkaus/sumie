from negative.probe import probe, replace_once


def rectangle_selection_controls():
    probe("Ctrl+Alt drag bypasses rectangle selection", "rectangle-test", "crates/sumie-core/src/mouse.rs",
          replace_once("left && event.modifiers.rectangle_selection() && event.over_grid", "false"),
          "test mouse::tests::ctrl_alt_drag_reserves_the_rectangle_on_both_platforms ... FAILED")
    probe("rectangle modifiers keep link actions enabled", "rectangle-test", "crates/sumie-core/src/lib.rs",
          replace_once("!modifiers.rectangle_selection()", "true"),
          "test app::tabs::tests::confirm::rectangle_modifiers_hide_link_actions ... FAILED")
    probe("rectangle highlight clips a wide glyph", "rectangle-test", "crates/sumie-core/src/selection.rs",
          replace_once("width(left) == 0", "width(left) == 2"),
          "test app::tabs::tests::confirm::rectangle_drag_highlights_and_copies_whole_cells ... FAILED")
    probe("rectangle copy joins rows without newlines", "rectangle-test", "crates/sumie-vt/src/selection.rs",
          replace_once("if row != range.start.row {", "if false {"),
          "test app::tabs::tests::confirm::rectangle_drag_highlights_and_copies_whole_cells ... FAILED")
