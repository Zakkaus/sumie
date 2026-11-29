use skrifa::font::glyph::color::{Brush, Color, ColorGlyph, CompositeMode, PaintSink};
use skrifa::raw::types::{BoundingBox, Matrix};
use skrifa::{Font, GlyphId, ScalerFont};
use zeno::{Command, Mask, Point, Transform};

use super::{Path, Rasterizer};
use crate::{Atlas, AtlasGlyph, FontError, GlyphKey};

const MAX_SCRATCH: u32 = 4 * 1024 * 1024;
const MAX_PIXEL_VISITS: u32 = 2 * 1024 * 1024;
const MAX_PASSES: u32 = 1024;

pub(crate) fn pixel_budget(font: &Font, glyph: &ColorGlyph<'_>) -> u32 {
    let Some(palette) = font.palettes().get(0) else {
        return 0;
    };
    let mut check = SolidCheck {
        entries: palette.colors().len(),
        supported: true,
        depth: 1,
        max_depth: 1,
        passes: 2, // Clear the base plane and encode the atlas entry.
    };
    if glyph.paint(&mut check).is_ok() && check.supported && check.passes <= MAX_PASSES {
        // One RGBA f32 plane and at most one mask plane per live layer.
        let memory = MAX_SCRATCH / (17 * check.max_depth);
        memory.min(MAX_PIXEL_VISITS / check.passes)
    } else {
        0
    }
}

// Reject unsupported paints before shaping chooses the color atlas and cell origin.
struct SolidCheck {
    entries: usize,
    supported: bool,
    depth: u32,
    max_depth: u32,
    passes: u32,
}

impl SolidCheck {
    fn clip(&mut self) {
        self.push_layer(CompositeMode::SrcOver);
        self.passes += 3; // Clear, rasterize and apply the mask.
    }
}

impl PaintSink for SolidCheck {
    fn push_transform(&mut self, _: Matrix<f32>) {}
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, _: GlyphId) {
        self.clip();
    }
    fn push_clip_box(&mut self, _: BoundingBox<f32>) {
        self.clip();
    }
    fn pop_clip(&mut self) {
        self.pop_layer();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        self.passes += 1;
        self.supported &= matches!(brush, Brush::Solid { palette_index, .. }
            if palette_index != u16::MAX && usize::from(palette_index) < self.entries);
    }

    fn fill_glyph(&mut self, _: GlyphId, _: Option<Matrix<f32>>, brush: Brush<'_>) {
        self.passes += 2; // Clear and rasterize the mask.
        self.fill(brush);
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        self.supported &= mode as u8 <= CompositeMode::Plus as u8;
        self.depth += 1;
        self.max_depth = self.max_depth.max(self.depth);
        self.passes += 2; // Clear and composite the layer.
    }

    fn pop_layer(&mut self) {
        self.depth -= 1;
    }
}

#[derive(Default)]
pub(super) struct Buffers {
    transforms: Vec<Matrix<f32>>,
    masks: Vec<u8>,
    layers: Vec<[f32; 4]>,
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
    let transform = Matrix::from_elements([
        scale,
        0.0,
        0.0,
        scale,
        (w - ink.width * scale) * 0.5 - ink.x_bearing * scale,
        (ink.height * scale - h) * 0.5 - ink.y_bearing * scale,
    ]);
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
    let base = painter.plane(0);
    atlas.insert_color(key, height, |dst, stride| {
        let width = width as usize;
        for (src, dst) in rasterizer.colr.layers[base]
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
    fn plane(&self, depth: usize) -> std::ops::Range<usize> {
        let area = self.width as usize * self.height as usize;
        depth * area..(depth + 1) * area
    }

    fn outline(&mut self, glyph: GlyphId) {
        if self.error.is_some() {
            return;
        }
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
        if self.error.is_some() {
            return;
        }
        let plane = self.plane(self.clips);
        let Rasterizer {
            path,
            scratch,
            colr,
            ..
        } = &mut *self.rasterizer;
        // PathSink already flipped Y. Convert the accumulated font-space matrix once.
        let [xx, yx, xy, yy, dx, dy] = colr.transforms.last().unwrap().elements();
        let transform = Transform::new(xx, -yx, -xy, yy, dx, -dy);
        for command in &mut path.0 {
            *command = command.transform(&transform);
            if !safe_command(*command) {
                self.error = Some(FontError::ColorGlyph);
                return;
            }
        }
        let mask = clear_plane(&mut colr.masks, plane);
        Mask::with_scratch(&path.0, scratch)
            .size(self.width, self.height)
            .render_into(mask, None);
    }

    fn clip_path(&mut self) {
        self.rasterize_mask();
        self.clips += 1;
        self.push_layer(CompositeMode::SrcOver);
    }

    fn clear_layer(&mut self) {
        let plane = self.plane(self.layer);
        clear_plane(&mut self.rasterizer.colr.layers, plane);
    }

    fn paint_solid(&mut self, brush: &Brush<'_>, masked: bool) {
        if self.error.is_some() {
            return;
        }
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
        let alpha = alpha.clamp(0.0, 1.0) * f32::from(opacity) / 255.0;
        let layer = self.plane(self.layer);
        let mask = self.plane(self.clips);
        let colr = &mut self.rasterizer.colr;
        let dst = &mut colr.layers[layer];
        if masked {
            for (pixel, &coverage) in dst.iter_mut().zip(&colr.masks[mask]) {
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
        transforms.push(*transforms.last().unwrap() * t);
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
        if self.error.is_none() {
            let layer = self.plane(self.layer);
            let mask = self.plane(self.clips);
            let colr = &mut self.rasterizer.colr;
            // Clip the isolated group once, not each overlapping fill at the antialiased edge.
            for (pixel, &coverage) in colr.layers[layer].iter_mut().zip(&colr.masks[mask]) {
                *pixel = pixel.map(|v| v * f32::from(coverage) / 255.0);
            }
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
        if self.error.is_none() {
            self.clear_layer();
        }
    }

    fn pop_layer_with_mode(&mut self, mode: CompositeMode) {
        let src = self.plane(self.layer);
        self.layer -= 1;
        if self.error.is_some() {
            return;
        }
        let dst = self.plane(self.layer);
        let (previous, current) = self.rasterizer.colr.layers.split_at_mut(src.start);
        for (dst, &src) in previous[dst].iter_mut().zip(&current[..src.len()]) {
            let (s, d) = factors(mode, src[3], dst[3]);
            for (dst, src) in dst.iter_mut().zip(src) {
                *dst = (src * s + *dst * d).min(1.0);
            }
        }
    }
}

fn safe_command(command: Command) -> bool {
    // Leave headroom for Zeno's signed 24.8 deltas and scanline products.
    let safe = |p: Point| p.x.abs() <= 4096.0 && p.y.abs() <= 4096.0;
    match command {
        Command::MoveTo(p) | Command::LineTo(p) => safe(p),
        Command::QuadTo(a, b) => safe(a) && safe(b),
        Command::CurveTo(a, b, c) => safe(a) && safe(b) && safe(c),
        Command::Close => true,
    }
}

fn clear_plane<T: Copy + Default>(data: &mut Vec<T>, plane: std::ops::Range<usize>) -> &mut [T] {
    let reused = plane.start..plane.end.min(data.len());
    if !reused.is_empty() {
        data[reused].fill(T::default());
    }
    if data.len() < plane.end {
        data.resize(plane.end, T::default());
    }
    &mut data[plane]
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

    #[test]
    fn colrv1_rotates_a_nested_translation() {
        let mut fonts = fixture();
        let pixel = pixels(&mut fonts, "D");
        assert_eq!(pixel(2, 4), [255, 0, 0, 255]);
        assert_eq!(pixel(2, 12), [0; 4]);
    }

    #[test]
    fn colrv1_clamps_alpha_before_applying_cpal_opacity() {
        let mut fonts = fixture();
        assert_eq!(pixels(&mut fonts, "E")(8, 8), [0, 0, 128, 128]);
    }

    #[test]
    fn colrv1_rejects_out_of_range_mask_coordinates() {
        let mut fonts = fixture();
        let key = fonts.shape("F", &[2]).unwrap().glyphs[0].key;
        assert!(key.is_color());
        assert!(matches!(
            fonts.rasterize(key),
            Err(crate::FontError::ColorGlyph)
        ));
    }

    #[test]
    fn colrv1_over_budget_layers_keep_the_outline() {
        assert_budget_outline("B", 256);
    }

    #[test]
    fn colrv0_over_budget_fills_keep_the_outline() {
        assert_budget_outline("G", 384);
    }

    fn assert_budget_outline(text: &str, height: u32) {
        let mut fonts = fixture();
        assert!(fonts.shape(text, &[2]).unwrap().glyphs[0].key.is_color());
        fonts.metrics.width = 128;
        fonts.metrics.height = height;
        assert!(fonts.shape("A", &[2]).unwrap().glyphs[0].key.is_color());
        let key = fonts.shape(text, &[2]).unwrap().glyphs[0].key;
        assert!(!key.is_color());
        assert!(fonts.rasterize(key).unwrap().rect.width > 0);
        assert!(fonts.atlas().pixels().contains(&255));
    }
}
