//! Measure and draw tab chrome in its own atlas; hit-test only the presented strip.

use std::{borrow::Cow, time::Instant};

use sumie_core::notify::Progress;
use sumie_font::{FontError, FontOptions, FontSystem, GlyphKey, TextRun};
use sumie_render::{AtlasRect, ChromeLayer, Fill, GlyphQuad, PixelRect, Rgba};
use sumie_ui::{
    LABEL_FAMILY, LABEL_PX, LABEL_WEIGHT, NUMBER_FAMILY, NUMBER_PX, Palette, TAB_TOOLTIP_DELAY,
    TabHit, TabLayout, TabMeasurement, TabPalette, tab_bar_height,
};
use sumie_vt::Snapshot;
use unicode_segmentation::UnicodeSegmentation;

use super::{
    FontErrors, Glyphs, View,
    attributes::glyph_quad,
    collect_dirty,
    edge::{draw_tab_tooltip, tab_ink},
    overlays::Mask,
    rgba, upload,
};
use crate::{Result, platform::Position};

pub(super) struct Tabs {
    count: usize,
    height: u32,
    presented_height: u32,
    paint: Option<TabPaint>,
    pointer: Option<Position>,
    presented: Option<TabPlacement>,
    tooltip: Option<(usize, Instant)>,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            count: 1,
            height: 0,
            presented_height: 0,
            paint: None,
            pointer: None,
            presented: None,
            tooltip: None,
        }
    }
}

#[derive(Clone)]
struct TabPlacement {
    layout: TabLayout,
    size: [u32; 2],
    active: usize,
    hover: Option<TabHit>,
    tooltip: Option<usize>,
}

impl TabPlacement {
    fn hovered_tab(&self) -> Option<usize> {
        tab_index(self.hover)
    }
}

fn tab_index(hit: Option<TabHit>) -> Option<usize> {
    match hit {
        Some(TabHit::Tab(index) | TabHit::Close(index)) => Some(index),
        _ => None,
    }
}

#[derive(Default)]
struct TabLabel {
    source: String,
    run: TextRun,
    ink: Vec<GlyphQuad>,
    fit: Option<u32>,
}

struct TabDigits {
    keys: [GlyphKey; 10],
    ink: Option<[Option<GlyphQuad>; 10]>,
    cell: u32,
}

struct TabPaint {
    font: FontSystem,
    glyphs: Glyphs,
    dirty: [Vec<AtlasRect>; 2],
    labels: Vec<TabLabel>,
    measurements: Vec<TabMeasurement>,
    digits: TabDigits,
    ellipsis: TextRun,
    scratch: String,
    frame: Option<(TabPlacement, TabPalette)>,
    fills: Vec<Fill>,
    overlay_text: Option<(usize, Rgba)>,
}

impl Tabs {
    pub(super) fn rescale(&mut self, scale: u32) -> Result<()> {
        self.paint = (self.count >= 2)
            .then(|| TabPaint::new(scale))
            .transpose()?;
        Ok(())
    }

    pub(super) fn layer(&self) -> Option<ChromeLayer<'_>> {
        let paint = self.paint.as_ref()?;
        let (_, palette) = paint.frame.as_ref()?;
        Some(ChromeLayer {
            fills: &paint.fills,
            glyphs: &paint.glyphs.quads,
            text_background: palette.surface,
            overlay_text: paint.overlay_text,
            atlas: upload(&paint.font, &paint.dirty),
        })
    }

    pub(super) fn presented(&mut self) {
        self.presented_height = self.height;
        self.presented = self
            .paint
            .as_ref()
            .and_then(|paint| paint.frame.as_ref().map(|(placement, _)| placement.clone()));
        let hover = self
            .presented
            .as_ref()
            .and_then(|p| p.hovered_tab().filter(|&i| p.layout.title_is_truncated(i)));
        if hover != self.tooltip.map(|(index, _)| index) {
            self.tooltip = hover.map(|index| (index, Instant::now() + TAB_TOOLTIP_DELAY));
        }
        if let Some(paint) = &mut self.paint {
            paint.font.clear_dirty_regions();
            paint.dirty.iter_mut().for_each(Vec::clear);
        }
    }
}

impl View {
    /// Returns true only when showing or hiding the strip changes the available PTY pixels.
    pub(crate) fn set_tab_count(&mut self, count: usize) -> Result<bool> {
        if count == self.tabs.count {
            return Ok(false);
        }
        if count >= 2 && self.tabs.paint.is_none() {
            self.tabs.paint = Some(TabPaint::new(self.scale)?);
        }
        self.reset_hits();
        self.tabs.count = count;
        let old = self.tabs.height;
        self.resize_strip();
        Ok(old != self.tabs.height)
    }

    pub(super) fn resize_strip(&mut self) {
        self.tabs.height = tab_bar_height(self.tabs.count, self.scale_units(), self.device[1]);
    }

    pub(super) fn scale_units(&self) -> u16 {
        u16::try_from(self.scale).expect("validated device scale")
    }

    pub(super) const fn bar_height(&self) -> u32 {
        self.tabs.height
    }

    /// A layout change must not turn a hit on old chrome into an action on a different tab.
    pub(crate) fn reset_hits(&mut self) {
        self.tabs.presented = None;
        self.tabs.tooltip = None;
        if let Some(paint) = &mut self.tabs.paint {
            paint.frame = None;
        }
        self.presented_search = None;
    }

    pub(crate) fn over_tab_bar(&self, position: Position) -> bool {
        let [x, y] = self.window_pixel(position);
        let occluded = self.tabs.height.max(self.tabs.presented_height);
        (0.0..f64::from(self.device[0])).contains(&x) && (0.0..f64::from(occluded)).contains(&y)
    }

    /// Remember the reported position even when the pointer is outside the current strip.
    /// Returns whether the built frame needs a hover repaint.
    pub(crate) fn set_tab_pointer(&mut self, position: Option<Position>) -> bool {
        self.tabs.pointer = position;
        if let Some((index, _)) = self.tabs.tooltip
            && self.tabs.presented.as_ref().and_then(|shown| {
                tab_index(position.and_then(|p| shown.layout.hit(self.window_pixel(p))))
            }) != Some(index)
        {
            self.tabs.tooltip = None;
        }
        self.tabs
            .paint
            .as_ref()
            .and_then(|paint| paint.frame.as_ref())
            .is_some_and(|(placement, _)| {
                let hover = position.and_then(|p| placement.layout.hit(self.window_pixel(p)));
                hover != placement.hover
            })
    }

    pub(crate) fn tab_tooltip_deadline(&self) -> Option<Instant> {
        let (index, at) = self.tabs.tooltip?;
        (self.tabs.presented.as_ref()?.tooltip != Some(index)).then_some(at)
    }

    /// Includes the reserved close area, even before the hover frame reveals the button.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn tab_hover_hit(&self, position: Position) -> Option<TabHit> {
        self.tabs
            .presented
            .as_ref()?
            .layout
            .hit(self.window_pixel(position))
    }

    pub(crate) fn tab_hit(&self, position: Position) -> Option<TabHit> {
        let presented = self.tabs.presented.as_ref()?;
        match presented.layout.hit(self.window_pixel(position))? {
            TabHit::Close(index)
                if index != presented.active && presented.hovered_tab() != Some(index) =>
            {
                Some(TabHit::Tab(index))
            }
            hit => Some(hit),
        }
    }

    pub(crate) fn truncated_tab_hit(&self, position: Position) -> Option<TabHit> {
        let shown = self.tabs.presented.as_ref()?;
        let hit = shown.layout.hit(self.window_pixel(position));
        let index = tab_index(hit)?;
        hit.filter(|_| shown.layout.title_is_truncated(index))
    }

    /// Call after composing the terminal panes, before presenting. Labels, activity flags and progress
    /// are in window order.
    pub(crate) fn draw_tabs<'a>(
        &mut self,
        titles: impl Iterator<Item = (&'a str, bool, Option<Progress>)>,
        active: usize,
        snapshot: &Snapshot,
        now: Instant,
    ) {
        let scale = self.scale_units();
        let pointer = self.tabs.pointer.map(|p| self.window_pixel(p));
        let Some(paint) = &mut self.tabs.paint else {
            return;
        };
        if self.tabs.height == 0 {
            paint.frame = None;
            return;
        }
        let (measured, shaped) =
            paint.measure(self.tabs.count, active, titles, &mut self.font_errors);
        let palette = TabPalette::new(
            rgba(snapshot.background),
            rgba(snapshot.foreground),
            rgba(snapshot.ansi_yellow),
            rgba(snapshot.ansi_red),
        );
        // Paint follows the new layout; actions continue to use only the presented placement.
        let previous = paint
            .frame
            .as_ref()
            .filter(|(p, _)| !measured && p.size == self.device && p.active == active);
        let layout = if let Some((frame, _)) = previous {
            Cow::Borrowed(&frame.layout)
        } else if let Some(layout) = TabLayout::new(self.device, scale, active, &paint.measurements)
        {
            Cow::Owned(layout)
        } else {
            paint.frame = None;
            return;
        };
        let hover = pointer.and_then(|point| layout.hit(point));
        let tooltip = self.tabs.tooltip.and_then(|(index, at)| {
            (now >= at && tab_index(hover) == Some(index) && layout.title_is_truncated(index))
                .then_some(index)
        });
        let unchanged =
            previous.is_some_and(|(p, c)| (p.hover, p.tooltip, *c) == (hover, tooltip, palette));
        if !shaped && unchanged {
            return;
        }
        let placement = TabPlacement {
            layout: layout.into_owned(),
            size: self.device,
            active,
            hover,
            tooltip,
        };
        paint.build(placement, palette, self.palette, &mut self.font_errors);
    }
}

impl TabPaint {
    fn new(scale: u32) -> Result<Self> {
        let scale = f32::from(u16::try_from(scale)?) / 120.0;
        let options = FontOptions {
            weight: Some(LABEL_WEIGHT),
            ..FontOptions::default()
        };
        let mut font = FontSystem::new(LABEL_FAMILY, LABEL_PX, scale, options)
            .or_else(|_| FontSystem::new(NUMBER_FAMILY, LABEL_PX, scale, options))?;
        let digits = TabDigits::new(&mut font, NUMBER_PX * scale)?;
        let ellipsis = shape_truncation_suffix(&mut font, ["…", "..."]);
        Ok(Self {
            font,
            glyphs: Glyphs::default(),
            dirty: Default::default(),
            labels: Vec::new(),
            measurements: Vec::new(),
            digits,
            ellipsis,
            scratch: String::new(),
            frame: None,
            fills: Vec::new(),
            overlay_text: None,
        })
    }

    fn measure<'a>(
        &mut self,
        count: usize,
        active: usize,
        titles: impl Iterator<Item = (&'a str, bool, Option<Progress>)>,
        errors: &mut FontErrors,
    ) -> (bool, bool) {
        let mut measured = count != self.labels.len();
        let mut shaped = false;
        self.labels.resize_with(count, TabLabel::default);
        self.measurements.resize_with(count, || TabMeasurement {
            number: 0,
            title: 0,
            activity: false,
            progress: None,
        });
        for (index, ((label, measurement), (title, activity, progress))) in self
            .labels
            .iter_mut()
            .zip(&mut self.measurements)
            .zip(titles)
            .enumerate()
        {
            shaped |= label.update(title, &mut self.scratch, &mut self.font, errors);
            let next = TabMeasurement {
                number: self.digits.width(index + 1),
                title: label.run.width(),
                activity: activity && index != active,
                progress,
            };
            measured |= *measurement != next;
            *measurement = next;
        }
        (measured, shaped)
    }

    fn build(
        &mut self,
        placement: TabPlacement,
        palette: TabPalette,
        theme: Palette,
        errors: &mut FontErrors,
    ) {
        // A reset invalidates every cached quad, including ink emitted earlier in this frame.
        for _ in 0..2 {
            let generation = self.font.atlas_resets();
            self.draw_chrome(&placement, palette, theme, errors);
            if generation == self.font.atlas_resets() {
                break;
            }
            self.digits.ink = None;
            for label in &mut self.labels {
                label.fit = None;
            }
            self.glyphs.quads.clear();
            if self.overlay_text.take().is_some() {
                self.fills.pop();
            }
        }
        collect_dirty(&self.font, &mut self.dirty);
        self.frame = Some((placement, palette));
    }

    fn draw_chrome(
        &mut self,
        placement: &TabPlacement,
        palette: TabPalette,
        theme: Palette,
        errors: &mut FontErrors,
    ) {
        self.digits.prepare(&mut self.font, errors);
        self.glyphs.quads.clear();
        self.fills.clear();
        placement
            .layout
            .fills(palette, placement.hover, &mut self.fills);
        for index in placement.layout.visible() {
            self.draw_label(index, placement, palette, errors);
        }
        let first = self.glyphs.quads.len();
        self.overlay_text = placement.tooltip.and_then(|index| {
            let fill = draw_tab_tooltip(
                &mut self.font,
                errors,
                &mut self.glyphs,
                &self.labels[index].run,
                &self.ellipsis,
                placement.layout.tooltip_bounds(index),
                theme,
            )?;
            self.fills.push(fill);
            Some((first, fill.color))
        });
    }

    fn draw_label(
        &mut self,
        index: usize,
        placement: &TabPlacement,
        palette: TabPalette,
        errors: &mut FontErrors,
    ) {
        let layout = &placement.layout;
        let rect = layout.number(index);
        let metrics = self.font.metrics();
        let top = (rect.size[1].cast_signed() - metrics.height.cast_signed()) / 2;
        let selected = index == placement.active;
        let color = if selected {
            palette.selected
        } else if placement.hovered_tab() == Some(index) {
            palette.hovered
        } else {
            palette.label
        };
        let digit_color = if selected {
            palette.active_number
        } else {
            palette.digits()
        };
        self.digits
            .draw(index + 1, rect, top, digit_color, &mut self.glyphs);
        layout.activity_dot(palette, index, &mut self.fills);
        let title = layout.title(index);
        let label = &mut self.labels[index];
        label.fit_ink(title.size[0], &self.ellipsis, &mut self.font, errors);
        self.glyphs.cover = Some(Mask::Inside(title));
        place_ink(&mut self.glyphs, &label.ink, [title.origin[0], top], color);
    }
}

fn shape_truncation_suffix(font: &mut FontSystem, candidates: [&str; 2]) -> TextRun {
    let mut run = TextRun::default();
    for candidate in candidates {
        if font
            .shape_text_into(candidate.graphemes(true), &mut run)
            .is_ok()
        {
            break;
        }
    }
    run
}

impl TabLabel {
    fn update(
        &mut self,
        source: &str,
        scratch: &mut String,
        font: &mut FontSystem,
        errors: &mut FontErrors,
    ) -> bool {
        if self.source == source {
            return false;
        }
        self.source.clear();
        self.source.push_str(source);
        self.fit = None;
        scratch.clear();
        if source.chars().any(char::is_control) {
            scratch.extend(
                source
                    .chars()
                    .map(|ch| if ch.is_control() { ' ' } else { ch }),
            );
        }
        loop {
            let input = if scratch.is_empty() {
                source
            } else {
                scratch.as_str()
            };
            let Err(error) = font.shape_text_into(input.graphemes(true), &mut self.run) else {
                break;
            };
            errors.warn(&error);
            let FontError::MissingGlyph {
                codepoint: value, ..
            } = error
            else {
                break;
            };
            let Some(ch) = char::from_u32(value).filter(|&ch| ch != '\u{fffd}') else {
                break;
            };
            if scratch.is_empty() {
                scratch.push_str(source);
            }
            let mut start = 0;
            while let Some(offset) = scratch[start..].find(ch) {
                start += offset;
                scratch.replace_range(start..start + ch.len_utf8(), "\u{fffd}");
                start += '\u{fffd}'.len_utf8();
            }
        }
        true
    }

    fn fit_ink(
        &mut self,
        width: u32,
        ellipsis: &TextRun,
        font: &mut FontSystem,
        errors: &mut FontErrors,
    ) {
        if self.fit == Some(width) {
            return;
        }
        let (prefix, suffix_x, _) = self.run.fit(width, ellipsis);
        self.ink.clear();
        self.ink.extend(tab_ink(font, errors, prefix, 0));
        if let Some(x) = suffix_x {
            self.ink.extend(tab_ink(font, errors, &ellipsis.glyphs, x));
        }
        self.fit = Some(width);
    }
}

impl TabDigits {
    fn new(font: &mut FontSystem, ppem: f32) -> Result<Self> {
        let (keys, cell) = font.load_digits(NUMBER_FAMILY, ppem)?;
        Ok(Self {
            keys,
            ink: None,
            cell,
        })
    }

    fn prepare(&mut self, font: &mut FontSystem, errors: &mut FontErrors) {
        self.ink.get_or_insert_with(|| {
            self.keys.map(|key| match font.rasterize(key) {
                Ok(image) => Some(glyph_quad(
                    image,
                    key.is_color(),
                    [0, font.metrics().baseline],
                    [0, 0],
                    [0; 4],
                )),
                Err(error) => {
                    errors.warn(&error);
                    None
                }
            })
        });
    }

    fn width(&self, number: usize) -> u32 {
        (number.ilog10() + 1) * self.cell
    }

    fn draw(&self, mut number: usize, rect: PixelRect, top: i32, color: Rgba, glyphs: &mut Glyphs) {
        let ink = self.ink.as_ref().expect("tab digits prepared");
        glyphs.cover = Some(Mask::Inside(rect));
        let mut x = rect.origin[0] + (number.ilog10() * self.cell).cast_signed();
        while number != 0 {
            let digit = number % 10;
            place_ink(glyphs, ink[digit].as_slice(), [x, top], color);
            number /= 10;
            x -= self.cell.cast_signed();
        }
    }
}

fn place_ink(target: &mut Glyphs, ink: &[GlyphQuad], [x, y]: [i32; 2], color: Rgba) {
    for &glyph in ink {
        let mut glyph = glyph;
        glyph.dest.origin[0] += x;
        glyph.dest.origin[1] += y;
        glyph.color = color;
        target.push(glyph);
    }
}

#[cfg(test)]
mod tests;
