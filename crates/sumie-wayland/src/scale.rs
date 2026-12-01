use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, globals::GlobalList,
    protocol::wl_surface::WlSurface,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

use sumie_core::CellGrid;

use crate::platform::State;

const UNIT: u32 = 120;

pub(crate) struct Scale {
    viewport: Option<(WpFractionalScaleV1, WpViewport)>,
    units: u32,
}

impl Scale {
    pub(crate) fn bind(globals: &GlobalList, qh: &QueueHandle<State>, surface: &WlSurface) -> Self {
        Self {
            viewport: bind_viewport(globals, qh, surface),
            units: UNIT,
        }
    }

    pub(crate) fn units(&self) -> u32 {
        self.units
    }

    pub(crate) fn device_size(&self, (width, height): (u32, u32)) -> (u32, u32) {
        (
            device_pixels(width, self.units),
            device_pixels(height, self.units),
        )
    }

    /// The largest size within `logical` whose buffer is the grid's base plus whole cells,
    /// or `logical` while the grid is from another scale. A fractional scale cannot reach
    /// every buffer size, so the buffer may keep less than one logical pixel more.
    pub(crate) fn snap(&self, (width, height): (u32, u32), grid: &CellGrid) -> (u32, u32) {
        if grid.scale != self.units {
            return (width, height);
        }
        let [x, y] = grid.fit([
            device_pixels(width, self.units),
            device_pixels(height, self.units),
        ]);
        // The smallest logical size whose rounded buffer holds `target` pixels.
        let logical = |target: u32, limit: u32| {
            let size = (u64::from(target) * u64::from(UNIT) - u64::from(UNIT / 2))
                .div_ceil(u64::from(self.units));
            u32::try_from(size).map_or(limit, |size| size.min(limit))
        };
        (logical(x, width), logical(y, height))
    }

    pub(crate) fn set_fractional(&mut self, units: u32) -> bool {
        self.set_units(units)
    }

    pub(crate) fn set_integer(&mut self, is_window: bool, version: u32, factor: i32) -> bool {
        if !is_window || self.viewport.is_some() || version < 3 {
            return false;
        }
        self.set_units(factor.unsigned_abs().saturating_mul(UNIT))
    }

    fn set_units(&mut self, units: u32) -> bool {
        if units == 0 || units == self.units {
            return false;
        }
        self.units = units;
        true
    }

    pub(crate) fn apply(&self, surface: &WlSurface, (width, height): (u32, u32)) {
        if let Some((_, viewport)) = &self.viewport {
            // buffer_scale stays at its default of 1; only the destination is in logical pixels.
            viewport.set_destination(
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            );
        } else if surface.version() >= 3 {
            surface.set_buffer_scale(i32::try_from(self.units / UNIT).unwrap_or(i32::MAX));
        }
    }
}

impl Drop for Scale {
    fn drop(&mut self) {
        if let Some((fractional, viewport)) = &self.viewport {
            fractional.destroy();
            viewport.destroy();
        }
    }
}

fn bind_viewport(
    globals: &GlobalList,
    qh: &QueueHandle<State>,
    surface: &WlSurface,
) -> Option<(WpFractionalScaleV1, WpViewport)> {
    let fractional = globals
        .bind::<WpFractionalScaleManagerV1, _, _>(qh, 1..=1, ())
        .ok()?;
    let viewport = globals.bind::<WpViewporter, _, _>(qh, 1..=1, ());
    let result = viewport.ok().map(|viewport| {
        let object = viewport.get_viewport(surface, qh, ());
        viewport.destroy();
        (fractional.get_fractional_scale(surface, qh, ()), object)
    });
    fractional.destroy();
    result
}

fn device_pixels(logical: u32, units: u32) -> u32 {
    let pixels = (u64::from(logical) * u64::from(units) + u64::from(UNIT / 2)) / u64::from(UNIT);
    u32::try_from(pixels).unwrap_or(u32::MAX)
}

impl Dispatch<WpFractionalScaleV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional_scale_changed(scale);
        }
    }
}

delegate_noop!(State: ignore WpFractionalScaleManagerV1);
delegate_noop!(State: ignore WpViewporter);
delegate_noop!(State: ignore WpViewport);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_surface_scale_does_not_resize_the_window() {
        let mut scale = Scale {
            viewport: None,
            units: UNIT,
        };

        assert!(scale.set_integer(true, 6, 2));
        assert!(!scale.set_integer(false, 6, 3));
        assert_eq!(scale.device_size((800, 600)), (1600, 1200));
    }

    #[test]
    fn snap_leaves_whole_cells_inside_the_padding_and_tab_bar() {
        let scale = |units| Scale {
            viewport: None,
            units,
        };
        // 10 logical pixels of padding per side, 13 device pixels at 1.25×.
        let grid = |units, pad: u32, cell, bar| CellGrid {
            scale: units,
            base: [2 * pad, 2 * pad + bar],
            cell,
        };
        assert_eq!(
            scale(UNIT).snap((800, 600), &grid(UNIT, 10, [9, 20], 0)),
            (20 + 86 * 9, 20 + 29 * 20)
        );
        assert_eq!(
            scale(UNIT).snap((800, 600), &grid(UNIT, 10, [9, 20], 30)),
            (20 + 86 * 9, 50 + 27 * 20)
        );
        // 2×: whole device cells of 18 × 40 are whole logical cells of 9 × 20.
        assert_eq!(
            scale(240).snap((800, 600), &grid(240, 20, [18, 40], 0)),
            (20 + 86 * 9, 20 + 29 * 20)
        );
        // 1.25×: the buffer of 1000 × 750 holds 81 × 26 cells of 12 × 27.
        let snapped = scale(150).snap((800, 600), &grid(150, 13, [12, 27], 0));
        assert_eq!(snapped, (798, 582));
        assert_eq!(
            scale(150).device_size(snapped),
            (26 + 81 * 12, 26 + 26 * 27)
        );
        // 1.25× reaches no buffer width of 992: the next one keeps a pixel more.
        let snapped = scale(150).snap((800, 600), &grid(150, 13, [14, 27], 0));
        assert_eq!(scale(150).device_size(snapped), (26 + 69 * 14 + 1, 728));
        // A grid of the previous scale, or a window narrower than one cell, is left alone.
        assert_eq!(
            scale(150).snap((800, 600), &grid(UNIT, 10, [9, 20], 0)),
            (800, 600)
        );
        assert_eq!(
            scale(UNIT).snap((28, 600), &grid(UNIT, 10, [9, 20], 0)).0,
            28
        );
    }

    #[test]
    fn device_pixels_round_half_up() {
        let sizes = [1, 2, 3, 101, 800];
        for (scale, expected) in [
            (120, [1, 2, 3, 101, 800]),
            (150, [1, 3, 4, 126, 1000]),
            (180, [2, 3, 5, 152, 1200]),
            (240, [2, 4, 6, 202, 1600]),
        ] {
            assert_eq!(
                sizes.map(|size| device_pixels(size, scale)),
                expected,
                "scale {scale}/120"
            );
        }
    }
}
