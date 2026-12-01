//! Settings results: resolved settings, or a located diagnostic for the banner. Linux watches
//! the file on the event-loop thread (`watch`); macOS watches it in a child process
//! (`macos::reload`) that sends each result as a `frame`.

use std::{fmt, path::Path};

use sumie_config::{Config, Error};
use sumie_locale::Locale;

use crate::view::View;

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

/// Use the location from the same parse that supplied the font settings.
pub(crate) fn font_diagnostic(error: &dyn fmt::Display, config: &Config, locale: Locale) -> String {
    tracing::warn!("cannot load the font: {error}");
    font_located(config, locale.text("banner.font"))
}

/// The banner for a configured family that is not installed, naming the face drawn instead,
/// in the language of `config`.
pub(crate) fn font_substitute(view: &View, config: &Config) -> Option<String> {
    let (family, substitute) = view.font_substitute()?;
    let text = Locale::from_language(config.language())
        .text("banner.font-substitute")
        .replace("{family}", family)
        .replace("{substitute}", substitute);
    Some(font_located(config, &text))
}

fn font_located(config: &Config, text: &str) -> String {
    let (file, line) = config
        .font_source()
        .map_or(("sumie.toml", None), |(file, line)| (file, Some(line)));
    located(Path::new(file), line, text)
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
    use std::{fs, io, os::unix::fs::DirBuilderExt, path::PathBuf};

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
    fn a_font_diagnostic_uses_the_parsed_family_source() {
        let base =
            std::env::temp_dir().join(format!("sumie-font-diagnostic-{}", std::process::id()));
        let dir = (0..128)
            .map(|attempt| base.with_extension(attempt.to_string()))
            .find(
                |path| match fs::DirBuilder::new().mode(0o700).create(path) {
                    Ok(()) => true,
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
                    Err(error) => panic!("create font diagnostic fixture: {error}"),
                },
            )
            .expect("an unused font diagnostic fixture directory");
        let main = dir.join("sumie.toml");
        let header = "include = ['other.toml', 'font.toml']\n";
        fs::write(&main, format!("{header}[font]\nsize = 12\n")).unwrap();
        fs::write(dir.join("other.toml"), "[font]\nfamily = 'Other'\n").unwrap();
        fs::write(
            dir.join("font.toml"),
            "# Font\n\n[font]\nfamily = 'Missing'\n",
        )
        .unwrap();
        let included = sumie_config::load(&main).unwrap();
        fs::write(&main, format!("{header}font.family = 'Override'\n")).unwrap();
        let overridden = sumie_config::load(&main).unwrap();
        fs::remove_dir_all(&dir).unwrap();

        for (config, expected) in [
            (included, "font.toml:4: Could not load the font."),
            (overridden, "sumie.toml:2: Could not load the font."),
            (Config::default(), "sumie.toml: Could not load the font."),
        ] {
            let received = Config::from_json(config.to_json().as_bytes()).unwrap();
            assert_eq!(
                font_diagnostic(&"font not found", &received, Locale::En),
                expected
            );
        }
    }
}
