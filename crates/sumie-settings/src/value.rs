use std::{
    borrow::Cow,
    io,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, mpsc},
    thread,
};

use sumie_config::{
    Category, Choice, EditValues, Kind, SettingInfo, Snapshot, Value, WriteError, format_list,
    load, parse_list, save_keys,
};
use sumie_core::{Chord, Platform};
use sumie_locale::Locale;

pub(crate) const SCHEME: &str = "colors.scheme";
pub(crate) const DEFAULT_SCHEME: &str = "default";
const CURSOR: &str = "colors.cursor";
pub(crate) const SCHEME_KEYS: [&str; 6] = [
    "colors.foreground",
    "colors.background",
    CURSOR,
    "colors.selection-foreground",
    "colors.selection-background",
    "colors.palette",
];

// Terminal profile data, not settings TUI styling. Sources are in third_party/README.md.
pub(crate) static PRESETS: LazyLock<[(&str, [Value; 6]); 2]> = LazyLock::new(|| {
    [
        (
            "dracula",
            preset(
                ["#f8f8f2", "#282a36", "#f8f8f2", "#ffffff", "#44475a"],
                [
                    "#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd",
                    "#f8f8f2", "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5", "#d6acff", "#ff92df",
                    "#a4ffff", "#ffffff",
                ],
            ),
        ),
        (
            "solarized-light",
            preset(
                ["#657b83", "#fdf6e3", "#586e75", "#073642", "#eee8d5"],
                [
                    "#eee8d5", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198",
                    "#073642", "#fdf6e3", "#cb4b16", "#93a1a1", "#839496", "#657b83", "#6c71c4",
                    "#586e75", "#002b36",
                ],
            ),
        ),
    ]
});

pub(crate) fn preset_colors(tag: &str) -> Option<&'static [Value; 6]> {
    PRESETS
        .iter()
        .find(|(name, _)| *name == tag)
        .map(|(_, colors)| colors)
}

fn preset([fg, bg, cursor, ink, fill]: [&str; 5], ansi: [&str; 16]) -> [Value; 6] {
    let color = |text: &str| Value::String(text.into());
    [
        color(fg),
        color(bg),
        color(cursor),
        color(ink),
        color(fill),
        Value::Array(ansi.into_iter().map(color).collect()),
    ]
}

pub(crate) fn same_color(value: &Value, target: &Value) -> bool {
    match (value, target) {
        (Value::String(value), Value::String(target)) => value.eq_ignore_ascii_case(target),
        (Value::Array(value), Value::Array(target)) => {
            value.len() == target.len() && value.iter().zip(target).all(|(a, b)| same_color(a, b))
        }
        _ => false,
    }
}

type SchemeResult = Result<(), (Option<PathBuf>, WriteError)>;

pub(crate) struct SchemeSave {
    pub(crate) ready: UnixStream,
    pub(crate) result: mpsc::Receiver<(EditValues, bool, String, SchemeResult)>,
    pub(crate) index: usize,
}

impl SchemeSave {
    pub(crate) fn start(
        main: &Path,
        values: &Arc<EditValues>,
        index: usize,
        tag: String,
        defaults: [Value; 6],
    ) -> io::Result<Self> {
        let (ready, wake) = UnixStream::pair()?;
        let (send, result) = mpsc::channel();
        let main = main.to_owned();
        let values = Arc::clone(values);
        let save = move || {
            let saved = write_scheme(&main, &values, &tag, &defaults);
            let (values, invalid) = read_config(&main);
            let _ = send.send((values, invalid, tag, saved));
            drop(wake);
        };
        thread::Builder::new().spawn(save)?;
        Ok(Self {
            ready,
            result,
            index,
        })
    }
}

pub(crate) fn read_config(main: &Path) -> (EditValues, bool) {
    (EditValues::read(main), load(main).is_err())
}

fn write_scheme(
    main: &Path,
    values: &EditValues,
    tag: &str,
    defaults: &[Value; 6],
) -> SchemeResult {
    let colors = preset_colors(tag).unwrap_or(defaults);
    let mut files: Vec<(&Snapshot, Vec<_>)> = Vec::new();
    for ((key, target), default) in SCHEME_KEYS.into_iter().zip(colors).zip(defaults) {
        let current = values.get(key);
        let change = if key == CURSOR
            && tag == DEFAULT_SCHEME
            && current.is_some()
            && same_color(values.shadowed(key).as_ref().unwrap_or(&colors[0]), target)
        {
            (key, None)
        } else {
            let default = if key == CURSOR { &colors[0] } else { default };
            if same_color(current.unwrap_or(default), target) {
                continue;
            }
            (key, Some(target))
        };
        let source = values.source(key).expect("main snapshot is available");
        if let Some((_, changes)) = files
            .iter_mut()
            .find(|(file, _)| file.real_path == source.real_path)
        {
            changes.push(change);
        } else {
            files.push((source, vec![change]));
        }
    }
    for (index, (source, changes)) in files.into_iter().enumerate() {
        if let Err(error) = save_keys(main, source, &changes).map(|_| ()) {
            return Err(((index != 0).then(|| source.path.clone()), error));
        }
    }
    Ok(())
}

pub(crate) struct OptionInfo {
    pub(crate) info: SettingInfo,
    pub(crate) default: Option<Value>,
}

impl OptionInfo {
    pub(crate) fn new(info: SettingInfo) -> Self {
        let default = info
            .default
            .as_ref()
            .map(|value| Value::try_from(value).expect("settings defaults are TOML values"))
            .or_else(|| matches!(info.kind, Kind::Paths).then(|| Value::Array(Vec::new())));
        Self { info, default }
    }

    pub(crate) fn scheme() -> Self {
        let choices = std::iter::once(DEFAULT_SCHEME)
            .chain(PRESETS.iter().map(|(tag, _)| *tag))
            .map(|tag| Choice {
                value: tag.into(),
                label: Locale::En.text(&format!("choice.{SCHEME}.{tag}")).into(),
            })
            .collect();
        Self::new(SettingInfo {
            path: SCHEME.into(),
            kind: Kind::Choice(choices),
            default: Some(DEFAULT_SCHEME.into()),
            default_from: None,
            label: Locale::En.text("setting.colors.scheme.label").into(),
            description: Locale::En.text("setting.colors.scheme.help").into(),
            category: Category::Colors,
        })
    }

    pub(crate) fn label(&self, locale: Locale) -> &str {
        locale.setting_label(&self.info)
    }

    pub(crate) fn help(&self, locale: Locale) -> &str {
        locale.setting_help(&self.info)
    }

    pub(crate) fn display<'a>(&'a self, locale: Locale, value: Option<&'a Value>) -> Cow<'a, str> {
        match (&self.info.kind, value) {
            (Kind::Choice(choices), Some(Value::String(value))) => choices
                .iter()
                .find(|choice| choice.value == *value)
                .map_or_else(
                    || locale.text("ui.invalid-value"),
                    |choice| locale.choice_label(&self.info, choice),
                )
                .into(),
            (Kind::Bool, Some(Value::Boolean(value))) => {
                locale.text(if *value { "ui.on" } else { "ui.off" }).into()
            }
            (Kind::Text | Kind::Color, Some(Value::String(text))) => text.as_str().into(),
            (Kind::Binding(_), Some(Value::String(text))) => Chord::parse(text).map_or_else(
                || locale.text("ui.invalid-value").into(),
                |chord| chord.display(Platform::current()).into(),
            ),
            (Kind::Integer { .. } | Kind::Number { .. }, Some(Value::Integer(value))) => {
                value.to_string().into()
            }
            (Kind::Number { .. }, Some(Value::Float(value))) => value.to_string().into(),
            (Kind::Paths, Some(Value::Array(items))) if items.is_empty() => {
                locale.text("ui.empty-list").into()
            }
            (Kind::Palette | Kind::Paths, Some(value @ Value::Array(_))) => {
                format_list(value).into()
            }
            (_, None) if self.info.path == SCHEME => locale.text("ui.custom-scheme").into(),
            (_, None) => locale.text("ui.automatic").into(),
            _ => locale.text("ui.invalid-value").into(),
        }
    }

    pub(crate) fn allowed(&self, locale: Locale) -> Cow<'_, str> {
        match &self.info.kind {
            Kind::Bool => format!("{} / {}", locale.text("ui.off"), locale.text("ui.on")).into(),
            Kind::Choice(choices) => choices
                .iter()
                .map(|choice| locale.choice_label(&self.info, choice))
                .collect::<Vec<_>>()
                .join(" / ")
                .into(),
            Kind::Text => locale.text("kind.text").into(),
            Kind::Color => locale.text("kind.color").into(),
            Kind::Palette => locale.text("kind.palette").into(),
            Kind::Paths => locale.text("kind.paths").into(),
            Kind::Binding(_) => locale.text("kind.binding").into(),
            Kind::Integer { min, max } => bounds(locale.text("kind.integer"), *min, *max, false),
            Kind::Number {
                min,
                max,
                exclusive_min,
            } => bounds(locale.text("kind.number"), *min, *max, *exclusive_min),
        }
    }

    pub(crate) fn edit_text(&self, value: Option<&Value>) -> Option<String> {
        match self.info.kind {
            Kind::Bool | Kind::Choice(_) | Kind::Binding(_) => None,
            Kind::Paths | Kind::Palette => Some(value.map_or_else(|| "[]".into(), format_list)),
            _ => Some(match value {
                Some(Value::Integer(value)) => value.to_string(),
                Some(Value::Float(value)) => value.to_string(),
                Some(Value::String(text)) => text.clone(),
                _ => String::new(),
            }),
        }
    }

    pub(crate) fn parse(&self, input: &str) -> Option<Value> {
        match self.info.kind {
            Kind::Integer { min, max } => input
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|n| within(*n, min, max, false))
                .map(Value::Integer),
            Kind::Number {
                min,
                max,
                exclusive_min,
            } => input
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && within(*n, min, max, exclusive_min))
                .map(Value::Float),
            Kind::Text | Kind::Color => Some(Value::String(input.to_owned())),
            Kind::Paths | Kind::Palette => parse_list(input),
            Kind::Bool | Kind::Choice(_) | Kind::Binding(_) => None,
        }
    }

    pub(crate) fn step(&self, value: Option<&Value>, right: bool) -> Option<Value> {
        let step = if right { 1_i32 } else { -1_i32 };
        match &self.info.kind {
            Kind::Bool => Some(Value::Boolean(
                !value.and_then(Value::as_bool).unwrap_or(!right),
            )),
            Kind::Choice(choices) => {
                let current = value
                    .and_then(Value::as_str)
                    .and_then(|tag| choices.iter().position(|choice| choice.value == tag));
                let len = choices.len();
                let index = if right {
                    current.map_or(0, |i| (i + 1) % len)
                } else {
                    current.map_or(len - 1, |i| (i + len - 1) % len)
                };
                Some(Value::String(choices[index].value.clone()))
            }
            Kind::Integer { min, max } => {
                let start = if right {
                    min.unwrap_or(0)
                } else {
                    max.unwrap_or(0)
                };
                let next = value
                    .and_then(Value::as_integer)
                    .map_or(start, |n| n.saturating_add(i64::from(step)));
                Some(Value::Integer(
                    next.clamp(min.unwrap_or(i64::MIN), max.unwrap_or(i64::MAX)),
                ))
            }
            Kind::Number {
                min,
                max,
                exclusive_min,
            } => {
                let lower = min.map_or(f64::MIN, |n| if *exclusive_min { n + 0.1 } else { n });
                let upper = max.unwrap_or(f64::MAX);
                let current = value.and_then(as_number).unwrap_or(0.0);
                let next = ((current * 10.0).round() + f64::from(step)) / 10.0;
                Some(Value::Float(next.clamp(lower, upper)))
            }
            _ => None,
        }
    }
}

fn within<T: Copy + PartialOrd>(
    value: T,
    min: Option<T>,
    max: Option<T>,
    exclusive_min: bool,
) -> bool {
    min.is_none_or(|min| {
        if exclusive_min {
            value > min
        } else {
            value >= min
        }
    }) && max.is_none_or(|max| value <= max)
}

pub(crate) fn same(left: Option<&Value>, right: Option<&Value>) -> bool {
    left == right
        || matches!((left, right),
            (Some(a @ Value::Float(_)), Some(b @ Value::Integer(_)))
            | (Some(a @ Value::Integer(_)), Some(b @ Value::Float(_)))
            if as_number(a).zip(as_number(b)).is_some_and(|(a, b)| a.total_cmp(&b).is_eq()))
}

fn as_number(value: &Value) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "TOML integer converted only for floating settings or comparison"
    )]
    value
        .as_float()
        .or_else(|| value.as_integer().map(|value| value as f64))
}

fn bounds<T: std::fmt::Display>(
    label: &'static str,
    min: Option<T>,
    max: Option<T>,
    exclusive: bool,
) -> Cow<'static, str> {
    match (min, max) {
        (Some(min), Some(max)) if !exclusive => format!("{label} · {min}–{max}").into(),
        (Some(min), _) => format!("{label} · {} {min}", if exclusive { ">" } else { "≥" }).into(),
        (None, Some(max)) => format!("{label} · ≤ {max}").into(),
        (None, None) => label.into(),
    }
}
