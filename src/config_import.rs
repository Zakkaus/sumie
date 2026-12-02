//! `sumie config import ghostty`: fill unset sumie settings from Ghostty's configuration.

mod ghostty;
mod keybinds;

use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use sumie_config::{
    Config, EditValues, Value, WriteError, format_list, read_file, save, user_config_path,
};
use sumie_core::{Platform, binding_conflict};
use sumie_locale::Locale;

use crate::Result;
use ghostty::Target;

const USAGE: &str = "sumie config import ghostty [PATH]";
const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

pub(crate) fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    if args.next().is_none_or(|source| source != "ghostty") {
        return Err(crate::usage(USAGE));
    }
    let source = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err(crate::usage(USAGE));
    }
    let destination = user_config_path().ok_or_else(|| {
        Locale::from_language(sumie_config::Language::default()).text("ui.no-config-path")
    })?;
    import(source, &destination, io::stdout().lock())
}

fn import(source: Option<PathBuf>, destination: &Path, mut out: impl io::Write) -> Result<()> {
    let config = sumie_config::load(destination)?;
    let locale = Locale::from_language(config.language());
    let mut sources = read_sources(source)?;
    if sources.is_empty() {
        return Err(locale.text("import.no-source").into());
    }
    let theme = read_theme(&mut sources);
    let configured = EditValues::read(destination);
    let mut seen = BTreeSet::new();
    let mut overrides: Vec<_> = config.keybinds.overrides().collect();
    let mut palette: Vec<Value> = Config::default()
        .colors
        .palette()
        .into_iter()
        .map(|[r, g, b]| Value::String(format!("#{r:02x}{g:02x}{b:02x}")))
        .collect();
    let mut palette_changed = false;
    for setting in ghostty::parse(&sources) {
        if theme
            .as_ref()
            .is_some_and(|(path, line)| path == setting.path && *line == setting.line)
        {
            continue;
        }
        let skipped = |out: &mut dyn io::Write| {
            let path = setting.path.to_string_lossy();
            let (path, line) = (path.escape_debug(), setting.line);
            let label = locale.text("import.skipped");
            if let Some(key) = setting.key {
                writeln!(out, "{path}:{line}: {} ({label})", key.escape_debug())
            } else {
                writeln!(out, "{path}:{line}: ({label})")
            }
        };
        match setting.value {
            Some((Target::Key(target), value))
                if configured.get(&target).is_none() && seen.insert(target.clone()) =>
            {
                let binding = keybinds::binding(&target, &value);
                if let Some((target, chord)) = binding
                    && binding_conflict(Platform::current(), chord, target, |binding| {
                        overrides.iter().find_map(|&(chord, action)| {
                            (action == binding.action).then_some(chord)
                        })
                    })
                    .is_some()
                {
                    skipped(&mut out)?;
                    continue;
                }
                let snapshot = configured.source(&target).ok_or("no settings snapshot")?;
                match save(destination, snapshot, &target, Some(&value)) {
                    Ok(_) => {
                        if let Some((binding, chord)) = binding {
                            overrides.push((chord, binding.action));
                        }
                        writeln!(out, "{target} = {}", format_list(&value))?;
                    }
                    Err(WriteError::Invalid(_)) => skipped(&mut out)?,
                    Err(error) => return Err(error.into()),
                }
            }
            Some((Target::Palette(index), value)) if configured.get("colors.palette").is_none() => {
                palette_changed = true;
                palette[index] = value;
            }
            _ => skipped(&mut out)?,
        }
    }
    if palette_changed {
        let value = Value::Array(palette);
        let snapshot = configured
            .source("colors.palette")
            .ok_or("no settings snapshot")?;
        save(destination, snapshot, "colors.palette", Some(&value))?;
        writeln!(out, "colors.palette = {}", format_list(&value))?;
    }
    Ok(())
}

fn read_sources(source: Option<PathBuf>) -> Result<Vec<(PathBuf, String)>> {
    let mut sources = Vec::new();
    for path in source.map_or_else(default_sources, |path| vec![path]) {
        match read_file(&path, Some(MAX_SOURCE_BYTES)) {
            Ok(text) => {
                sources.push((path, text));
                if !cfg!(target_os = "macos") {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => {
                return Err(format!("{}: {error}", path.to_string_lossy().escape_debug()).into());
            }
        }
    }
    Ok(sources)
}

/// Load the theme file the last `theme` line names first, as Ghostty does, so every config file
/// overrides it; returns that line. The file must be readable where Ghostty looks: an absolute
/// path as is, a name in the user's and then the installed `themes` directory. A
/// `light:…,dark:…` pair is not resolved; sumie has one set of colors.
fn read_theme(sources: &mut Vec<(PathBuf, String)>) -> Option<(PathBuf, usize)> {
    let lines = sources.iter().flat_map(|(path, text)| {
        let numbered = text.lines().enumerate();
        numbered.map(move |(index, text)| (path, index + 1, text))
    });
    let (path, line, name) = lines
        .filter_map(|(path, line, text)| {
            let (key, value) = text.split_once('=')?;
            (key.trim() == "theme").then(|| (path, line, value.trim().trim_matches('"')))
        })
        .last()?;
    let installed = if cfg!(target_os = "macos") {
        "/Applications/Ghostty.app/Contents/Resources/ghostty"
    } else {
        "/usr/share/ghostty"
    };
    let candidates = if Path::new(name).is_absolute() {
        vec![PathBuf::from(name)]
    } else if name.is_empty() || name.contains(['/', ',']) {
        Vec::new()
    } else {
        let mut dirs = vec![config_dir()?.join("ghostty"), PathBuf::from(installed)];
        // Ghostty on macOS also keeps its config, and so its themes, in Application Support.
        if cfg!(target_os = "macos")
            && let Some(home) = env::var_os("HOME")
        {
            dirs.insert(
                1,
                PathBuf::from(home).join("Library/Application Support/com.mitchellh.ghostty"),
            );
        }
        dirs.iter()
            .map(|dir| dir.join("themes").join(name))
            .collect()
    };
    let theme = candidates.into_iter().find_map(|path| {
        let text = read_file(&path, Some(MAX_SOURCE_BYTES)).ok()?;
        Some((path, text))
    })?;
    let line = (path.clone(), line);
    sources.insert(0, theme);
    Some(line)
}

fn config_dir() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".config")))
}

// macOS reads both names in each directory in Ghostty load order; Linux probes the newer name first.
fn default_sources() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let config = config_dir();
    let mac = home
        .filter(|_| cfg!(target_os = "macos"))
        .map(|home| home.join("Library/Application Support/com.mitchellh.ghostty"));
    let names = if cfg!(target_os = "macos") {
        ["config", "config.ghostty"]
    } else {
        ["config.ghostty", "config"]
    };
    [config.map(|dir| dir.join("ghostty")), mac]
        .into_iter()
        .flatten()
        .flat_map(|dir| names.map(|name| dir.join(name)))
        .collect()
}
