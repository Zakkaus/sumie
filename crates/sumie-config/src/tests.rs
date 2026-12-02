use super::*;

use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("sumie-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(target_os = "linux")]
#[test]
fn fifo_include_is_rejected_without_a_writer() {
    use rustix::fs::{CWD, Mode, mkfifoat};
    use std::{sync::mpsc, thread, time::Duration};

    let scratch = Scratch::new("fifo-include");
    let main = scratch.0.join("sumie.toml");
    let fifo = scratch.0.join("fifo.toml");
    fs::write(&main, "include = ['fifo.toml']\n").unwrap();
    mkfifoat(CWD, &fifo, Mode::RUSR | Mode::WUSR).unwrap();

    let (send, recv) = mpsc::channel();
    thread::spawn(move || send.send(load(&main)).unwrap());
    let error = recv
        .recv_timeout(Duration::from_secs(2))
        .expect("loading a FIFO without a writer blocked")
        .unwrap_err();
    assert!(
        matches!(&error, Error::Invalid { line: 1, column: 12, message: Problem::Read { path, .. }, .. } if *path == fifo),
        "{error}"
    );
}

#[test]
fn wheel_lines_override_and_reject_zero() {
    let scratch = Scratch::new("wheel-lines");
    let main = scratch.0.join("sumie.toml");
    fs::write(scratch.0.join("shared.toml"), "[scroll]\nwheel-lines = 5\n").unwrap();
    fs::write(&main, "include = ['shared.toml']\n").unwrap();
    assert_eq!(load(&main).unwrap().scroll.wheel_lines(), 5);
    fs::write(&main, "[scroll]\nwheel-lines = 0\n").unwrap();
    assert!(load(&main).is_err());
}

#[test]
fn oversized_font_sizes_are_rejected() {
    let scratch = Scratch::new("font-size");
    let main = scratch.0.join("sumie.toml");
    fs::write(&main, "[font]\nsize = 200\n").unwrap();
    assert_eq!(
        load(&main).unwrap().font.logical_px().to_bits(),
        (200.0 * POINT_TO_PX).to_bits()
    );

    for size in [4096.0, 200.25] {
        fs::write(&main, format!("[font]\nsize = {size}\n")).unwrap();
        assert!(matches!(
            load(&main),
            Err(Error::Invalid {
                line: 2,
                column: 8,
                message: Problem::FontSize,
                ..
            })
        ));
        let json = format!(r#"[{{"font":{{"size":{size}}}}},null]"#);
        assert!(Config::from_json(json.as_bytes()).is_err());
    }
}

#[test]
fn load_configuration() {
    type Case<'a> = (&'a str, Result<fn(Config), (usize, usize, &'static str)>);

    let scratch = Scratch::new("config");
    let main = scratch.0.join("sumie.toml");
    fs::write(
        scratch.0.join("shared.toml"),
        "minimum-contrast = 7.0\nscrollback-limit = 104857600\n\
         [font]\nfamily = 'Iosevka'\nsize = 12\nweight = 500\n\
         hinting = 'off'\n[colors]\nforeground = '#AB12EF'\nbackground = '#123456'\n\
         [window]\npadding-x = 4\npadding-y = 9\n",
    )
    .unwrap();

    let defaults = defaults_toml();
    let palette = ["#010203"; 16];
    let colors = format!(
        "include = ['shared.toml']\nminimum-contrast = 1.0\nscrollback-limit = 0\n[colors]\n\
         background = '#fedcba'\ncursor = '#123456'\nselection-foreground = '#abcdef'\n\
         selection-background = '#654321'\npalette = {palette:?}\n"
    );
    let cases: [Case<'_>; 14] = [
        (
            "[font]\nfamily = 'Monospace'\nsize = 18\nweight = 600\nhinting = 'normal'\n",
            Ok(|config| {
                assert_eq!(config.scrollback_limit(), 50_000_000);
                assert_font(config.font, "Monospace", 18.0, 600, Hinting::Normal);
            }),
        ),
        ("[font]\nunknown = true\n", Err((2, 1, "unknown field"))),
        (
            "[colors]\nforeground = '#000000'\n",
            Ok(|config| assert_eq!(config.colors.cursor(), Some([0; 3]))),
        ),
        (
            "include = ['shared.toml']\n[font]\nsize = 15\nweight = 700\n",
            Ok(|config| {
                assert_eq!(config.minimum_contrast().to_bits(), 7.0_f32.to_bits());
                assert_eq!(config.scrollback_limit(), 104_857_600);
                assert_font(config.font, "Iosevka", 15.0, 700, Hinting::Off);
            }),
        ),
        (
            "include = ['shared.toml']\n[window]\npadding-x = 0\n",
            Ok(|config| {
                assert_eq!(config.window.padding(), [0, 9]);
                assert!(Config::default().changes(&config).padding);
            }),
        ),
        (
            "[window]\nbackground-opacity = 0.5\nbackground-blur = true\n",
            Ok(|config| assert_background(&config)),
        ),
        (
            "[font]\nhinting = 'strong'\n",
            Err((2, 11, "unknown variant")),
        ),
        ("", Ok(assert_defaults)),
        (&defaults, Ok(assert_defaults)),
        (&colors, Ok(assert_colors)),
        (
            "[colors]\nforeground = '#aa00gg'\n",
            Err((2, 14, "#rrggbb")),
        ),
        ("[colors]\npalette = ['#+00000']\n", Err((2, 12, "#rrggbb"))),
        (
            "minimum-contrast = 21.00000001\n",
            Err((1, 20, "between 1.0 and 21.0")),
        ),
        (
            "[window]\nbackground-opacity = 1.00000001\n",
            Err((2, 22, "between 0.0 and 1.0")),
        ),
    ];
    for (input, expected) in cases {
        fs::write(&main, input).unwrap();
        let result = load(&main);
        let input = input.trim_end();
        match expected {
            Ok(check) => check(result.unwrap()),
            Err(expected) => assert_invalid(result.expect_err(input), &main, expected),
        }
    }
}

fn assert_invalid(error: Error, main: &Path, (line, column, reason): (usize, usize, &str)) {
    let Error::Invalid {
        path,
        line: actual_line,
        column: actual_column,
        message,
    } = error
    else {
        panic!("{error}");
    };
    assert_eq!(path, main);
    assert_eq!((actual_line, actual_column), (line, column), "{message}");
    assert!(message.to_string().contains(reason), "{message}");
}

fn assert_font(font: Font, family: &str, points: f32, weight: u16, hinting: Hinting) {
    assert_eq!(
        font.logical_px().to_bits(),
        (points * POINT_TO_PX).to_bits()
    );
    assert_eq!(font.weight(), Some(weight));
    assert_eq!(font.hinting(), hinting);
    assert_eq!(font.into_family(), family);
}

fn assert_background(config: &Config) {
    assert!(Config::default().changes(config).background);
    assert!(config.window.background_blur());
    assert_eq!(
        config.window.background_opacity().to_bits(),
        0.5_f32.to_bits()
    );
}

fn assert_scroll(config: &Config) {
    assert!(config.scroll.smooth());
    assert_eq!(config.scroll.wheel_lines(), 3);
}

fn assert_defaults(config: Config) {
    assert_scroll(&config);
    assert_eq!(config.minimum_contrast().to_bits(), 1.1_f32.to_bits());
    assert_eq!(config.window.padding(), [4, 6]);
    assert_eq!(
        config.window.background_opacity().to_bits(),
        0.9_f32.to_bits()
    );
    assert!(config.window.background_blur());
    assert_eq!(config.colors.foreground(), [0xcc; 3]);
    assert_eq!(config.colors.background(), [0x0c; 3]);
    assert_eq!(config.colors.cursor(), Some([0xcc; 3]));
    assert_eq!(config.colors.selection_foreground(), Some([0xcc; 3]));
    assert_eq!(config.colors.selection_background(), Some([0x44; 3]));
    assert_eq!(config.colors.palette()[1], [0xc5, 0x0f, 0x1f]);
    assert_eq!(
        config.font.logical_px().to_bits(),
        (15.0 * POINT_TO_PX).to_bits()
    );
    assert_eq!(config.font.weight(), None);
    assert_eq!(config.font.hinting(), Hinting::Light);
    assert_eq!(config.font.into_family(), "monospace");
}

fn assert_colors(config: Config) {
    assert_eq!(config.minimum_contrast().to_bits(), 1.0_f32.to_bits());
    assert_eq!(config.scrollback_limit(), 0);
    let colors = config.colors;
    assert_eq!(colors.foreground(), [0xab, 0x12, 0xef]);
    assert_eq!(colors.background(), [0xfe, 0xdc, 0xba]);
    assert_eq!(colors.cursor(), Some([0x12, 0x34, 0x56]));
    assert_eq!(colors.selection_foreground(), Some([0xab, 0xcd, 0xef]));
    assert_eq!(colors.selection_background(), Some([0x65, 0x43, 0x21]));
    assert_eq!(colors.palette(), [[1, 2, 3]; 16]);
}

#[cfg(target_os = "macos")]
#[test]
fn resolved_settings_survive_json() {
    let scratch = Scratch(env::temp_dir().join(format!("sumie-json-{}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let palette = ["#010203"; 16];
    let main = scratch.0.join("sumie.toml");
    fs::write(scratch.0.join("shared.toml"), "[scroll]\nsmooth = false\n").unwrap();
    fs::write(
        &main,
        format!(
            "include = ['shared.toml']\nminimum-contrast = 4.5\nscrollback-limit = 7\n\
             [font]\nfamily = 'Iosevka'\nsize = 12.3\nweight = 500\nhinting = 'off'\n\
             [cursor]\nstyle = 'bar'\nblink = false\n[colors]\nforeground = '#AB12EF'\n\
             background = '#123456'\ncursor = '#fedcba'\nselection-foreground = '#abcdef'\n\
             selection-background = '#654321'\npalette = {palette:?}\n\
             [images]\nthumbnail-rows = 3\n[shell]\nintegration = false\n\
             [window]\npadding-x = 4\npadding-y = 9\nbackground-opacity = 0.9\n\
             background-blur = true\n"
        ),
    )
    .unwrap();
    for config in [load(&main).unwrap(), Config::default()] {
        let json = config.to_json();
        let decoded = Config::from_json(json.as_bytes()).unwrap();
        assert_eq!(format!("{decoded:?}"), format!("{config:?}"), "{json}");
        assert_eq!(config.changes(&decoded), Changes::default());
    }
    assert!(Config::from_json(br#"[{"minimum-contrast":30},null]"#).is_err());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn creating_a_dangling_config_target_reloads_settings() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("dangling-watch");
    let settings = scratch.0.join("settings");
    fs::create_dir(&settings).unwrap();
    let main = scratch.0.join("sumie.toml");
    symlink("settings/link.toml", &main).unwrap();
    symlink("target.toml", settings.join("link.toml")).unwrap();

    #[cfg(target_os = "linux")]
    let mut watch = Watch::new(main).unwrap();
    #[cfg(target_os = "macos")]
    let (_stop, control) = std::os::unix::net::UnixStream::pair().unwrap();
    #[cfg(target_os = "macos")]
    let mut watch = Watch::new(Some(main), &control).unwrap();
    watch.load().unwrap().unwrap();

    fs::write(settings.join("target.toml"), "[cursor]\nstyle = 'bar'").unwrap();
    #[cfg(target_os = "linux")]
    assert!(watch.changed().unwrap());
    #[cfg(target_os = "macos")]
    {
        use std::time::{Duration, Instant};
        assert_eq!(
            watch
                .wait(Some(Instant::now() + Duration::from_secs(2)))
                .unwrap(),
            WatchEvent::Changed,
        );
    }
    assert_eq!(
        watch.load().unwrap().unwrap().cursor.style(),
        CursorStyle::Bar
    );
}

#[cfg(target_os = "macos")]
#[test]
fn rename_replacement_reloads_and_rearms() {
    use std::{
        os::unix::net::UnixStream,
        time::{Duration, Instant},
    };

    let dir = env::temp_dir().join(format!("sumie-watch-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let main = scratch.0.join("sumie.toml");
    let replacement = scratch.0.join("replacement.toml");
    fs::write(&main, "[cursor]\nstyle = 'block'").unwrap();
    let (_stop, control) = UnixStream::pair().unwrap();
    let mut watch = Watch::new(Some(main.clone()), &control).unwrap();
    assert_eq!(
        watch.load().unwrap().unwrap().cursor.style(),
        CursorStyle::Block
    );

    fs::write(&replacement, "[cursor]\nstyle = 'bar'").unwrap();
    fs::rename(&replacement, &main).unwrap();
    assert_eq!(
        watch
            .wait(Some(Instant::now() + Duration::from_secs(2)))
            .unwrap(),
        WatchEvent::Changed,
    );
    assert_eq!(
        watch.load().unwrap().unwrap().cursor.style(),
        CursorStyle::Bar
    );

    // The new inode must also report in-place writes after the reload.
    fs::write(&main, "[cursor]\nstyle = 'underline'").unwrap();
    assert_eq!(
        watch
            .wait(Some(Instant::now() + Duration::from_secs(2)))
            .unwrap(),
        WatchEvent::Changed,
    );
    assert_eq!(
        watch.load().unwrap().unwrap().cursor.style(),
        CursorStyle::Underline
    );
}

#[test]
fn a_starter_file_yields_the_defaults_and_the_title_bar_is_a_background_change() {
    let scratch = Scratch::new("starter-defaults");
    let main = scratch.0.join("sumie.toml");
    fs::write(&main, starter_toml()).unwrap();
    let config = load(&main).unwrap();
    assert_eq!(config.window.titlebar_color(), TitlebarColor::Background);
    assert_defaults(config);

    fs::write(&main, "[window]\ntitlebar-color = 'system'\n").unwrap();
    let config = load(&main).unwrap();
    assert_eq!(config.window.titlebar_color(), TitlebarColor::System);
    assert!(Config::default().changes(&config).background);
}

#[cfg(unix)]
#[test]
fn a_starter_file_is_written_once_and_never_replaces_a_file() {
    let scratch = Scratch::new("starter");
    let path = scratch.0.join("config/sumie/sumie.toml");
    assert!(create_starter(&path).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), starter_toml());
    assert_defaults(load(&path).unwrap());
    let leftovers = fs::read_dir(path.parent().unwrap()).unwrap().count();
    assert_eq!(leftovers, 1, "the staged file stays behind");

    fs::write(&path, "[font]\nsize = 18\n").unwrap();
    assert!(!create_starter(&path).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "[font]\nsize = 18\n");

    // A link to a file the user has yet to create stays a dangling link.
    let link = scratch.0.join("linked.toml");
    std::os::unix::fs::symlink(scratch.0.join("dotfiles/sumie.toml"), &link).unwrap();
    assert!(!create_starter(&link).unwrap());
    assert!(!scratch.0.join("dotfiles").exists());
}

#[cfg(unix)]
#[test]
fn a_starter_file_keeps_its_header_first_when_edited() {
    let scratch = Scratch::new("edit-starter");
    let main = scratch.0.join("sumie.toml");
    assert!(create_starter(&main).unwrap());
    for (key, value) in [
        ("language", Value::String("ja".into())),
        ("window.padding-x", Value::Integer(8)),
    ] {
        let snapshot = Snapshot::read(&winner(&main, key)).unwrap();
        save(&main, &snapshot, key, Some(&value)).unwrap();
    }
    let written = fs::read_to_string(&main).unwrap();
    assert!(written.starts_with(settings::SCHEMA_HEADER), "{written}");
    assert!(
        written.contains("# settings-vim-keys = true\n\nlanguage = \"ja\"\n\n[font]\n"),
        "{written}"
    );
    assert!(written.contains("\n[window]\npadding-x = 8\n"), "{written}");
    let config = load(&main).unwrap();
    assert_eq!(
        (config.language(), config.window.padding()),
        (Language::Ja, [8, 6])
    );
}

#[test]
fn the_home_directory_is_shown_as_a_tilde() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert_eq!(
        shown(&home.join(".config/sumie/sumie.toml")),
        "~/.config/sumie/sumie.toml"
    );
    assert_eq!(shown(Path::new("/etc/sumie.toml")), "/etc/sumie.toml");
}
