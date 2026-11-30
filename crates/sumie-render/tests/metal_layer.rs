//! Checks how configure leaves a bare `CAMetalLayer` on macOS: the pinned wgpu-hal fork lets
//! `nextDrawable` time out, and the layer is opaque unless the background is translucent.
//! Creating a surface from the layer needs one unsafe call, so these probes live in their own
//! test target and the library keeps `#![forbid(unsafe_code)]`.
#![cfg(target_os = "macos")]

use std::ffi::c_void;

use objc2_quartz_core::CAMetalLayer;
use sumie_render::{SurfaceRenderer, backends, instance_descriptor, wgpu};

/// Configure a 64 by 64 surface on `layer`, or `None` without a Metal adapter.
fn configure(layer: &CAMetalLayer) -> Option<SurfaceRenderer<'static>> {
    let instance = wgpu::Instance::new(instance_descriptor(
        wgpu::InstanceDescriptor::new_without_display_handle(),
        backends(),
    ));
    let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
        std::ptr::from_ref::<CAMetalLayer>(layer)
            .cast_mut()
            .cast::<c_void>(),
    );
    // SAFETY: `layer` is a live CAMetalLayer, and wgpu-hal retains it for the surface.
    let surface = unsafe { instance.create_surface_unsafe(target) }
        .expect("wgpu creates a Metal surface from a CAMetalLayer");
    let options = wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    };
    let adapter = match pollster::block_on(instance.request_adapter(&options)) {
        Ok(adapter) => adapter,
        Err(err) => {
            let reason = format!("no Metal adapter: {err}");
            assert_ne!(
                std::env::var("SUMIE_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "{reason}"
            );
            eprintln!("Skipping the CAMetalLayer check: {reason}");
            return None;
        }
    };
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("the Metal adapter supplies a device");
    Some(
        SurfaceRenderer::new(surface, &adapter, &device, &queue, [64, 64])
            .expect("the CAMetalLayer surface configures"),
    )
}

#[test]
fn configure_allows_next_drawable_timeout() {
    let layer = CAMetalLayer::new();
    // Start from the value stock wgpu-hal sets, so only configure can make it true.
    layer.setAllowsNextDrawableTimeout(false);
    let Some(renderer) = configure(&layer) else {
        return;
    };
    assert!(
        layer.allowsNextDrawableTimeout(),
        "configure left CAMetalLayer.allowsNextDrawableTimeout false, so nextDrawable can block \
         without bound; is the wgpu-hal fork in [patch.crates-io] applied?"
    );
    drop(renderer);
}

#[test]
fn only_a_translucent_background_clears_the_layer_opaque_flag() {
    let layer = CAMetalLayer::new();
    let Some(mut renderer) = configure(&layer) else {
        return;
    };
    assert!(
        layer.isOpaque(),
        "an opaque background configured a non-opaque layer"
    );
    assert!(
        renderer.set_transparent(true),
        "the Metal surface refused transparency"
    );
    assert!(
        !layer.isOpaque(),
        "a translucent background left the layer opaque"
    );
    assert!(
        renderer.is_premultiplied(),
        "Core Animation composites the layer as premultiplied, but the frame is encoded straight"
    );
    assert!(!renderer.set_transparent(false));
    assert!(
        layer.isOpaque(),
        "opacity 1.0 after a translucent one left the layer non-opaque"
    );
    drop(renderer);
}
