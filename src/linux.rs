mod driver;
mod events;
mod notify;
pub(crate) mod sources;
pub(crate) use driver::run;
use sources::Watches;

use std::{collections::VecDeque, time::Duration};

use sumie_render::{backends, fallback_backends, instance_descriptor, wgpu};
use sumie_wayland::Platform;

use sumie_core::notify::Notification;

use crate::{
    Result,
    frame_window::FrameWindow,
    gpu::Gpu,
    platform::{CaretBounds, CursorIcon, Effects, Event, LogicalRect, WindowOps},
    view,
};

pub(crate) struct LinuxWindow {
    pub(crate) watches: Watches,
    platform: Platform,
    batch: VecDeque<sumie_wayland::Event>,
    copy_serial: Option<u32>,
    notifier: notify::Notifier,
    reduce_motion: notify::ReduceMotion,
}

impl LinuxWindow {
    pub(crate) fn open(title: &str) -> Result<Self> {
        let platform = Platform::connect(title)?;
        Ok(Self {
            watches: Watches::new(platform.loop_handle()),
            platform,
            batch: VecDeque::new(),
            copy_serial: None,
            notifier: notify::Notifier::new(),
            reduce_motion: notify::ReduceMotion::new(),
        })
    }

    pub(crate) fn create_gpu(&self, capture: bool, minimum_contrast: f32) -> Result<Gpu> {
        let mut backends = backends();
        loop {
            let instance = wgpu::Instance::new(instance_descriptor(
                wgpu::InstanceDescriptor::new_with_display_handle(Box::new(
                    self.platform.display_handle_source(),
                )),
                backends,
            ));
            let attempt = instance
                .create_surface(self.platform.window_owner())
                .map_err(crate::Error::from)
                .and_then(|surface| Gpu::new(instance, surface, capture, minimum_contrast));
            match attempt {
                Ok(gpu) => {
                    tracing::info!(?backends, "GPU backend");
                    return Ok(gpu);
                }
                Err(error)
                    if error.is::<wgpu::CreateSurfaceError>()
                        || error.is::<wgpu::RequestAdapterError>() =>
                {
                    let failed = backends;
                    let Some(next) = fallback_backends(backends) else {
                        return Err(error);
                    };
                    backends = next;
                    tracing::warn!(?failed, %error, "GPU backend unavailable; trying GLES");
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(crate) fn dispatch(&mut self, timeout: Option<Duration>) -> Result<()> {
        self.platform.dispatch(timeout)?;
        self.platform.swap_events(&mut self.batch);
        Ok(())
    }

    pub(crate) fn deliver_events(
        &mut self,
        mut deliver: impl FnMut(Event, &mut Self) -> Result<bool>,
    ) -> Result<bool> {
        while let Some(raw) = self.batch.pop_front() {
            if let Some((event, serial)) = events::convert(raw) {
                self.copy_serial = serial;
                let result = deliver(event, self);
                self.copy_serial = None;
                if !matches!(result, Ok(false)) {
                    self.batch.clear();
                    return result;
                }
            }
        }
        Ok(false)
    }
}

impl FrameWindow for LinuxWindow {
    fn frame_slot_available(&self) -> bool {
        self.platform.can_present()
    }

    fn arm_frame_callback(&mut self) {
        assert!(self.platform.begin_frame());
    }
}

impl WindowOps for LinuxWindow {
    fn click_interval() -> Option<u32> {
        sumie_wayland::double_click_interval()
    }

    fn reduce_motion(&self) -> bool {
        self.reduce_motion.get()
    }

    fn hostname() -> Result<String> {
        Ok(std::fs::read_to_string("/proc/sys/kernel/hostname")?
            .trim_end()
            .to_owned())
    }

    fn logical_rect(bounds: CaretBounds) -> Option<LogicalRect> {
        view::surface_logical_rect(bounds)
    }

    fn recover_frame_slot(&mut self) {
        self.platform.recover_frame_slot();
    }

    fn set_cursor_rectangle(&mut self, rect: LogicalRect) {
        self.platform
            .set_cursor_rectangle(sumie_wayland::CursorRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            });
    }

    fn set_pointer_icon(&mut self, icon: CursorIcon) {
        self.platform.set_pointer_icon(match icon {
            CursorIcon::Default => sumie_wayland::CursorIcon::Default,
            CursorIcon::Text => sumie_wayland::CursorIcon::Text,
            CursorIcon::Pointer => sumie_wayland::CursorIcon::Pointer,
        });
    }

    fn set_input_generation(&mut self, generation: u64, recipient: u64) {
        self.platform.set_input_generation(generation, recipient);
    }

    fn read_clipboard(&mut self, recipient: u64) {
        if let Err(error) = self
            .platform
            .read_clipboard(sumie_pty::INPUT_LIMIT, recipient)
        {
            tracing::warn!(%error, "could not request clipboard text");
        }
    }

    fn has_primary_selection(&self) -> bool {
        self.platform.has_primary_selection()
    }

    fn read_primary(&mut self, recipient: u64) {
        if let Err(error) = self
            .platform
            .read_primary(sumie_pty::INPUT_LIMIT, recipient)
        {
            tracing::warn!(%error, "could not request primary selection text");
        }
    }

    fn write_clipboard(&mut self, text: String, on_release: bool) {
        if let Some(serial) = self.copy_serial {
            self.platform.write_clipboard(serial, text, on_release);
        } else {
            tracing::warn!("cannot copy to the clipboard without an input serial");
        }
    }

    fn write_terminal_clipboard(&mut self, bytes: Option<Vec<u8>>) {
        self.platform.write_terminal_clipboard(bytes);
    }

    fn queue_title(&mut self, title: String) {
        self.platform.queue_title(title);
    }

    fn open_window(&mut self, cwd: &std::path::Path) {
        crate::app::new_window::open(cwd);
    }

    fn notify(&mut self, request: Notification) {
        self.notifier.send(request);
    }

    fn set_background_effects(&mut self, backdrop: Option<[u8; 4]>, effects: Effects) -> bool {
        let transparent = backdrop.is_some_and(|[.., alpha]| alpha < u8::MAX);
        self.platform
            .set_background_effects(transparent, effects.blur)
    }

    fn set_cell_grid(&mut self, grid: sumie_core::CellGrid) -> Option<Event> {
        let resized = self.platform.set_cell_grid(grid)?;
        events::convert(resized).map(|(event, _)| event)
    }

    fn background_commit_needed(&self) -> bool {
        self.platform.background_commit_needed()
    }
}
