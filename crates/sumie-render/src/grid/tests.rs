use super::*;

#[test]
fn padding_takes_edge_colors_and_skips_default_backgrounds() {
    const DEFAULT: Rgba = [1, 2, 3, 128];
    const SELECTED: Rgba = [9; 4];
    let color = |n: u8| [n, 0, 0, 255];
    // Two columns of 10 by 20 at (5, 8) in a 30 by 50 pane: 5 px of padding plus 5 px
    // left over on the right, 8 above and 2 below.
    let bounds = PixelRect {
        origin: [0, 0],
        size: [30, 50],
    };
    let mut list = DrawList {
        grid_size: [2, 2],
        cell_size: [10, 20],
        origin: [5, 8],
        scroll: Scroll::default(),
        backgrounds: &[SELECTED; 4],
        default_background: DEFAULT,
        edges: EdgeBackgrounds {
            left: &[color(1), color(2)],
            right: &[DEFAULT, color(4)],
            top: &[color(5), color(6)],
            bottom: &[color(7), DEFAULT],
        },
        default_backgrounds: &[],
        images: &[],
        image_source: None,
        image_exclusions: [None; 2],
        glyphs: &[],
        cursor: None,
        chrome: None,
    };
    let strips = |list: &DrawList<'_>| {
        let mut instances = Vec::new();
        list.write_backgrounds::<false>(|instance| instances.push(instance), false, bounds);
        assert_eq!(instances.len(), list.background_instances());
        instances
            .split_off(list.backgrounds.len())
            .into_iter()
            .filter(|strip| strip.size != [0; 2])
            .map(|strip| (strip.origin, strip.size, strip.color))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        strips(&list),
        [
            ([0, 8], [5, 20], color(1)),
            ([0, 28], [5, 20], color(2)),
            ([25, 28], [5, 20], color(4)),
            ([0, 0], [15, 8], color(5)),
            ([0, 48], [15, 2], color(7)),
            ([15, 0], [15, 8], color(6)),
        ]
    );

    // While scrolling, side strips move with their rows inside the grid; the top and
    // bottom strips take the first and last buffer rows and stay put.
    list.scroll = Scroll {
        offset: 5,
        extra_rows: 1,
    };
    list.backgrounds = &[SELECTED; 6];
    let left = [color(1), color(2), color(3)];
    list.edges.left = &left;
    list.edges.right = &[DEFAULT; 3];
    assert_eq!(
        strips(&list),
        [
            ([0, 8], [5, 15], color(1)),
            ([0, 23], [5, 20], color(2)),
            ([0, 43], [5, 5], color(3)),
            ([0, 0], [15, 8], color(5)),
            ([0, 48], [15, 2], color(7)),
            ([15, 0], [15, 8], color(6)),
        ]
    );
}

#[test]
fn scrolled_instances_move_up_and_clip_to_the_grid() {
    let instance = |y: i32, solid: bool| Instance {
        origin: [7, y],
        size: [4, 10],
        atlas_origin: if solid { [u32::MAX, 0] } else { [30, 40] },
        color: [0; 4],
        background: [0; 4],
    };
    // Grid rows span y 20..60; the content moves up by 5.
    for (y, solid, expected) in [
        // Inside: only the origin moves.
        (30, false, ([7, 25], [4, 10], [30, 40])),
        // Clipped at the top: the atlas starts further down.
        (22, false, ([7, 20], [4, 7], [30, 43])),
        (22, true, ([7, 20], [4, 7], [u32::MAX, 0])),
        // Clipped at the bottom: the atlas start stays.
        (58, false, ([7, 53], [4, 7], [30, 40])),
        // Outside: an empty quad.
        (70, false, ([7, 70], [0, 0], [30, 40])),
    ] {
        let moved = instance(y, solid).scrolled(5, [20, 60]);
        assert_eq!(
            (moved.origin, moved.size, moved.atlas_origin),
            expected,
            "{y}"
        );
    }
}
