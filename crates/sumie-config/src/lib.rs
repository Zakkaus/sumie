#![forbid(unsafe_code)]

//! Owns settings definitions, loading, validation, hot reload, TOML write-back,
//! and JSON Schema generation. Does not manage windows or render.

mod changes;
mod colors;
mod cursor;
#[cfg(unix)]
mod edit;
mod images;
mod keybinds;
mod language;
mod load;
mod problem;
mod settings;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "watch_macos.rs")]
mod watch;
mod window;
#[cfg(unix)]
mod write;

pub use changes::Changes;
pub use colors::Colors;
pub use cursor::{Cursor, CursorStyle};
#[cfg(unix)]
pub use edit::{EditValues, WriteError, format_list, parse_list, save, winner};
pub use images::Images;
pub use keybinds::Keybinds;
pub use language::Language;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use load::load_visited;
pub use load::{Error, check, load, read_file, shown, user_config_path};
pub use problem::Problem;
pub use settings::{
    Category, Choice, Kind, SettingInfo, defaults_toml, schema_json, settings, starter_toml,
};
pub use toml::Value;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use watch::Watch;
#[cfg(target_os = "macos")]
pub use watch::WatchEvent;
pub use window::{PaddingColor, TitlebarColor, Window};
#[cfg(unix)]
pub use write::{Refusal, Snapshot, create_starter};

use std::{borrow::Cow, path::PathBuf};

use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Deserializer, Serialize, de};
use toml::Spanned;

mod scroll;
pub use scroll::Scroll;
mod shell;
pub use shell::Shell;

/// Logical pixels per typographic point. macOS draws a point as one logical pixel, as Terminal.app
/// and Ghostty do there; elsewhere a point is 1/72 inch at 96 DPI.
#[cfg(target_os = "macos")]
pub const POINT_TO_PX: f32 = 1.0;
#[cfg(not(target_os = "macos"))]
pub const POINT_TO_PX: f32 = 96.0 / 72.0;
// Match the zoom ceiling; 200 pt stays under sumie-font's 4096 px limit through 15×.
const MAX_FONT_SIZE: f32 = 200.0;
const MIN_WEIGHT: u16 = 100;
const MAX_WEIGHT: u16 = 900;

/// Settings for the terminal and its renderer.
#[derive(Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    #[serde(skip)]
    font_source: Option<(String, usize)>,
    /// Copy a selection to the clipboard when the mouse button is released; on Linux, also to
    /// the primary selection. Otherwise only the copy shortcut copies it.
    #[schemars(with = "bool", default = "default_copy_on_select", title = "Copy on select", extend("x-sumie-category" = "behavior"))]
    copy_on_select: Option<bool>,
    /// Share settings across machines. Paths are relative to the file that lists them.
    /// Later includes override earlier ones; this file overrides all of them per key.
    #[schemars(with = "Vec<PathBuf>", title = "Include files", extend("x-sumie-category" = "behavior"))]
    #[serde(skip_serializing)]
    include: Vec<Spanned<PathBuf>>,
    /// Language of the settings editor and window messages. `auto` follows the locale environment.
    #[schemars(
        with = "Language",
        default = "Language::default",
        title = "Language",
        extend("x-sumie-category" = "behavior")
    )]
    language: Option<Language>,
    /// Font selection and rasterization settings.
    #[schemars(title = "Font", extend("x-sumie-category" = "font"))]
    pub font: Font,
    /// Default terminal cursor appearance.
    #[schemars(title = "Cursor", extend("x-sumie-category" = "appearance"))]
    pub cursor: Cursor,
    /// Default terminal colors and selection overrides.
    #[schemars(title = "Colors", extend("x-sumie-category" = "colors"))]
    pub colors: Colors,
    /// Kitty image placement settings.
    #[schemars(title = "Images", extend("x-sumie-category" = "behavior"))]
    pub images: Images,
    /// Interactive login shell settings.
    #[schemars(title = "Shell", extend("x-sumie-category" = "behavior"))]
    pub shell: Shell,
    /// Pane padding and window background settings.
    #[schemars(title = "Window", extend("x-sumie-category" = "appearance"))]
    pub window: Window,
    /// History scrolling behavior.
    #[schemars(title = "Scrolling", extend("x-sumie-category" = "behavior"))]
    pub scroll: Scroll,
    /// Override application shortcuts by action.
    #[schemars(title = "Shortcuts", extend("x-sumie-category" = "keybinds"))]
    pub keybinds: Keybinds,
    /// Minimum WCAG contrast ratio for text. Set to 1.0 to disable correction.
    #[serde(deserialize_with = "deserialize_contrast")]
    #[schemars(
        with = "f64",
        range(min = 1.0, max = 21.0),
        default = "default_contrast",
        title = "Minimum contrast",
        extend("x-sumie-category" = "colors")
    )]
    minimum_contrast: Option<f64>,
    /// Approximate scrollback limit in bytes. Lowering it can discard history immediately.
    /// Set to 0 to clear and disable scrollback.
    #[schemars(
        with = "usize",
        default = "default_scrollback_limit",
        title = "Scrollback limit",
        extend("x-sumie-category" = "behavior", "x-sumie-step" = "double")
    )]
    scrollback_limit: Option<usize>,
    /// Use h, j, k and l in the settings editor in addition to the arrow keys.
    #[serde(rename = "settings-vim-keys")]
    #[schemars(with = "bool", default = "default_settings_vim_keys", title = "Vim keys in settings", extend("x-sumie-category" = "behavior"))]
    settings_vim_keys: Option<bool>,
}

const fn default_settings_vim_keys() -> bool {
    true
}

const fn default_copy_on_select() -> bool {
    true
}

impl Config {
    /// Encode resolved settings and the font diagnostic location for another sumie process.
    ///
    /// # Panics
    /// Panics only if a settings type stops being serializable, which is a bug.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(&(self, &self.font_source)).expect("settings serialize to JSON")
    }

    /// Decode [`Config::to_json`] output with the same validation as a settings file.
    ///
    /// # Errors
    /// Returns the JSON or validation error.
    pub fn from_json(json: &[u8]) -> Result<Self, serde_json::Error> {
        let (mut config, font_source): (Self, _) = serde_json::from_slice(json)?;
        config.font_source = font_source;
        Ok(config)
    }

    /// The filename and line of the winning `font.family` assignment, if set.
    #[must_use]
    pub fn font_source(&self) -> Option<(&str, usize)> {
        self.font_source
            .as_ref()
            .map(|(file, line)| (file.as_str(), *line))
    }

    #[must_use]
    pub fn language(&self) -> Language {
        self.language.unwrap_or_default()
    }

    #[must_use]
    pub fn minimum_contrast(&self) -> f32 {
        #[expect(clippy::cast_possible_truncation, reason = "validated ratio in 1..=21")]
        {
            self.minimum_contrast.unwrap_or_else(default_contrast) as f32
        }
    }

    #[must_use]
    pub fn copy_on_select(&self) -> bool {
        self.copy_on_select.unwrap_or_else(default_copy_on_select)
    }

    #[must_use]
    pub fn scrollback_limit(&self) -> usize {
        self.scrollback_limit
            .unwrap_or_else(default_scrollback_limit)
    }

    fn overlay(&mut self, file: Self) {
        self.language = file.language.or(self.language);
        self.font.overlay(file.font);
        self.font_source = file.font_source.or(self.font_source.take());
        self.colors.overlay(&file.colors);
        self.cursor.overlay(file.cursor);
        self.images.overlay(&file.images);
        self.shell.overlay(&file.shell);
        self.window.overlay(&file.window);
        self.scroll.overlay(&file.scroll);
        self.keybinds.overlay(file.keybinds);
        self.settings_vim_keys = file.settings_vim_keys.or(self.settings_vim_keys);
        self.copy_on_select = file.copy_on_select.or(self.copy_on_select);
        self.minimum_contrast = file.minimum_contrast.or(self.minimum_contrast);
        self.scrollback_limit = file.scrollback_limit.or(self.scrollback_limit);
    }
}

const fn default_contrast() -> f64 {
    1.1
}

const fn default_scrollback_limit() -> usize {
    50_000_000
}

/// Read an optional value and apply the check that a settings file also gets from the audit.
fn checked<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
    check: fn(T) -> Result<T, Problem>,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(input)?
        .map(check)
        .transpose()
        .map_err(de::Error::custom)
}

fn deserialize_contrast<'de, D: Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    checked(input, contrast)
}

fn contrast(ratio: f64) -> Result<f64, Problem> {
    if (1.0..=21.0).contains(&ratio) {
        Ok(ratio)
    } else {
        Err(Problem::range("minimum-contrast", 1.0, 21.0))
    }
}

/// Font selection and rasterization settings.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Font {
    /// Choose a different installed font family for the terminal grid. On macOS, a family that
    /// is not installed falls back to the system monospaced font.
    #[schemars(with = "String", default = "default_family", title = "Family")]
    family: Option<String>,
    /// Adjust text size for readability, in points: one logical pixel on macOS, 96 DPI elsewhere.
    #[serde(deserialize_with = "deserialize_size")]
    #[schemars(
        with = "f32",
        default = "default_size",
        transform = positive_number,
        range(max = MAX_FONT_SIZE),
        extend("x-sumie-step" = 0.5),
        title = "Font size"
    )]
    size: Option<f32>,
    /// Set a CSS weight for primary and fallback fonts. Omit to use platform matching.
    #[serde(deserialize_with = "deserialize_weight")]
    #[schemars(with = "u16", range(min = MIN_WEIGHT, max = MAX_WEIGHT), title = "Weight", extend("x-sumie-step" = 100))]
    weight: Option<u16>,
    /// Tune glyph grid fitting for legibility on low-DPI displays: off, light, or normal.
    #[schemars(with = "Hinting", default = "Hinting::default", title = "Hinting")]
    hinting: Option<Hinting>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hinting {
    #[schemars(title = "Off")]
    Off,
    #[default]
    #[schemars(title = "Light")]
    Light,
    #[schemars(title = "Normal")]
    Normal,
}

impl Font {
    #[must_use]
    pub fn into_family(self) -> Cow<'static, str> {
        self.family
            .map_or_else(|| default_family().into(), Cow::Owned)
    }

    #[must_use]
    pub fn family(&self) -> &str {
        self.family.as_deref().unwrap_or_else(|| default_family())
    }

    #[must_use]
    pub fn logical_px(&self) -> f32 {
        self.size.unwrap_or_else(default_size) * POINT_TO_PX
    }

    #[must_use]
    pub fn weight(&self) -> Option<u16> {
        self.weight
    }

    #[must_use]
    pub fn hinting(&self) -> Hinting {
        self.hinting.unwrap_or_default()
    }

    fn overlay(&mut self, file: Self) {
        self.family = file.family.or(self.family.take());
        self.size = file.size.or(self.size);
        self.weight = file.weight.or(self.weight);
        self.hinting = file.hinting.or(self.hinting);
    }
}

const fn default_family() -> &'static str {
    "monospace"
}

const fn default_size() -> f32 {
    15.0
}

fn positive_number(schema: &mut Schema) {
    schema.insert("exclusiveMinimum".into(), 0.into());
}

fn deserialize_size<'de, D: Deserializer<'de>>(input: D) -> Result<Option<f32>, D::Error> {
    checked(input, font_size)
}

fn font_size(size: f32) -> Result<f32, Problem> {
    if size > 0.0 && size <= MAX_FONT_SIZE {
        Ok(size)
    } else {
        Err(Problem::FontSize)
    }
}

fn deserialize_weight<'de, D: Deserializer<'de>>(input: D) -> Result<Option<u16>, D::Error> {
    checked(input, font_weight)
}

fn font_weight(weight: u16) -> Result<u16, Problem> {
    if (MIN_WEIGHT..=MAX_WEIGHT).contains(&weight) {
        Ok(weight)
    } else {
        Err(Problem::range("font.weight", MIN_WEIGHT, MAX_WEIGHT))
    }
}

#[cfg(test)]
mod tests;
