//! Reduce motion from xdg-desktop-portal: `reduced-motion` in `org.freedesktop.appearance`, read
//! once through `org.freedesktop.portal.Settings.ReadOne` on a short-lived thread, so a slow or
//! absent portal never blocks startup and leaves the setting off. A change applies at the next
//! start.

use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Connection, Result, session_address, wire};

pub(crate) struct ReduceMotion(Arc<AtomicBool>);

impl ReduceMotion {
    pub(crate) fn new() -> Self {
        let address = session_address(
            std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref(),
            std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        );
        let state = Arc::new(AtomicBool::new(false));
        let shared = Arc::clone(&state);
        let spawned = std::thread::Builder::new()
            .name("sumie-portal".into())
            .spawn(move || match read(&address) {
                Ok(value) => shared.store(reduced(value), Ordering::Relaxed),
                Err(error) => tracing::debug!(%error, "no reduce motion setting from the portal"),
            });
        if let Err(error) = spawned {
            tracing::debug!(%error, "no reduce motion setting from the portal");
        }
        Self(state)
    }

    pub(crate) fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The portal documents `1` as reduced motion and asks for unknown values to mean no preference.
fn reduced(value: u32) -> bool {
    value == 1
}

fn read(address: &str) -> Result<u32> {
    let mut connection = Connection::open(address)?;
    // Activating the portal may outlast the I/O timeout; the bus answers a stalled call itself.
    connection.socket.set_read_timeout(None)?;
    let serial = connection.next_serial();
    connection.socket.write_all(&wire::read_one(
        serial,
        "org.freedesktop.appearance",
        "reduced-motion",
    ))?;
    wire::read_one_value(&connection.await_reply(serial)?)
        .ok_or_else(|| std::io::Error::other("the portal does not publish reduced-motion"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_documented_reduced_value_reduces_motion() {
        for (value, expected) in [(0, false), (1, true), (2, false)] {
            assert_eq!(reduced(value), expected, "{value}");
        }
    }
}
