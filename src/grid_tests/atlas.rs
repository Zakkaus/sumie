use sumie_core::graphics::ImageSource;
use sumie_render::{OffscreenTarget, PixelRect, Renderer};
use sumie_vt::Terminal;

use crate::view::{FontSettings, View};

const DEVICE: [u32; 2] = [128, 128];

/// A glyph atlas full at the device's texture limit starts over instead of outgrowing the
/// texture, and the frame that filled it is composed again so no glyph keeps a stale rectangle.
#[test]
fn full_atlas_resets_within_the_texture_limit() {
    let Some((_gpu, device, queue)) =
        super::limited_gpu_device(sumie_render::backends(), DEVICE[0])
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

#[test]
fn overfull_frame_keeps_fitting_glyphs_and_the_cached_kitty_image() {
    const BUFFER: [u32; 2] = [640, 480];
    let Some((_gpu, device, queue)) = super::gpu_device(sumie_render::backends()) else {
        return;
    };
    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(240, [320, 240], BUFFER, font, &config.colors, [0; 2]).unwrap();
    view.set_atlas_limit(DEVICE[0]);
    let [w, h] = view.cell;
    let capacity = ((DEVICE[0] / w) * (DEVICE[1] / h)) as usize;
    let size = view.size();
    assert!((1..160).contains(&capacity));
    assert!(capacity < usize::from(size.cols) * usize::from(size.rows - 1));
    let mut vt = Terminal::new(size.cols, size.rows).unwrap();
    vt.resize_pixels(size.cols, size.rows, view.cell).unwrap();
    vt.set_colors([255; 3], [0; 3], None, &[[0; 3]; 16])
        .unwrap();
    vt.write(b"\x1b_Ga=T,f=32,s=1,v=1,i=1,C=1;/wAA/w==\x1b\\");
    let mut renderer = Renderer::new(&device, &queue);
    let target = renderer.create_offscreen(BUFFER);
    for overflow in [false, true] {
        if overflow {
            vt.write(b"\x1b[2;1H");
            let text: String = ('\u{2500}'..='\u{259f}').take(capacity + 1).collect();
            vt.write(text.as_bytes());
        }
        let snapshot = vt.render_snapshot().unwrap();
        view.build(&snapshot, None, &[], None, true);
        renderer.upload_atlas(&view.atlas());
        view.atlas_uploaded();
        // The second draw can only get this image from the renderer's cache.
        let source = (!overflow).then_some(&vt as &dyn ImageSource);
        renderer.draw_frame(&view.frame(true, |_| source), &target);
        let pixels = super::readback(&device, &queue, target.texture());
        let origin = view.draw_list(true).origin;
        let [x, y] = origin.map(|n| n.cast_unsigned() as usize);
        let at = 4 * (y * BUFFER[0] as usize + x);
        assert_eq!(&pixels[at..at + 4], &[255, 0, 0, 255]);
        let bounds = PixelRect {
            origin,
            size: [1; 2],
        };
        view.images_presented(std::iter::once((0, 0, bounds)));
        assert!(
            view.visible_placements(0, &snapshot.images)
                .eq(&*snapshot.images)
        );
        if overflow {
            assert_eq!(view.draw_list(true).glyphs.len(), capacity);
            let ink = (h..2 * h).any(|y| {
                let start = (y * BUFFER[0] * 4) as usize;
                pixels[start..start + (w * 4) as usize]
                    .as_chunks::<4>()
                    .0
                    .contains(&[255; 4])
            });
            assert!(ink, "the first glyph lost its atlas pixels");
        }
    }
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
