from .probe import probe, replace_once


def colr_controls():
    probe("COLR glyphs use only the outline", "font-test", "crates/sumie-font/src/discovery.rs",
          replace_once("if self.has_colr(glyph, size) {", "if false && self.has_colr(glyph, size) {"),
          "test raster::colr::tests::colrv0_layers_reach_the_rgba_atlas ... FAILED")
    probe("COLRv1 gradients are sent to the solid painter", "font-test", "crates/sumie-font/src/raster/colr.rs",
          replace_once(" && check.supported", ""),
          "test raster::colr::tests::colrv1_gradient_keeps_its_outline ... FAILED")
