use std::path::{Path, PathBuf};

use sumie_render::{
    AtlasRect, AtlasUpload, Cursor, CursorShape, DrawList, EdgeBackgrounds, GlyphQuad,
    OffscreenTarget, PixelRect, Renderer, Rgba, Scroll, backends, fallback_backends,
    instance_descriptor, wgpu,
};

mod atlas;
mod attributes;
mod readback;
use readback::readback;

#[cfg(target_os = "linux")]
mod images;
#[cfg(target_os = "linux")]
mod splits;
#[cfg(target_os = "linux")]
mod tabs;

#[cfg(target_os = "linux")]
#[test]
fn search_keeps_terminal_dimensions() {
    use crate::view::{FontSettings, View};

    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(150, [640, 320], [800, 400], font, &config.colors, [0; 2]).unwrap();
    let dimensions = |view: &View| {
        let size = view.size();
        [size.cols, size.rows, size.width_px, size.height_px]
    };
    let original = dimensions(&view);
    for bar in [Some(String::new()), None] {
        view.search_bar = bar;
        assert_eq!(dimensions(&view), original);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn font_zoom_reflows_grid_and_reset_restores_config_size() {
    use crate::view::{FontSettings, View};
    use sumie_core::FontZoom;

    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(150, [640, 320], [800, 400], font, &config.colors, [0; 2]).unwrap();
    let cell = view.cell;
    // End at a row boundary so a single increase in cell height changes the row count.
    let height = 20 * cell[1];
    view.request_resize(150, [640, 16 * cell[1]], [800, height]);
    view.apply_pending_resize().unwrap();
    let initial = view.size();

    assert!(view.zoom(FontZoom::Increase).unwrap());
    let zoomed = view.size();
    assert!(view.cell[1] > cell[1] && zoomed.rows < initial.rows);
    // The PTY's pixel size covers the whole cells, without the leftover around them.
    assert_eq!(
        [zoomed.width_px, zoomed.height_px].map(u32::from),
        [
            u32::from(zoomed.cols) * view.cell[0],
            u32::from(zoomed.rows) * view.cell[1]
        ]
    );

    assert!(view.zoom(FontZoom::Reset).unwrap());
    assert_eq!(view.cell, cell);
    let restored = view.size();
    assert_eq!([restored.cols, restored.rows], [initial.cols, initial.rows]);
}

const WIDTH: u32 = 36;
const HEIGHT: u32 = 34;
const CELL: [u32; 2] = [8, 16];
const FULL: AtlasRect = AtlasRect {
    origin: [1, 1],
    size: CELL,
};
const HALF: AtlasRect = AtlasRect {
    origin: [10, 1],
    size: CELL,
};

#[test]
fn grid_on_selected_backend() {
    let artifact_dir = std::env::var_os("SUMIE_RENDER_ARTIFACT_DIR").map(PathBuf::from);
    snapshot(backends(), artifact_dir.as_deref());
}

fn assert_diagnostic_banner(renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue) {
    use crate::view::{FontSettings, View};

    const DEVICE: [u32; 2] = [320, 120];
    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(120, DEVICE, DEVICE, font, &config.colors, [0; 2]).unwrap();
    let size = view.size();
    let mut terminal = sumie_vt::Terminal::new(size.cols, size.rows).unwrap();
    terminal
        .set_colors([255; 3], [0; 3], None, &[[0; 3]; 16])
        .unwrap();
    let snapshot = terminal.render_snapshot().unwrap();
    let target = renderer.create_offscreen(DEVICE);
    let row_bytes = (u32::from(size.cols) * view.cell[0] * 4) as usize;
    for diagnostic in [Some("Invalid TOML"), None] {
        view.build(&snapshot, None, &[], diagnostic, true);
        renderer.upload_atlas(&view.atlas());
        renderer.draw_frame(&view.frame(true, |_| None), &target);
        let pixels = readback(device, queue, target.texture());
        let mut row = pixels
            .as_chunks::<{ (DEVICE[0] * 4) as usize }>()
            .0
            .iter()
            .take(view.cell[1] as usize)
            .flat_map(|line| line[..row_bytes].as_chunks::<4>().0);
        if diagnostic.is_some() {
            assert!(
                row.clone().any(|pixel| *pixel == [255; 4]),
                "missing diagnostic background"
            );
            assert!(row.any(|pixel| pixel[0] < 255), "missing diagnostic text");
        } else {
            assert!(
                row.all(|pixel| *pixel == [0, 0, 0, 255]),
                "diagnostic stayed visible"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn grid_on_gl() {
    snapshot(wgpu::Backends::GL, None);
}

fn gpu_device(backends: wgpu::Backends) -> Option<(wgpu::Device, wgpu::Queue)> {
    limited_gpu_device(backends, u32::MAX)
}

/// A device whose `max_texture_dimension_2d` is at most `texture_limit`.
fn limited_gpu_device(
    backends: wgpu::Backends,
    texture_limit: u32,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(instance_descriptor(
        wgpu::InstanceDescriptor::new_without_display_handle(),
        backends,
    ));
    let adapter =
        match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        {
            Ok(adapter) => adapter,
            Err(_) if let Some(next) = fallback_backends(backends) => {
                return limited_gpu_device(next, texture_limit);
            }
            Err(err) => {
                let reason = format!("no adapter for {backends:?}: {err}");
                assert_ne!(
                    std::env::var("SUMIE_REQUIRE_GPU").as_deref(),
                    Ok("1"),
                    "{reason}"
                );
                eprintln!("Skipping grid snapshot: {reason}");
                return None;
            }
        };
    let info = adapter.get_info();
    eprintln!(
        "Grid snapshot: {:?}, {} ({:?}; {})",
        info.backend, info.name, info.device_type, info.driver_info
    );
    let mut required_limits =
        wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
    required_limits.max_texture_dimension_2d =
        required_limits.max_texture_dimension_2d.min(texture_limit);
    Some(
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits,
            ..Default::default()
        }))
        .expect("requesting a downlevel device"),
    )
}

fn snapshot(backends: wgpu::Backends, artifact_dir: Option<&Path>) {
    let Some((device, queue)) = gpu_device(backends) else {
        return;
    };

    let mut renderer = Renderer::new(&device, &queue);
    assert_diagnostic_banner(&mut renderer, &device, &queue);
    let target = renderer.create_offscreen([WIDTH, HEIGHT]);
    upload_atlas(&mut renderer);
    for (setting, grays) in [
        (None, [70, 183]),
        (Some(1.0), [64, 192]),
        (Some(2.0), [109, 134]),
    ] {
        if let Some(ratio) = setting {
            renderer.set_minimum_contrast(ratio);
        }
        renderer.draw(&GRID, &target);
        let pixels = readback(&device, &queue, target.texture());
        assert_grid(&pixels, grays);
        if let (None, Some(dir)) = (setting, artifact_dir) {
            let file = std::fs::File::create(dir.join("grid.png")).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), WIDTH, HEIGHT);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
            writer.finish().unwrap();
        }
    }
    attributes::assert_decorations(&mut renderer, &device, &queue);
    attributes::assert_scrolled_rows_match_rest(&mut renderer, &device, &queue);
    #[cfg(target_os = "linux")]
    assert_padded_grid(&mut renderer, &device, &queue);
    #[cfg(target_os = "linux")]
    assert_image_sampling(&mut renderer, &device, &queue, &target);
    #[cfg(target_os = "linux")]
    images::assert_packed_formats(&mut renderer, &device, &queue, &target);
    #[cfg(target_os = "linux")]
    tabs::assert_tab_bar(&mut renderer, &device, &queue);
    assert_cursor_shapes(&mut renderer, &device, &queue, &target);
}

#[cfg(target_os = "linux")]
fn assert_padded_grid(renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue) {
    use crate::view::{FontSettings, View};

    const DEVICE: [u32; 2] = [200, 150];
    const PADDING: [u32; 2] = [5, 8];
    let config = sumie_config::Config::default();
    let font = FontSettings::from_config(config.font).unwrap();
    let mut view = View::new(
        150,
        [160, 120],
        DEVICE,
        font,
        &config.colors,
        config.window.padding(),
    )
    .unwrap();
    let size = view.size();
    // The padding leaves 190 x 134; the leftover after whole cells is split around the grid.
    let grid = [size.cols, size.rows].map(u32::from);
    let used: [u32; 2] = std::array::from_fn(|i| grid[i] * view.cell[i]);
    assert_eq!([size.width_px, size.height_px].map(u32::from), used);
    let origin: [u32; 2] = std::array::from_fn(|i| PADDING[i] + ([190, 134][i] - used[i]) / 2);
    let mut terminal = sumie_vt::Terminal::new(size.cols, size.rows).unwrap();
    terminal
        .resize_pixels(size.cols, size.rows, view.cell)
        .unwrap();
    terminal.write(b"\x1b[38;2;255;255;255mX");
    // Red, green, blue, white. Keep the native size and put it in the second row.
    terminal.write(b"\x1b[2;2H\x1b_Ga=T,f=32,s=2,v=2,i=1,C=1;/wAA/wD/AP8AAP///////w==\x1b\\");
    let snapshot = terminal.render_snapshot().unwrap();
    view.build(&snapshot, None, &[], None, true);
    renderer.upload_atlas(&view.atlas());
    let target = renderer.create_offscreen(DEVICE);
    let frame = view.frame(true, |_| Some(&terminal));
    assert_eq!(
        frame.panes.clone().next().unwrap().draw.origin,
        origin.map(u32::cast_signed)
    );
    renderer.draw_frame(&frame, &target);
    let pixels = readback(device, queue, target.texture());
    let [red, green, blue] = snapshot.background;
    let bg = [red, green, blue, 255];
    let pixel = |x, y| {
        let index = ((y * DEVICE[0] + x) * 4) as usize;
        &pixels[index..index + 4]
    };
    let [x, y] = origin;
    assert_eq!(pixel(x, y - 1), bg);
    assert_eq!(pixel(x - 1, y), bg);
    assert!(
        (y..y + view.cell[1])
            .any(|row| { (x..x + view.cell[0]).any(|column| pixel(column, row) != bg) })
    );
    for (dx, dy, color) in [
        (0, 0, [255, 0, 0, 255]),
        (1, 0, [0, 255, 0, 255]),
        (0, 1, [0, 0, 255, 255]),
        (1, 1, [255; 4]),
        (2, 1, bg),
    ] {
        assert_eq!(pixel(x + view.cell[0] + dx, y + view.cell[1] + dy), color);
    }
}

#[cfg(target_os = "linux")]
fn assert_image_sampling(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &OffscreenTarget,
) {
    use sumie_core::graphics::{Image, PixelFormat, Placement};

    let green = [0, 255, 0, 255];
    let red = [255, 0, 0, 255];
    let transparent_blue = [0, 0, 255, 0];
    let pixels = [
        [green, green, green, green],
        [green, red, transparent_blue, green],
        [green, transparent_blue, transparent_blue, green],
        [green, green, green, green],
    ];
    let source = TestImages(&[(u64::MAX, pixels.as_flattened().as_flattened())]);
    let scaled = Placement {
        image: Image {
            generation: u64::MAX,
            size: [4, 4],
            format: PixelFormat::Rgba,
        },
        image_id: 1,
        placement_id: 1,
        storage_key: [0; 3],
        z: 0,
        cell: [-1, 0],
        offset: [7, 0],
        size: [8, 8],
        source: [1, 1, 2, 2],
        thumbnail: false,
    };
    let native = Placement {
        placement_id: 2,
        cell: [1, 0],
        offset: [0, 0],
        size: [2, 2],
        ..scaled.clone()
    };
    renderer.draw(
        &DrawList {
            grid_size: [2, 1],
            origin: [2, 1],
            scroll: Scroll::default(),
            cell_size: CELL,
            backgrounds: &[[0; 4]; 2],
            default_background: [0; 4],
            default_backgrounds: &[],
            edges: EdgeBackgrounds::NONE,
            images: &[scaled, native],
            image_source: Some(&source),
            image_exclusions: [None; 2],
            glyphs: &[],
            cursor: None,
            chrome: None,
        },
        target,
    );
    let pixels = readback(device, queue, target.texture());
    assert_pixel(&pixels, 1, 1, [0; 4], 0); // Grid clips the first destination pixel.
    assert_pixel(&pixels, 2, 1, red, 0); // The crop excludes green on both axes.
    assert_pixel(&pixels, 3, 1, [240, 0, 0, 223], 1); // The clipped scale is still 4×.
    assert_pixel(&pixels, 4, 4, [168, 0, 0, 100], 1); // Only premultiplied red contributes.
    assert_pixel(&pixels, 8, 8, [0; 4], 0);
    assert_pixel(&pixels, 10, 1, red, 0);
    assert_pixel(&pixels, 11, 1, [0; 4], 0);
}

#[cfg(target_os = "linux")]
struct TestImages<'a>(&'a [(u64, &'a [u8])]);

#[cfg(target_os = "linux")]
impl sumie_core::graphics::ImageSource for TestImages<'_> {
    fn pixels(&self, placement: &sumie_core::graphics::Placement) -> Option<&[u8]> {
        self.0.iter().find_map(|&(revision, pixels)| {
            (revision == placement.image.generation).then_some(pixels)
        })
    }
}

const EMPTY_COLOR: AtlasUpload<'static> = AtlasUpload {
    width: 1,
    height: 1,
    bytes: &[0; 4],
    dirty: &[],
};

fn upload_atlas(renderer: &mut Renderer) {
    const STRIDE: usize = 19;
    const HEIGHT: u32 = 18;
    renderer.upload_atlas(&[
        AtlasUpload {
            width: 8,
            height: 16,
            bytes: &[0; 128],
            dirty: &[],
        },
        EMPTY_COLOR,
    ]);
    let mut bytes = [0; STRIDE * HEIGHT as usize];
    for row in &mut bytes.as_chunks_mut::<STRIDE>().0[1..17] {
        row[1..9].fill(255);
    }
    // The full glyph must arrive on growth despite an empty dirty list.
    renderer.upload_atlas(&[
        AtlasUpload {
            width: 19,
            height: HEIGHT,
            bytes: &bytes,
            dirty: &[],
        },
        EMPTY_COLOR,
    ]);
    for row in &mut bytes.as_chunks_mut::<STRIDE>().0[1..17] {
        row[1..9].fill(0);
        row[10..18].fill(128);
    }
    // Poison the full glyph's source bytes to catch an unexpected whole-atlas upload.
    renderer.upload_atlas(&[
        AtlasUpload {
            width: 19,
            height: HEIGHT,
            bytes: &bytes,
            dirty: &[HALF],
        },
        EMPTY_COLOR,
    ]);
}

const fn glyph(col: u32, x: i32, atlas: AtlasRect, color: Rgba) -> GlyphQuad {
    GlyphQuad {
        atlas,
        color_glyph: false,
        dest: PixelRect {
            origin: [x, 1],
            size: CELL,
        },
        color,
        cell: [col, 0],
    }
}

const GRID: DrawList<'static> = DrawList {
    grid_size: [4, 2],
    chrome: None,
    origin: [2, 1],
    scroll: Scroll {
        offset: 0,
        extra_rows: 0,
    },
    cell_size: CELL,
    images: &[],
    image_source: None,
    image_exclusions: [None; 2],
    default_background: [0, 0, 0, 255],
    default_backgrounds: &[],
    edges: EdgeBackgrounds::NONE,
    backgrounds: &[
        [12, 25, 40, 255],
        [16, 60, 128, 255],
        [64, 64, 64, 255],
        [192, 192, 192, 255],
        [65, 112, 94, 255],
        [71, 97, 31, 255],
        [22, 18, 40, 255],
        [236, 231, 242, 255],
    ],
    glyphs: &[
        glyph(0, 2, FULL, [245, 220, 115, 255]),
        glyph(1, 10, HALF, [240, 80, 40, 255]),
        glyph(2, 18, FULL, [64, 64, 64, 255]),
        glyph(3, 26, FULL, [192, 192, 192, 255]),
        GlyphQuad {
            dest: PixelRect {
                origin: [18, 17],
                size: CELL,
            },
            cell: [2, 1],
            ..glyph(2, 18, FULL, [250, 80, 40, 128])
        },
        GlyphQuad {
            atlas: AtlasRect {
                size: [4, 16],
                ..FULL
            },
            dest: PixelRect {
                origin: [26, 17],
                size: [4, 16],
            },
            cell: [3, 1],
            ..glyph(3, 26, FULL, [250, 80, 40, 255])
        },
    ],
    cursor: Some(Cursor {
        rect: PixelRect {
            origin: [18, 17],
            size: [16, 16],
        },
        color: [255; 4],
        shape: CursorShape::Block {
            cell: [2, 1],
            columns: 2,
        },
    }),
};

fn assert_grid(pixels: &[u8], [lightened, darkened]: [u8; 2]) {
    let samples = [
        ([1, 1], [0, 0, 0, 0], 0),
        ([2, 1], [245, 220, 115, 255], 1),
        ([9, 16], [245, 220, 115, 255], 1),
        // 128/255 coverage darkens to 0.562 before the luminance correction.
        ([10, 16], [168, 70, 100, 255], 2),
        ([18, 1], [lightened, lightened, lightened, 255], 1),
        ([33, 16], [darkened, darkened, darkened, 255], 1),
        ([34, 16], [0, 0, 0, 0], 0),
        ([2, 17], [65, 112, 94, 255], 1),
        // Cursor glyphs use the cell's background RGB but keep the glyph alpha.
        ([18, 17], [188, 188, 189, 255], 1),
        ([26, 17], [236, 231, 242, 255], 1),
        ([33, 18], [255; 4], 1),
    ];
    for ([x, y], expected, tolerance) in samples {
        assert_pixel(pixels, x, y, expected, tolerance);
    }
}

fn assert_cursor_shapes(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &OffscreenTarget,
) {
    const SIZE: [u32; 2] = [8, 24];
    const BACKGROUND: Rgba = [0, 0, 0, 255];
    const INK: Rgba = [255; 4];
    for shape in [
        CursorShape::Bar,
        CursorShape::Underline,
        CursorShape::Hollow,
    ] {
        renderer.draw(
            &DrawList {
                grid_size: [1, 1],
                chrome: None,
                cell_size: SIZE,
                origin: [2, 1],
                scroll: Scroll::default(),
                images: &[],
                image_source: None,
                image_exclusions: [None; 2],
                default_background: BACKGROUND,
                default_backgrounds: &[],
                edges: EdgeBackgrounds::NONE,
                backgrounds: &[BACKGROUND],
                glyphs: &[],
                cursor: Some(Cursor {
                    rect: PixelRect {
                        origin: [2, 1],
                        size: SIZE,
                    },
                    shape,
                    color: INK,
                }),
            },
            target,
        );
        let pixels = readback(device, queue, target.texture());
        for y in 0..24 {
            for x in 0..8 {
                let marked = match shape {
                    CursorShape::Bar => x < 2,
                    CursorShape::Underline => y >= 22,
                    CursorShape::Hollow => x == 0 || x == 7 || y == 0 || y == 23,
                    CursorShape::Block { .. } | CursorShape::Solid => unreachable!(),
                };
                assert_pixel(
                    &pixels,
                    x + 2,
                    y + 1,
                    if marked { INK } else { BACKGROUND },
                    0,
                );
            }
        }
    }
}

fn assert_pixel(pixels: &[u8], x: u32, y: u32, expected: Rgba, tolerance: u8) {
    let offset = ((y * WIDTH + x) * 4) as usize;
    let actual = &pixels[offset..offset + 4];
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= tolerance),
        "pixel ({x}, {y}): expected {expected:?} ±{tolerance}, got {actual:?}"
    );
}
