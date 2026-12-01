#![forbid(unsafe_code)]
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
};

use sumie_config::PaddingColor;
use sumie_core::{
    Chord, KeyAction, KeyCode, KeyModifiers, PhysicalKey, Platform, Shortcut, Shortcuts,
};

/// A temporary directory that is also `HOME` and `XDG_CONFIG_HOME` for the command.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sumie-ghostty-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn sumie_config(&self) -> PathBuf {
        self.0.join("sumie/sumie.toml")
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn import(&self, source: Option<&Path>) -> Output {
        Command::new(env!("CARGO_BIN_EXE_sumie"))
            .args(["config", "import", "ghostty"])
            .args(source)
            .env("HOME", &self.0)
            .env("XDG_CONFIG_HOME", &self.0)
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn translates_ghostty_config_and_keybinds() {
    let fixture = Fixture::new("map");
    let source = fixture.write(
        "ghostty",
        r#"
# a comment
font-family = "Primary Mono"
font-family = Fallback Mono
font-size = 12
font-size = 13.5
background = #aabbcc
foreground = 112233
palette = 1=#ee1122
keybind = ctrl+k=copy_to_clipboard
keybind = ctrl+j=text:not-supported
window-padding-x = 4
window-padding-color = extend-always
"#,
    );
    let summary = stdout(&fixture.import(Some(&source)));
    let written = fs::read_to_string(fixture.sumie_config()).unwrap();
    assert!(
        written.starts_with("#:schema ./sumie.schema.json\n\n"),
        "{written}"
    );
    let config = sumie_config::load(&fixture.sumie_config()).unwrap();
    assert_eq!(config.font.family(), "Primary Mono");
    assert_eq!(
        config.font.logical_px().to_bits(),
        (13.5 * sumie_config::POINT_TO_PX).to_bits()
    );
    assert_eq!(config.colors.background(), [0xaa, 0xbb, 0xcc]);
    assert_eq!(config.colors.foreground(), [0x11, 0x22, 0x33]);
    assert_eq!(config.colors.palette()[1], [0xee, 0x11, 0x22]);
    assert_eq!(config.window.padding_color(), PaddingColor::Extend);
    let path = source.display();
    for skipped in [4, 5, 11, 12] {
        assert!(
            summary.contains(&format!("{path}:{skipped}: ")),
            "{summary}"
        );
    }
    assert_eq!(summary.matches("(skipped)").count(), 4, "{summary}");

    let mut shortcuts = Shortcuts::new(Platform::Linux);
    shortcuts.set_bindings(config.keybinds.overrides());
    let ctrl = KeyModifiers {
        control: true,
        ..KeyModifiers::default()
    };
    let key = PhysicalKey::Code(KeyCode::KeyK);
    let matched = shortcuts.match_key(
        key,
        Some('k'),
        ctrl,
        KeyAction::Press,
        (false, false),
        || Ok::<_, ()>(true),
    );
    assert_eq!(matched, Ok(Some(Shortcut::Copy)));
}

#[test]
fn keeps_what_the_sumie_config_already_sets() {
    let fixture = Fixture::new("fill-only");
    let before = "[font]\nsize = 17 # mine\n";
    fixture.write("sumie/sumie.toml", before);
    let source = fixture.write("ghostty", "font-size = 22\nbackground = #010203\n");
    let summary = stdout(&fixture.import(Some(&source)));
    assert!(summary.contains(":1: font-size (skipped)"), "{summary}");
    let after = fs::read_to_string(fixture.sumie_config()).unwrap();
    assert!(after.starts_with(before), "{after}");
    assert!(after.contains("background = \"#010203\""), "{after}");
}

#[test]
fn skips_conflicting_keybinds() {
    let fixture = Fixture::new("conflict");
    fixture.write("sumie/sumie.toml", "[keybinds]\nsearch = \"Ctrl+J\"\n");
    let source = fixture.write(
        "ghostty",
        "keybind = ctrl+k=copy_to_clipboard\n\
         keybind = ctrl+k=paste_from_clipboard\n\
         keybind = ctrl+j=new_tab\n\
         keybind = ctrl+tab=new_split:right\n",
    );
    let summary = stdout(&fixture.import(Some(&source)));
    for line in [1, 3, 4] {
        assert!(summary.contains(&format!(":{line}: keybind (skipped)")));
    }
    let config = sumie_config::load(&fixture.sumie_config()).unwrap();
    assert_eq!(
        config.keybinds.overrides().collect::<Vec<_>>(),
        [
            (Chord::parse("Ctrl+K").unwrap(), Shortcut::Paste),
            (Chord::parse("Ctrl+J").unwrap(), Shortcut::Search),
        ]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn skips_super_keybinds() {
    let fixture = Fixture::new("super");
    let source = fixture.write("ghostty", "keybind = super+k=copy_to_clipboard\n");
    let summary = stdout(&fixture.import(Some(&source)));
    assert!(summary.contains(":1: keybind (skipped)"));
    let config = sumie_config::load(&fixture.sumie_config()).unwrap();
    assert!(config.keybinds.overrides().next().is_none());
}

#[test]
fn fails_without_a_source() {
    let fixture = Fixture::new("missing");
    let missing = fixture.0.join("missing");
    for source in [None, Some(missing.as_path())] {
        let output = fixture.import(source);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("No Ghostty configuration file found"),
            "{stderr}"
        );
        assert!(!fixture.sumie_config().exists());
    }
}

#[test]
fn replaced_triggers_do_not_restore_old_actions() {
    let fixture = Fixture::new("replaced-triggers");
    let source = fixture.write(
        "config",
        "keybind = ctrl+k=close_surface\n\
         keybind = control+k=unbind\n\
         keybind = ctrl+==copy_to_clipboard\n\
         keybind = ctrl+==text:a=b\n\
         keybind = ctrl+j=new_tab\n\
         keybind = unconsumed:ctrl+j=new_tab\n",
    );
    let summary = stdout(&fixture.import(Some(&source)));
    assert!(!fixture.sumie_config().exists(), "{summary}");
}

#[test]
fn skipped_diagnostics_escape_controls_and_hide_malformed_text() {
    let fixture = Fixture::new("diagnostics");
    let source = fixture.write("config\n\x1b", "bad\x1b\tkey = 1\nnot-an-assignment\n");
    let summary = stdout(&fixture.import(Some(&source)));
    let path = source.to_string_lossy();
    let path = path.escape_debug();
    assert_eq!(
        summary,
        format!("{path}:1: bad\\u{{1b}}\\tkey (skipped)\n{path}:2: (skipped)\n"),
    );
}

#[test]
fn refuses_unreadable_sources_instead_of_falling_back() {
    let fixture = Fixture::new("unsafe-sources");
    fixture.write("ghostty/config", "font-size = 17\n");
    let invalid = fixture.write("ghostty/config.ghostty", b"\xff");
    let oversized = fixture.write("oversized", "font-size = 21\n");
    fs::OpenOptions::new()
        .write(true)
        .open(&oversized)
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    for (source, path, message) in [
        (None, &invalid, "valid UTF-8"),
        (
            Some(oversized.as_path()),
            &oversized,
            "exceeds 1048576 bytes",
        ),
        (Some(fixture.0.as_path()), &fixture.0, "not a regular file"),
    ] {
        let output = fixture.import(source);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "imported {}", path.display());
        assert!(stderr.contains(path.to_str().unwrap()), "{stderr}");
        assert!(stderr.contains(message), "{stderr}");
        assert!(!fixture.sumie_config().exists());
    }
    fs::remove_file(invalid).unwrap();
    assert!(stdout(&fixture.import(None)).contains("font.size = 17"));
}

#[test]
fn resolves_palette_indices_and_font_resets() {
    let fixture = Fixture::new("repeated-settings");
    let source = fixture.write(
        "config",
        "font-family = Before\nfont-family =\nfont-family = Middle\nfont-family = \"\"\n\
         font-family = After\nfont-family = Fallback\n\
         palette = 1=#010203\npalette = 2=#040506\npalette = 1=#070809\n",
    );
    stdout(&fixture.import(Some(&source)));
    let config = sumie_config::load(&fixture.sumie_config()).unwrap();
    assert_eq!(config.font.family(), "After");
    assert_eq!(config.colors.palette()[1..3], [[7, 8, 9], [4, 5, 6]]);
}

#[test]
fn discovers_defaults_in_platform_order_but_explicit_path_is_single_file() {
    let fixture = Fixture::new("discovery");
    let xdg = fixture.write(
        "ghostty/config.ghostty",
        "font-size = 12\nbackground = #010203\n",
    );
    fixture.write(
        "Library/Application Support/com.mitchellh.ghostty/config",
        "font-size = 15\nforeground = #040506\n",
    );
    fixture.write(
        "Library/Application Support/com.mitchellh.ghostty/config.ghostty",
        "font-size = 16\n",
    );
    let summary = stdout(&fixture.import(Some(&xdg)));
    assert!(summary.contains("font.size = 12"), "{summary}");
    assert!(!summary.contains("colors.foreground"), "{summary}");
    fs::remove_file(fixture.sumie_config()).unwrap();

    let summary = stdout(&fixture.import(None));
    assert!(summary.contains("colors.background"), "{summary}");
    if cfg!(target_os = "macos") {
        assert!(summary.contains("font.size = 16"), "{summary}");
        assert!(summary.contains("colors.foreground"), "{summary}");
    } else {
        assert!(summary.contains("font.size = 12"), "{summary}");
        assert!(!summary.contains("colors.foreground"), "{summary}");
    }
}

#[test]
fn reads_a_named_theme_under_the_config() {
    let fixture = Fixture::new("theme");
    fixture.write(
        "ghostty/themes/Calm Night",
        "background = #010203\nforeground = #040506\npalette = 2=#070809\n",
    );
    let source = fixture.write(
        "ghostty/config",
        "theme = Calm Night\nforeground = #aabbcc\n",
    );
    let summary = stdout(&fixture.import(Some(&source)));
    // The config's foreground overrides the theme's, as in Ghostty.
    assert!(
        summary.contains("Calm Night:2: foreground (skipped)"),
        "{summary}"
    );
    assert_eq!(summary.matches("(skipped)").count(), 1, "{summary}");
    let config = sumie_config::load(&fixture.sumie_config()).unwrap();
    assert_eq!(config.colors.background(), [0x01, 0x02, 0x03]);
    assert_eq!(config.colors.foreground(), [0xaa, 0xbb, 0xcc]);
    assert_eq!(config.colors.palette()[2], [0x07, 0x08, 0x09]);

    fs::remove_file(fixture.sumie_config()).unwrap();
    fixture.write(
        "ghostty/config",
        "theme = light:Calm Night,dark:Calm Night\n",
    );
    let summary = stdout(&fixture.import(Some(&source)));
    assert!(summary.contains(":1: theme (skipped)"), "{summary}");
}
