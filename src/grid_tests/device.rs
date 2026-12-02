use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use sumie_render::{fallback_backends, instance_descriptor, wgpu};

// libGLX_nvidia, which the Vulkan loader pulls in, registers a `pthread_atfork` handler that
// takes a driver mutex while another thread creates or tears down a wgpu device. GPU tests
// hold the read side for the life of their wgpu objects; a test that forks holds the write side.
static GPU_FORK: RwLock<()> = RwLock::new(());

/// Hold around a fork in a test so that no wgpu object is being created or dropped.
pub(crate) fn forking() -> RwLockWriteGuard<'static, ()> {
    GPU_FORK.write().unwrap_or_else(PoisonError::into_inner)
}

/// A device, with the guard that keeps forks out; bind the guard first so it drops last.
type GpuDevice = (RwLockReadGuard<'static, ()>, wgpu::Device, wgpu::Queue);

pub(super) fn gpu_device(backends: wgpu::Backends) -> Option<GpuDevice> {
    limited_gpu_device(backends, u32::MAX)
}

/// A device whose `max_texture_dimension_2d` is at most `texture_limit`.
pub(super) fn limited_gpu_device(
    backends: wgpu::Backends,
    texture_limit: u32,
) -> Option<GpuDevice> {
    let guard = GPU_FORK.read().unwrap_or_else(PoisonError::into_inner);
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
