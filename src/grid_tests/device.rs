use std::sync::RwLockWriteGuard;

use sumie_render::{fallback_backends, instance_descriptor, wgpu};

// Driver initialization and teardown must not overlap another test's device or a PTY fork:
// the Vulkan loader can register driver callbacks with pthread_atfork. Bind the guard first
// so the queue and device drop before the next test can spawn or create a device.
type GpuDevice = (RwLockWriteGuard<'static, ()>, wgpu::Device, wgpu::Queue);

pub(super) fn gpu_device(backends: wgpu::Backends) -> Option<GpuDevice> {
    limited_gpu_device(backends, u32::MAX)
}

/// A device whose `max_texture_dimension_2d` is at most `texture_limit`.
pub(super) fn limited_gpu_device(
    backends: wgpu::Backends,
    texture_limit: u32,
) -> Option<GpuDevice> {
    let guard = sumie_pty::exclude_spawns();
    let (device, queue) = create_device(backends, texture_limit)?;
    Some((guard, device, queue))
}

fn create_device(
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
                return create_device(next, texture_limit);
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
