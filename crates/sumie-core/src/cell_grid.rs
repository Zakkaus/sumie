//! Whole-cell window sizes, so a floating window shows no band beyond its padding.

/// The layout a floating window snaps to, in device pixels at `scale`/120: `base` (padding
/// on both sides and the tab bar) around whole cells of one unsplit pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellGrid {
    pub scale: u32,
    pub base: [u32; 2],
    pub cell: [u32; 2],
}

impl CellGrid {
    /// The largest size within `device` that is `base` plus at least one whole cell. An axis
    /// too small for one cell keeps its size.
    #[must_use]
    pub fn fit(&self, device: [u32; 2]) -> [u32; 2] {
        std::array::from_fn(|axis| {
            let cell = self.cell[axis].max(1);
            match device[axis].checked_sub(self.base[axis]) {
                Some(room) if room >= cell => self.base[axis] + room / cell * cell,
                _ => device[axis],
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::CellGrid;

    #[test]
    fn fit_keeps_the_base_and_drops_the_partial_cell() {
        // 10 px padding per side, cells 9 × 20.
        let grid = |bar: u32| CellGrid {
            scale: 120,
            base: [20, 20 + bar],
            cell: [9, 20],
        };
        assert_eq!(grid(0).fit([800, 600]), [20 + 86 * 9, 20 + 29 * 20]);
        // A 30 px tab bar is chrome: the rows below it are whole.
        assert_eq!(grid(30).fit([800, 600]), [20 + 86 * 9, 50 + 27 * 20]);
        assert_eq!(grid(0).fit([29, 40]), [29, 40], "exactly one cell");
        assert_eq!(
            grid(0).fit([28, 39]),
            [28, 39],
            "less than one cell keeps its size"
        );
        assert_eq!(grid(0).fit([10, 10]), [10, 10], "smaller than the padding");
    }
}
