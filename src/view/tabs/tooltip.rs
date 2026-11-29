//! The full title of a truncated tab, wrapped below the strip.

use sumie_font::{FontSystem, TextGlyph};
use sumie_render::{Fill, GlyphQuad, PixelRect};
use sumie_ui::Palette;

use super::{FontErrors, Mask, TabPaint, glyph_quad, place_ink};

impl TabPaint {
    /// Wrap the full title below the strip; the last line that fits ends with the ellipsis.
    pub(super) fn draw_tooltip(
        &mut self,
        index: usize,
        (mut bounds, pad): (PixelRect, u32),
        theme: Palette,
        errors: &mut FontErrors,
    ) -> Option<Fill> {
        let height = self.font.metrics().height;
        let lines = bounds.size[1].saturating_sub(2 * pad) / height;
        let width = bounds.size[0].saturating_sub(2 * pad);
        if lines == 0 || width == 0 {
            return None;
        }
        let [x, y] = bounds.origin.map(|coord| coord + pad.cast_signed());
        let mut bottom = y;
        let mut ink = Vec::new();
        let run = &self.labels[index].run;
        for (line, offset, suffix_x) in run.wrapped_lines(width, lines, &self.ellipsis) {
            ink.clear();
            ink.extend(tab_ink(&mut self.font, errors, line, -offset));
            if let Some(suffix_x) = suffix_x {
                let glyphs = &self.ellipsis.glyphs;
                ink.extend(tab_ink(&mut self.font, errors, glyphs, suffix_x - offset));
            }
            self.glyphs.cover = Some(Mask::Inside(PixelRect {
                origin: [x, bottom],
                size: [width, height],
            }));
            place_ink(&mut self.glyphs, &ink, [x, bottom], theme.selected);
            bottom += height.cast_signed();
        }
        bounds.size[1] = (bottom - y).cast_unsigned() + 2 * pad;
        Some(Fill {
            rect: bounds,
            color: theme.surface,
        })
    }
}

pub(super) fn tab_ink<'a>(
    font: &'a mut FontSystem,
    errors: &'a mut FontErrors,
    glyphs: &'a [TextGlyph],
    offset: i32,
) -> impl Iterator<Item = GlyphQuad> + 'a {
    glyphs
        .iter()
        .filter_map(move |glyph| match font.rasterize(glyph.key) {
            Ok(image) if image.rect.width != 0 && image.rect.height != 0 => Some(glyph_quad(
                image,
                glyph.key.is_color(),
                [glyph.x + offset, glyph.y],
                [0, 0],
                [0; 4],
            )),
            Ok(_) => None,
            Err(error) => {
                errors.warn(&error);
                None
            }
        })
}
