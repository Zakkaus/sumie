use super::scaled_view;

#[test]
fn a_window_fitted_to_the_cell_grid_leaves_whole_cells_with_and_without_the_tab_bar() {
    for tabs in [1, 2] {
        let mut view = scaled_view(150, [800, 500], [1000, 625]);
        view.set_tab_count(tabs).unwrap();
        let grid = view.cell_grid();
        let [x, y] = view.pane_padding();
        assert_eq!(grid.scale, 150);
        assert_eq!(grid.cell, view.cell);
        assert_eq!(grid.base, [2 * x, 2 * y + view.content_rect().y]);
        assert_eq!(
            view.content_rect().y > 0,
            tabs > 1,
            "the bar shows with two tabs"
        );

        let device = grid.fit([1000, 625]);
        view.request_resize(150, [800, 500], device);
        assert!(view.apply_pending_resize().unwrap());
        let pane = view.pane_grid(view.content_rect());
        assert_eq!(pane.width % view.cell[0], 0, "{tabs} tabs");
        assert_eq!(pane.height % view.cell[1], 0, "{tabs} tabs");
        assert_eq!([pane.x, pane.y - view.content_rect().y], [x, y]);
    }
}
