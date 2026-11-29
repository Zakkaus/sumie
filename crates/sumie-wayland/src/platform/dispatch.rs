use std::{collections::VecDeque, time::Duration};

use smithay_client_toolkit::{
    data_device_manager::{
        data_device::{DataDeviceData, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer, receive_to_fd},
    },
    reexports::{
        calloop,
        client::{
            Connection, Proxy, QueueHandle,
            protocol::{
                wl_data_device::WlDataDevice, wl_data_device_manager::DndAction,
                wl_surface::WlSurface,
            },
        },
    },
};

use super::{Event, Platform, State};

const URI_LIST: &str = "text/uri-list";
const MAX_URI_LIST_BYTES: usize = 1024 * 1024;

impl Platform {
    /// Wait up to `timeout` and dispatch ready sources. `None` waits indefinitely.
    ///
    /// # Errors
    /// Returns an error from calloop or the Wayland event source.
    pub fn dispatch(&mut self, timeout: Option<Duration>) -> calloop::Result<()> {
        self.event_loop.dispatch(timeout, &mut self.state)
    }

    /// Drain events before the next dispatch or presentation.
    pub fn drain_events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.state.events.drain(..)
    }

    /// Exchange an empty reusable queue for this dispatch's events. Events
    /// generated while handling the batch stay queued until the next dispatch.
    pub fn swap_events(&mut self, batch: &mut VecDeque<Event>) {
        debug_assert!(batch.is_empty());
        std::mem::swap(batch, &mut self.state.events);
    }
}

// SCTK leaves destruction of a dropped offer to the receiver, including on timeout.
struct DroppedOffer(DragOffer);

impl DroppedOffer {
    fn complete(self, data: Vec<u8>, generation: u64) -> Option<Event> {
        self.0.finish();
        (!data.is_empty()).then_some(Event::FileUriList { data, generation })
    }
}

impl Drop for DroppedOffer {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

fn drag_offer(device: &WlDataDevice) -> Option<DragOffer> {
    device.data::<DataDeviceData>()?.drag_offer()
}

fn offers_files(offer: &DragOffer) -> bool {
    offer.with_mime_types(|types| types.iter().any(|mime| mime == URI_LIST))
}

impl DataDeviceHandler for State {
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
        _: f64,
        _: f64,
        surface: &WlSurface,
    ) {
        if surface == self.wl_surface()
            && let Some(offer) = drag_offer(device)
            && offers_files(&offer)
        {
            offer.accept_mime_type(offer.serial, Some(URI_LIST.into()));
            offer.set_actions(DndAction::Copy, DndAction::Copy);
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, device: &WlDataDevice) {
        let Some(offer) = drag_offer(device).map(DroppedOffer) else {
            return;
        };
        let proxy = offer.0.inner().clone();
        if &offer.0.surface != self.wl_surface()
            || !offers_files(&offer.0)
            || (proxy.version() >= 3 && offer.0.selected_action != DndAction::Copy)
        {
            return;
        }
        let generation = self.text_recipient;
        if let Err(error) = self.queue_clipboard_read(
            MAX_URI_LIST_BYTES,
            move |data| offer.complete(data, generation),
            |writer| receive_to_fd(&proxy, URI_LIST.into(), writer),
        ) {
            tracing::warn!(%error, "could not read dropped files");
        }
    }
}

impl DataOfferHandler for State {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}
