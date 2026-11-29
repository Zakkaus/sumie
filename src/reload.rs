//! Settings results: resolved settings, or a located diagnostic for the banner. Linux watches
//! the file on the event-loop thread (`watch`); macOS watches it in a child process
//! (`macos::reload`) that sends each result as a `frame`.

use std::{fmt, path::Path};

use sumie_config::Error;
use sumie_locale::Locale;

#[cfg(target_os = "macos")]
pub(crate) mod frame;
#[cfg(target_os = "linux")]
mod watch;
#[cfg(target_os = "linux")]
pub(crate) use watch::Reload;

/// A load error as the banner shows it: `file:line: message` in the interface language. The
/// parser's or the system's own text goes to the log only.
pub(crate) fn diagnostic(error: &Error, locale: Locale) -> String {
    tracing::warn!("cannot load settings: {error}");
    match error {
        Error::Read { path, .. } => located(path, None, locale.text("banner.unreadable")),
        Error::Invalid { path, line, .. } => {
            located(path, Some(*line), locale.text("banner.invalid"))
        }
    }
}

/// The banner for a font that does not load, at the line of `font.family` in the file under
/// `main` that sets it; its error goes to the log only.
pub(crate) fn font_diagnostic(
    error: &dyn fmt::Display,
    main: Option<&Path>,
    locale: Locale,
) -> String {
    tracing::warn!("cannot load the font: {error}");
    let (path, line) = main.map_or((Path::new("sumie.toml").into(), None), |main| {
        sumie_config::locate(main, "font.family")
    });
    located(&path, line, locale.text("banner.font"))
}

/// `file:line: text`, or `file: text` without a line.
pub(crate) fn located(path: &Path, line: Option<usize>, text: &str) -> String {
    let file = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    match line {
        Some(line) => format!("{file}:{line}: {text}"),
        None => format!("{file}: {text}"),
    }
}

#[cfg(test)]
mod tests {
    use std::{io, path::PathBuf};

    use sumie_config::Problem;

    use super::*;

    #[test]
    fn diagnostics_show_the_location_and_localized_text_without_the_raw_error() {
        let read = Error::Read {
            path: PathBuf::from("/home/user/.config/sumie/sumie.toml"),
            source: io::Error::from_raw_os_error(2),
        };
        assert_eq!(
            diagnostic(&read, Locale::ZhTw),
            "sumie.toml: 無法讀取設定檔。"
        );
        let invalid = Error::Invalid {
            path: PathBuf::from("colors.toml"),
            line: 3,
            column: 9,
            message: Problem::Syntax("expected `=`".into()),
        };
        assert_eq!(
            diagnostic(&invalid, Locale::En),
            "colors.toml:3: Invalid setting."
        );
    }

    #[test]
    fn a_font_diagnostic_points_at_the_family_that_sets_the_font() {
        let dir =
            std::env::temp_dir().join(format!("sumie-font-diagnostic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let main = dir.join("sumie.toml");
        std::fs::write(&main, "include = ['font.toml']\n").unwrap();
        std::fs::write(
            dir.join("font.toml"),
            "# Font\n\n[font]\nfamily = 'Missing'\n",
        )
        .unwrap();
        let banner = font_diagnostic(&"no font named Missing", Some(&main), Locale::En);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(banner, "font.toml:4: Could not load the font.");
    }
}
