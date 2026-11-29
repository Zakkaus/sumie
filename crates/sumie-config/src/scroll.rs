use std::num::NonZeroU8;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Scroll {
    /// Scroll history by pixels with kinetic touchpad motion. Set to false to scroll whole rows.
    #[schemars(with = "bool", default = "enabled", title = "Smooth scrolling")]
    smooth: Option<bool>,
    /// Lines a wheel notch scrolls the history, or arrow keys it sends to programs like `less`.
    #[schemars(
        with = "u8",
        range(min = 1),
        default = "default_wheel_lines",
        title = "Wheel lines"
    )]
    wheel_lines: Option<NonZeroU8>,
}

const fn enabled() -> bool {
    true
}

const fn default_wheel_lines() -> u8 {
    3
}

impl Scroll {
    #[must_use]
    pub fn smooth(&self) -> bool {
        self.smooth.unwrap_or_else(enabled)
    }

    #[must_use]
    pub fn wheel_lines(&self) -> u8 {
        self.wheel_lines
            .map_or_else(default_wheel_lines, NonZeroU8::get)
    }

    pub(super) fn overlay(&mut self, file: &Self) {
        self.smooth = file.smooth.or(self.smooth);
        self.wheel_lines = file.wheel_lines.or(self.wheel_lines);
    }
}
