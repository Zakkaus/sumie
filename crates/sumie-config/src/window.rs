use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::Problem;

/// Window appearance and close behavior.
#[derive(Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Window {
    /// Left and right padding. Set to 0 to remove it.
    #[schemars(
        with = "u16",
        default = "default_padding_x",
        title = "Horizontal padding"
    )]
    padding_x: Option<u16>,
    /// Top and bottom padding. Set to 0 to remove it.
    #[schemars(
        with = "u16",
        default = "default_padding_y",
        title = "Vertical padding"
    )]
    padding_y: Option<u16>,
    /// Fill the padding with the terminal background, or extend the edge cells' colors into it.
    #[schemars(
        with = "PaddingColor",
        default = "PaddingColor::default",
        title = "Padding color"
    )]
    padding_color: Option<PaddingColor>,
    /// Opacity of the default terminal background, including pane padding and split gutters.
    #[serde(deserialize_with = "deserialize_opacity")]
    #[schemars(
        with = "f32",
        range(min = 0.0, max = 1.0),
        default = "schema_background_opacity",
        title = "Background opacity"
    )]
    background_opacity: Option<f32>,
    /// macOS only: paint the title bar with the terminal background, or keep the system title bar.
    #[schemars(
        with = "TitlebarColor",
        default = "TitlebarColor::default",
        title = "Title bar color"
    )]
    titlebar_color: Option<TitlebarColor>,
    /// Blur what is behind a translucent window: through the window server on macOS, and on
    /// Linux where the Wayland compositor offers it.
    #[schemars(
        with = "bool",
        default = "default_background_blur",
        title = "Background blur"
    )]
    background_blur: Option<bool>,
    /// Ask before closing a window, tab, or pane that still has a running program.
    #[schemars(
        with = "bool",
        default = "default_confirm_close",
        title = "Confirm close"
    )]
    confirm_close: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PaddingColor {
    #[default]
    #[schemars(title = "Background")]
    Background,
    #[schemars(title = "Extend")]
    Extend,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TitlebarColor {
    #[default]
    #[schemars(title = "Background")]
    Background,
    #[schemars(title = "System")]
    System,
}

impl Window {
    #[must_use]
    pub fn padding(&self) -> [u16; 2] {
        [
            self.padding_x.unwrap_or_else(default_padding_x),
            self.padding_y.unwrap_or_else(default_padding_y),
        ]
    }

    #[must_use]
    pub fn padding_color(&self) -> PaddingColor {
        self.padding_color.unwrap_or_default()
    }

    #[must_use]
    pub fn background_opacity(&self) -> f32 {
        self.background_opacity
            .unwrap_or_else(default_background_opacity)
    }

    #[must_use]
    pub fn titlebar_color(&self) -> TitlebarColor {
        self.titlebar_color.unwrap_or_default()
    }

    #[must_use]
    pub fn background_blur(&self) -> bool {
        self.background_blur.unwrap_or_else(default_background_blur)
    }

    #[must_use]
    pub fn confirm_close(&self) -> bool {
        self.confirm_close.unwrap_or_else(default_confirm_close)
    }

    pub(super) fn overlay(&mut self, file: &Self) {
        self.padding_x = file.padding_x.or(self.padding_x);
        self.padding_y = file.padding_y.or(self.padding_y);
        self.padding_color = file.padding_color.or(self.padding_color);
        self.background_opacity = file.background_opacity.or(self.background_opacity);
        self.titlebar_color = file.titlebar_color.or(self.titlebar_color);
        self.background_blur = file.background_blur.or(self.background_blur);
        self.confirm_close = file.confirm_close.or(self.confirm_close);
    }
}

const fn default_padding_x() -> u16 {
    4
}

const fn default_padding_y() -> u16 {
    6
}

/// Translucent and blurred by default, so the near-black background does not read as solid
/// black.
const fn default_background_opacity() -> f32 {
    0.9
}

/// The same default as an `f64`, which the schema and `config show --defaults` print as 0.9.
const fn schema_background_opacity() -> f64 {
    0.9
}

const fn default_background_blur() -> bool {
    true
}

const fn default_confirm_close() -> bool {
    true
}

fn deserialize_opacity<'de, D: Deserializer<'de>>(input: D) -> Result<Option<f32>, D::Error> {
    let opacity = crate::checked(input, opacity)?;
    #[expect(clippy::cast_possible_truncation, reason = "validated unit interval")]
    Ok(opacity.map(|opacity| opacity as f32))
}

pub(crate) fn opacity(opacity: f64) -> Result<f64, Problem> {
    if (0.0..=1.0).contains(&opacity) {
        Ok(opacity)
    } else {
        Err(Problem::range("window.background-opacity", 0.0, 1.0))
    }
}
