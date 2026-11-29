use sumie_render::{OffscreenTarget, Renderer};
use sumie_vt::Terminal;

use crate::view::{FontSettings, View};

const DEVICE: [u32; 2] = [128, 128];

/// A glyph atlas full at the device's texture limit starts over instead of outgrowing the
/// texture, and the frame that filled it is composed again so no glyph keeps a stale rectangle.
#[test]
fn full_atlas_resets_within_the_texture_limit() {
    let Some((device, queue)) = super::limited_gpu_device(sumie_render::backends(), DEVICE[0])
    else {
        return;
    };
    let config = sumie_config::Config::default();
    let new_view = || {
        let font = FontSettings::from_config(config.font.clone()).unwrap();
        View::new(120, DEVICE, DEVICE, font, &config.colors, [0; 2]).unwrap()
    };
    let mut view = new_view();
    view.set_atlas_limit(device.limits().max_texture_dimension_2d);
    let mut renderer = Renderer::new(&device, &queue);
    let target = renderer.create_offscreen(DEVICE);
    let size = view.size();
    let cells = u32::from(size.cols) * u32::from(size.rows);
    let mut first = 0xa1;
    let snapshot = loop {
        assert!(first < 0x0500, "the atlas never filled");
        let text: String = (first..first + cells).filter_map(char::from_u32).collect();
        first += cells;
        let mut vt = Terminal::new(size.cols, size.rows).unwrap();
        vt.write(text.as_bytes());
        let snapshot = vt.render_snapshot().unwrap();
        render(&mut view, &mut renderer, &target, &snapshot);
        if view.atlas_resets() > 0 {
            break snapshot;
        }
    };
    assert_eq!(view.atlas()[0].width, DEVICE[0]);
    let after_reset = super::readback(&device, &queue, target.texture());

    let mut fresh = new_view();
    let mut renderer = Renderer::new(&device, &queue);
    let target = renderer.create_offscreen(DEVICE);
    render(&mut fresh, &mut renderer, &target, &snapshot);
    assert!(
        after_reset == super::readback(&device, &queue, target.texture()),
        "the frame after the reset differs from the same frame in a fresh atlas"
    );
}

fn render(
    view: &mut View,
    renderer: &mut Renderer,
    target: &OffscreenTarget,
    snapshot: &sumie_vt::Snapshot,
) {
    view.build(snapshot, None, &[], None, true);
    renderer.upload_atlas(&view.atlas());
    view.atlas_uploaded();
    renderer.draw(&view.draw_list(true), target);
}
