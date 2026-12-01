//! Resolve Ghostty assignments in load order before translating them into sumie settings.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
};

use sumie_config::Value;

use super::keybinds;

pub(super) enum Target {
    /// A dotted settings key such as `font.size`.
    Key(String),
    /// One of the sixteen `colors.palette` entries.
    Palette(usize),
}

pub(super) struct Setting<'a> {
    pub path: &'a Path,
    pub line: usize,
    pub key: Option<&'a str>,
    pub value: Option<(Target, Value)>,
}

pub(super) fn parse(sources: &[(PathBuf, String)]) -> Vec<Setting<'_>> {
    let mut settings = Vec::new();
    let mut scalars = BTreeSet::new();
    let mut triggers = HashSet::new();
    let mut palette = [false; 16];
    let mut font_reset = false;
    for (path, text) in sources.iter().rev() {
        let lines: Vec<_> = text.lines().collect();
        for (index, raw) in lines.into_iter().enumerate().rev() {
            let raw = raw.trim();
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            let assignment = raw
                .split_once('=')
                .map(|(key, value)| (key.trim(), value.trim()))
                .filter(|(key, _)| !key.is_empty());
            let value = assignment.and_then(|(key, value)| {
                let value = value
                    .strip_prefix('"')
                    .and_then(|body| body.strip_suffix('"'))
                    .unwrap_or(value);
                match key {
                    "keybind" => keybinds::translate(value, &mut triggers),
                    "palette" => {
                        let (index, color) = value.split_once('=')?;
                        let index: usize = index.trim().parse().ok()?;
                        let seen = palette.get_mut(index)?;
                        if *seen {
                            return None;
                        }
                        let color = color_value(color.trim())?;
                        *seen = true;
                        Some((Target::Palette(index), color))
                    }
                    "font-family" if value.is_empty() => {
                        font_reset = true;
                        None
                    }
                    "font-family" if !font_reset => translate(key, value),
                    "font-family" => None,
                    _ if scalars.insert(key) => translate(key, value),
                    _ => None,
                }
            });
            settings.push(Setting {
                path,
                line: index + 1,
                key: assignment.map(|(key, _)| key),
                value,
            });
        }
    }
    settings.reverse();
    settings
}

fn translate(key: &str, value: &str) -> Option<(Target, Value)> {
    let target = match key {
        "font-family" => "font.family",
        "font-size" => "font.size",
        "background" => "colors.background",
        "foreground" => "colors.foreground",
        "cursor-color" => "colors.cursor",
        "selection-background" => "colors.selection-background",
        "selection-foreground" => "colors.selection-foreground",
        "window-padding-color" => "window.padding-color",
        _ => return None,
    };
    let value = match target {
        "font.family" => Value::String(value.to_owned()),
        "font.size" => Value::Float(value.parse().ok()?),
        "window.padding-color" => Value::String(
            match value {
                "background" => "background",
                "extend" | "extend-always" => "extend",
                _ => return None,
            }
            .to_owned(),
        ),
        _ => color_value(value)?,
    };
    Some((Target::Key(target.to_owned()), value))
}

/// Only `#rrggbb` and `rrggbb`; sumie writes the first form.
fn color_value(text: &str) -> Option<Value> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    (digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| Value::String(format!("#{}", digits.to_ascii_lowercase())))
}

#[cfg(test)]
#[test]
fn diagnostic_key_outlives_parsed_records() {
    let sources = [(PathBuf::new(), String::from("font-size = 12"))];
    let key: Option<&str> = parse(&sources)[0].key;
    assert_eq!(key, Some("font-size"));
}
