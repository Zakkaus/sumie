//! Per-key metadata read from the JSON Schema, so serde, Taplo and the settings editor agree.

use std::{fmt::Write as _, sync::LazyLock};

use schemars::{Schema, generate::SchemaSettings};
use serde_json::Value;
use sumie_core::Binding;

use crate::Config;

const CATEGORY: &str = "x-sumie-category";

/// Settings editor tab that lists a key, as the design book's settings section orders them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Appearance,
    Font,
    Colors,
    Behavior,
    Keybinds,
}

impl Category {
    /// Tabs in display order.
    pub const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Font,
        Self::Colors,
        Self::Behavior,
        Self::Keybinds,
    ];

    /// Stable identifier used in the schema and in translation keys.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Font => "font",
            Self::Colors => "colors",
            Self::Behavior => "behavior",
            Self::Keybinds => "keybinds",
        }
    }
}

/// One allowed value of an enumerated key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Spelling in the settings file.
    pub value: String,
    /// English label.
    pub label: String,
}

/// Values a key accepts. The loader remains the authority on validity.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    Integer {
        min: Option<i64>,
        max: Option<i64>,
        /// Arrow increment, or `None` for doubling and halving.
        increment: Option<i64>,
    },
    /// A floating-point setting. Bounds come from the schema; the loader validates writes.
    Number {
        min: Option<f64>,
        max: Option<f64>,
        exclusive_min: bool,
        increment: f64,
    },
    Text,
    /// A `#rrggbb` color.
    Color,
    /// Sixteen `#rrggbb` colors.
    Palette,
    /// File paths relative to the file that lists them.
    Paths,
    Binding(&'static Binding),
    Choice(Vec<Choice>),
}

/// Metadata for one settings key.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingInfo {
    /// Dotted TOML key, for example `font.size`.
    pub path: String,
    pub kind: Kind,
    /// Effective value when no file sets the key; `None` when unset means platform behavior.
    pub default: Option<Value>,
    /// Another key supplies the runtime default when this setting is unset.
    pub default_from: Option<String>,
    /// English label.
    pub label: String,
    /// English description.
    pub description: String,
    pub category: Category,
}

static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    SchemaSettings::default()
        .with(|settings| settings.inline_subschemas = true)
        .into_generator()
        .into_root_schema_for::<Config>()
});

/// Field names of `table` (`""` for the top level) in declaration order, or `None` if it is
/// not a table.
pub(crate) fn fields(table: &str) -> Option<Vec<&'static str>> {
    let root = &SCHEMA.as_value()["properties"];
    let properties = if table.is_empty() {
        root
    } else {
        &root[table]["properties"]
    };
    Some(properties.as_object()?.keys().map(String::as_str).collect())
}

/// Generate the JSON Schema for the main file and its includes.
///
/// # Errors
/// Returns a JSON serialization error if the generated schema cannot be encoded.
pub fn schema_json() -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&*SCHEMA)
}

/// Every settings key in declaration order, top-level keys first.
///
/// # Panics
/// Panics if a key lacks a title, description or category, which is a bug the tests catch.
#[must_use]
pub fn settings() -> Vec<SettingInfo> {
    let (tables, leaves) = split(&SCHEMA.as_value()["properties"]);
    let mut settings: Vec<_> = leaves
        .map(|(key, leaf)| info(key.clone(), leaf, &Value::Null))
        .collect();
    for (table, schema) in tables {
        let (_, fields) = split(&schema["properties"]);
        settings.extend(fields.map(|(key, leaf)| info(format!("{table}.{key}"), leaf, schema)));
    }
    settings
}

fn split(
    properties: &Value,
) -> (
    impl Iterator<Item = (&String, &Value)>,
    impl Iterator<Item = (&String, &Value)>,
) {
    let entries = properties.as_object().into_iter().flatten();
    let is_table = |(_, schema): &(&String, &Value)| schema.get("properties").is_some();
    (
        entries.clone().filter(is_table),
        entries.filter(move |entry| !is_table(entry)),
    )
}

fn info(path: String, leaf: &Value, table: &Value) -> SettingInfo {
    let text = |name: &str| {
        leaf[name]
            .as_str()
            .unwrap_or_else(|| panic!("{path} has no {name}"))
            .to_owned()
    };
    let category = leaf
        .get(CATEGORY)
        .or_else(|| table.get(CATEGORY))
        .and_then(Value::as_str)
        .and_then(|id| {
            Category::ALL
                .into_iter()
                .find(|category| category.id() == id)
        })
        .unwrap_or_else(|| panic!("{path} has no category"));
    let kind = kind(&path, leaf);
    let default = match kind {
        Kind::Binding(binding) => Some(binding.default_on(sumie_core::Platform::current()).into()),
        _ => leaf
            .get("default")
            .filter(|value| !value.is_null())
            .cloned(),
    };
    SettingInfo {
        kind,
        default,
        default_from: leaf["x-sumie-default-from"].as_str().map(str::to_owned),
        label: text("title"),
        description: text("description"),
        category,
        path,
    }
}

fn kind(path: &str, leaf: &Value) -> Kind {
    if let Some(binding) = path
        .strip_prefix("keybinds.")
        .and_then(crate::keybinds::binding)
    {
        return Kind::Binding(binding);
    }
    if let Some(choices) = leaf["oneOf"].as_array() {
        return Kind::Choice(
            choices
                .iter()
                .map(|choice| Choice {
                    value: choice["const"]
                        .as_str()
                        .expect("choices are strings")
                        .into(),
                    label: choice["title"]
                        .as_str()
                        .unwrap_or_else(|| panic!("a {path} choice has no title"))
                        .into(),
                })
                .collect(),
        );
    }
    let bound = |name| leaf[name].as_f64();
    match leaf["type"].as_str() {
        Some("boolean") => Kind::Bool,
        Some("integer") => Kind::Integer {
            min: leaf["minimum"].as_i64(),
            max: leaf["maximum"].as_i64(),
            increment: match leaf.get("x-sumie-step") {
                None => Some(1),
                Some(step) if step == "double" => None,
                Some(step) => Some(step.as_i64().expect("integer increment")),
            },
        },
        Some("number") => Kind::Number {
            min: bound("minimum").or_else(|| bound("exclusiveMinimum")),
            max: bound("maximum"),
            exclusive_min: leaf.get("exclusiveMinimum").is_some(),
            increment: bound("x-sumie-step").unwrap_or(0.1),
        },
        Some("string") if leaf.get("pattern").is_some() => Kind::Color,
        Some("string") => Kind::Text,
        Some("array") if leaf["items"].get("pattern").is_some() => Kind::Palette,
        Some("array") => Kind::Paths,
        other => panic!("{path} has an unsupported type {other:?}"),
    }
}

/// The first lines of a settings file sumie writes from nothing: Taplo reads the schema from it.
pub(crate) const SCHEMA_HEADER: &str = "#:schema ./sumie.schema.json\n\n";

/// What a starter file says before the settings, after [`SCHEMA_HEADER`].
const STARTER_INTRO: &str = "\
# sumie settings. Each setting below shows its default, commented out: uncomment a line
# and change its value. sumie reloads this file when it is saved.
# Cmd+, on macOS, Ctrl+, on Linux or `sumie config` opens the settings editor.
# `sumie config show --defaults` prints the defaults of the installed version, and
# `sumie config schema > sumie.schema.json` in this directory turns on completion in
# editors that use Taplo.

";

/// Generate a parseable example with descriptions and defaults from the schema.
#[must_use]
pub fn defaults_toml() -> String {
    example(SCHEMA_HEADER, "")
}

/// The file sumie writes where no settings file exists: [`defaults_toml`] with every setting
/// commented out, so later releases can still change a default the user never set.
#[must_use]
pub fn starter_toml() -> String {
    example(&format!("{SCHEMA_HEADER}{STARTER_INTRO}"), "# ")
}

/// The settings from the schema after `header`, each assignment prefixed with `comment`.
fn example(header: &str, comment: &str) -> String {
    let (tables, leaves) = split(&SCHEMA.as_value()["properties"]);
    let mut text = String::from(header);
    for (key, leaf) in leaves {
        write_default(&mut text, key, leaf, comment);
    }
    for (table, schema) in tables {
        writeln!(text, "\n[{table}]").expect("writing to a String is infallible");
        let (_, fields) = split(&schema["properties"]);
        for (key, leaf) in fields {
            // A binding's default chord depends on the platform, so the schema has none. It stays
            // commented: setting it would turn off the action's other built-in chords.
            match crate::keybinds::binding(key).filter(|_| table == "keybinds") {
                Some(binding) => {
                    let chord = binding.default_on(sumie_core::Platform::current());
                    writeln!(text, "# {}\n# {key} = \"{chord}\"", binding.label)
                        .expect("writing to a String is infallible");
                }
                None => write_default(&mut text, key, leaf, comment),
            }
        }
    }
    text
}

fn write_default(text: &mut String, key: &str, schema: &Value, comment: &str) {
    if let Some(description) = schema["description"].as_str() {
        for line in description.lines() {
            writeln!(text, "# {line}").expect("writing to a String is infallible");
        }
    }
    if let Some(value) = schema.get("default").filter(|value| !value.is_null()) {
        writeln!(text, "{comment}{key} = {value}").expect("writing to a String is infallible");
    } else {
        writeln!(text, "# {key} (unset)").expect("writing to a String is infallible");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_leaf_has_title_and_category() {
        let settings = settings();
        let paths: Vec<_> = settings.iter().map(|info| info.path.as_str()).collect();
        assert_eq!(paths.len(), 29 + sumie_core::BINDINGS.len(), "{paths:?}");
        assert_eq!(
            paths[..9],
            [
                "copy-on-select",
                "include",
                "language",
                "minimum-contrast",
                "scrollback-limit",
                "settings-vim-keys",
                "font.family",
                "font.size",
                "font.weight",
            ]
        );
        for info in &settings {
            assert!(
                !info.label.is_empty() && !info.description.is_empty(),
                "{info:?}"
            );
            if let Kind::Choice(choices) = &info.kind {
                assert!(
                    choices.iter().all(|choice| !choice.label.is_empty()),
                    "{info:?}"
                );
            }
        }
        let count = |category| {
            settings
                .iter()
                .filter(|info| info.category == category)
                .count()
        };
        let counts = Category::ALL.map(count);
        assert_eq!(counts, [9, 4, 7, 9, sumie_core::BINDINGS.len()]);
    }

    #[test]
    fn settings_describe_kinds_and_defaults() {
        let settings = settings();
        let find = |path| settings.iter().find(|info| info.path == path).unwrap();
        assert_eq!(
            find("font.size").kind,
            Kind::Number {
                min: Some(0.0),
                max: Some(200.0),
                increment: 0.5,
                exclusive_min: true
            }
        );
        assert_eq!(
            find("font.weight").kind,
            Kind::Integer {
                min: Some(100),
                increment: Some(100),
                max: Some(900)
            }
        );
        assert_eq!(find("font.weight").default, None);
        assert_eq!(find("colors.palette").kind, Kind::Palette);
        assert_eq!(find("colors.cursor").category, Category::Colors);
        assert_eq!(find("minimum-contrast").category, Category::Colors);
        assert_eq!(find("cursor.blink").category, Category::Appearance);
        assert_eq!(find("window.padding-x").category, Category::Appearance);
        let confirm_close = find("window.confirm-close");
        assert_eq!(confirm_close.kind, Kind::Bool);
        assert_eq!(confirm_close.default, Some(true.into()));
        assert_eq!(find("scroll.smooth").category, Category::Behavior);
        assert_eq!(find("language").category, Category::Behavior);
        let Kind::Choice(languages) = &find("language").kind else {
            panic!("language is not a choice");
        };
        let values: Vec<_> = languages
            .iter()
            .map(|choice| choice.value.as_str())
            .collect();
        assert_eq!(values, ["auto", "en", "zh-TW", "zh-CN", "ja"]);
        assert_eq!(find("language").default, Some("auto".into()));
    }

    #[test]
    fn defaults_list_each_binding_with_its_platform_chord() {
        let text = defaults_toml();
        let keybinds = &text[text.find("\n[keybinds]\n").unwrap()..];
        for binding in sumie_core::BINDINGS {
            let chord = binding.default_on(sumie_core::Platform::current());
            let entry = format!("\n# {}\n# {} = \"{chord}\"\n", binding.label, binding.id);
            assert!(keybinds.contains(&entry), "{entry}");
        }
        assert!(!keybinds.contains("(unset)"), "{keybinds}");
    }

    #[test]
    fn the_starter_comments_out_each_default_line_for_line() {
        let defaults = defaults_toml();
        let starter = starter_toml();
        let body = starter
            .strip_prefix(SCHEMA_HEADER)
            .and_then(|body| body.strip_prefix(STARTER_INTRO))
            .unwrap();
        let expected = defaults.strip_prefix(SCHEMA_HEADER).unwrap();
        assert_eq!(body.lines().count(), expected.lines().count());
        let mut assignments = 0;
        for (line, default) in body.lines().zip(expected.lines()) {
            if default.is_empty() || default.starts_with(['#', '[']) {
                assert_eq!(line, default);
            } else {
                assert_eq!(line, format!("# {default}"));
                assignments += 1;
            }
        }
        assert!(assignments > 20, "{assignments}");
        assert!(
            starter.contains("\n# background-opacity = 0.9\n"),
            "{starter}"
        );
        assert!(
            starter.contains("\n# background-blur = true\n"),
            "{starter}"
        );
        assert!(
            starter.contains("\n# titlebar-color = \"background\"\n"),
            "{starter}"
        );
    }

    #[test]
    fn padding_color_is_an_appearance_choice_defaulting_to_the_background() {
        let settings = settings();
        let info = settings
            .iter()
            .find(|info| info.path == "window.padding-color")
            .unwrap();
        assert_eq!(info.category, Category::Appearance);
        let Kind::Choice(choices) = &info.kind else {
            panic!("padding-color is not a choice");
        };
        let values: Vec<_> = choices.iter().map(|choice| choice.value.as_str()).collect();
        assert_eq!(values, ["background", "extend"]);
        assert_eq!(info.default, Some("background".into()));
    }

    #[test]
    fn wheel_lines_is_a_positive_behavior_integer() {
        let settings = settings();
        let info = settings
            .iter()
            .find(|info| info.path == "scroll.wheel-lines")
            .unwrap();
        assert_eq!(info.category, Category::Behavior);
        assert_eq!(
            info.kind,
            Kind::Integer {
                min: Some(1),
                increment: Some(1),
                max: Some(255)
            }
        );
        assert_eq!(info.default, Some(3.into()));
    }
}
