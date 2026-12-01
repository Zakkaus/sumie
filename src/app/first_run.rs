//! The hint on the banner row of the first launch. A marker file in the state directory
//! records that it was shown, so no later start shows it. A start that writes the settings
//! file names it there instead, and leaves the shortcut hint to the next start.

use std::{
    env,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use sumie_config::Language;
use sumie_core::{
    BINDINGS, Chord, KeyAction, PaneAction, Platform, Shortcut, TabAction, letter_chord,
    mouse::MousePhase, splits::Axis,
};
use sumie_locale::Locale;

use crate::platform::{Event, POLICY, PointerEvent};

/// The settings file this start wrote.
static STARTER: OnceLock<PathBuf> = OnceLock::new();

/// Write a commented settings file where none exists, before anything reads or watches it.
/// Failing to write it, as on a read-only home, leaves sumie on its defaults.
pub(crate) fn write_starter() {
    let Some(path) = sumie_config::user_config_path() else {
        return;
    };
    match sumie_config::create_starter(&path) {
        Ok(true) => {
            tracing::info!(path = %path.display(), "wrote a commented settings file");
            let _ = STARTER.set(path);
        }
        Ok(false) => {}
        Err(error) => warn_unwritten(&path, &error),
    }
}

fn warn_unwritten(path: &Path, error: &io::Error) {
    tracing::warn!(path = %path.display(), %error, "cannot write a settings file");
}

/// The hint for this start: the settings file if this start wrote it, else the shortcuts if
/// this is the first start that finds `state_dir()` without a marker.
pub(super) fn hint(language: Language) -> Option<String> {
    let locale = Locale::from_language(language);
    if let Some(path) = STARTER.get() {
        return Some(starter_text(locale, POLICY, &shown(path)));
    }
    let dir = state_dir()?;
    match claim(&dir) {
        Ok(()) => Some(text(locale, POLICY)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => None,
        Err(error) => {
            tracing::warn!(%error, dir = %dir.display(), "cannot record the first-run hint");
            None
        }
    }
}

/// Create the marker; only the call that creates it succeeds.
fn claim(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    File::create_new(dir.join("first-run")).map(drop)
}

/// `$XDG_STATE_HOME/sumie` on Linux, `~/Library/Application Support/sumie` on macOS.
fn state_dir() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(target_os = "macos") {
        absolute("HOME")?.join("Library/Application Support")
    } else {
        absolute("XDG_STATE_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local/state")))?
    };
    Some(base.join("sumie"))
}

/// New tab, split, copy and paste, and search, labelled from the platform's shortcut table with
/// their shared modifier named once, then the settings chord; it fits 80 columns.
fn text(locale: Locale, platform: Platform) -> String {
    let chord = |shortcut| letter_chord(platform, shortcut).expect("the table binds it");
    let (prefix, tab) = chord(Shortcut::Tab(TabAction::Open));
    let split = chord(Shortcut::Pane(PaneAction::Split(Axis::Horizontal))).1;
    let (copy, paste) = (chord(Shortcut::Copy).1, chord(Shortcut::Paste).1);
    let find = chord(Shortcut::Search).1;
    let settings = settings_chord(platform);
    format!(
        "{prefix}: {tab} {} · {split} {} · {copy}/{paste} {} · {find} {} · {settings} {}",
        locale.text("hint.tab"),
        locale.text("hint.split"),
        locale.text("hint.copy-paste"),
        locale.text("hint.find"),
        locale.text("hint.settings"),
    )
}

/// Where the settings file is and the chord that opens the settings editor.
fn starter_text(locale: Locale, platform: Platform, path: &str) -> String {
    locale
        .text("hint.settings-file")
        .replace("{path}", path)
        .replace("{chord}", &settings_chord(platform))
}

fn settings_chord(platform: Platform) -> String {
    BINDINGS
        .iter()
        .find(|binding| binding.action == Shortcut::Settings)
        .and_then(|binding| Chord::parse(binding.default_on(platform)))
        .expect("the table binds it")
        .display(platform)
}

/// `path` with the home directory written as `~`.
fn shown(path: &Path) -> String {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .and_then(|home| {
            path.strip_prefix(home)
                .ok()
                .map(|rest| Path::new("~").join(rest))
        })
        .unwrap_or_else(|| path.to_owned())
        .display()
        .to_string()
}

/// Take the hint away on a key or mouse press, which is consumed, or on an input method's
/// commit, which is not. Returns whether the event is consumed.
pub(super) fn consume(hint: &mut Option<String>, event: &Event) -> bool {
    if matches!(event, Event::ImeCommit { .. }) {
        *hint = None;
        return false;
    }
    let pressed = matches!(
        event,
        Event::Key {
            action: KeyAction::Press,
            ..
        } | Event::Pointer(PointerEvent {
            phase: MousePhase::Press(..),
            ..
        })
    );
    pressed && hint.take().is_some()
}

#[cfg(test)]
mod tests;
