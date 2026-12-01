//! When the window `Platform::create` made transparent becomes opaque.

use std::time::{Duration, Instant};

/// The window shows at the latest this long after it opened, even if no frame presented by
/// then: a stalled GPU must not leave the application without a window. It exceeds the
/// driver's wait for the first settings, so the loading banner still reveals the window.
const REVEAL_BY: Duration = Duration::from_secs(1);

/// One refresh after the first present, by which the drawable is on the layer, or
/// [`REVEAL_BY`] after the window opened. `None` once shown.
pub(super) struct Reveal(Option<Instant>);

impl Reveal {
    pub(super) fn new(opened: Instant) -> Self {
        Self(Some(opened + REVEAL_BY))
    }

    /// A frame presents; `wake` is the frame slot's next refresh.
    pub(super) fn presented(&mut self, wake: Instant) {
        if let Some(at) = &mut self.0 {
            *at = (*at).min(wake);
        }
    }

    /// Whether the window shows at `now`; true once.
    pub(super) fn take_due(&mut self, now: Instant) -> bool {
        self.0.take_if(|at| now >= *at).is_some()
    }

    pub(super) const fn deadline(&self) -> Option<Instant> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_shows_once_after_its_first_present_or_at_the_bound() {
        let opened = Instant::now();
        let ms = |ms| opened + Duration::from_millis(ms);
        // (present wake, checked at, due)
        for (present, at, due) in [
            (Some(ms(80)), ms(79), false),
            (Some(ms(80)), ms(80), true),
            (None, ms(999), false),
            (None, opened + REVEAL_BY, true),
        ] {
            let mut reveal = Reveal::new(opened);
            if let Some(wake) = present {
                reveal.presented(wake);
            }
            assert_eq!(reveal.take_due(at), due);
            assert_eq!(reveal.deadline().is_none(), due);
            assert!(!reveal.take_due(at), "a shown window shows again");
        }
    }
}
