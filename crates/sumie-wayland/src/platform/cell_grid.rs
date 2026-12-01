//! Floating windows commit whole terminal cells, as foot's `resize-by-cells` does. xdg-shell
//! lets a floating client pick a smaller size than its configure; a maximized, fullscreen or
//! tiled one keeps the compositor's exact size. sumie draws no client-side decorations, so
//! the window geometry is the surface and follows the committed size.

use smithay_client_toolkit::reexports::csd_frame::WindowState;
use sumie_core::CellGrid;

use super::{Platform, State};
use crate::Event;

impl Platform {
    /// Snap floating sizes to `grid` from the next configure on; a later grid, such as a
    /// font zoom, never resizes the window by itself. The first grid also snaps the current
    /// size and returns that resize, which the caller handles before its next frame so the
    /// first frame already shows whole cells.
    pub fn set_cell_grid(&mut self, grid: CellGrid) -> Option<Event> {
        let state = &mut self.state;
        let first = state.cell_grid.replace(grid).is_none();
        if !first || !state.floating {
            return None;
        }
        let logical = state.scale.snap(state.logical, &grid);
        if logical == state.logical {
            return None;
        }
        state.logical = logical;
        state.geometry_dirty = true;
        Some(state.resized())
    }
}

impl State {
    /// The size to commit for a configure. A floating window snaps a new suggestion; one that
    /// repeats the current size, as on a focus change, keeps it, so a grid that changed since
    /// the last resize waits for the next one.
    pub(super) fn configured_size(
        &mut self,
        state: WindowState,
        suggested: (u32, u32),
    ) -> (u32, u32) {
        self.floating = floating(state);
        match self.cell_grid {
            Some(grid) if self.floating && suggested != self.logical => {
                self.scale.snap(suggested, &grid)
            }
            _ => suggested,
        }
    }
}

fn floating(state: WindowState) -> bool {
    !state.intersects(WindowState::MAXIMIZED | WindowState::FULLSCREEN | WindowState::TILED)
}

#[cfg(test)]
mod tests {
    use super::{WindowState, floating};

    #[test]
    fn only_a_window_free_on_every_edge_floats() {
        assert!(floating(WindowState::empty()));
        assert!(floating(WindowState::ACTIVATED | WindowState::RESIZING));
        for state in [
            WindowState::MAXIMIZED,
            WindowState::FULLSCREEN,
            WindowState::TILED_LEFT,
            WindowState::TILED_RIGHT,
            WindowState::TILED_TOP,
            WindowState::TILED_BOTTOM,
            WindowState::TILED,
        ] {
            assert!(!floating(state | WindowState::ACTIVATED), "{state:?}");
        }
    }
}
