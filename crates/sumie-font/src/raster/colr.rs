use skrifa::font::glyph::color::{Brush, Color, ColorGlyph, CompositeMode, PaintSink};
use skrifa::raw::types::{BoundingBox, Matrix};
use skrifa::{Font, GlyphId, ScalerFont};
use zeno::{Mask, Transform};

use super::{Path, Rasterizer};
use crate::{Atlas, AtlasGlyph, FontError, GlyphKey};

pub(crate) fn supported(font: &Font, glyph: &ColorGlyph<'_>) -> bool {
    let Some(palette) = font.palettes().get(0) else {
        return false;
    };
    let mut check = SolidCheck {
        entries: palette.colors().len(),
        supported: true,
    };
    glyph.paint(&mut check).is_ok() && check.supported
}

// Reject unsupported paints before shaping chooses the color atlas and cell origin.
struct SolidCheck {
    entries: usize,
    supported: bool,
}

impl PaintSink for SolidCheck {
    fn push_transform(&mut self, _: Matrix<f32>) {}
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, _: GlyphId) {}
    fn push_clip_box(&mut self, _: BoundingBox<f32>) {}
    fn pop_clip(&mut self) {}

    fn fill(&mut self, brush: Brush<'_>) {
        self.supported &= matches!(brush, Brush::Solid { palette_index, .. }
            if palette_index != u16::MAX && usize::from(palette_index) < self.entries);
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        self.supported &= mode as u8 <= CompositeMode::Plus as u8;
    }
}

#[derive(Default)]
pub(super) struct Buffers {
    transforms: Vec<Transform>,
    masks: Vec<Vec<u8>>,
    layers: Vec<Vec<[f32; 4]>>,
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn draw(
    rasterizer: &mut Rasterizer,
    font: &Font,
    key: GlyphKey,
    height: u32,
    atlas: &mut Atlas,
) -> Result<AtlasGlyph, FontError> {
    let width = key.color_width;
    if width.max(height) > atlas.limit() {
        return Err(FontError::AtlasFull);
    }
    let glyph = font
        .color_glyphs()
        .get(key.glyph)
        .ok_or(FontError::ColorGlyph)?;
    let ink = glyph.extents().map_err(|_| FontError::ColorGlyph)?;
    if ink.width <= 0.0 || ink.height <= 0.0 {
        return Ok(atlas.insert_blank(key));
    }
    let (w, h) = (width as f32, height as f32);
    let scale = (w / ink.width).max(h / ink.height);
    let transform = Transform::scale(scale, scale).then_translate(
        (w - ink.width * scale) * 0.5 - ink.x_bearing * scale,
        (h - ink.height * scale) * 0.5 + ink.y_bearing * scale,
    );
    let colors = font
        .palettes()
        .get(0)
        .ok_or(FontError::ColorGlyph)?
        .colors();
    let mut painter = Painter {
        rasterizer,
        scaler: ScalerFont::force_unhinted(font.clone(), None),
        colors,
        width,
        height,
        clips: 0,
        layer: 0,
        error: None,
    };
    painter.rasterizer.colr.transforms.clear();
    painter.rasterizer.colr.transforms.push(transform);
    painter.clear_layer();
    glyph
        .paint(&mut painter)
        .map_err(|_| FontError::ColorGlyph)?;
    if let Some(error) = painter.error {
        return Err(error);
    }
    atlas.insert_color(key, height, |dst, stride| {
        let width = width as usize;
        for (src, dst) in rasterizer.colr.layers[0]
            .chunks_exact(width)
            .zip(dst.chunks_mut(stride))
        {
            for (&pixel, rgba) in src.iter().zip(dst.as_chunks_mut::<4>().0) {
                *rgba = encode(pixel);
            }
        }
    })
}

struct Painter<'a, 'b> {
    rasterizer: &'a mut Rasterizer,
    scaler: ScalerFont,
    colors: &'b [Color],
    width: u32,
    height: u32,
    clips: usize,
    layer: usize,
    error: Option<FontError>,
}

impl Painter<'_, '_> {
    fn outline(&mut self, glyph: GlyphId) {
        let Rasterizer {
            path,
            outline_memory,
            ..
        } = &mut *self.rasterizer;
        path.0.clear();
        match path.draw_outline(&self.scaler, glyph, outline_memory) {
            Ok(true) => (),
            Ok(false) => self.error = Some(FontError::ColorGlyph),
            Err(error) => self.error = Some(error),
        }
    }

    fn rasterize_mask(&mut self) {
        let Rasterizer {
            path,
            scratch,
            colr,
            ..
        } = &mut *self.rasterizer;
        let mask = plane(
            &mut colr.masks,
            self.clips,
            self.width as usize * self.height as usize,
        );
        Mask::with_scratch(&path.0, scratch)
            .size(self.width, self.height)
            .transform(colr.transforms.last().copied())
            .render_into(mask, None);
    }

    fn clip_path(&mut self) {
        self.rasterize_mask();
        self.clips += 1;
        self.push_layer(CompositeMode::SrcOver);
    }

    fn clear_layer(&mut self) {
        let n = self.width as usize * self.height as usize;
        plane(&mut self.rasterizer.colr.layers, self.layer, n);
    }

    fn paint_solid(&mut self, brush: &Brush<'_>, masked: bool) {
        // Eligibility was checked before assigning the color atlas key.
        let &Brush::Solid {
            palette_index,
            alpha,
        } = brush
        else {
            unreachable!()
        };
        let Color {
            red,
            green,
            blue,
            alpha: opacity,
        } = self.colors[usize::from(palette_index)];
        let linear = [red, green, blue].map(decode);
        let alpha = alpha * f32::from(opacity) / 255.0;
        let colr = &mut self.rasterizer.colr;
        let dst = &mut colr.layers[self.layer];
        if masked {
            for (pixel, &coverage) in dst.iter_mut().zip(&colr.masks[self.clips]) {
                if coverage != 0 {
                    over(pixel, linear, alpha * f32::from(coverage) / 255.0);
                }
            }
        } else {
            for pixel in dst {
                over(pixel, linear, alpha);
            }
        }
    }
}

impl PaintSink for Painter<'_, '_> {
    fn push_transform(&mut self, t: Matrix<f32>) {
        let transforms = &mut self.rasterizer.colr.transforms;
        // PathSink flips Y before Zeno sees the path, so conjugate the font matrix by that flip.
        let transform = Transform::new(t.xx, -t.yx, -t.xy, t.yy, t.dx, -t.dy);
        transforms.push(transform.then(transforms.last().unwrap()));
    }

    fn pop_transform(&mut self) {
        self.rasterizer.colr.transforms.pop();
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.outline(glyph);
        self.clip_path();
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        use skrifa::PathSink as _;
        let path: &mut Path = &mut self.rasterizer.path;
        path.0.clear();
        path.move_to(b.x_min, b.y_min);
        path.line_to(b.x_max, b.y_min);
        path.line_to(b.x_max, b.y_max);
        path.line_to(b.x_min, b.y_max);
        path.close();
        self.clip_path();
    }

    fn pop_clip(&mut self) {
        self.clips -= 1;
        let colr = &mut self.rasterizer.colr;
        // Clip the isolated group once, not each overlapping fill at the antialiased edge.
        for (pixel, &coverage) in colr.layers[self.layer]
            .iter_mut()
            .zip(&colr.masks[self.clips])
        {
            *pixel = pixel.map(|v| v * f32::from(coverage) / 255.0);
        }
        self.pop_layer_with_mode(CompositeMode::SrcOver);
    }

    fn fill(&mut self, brush: Brush<'_>) {
        self.paint_solid(&brush, false);
    }

    fn fill_glyph(&mut self, glyph: GlyphId, _: Option<Matrix<f32>>, brush: Brush<'_>) {
        self.outline(glyph);
        self.rasterize_mask();
        self.paint_solid(&brush, true);
    }

    fn push_layer(&mut self, _: CompositeMode) {
        self.layer += 1;
        self.clear_layer();
    }

    fn pop_layer_with_mode(&mut self, mode: CompositeMode) {
        let (previous, current) = self.rasterizer.colr.layers.split_at_mut(self.layer);
        self.layer -= 1;
        for (dst, &src) in previous[self.layer].iter_mut().zip(&current[0]) {
            let (s, d) = factors(mode, src[3], dst[3]);
            for (dst, src) in dst.iter_mut().zip(src) {
                *dst = (src * s + *dst * d).min(1.0);
            }
        }
    }
}

fn plane<T: Copy + Default>(planes: &mut Vec<Vec<T>>, depth: usize, size: usize) -> &mut [T] {
    if depth == planes.len() {
        planes.push(Vec::new());
    }
    let pixels = &mut planes[depth];
    pixels.clear();
    pixels.resize(size, T::default());
    pixels
}

fn factors(mode: CompositeMode, src: f32, dst: f32) -> (f32, f32) {
    use CompositeMode::{
        Clear, Dest, DestAtop, DestIn, DestOut, DestOver, Plus, Src, SrcAtop, SrcIn, SrcOut,
        SrcOver, Xor,
    };
    match mode {
        Clear => (0.0, 0.0),
        Src => (1.0, 0.0),
        Dest => (0.0, 1.0),
        SrcOver => (1.0, 1.0 - src),
        DestOver => (1.0 - dst, 1.0),
        SrcIn => (dst, 0.0),
        DestIn => (0.0, src),
        SrcOut => (1.0 - dst, 0.0),
        DestOut => (0.0, 1.0 - src),
        SrcAtop => (dst, 1.0 - src),
        DestAtop => (1.0 - dst, src),
        Xor => (1.0 - dst, 1.0 - src),
        Plus => (1.0, 1.0),
        _ => unreachable!(),
    }
}

fn over(dst: &mut [f32; 4], [r, g, b]: [f32; 3], alpha: f32) {
    for (dst, src) in dst.iter_mut().zip([r, g, b, 1.0]) {
        *dst = src * alpha + *dst * (1.0 - alpha);
    }
}

fn decode(srgb: u8) -> f32 {
    let c = f32::from(srgb) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn encode([r, g, b, a]: [f32; 4]) -> [u8; 4] {
    let alpha = (a * 255.0).round() as u8;
    if alpha == 0 {
        return [0; 4];
    }
    let [r, g, b] = [r, g, b].map(|c| {
        let linear = (c / a).min(1.0);
        let srgb = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * a * 255.0).round() as u8
    });
    [r, g, b, alpha]
}

#[cfg(test)]
mod tests {
    use crate::{FontOptions, FontSystem, Hinting};

    fn fixture() -> FontSystem {
        let bytes: Vec<u8> = include_str!("../../tests/colr-font.hex")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .flat_map(|line| line.as_bytes().as_chunks::<2>().0)
            .map(|hex| u8::from_str_radix(str::from_utf8(hex).unwrap(), 16).unwrap())
            .collect();
        let opts = FontOptions {
            hinting: Hinting::Off,
            ..FontOptions::default()
        };
        let mut fonts = FontSystem::new("monospace", 16.0, 1.0, opts).unwrap();
        let font = super::Font::new(skrifa::font::Blob::from(bytes), 0).unwrap();
        fonts.metrics = crate::CellMetrics::measure(&font, 16.0).unwrap();
        fonts.faces[0].font = font;
        fonts.faces[0].baseline = fonts.metrics.baseline;
        fonts
    }

    fn pixels<'a>(fonts: &'a mut FontSystem, text: &str) -> impl Fn(u32, u32) -> [u8; 4] + 'a {
        let key = fonts.shape(text, &[2]).unwrap().glyphs[0].key;
        let rect = fonts.rasterize(key).unwrap().rect;
        assert!(key.is_color(), "{text} did not reach the RGBA atlas");
        assert_eq!([rect.width, rect.height], [16, 16]);
        let atlas = fonts.color_atlas();
        let [stride, _] = atlas.dimensions();
        move |x, y| {
            let i = ((rect.y + y) * stride + rect.x + x) as usize * 4;
            atlas.pixels()[i..i + 4].try_into().unwrap()
        }
    }

    #[test]
    fn colrv0_layers_reach_the_rgba_atlas() {
        let mut fonts = fixture();
        let pixel = pixels(&mut fonts, "A");
        assert_eq!(pixel(2, 4), [187, 0, 188, 255]);
        assert_eq!(pixel(13, 4), [255, 0, 0, 255]);
    }

    #[test]
    fn colrv1_solid_layers_transform_clip_and_composite() {
        let mut fonts = fixture();
        let pixel = pixels(&mut fonts, "B");
        assert_eq!(pixel(13, 2), [64, 0, 0, 64]);
        assert_eq!(pixel(13, 13), [0, 0, 64, 64]);
        assert_eq!(pixel(2, 2), [0, 0, 64, 64]);
    }

    #[test]
    fn colrv1_gradient_keeps_its_outline() {
        let mut fonts = fixture();
        let key = fonts.shape("C", &[2]).unwrap().glyphs[0].key;
        assert!(!key.is_color());
        let rect = fonts.rasterize(key).unwrap().rect;
        assert!(rect.width > 0 && rect.height > 0);
        assert!(fonts.atlas().pixels().contains(&255));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn installed_colrv0_font_has_colored_ink() {
        let family = "Noto Znamenny Musical Notation";
        let mut fonts = FontSystem::new("monospace", 24.0, 1.0, FontOptions::default()).unwrap();
        let ch = '\u{1cf00}';
        let matched = fonts
            .discovery
            .find(Some(ch), crate::FontStyle::default())
            .unwrap();
        if matched.family != family {
            eprintln!("skipped: fontconfig did not select {family} for U+1CF00");
            return;
        }
        let key = fonts.shape("\u{1cf00}", &[2]).unwrap().glyphs[0].key;
        assert_eq!(fonts.family(key.face()), Some(family));
        assert!(key.is_color());
        fonts.rasterize(key).unwrap();
        assert!(
            fonts
                .color_atlas()
                .pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|[r, g, b, a]| *a > 0 && (r != g || g != b))
        );
    }
}
