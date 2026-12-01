use std::io::ErrorKind;

use sumie_core::{KeyAction, KeyCode, KeyModifiers, PhysicalKey, mouse::Button};
use sumie_vt::codepoint_width;

use super::*;
use crate::platform::{LogicalKey, Position};

fn key(action: KeyAction) -> Event {
    Event::Key {
        physical: PhysicalKey::Code(KeyCode::KeyA),
        logical: LogicalKey::Character('a'),
        utf8: Some("a".into()),
        modifiers: KeyModifiers::default(),
        action,
    }
}

fn pointer(phase: MousePhase) -> Event {
    Event::Pointer(PointerEvent {
        phase,
        position: Position::SurfaceLogical(1.0, 1.0),
        modifiers: KeyModifiers::default(),
    })
}

#[test]
fn only_the_first_claim_shows_the_hint() {
    let dir = std::env::temp_dir().join(format!("sumie-first-run-{}", std::process::id()));
    assert!(claim(&dir).is_ok());
    assert_eq!(claim(&dir).unwrap_err().kind(), ErrorKind::AlreadyExists);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_press_dismisses_the_hint_and_is_consumed() {
    let mut hint = Some("hint".to_owned());
    assert!(!consume(&mut hint, &key(KeyAction::Release)));
    assert!(!consume(&mut hint, &pointer(MousePhase::Motion)));
    assert!(hint.is_some());
    assert!(consume(&mut hint, &key(KeyAction::Press)));
    assert!(hint.is_none());
    assert!(!consume(&mut hint, &key(KeyAction::Press)));

    let mut hint = Some("hint".to_owned());
    assert!(consume(
        &mut hint,
        &pointer(MousePhase::Press(Button::Left, 0))
    ));
}

#[test]
fn labels_come_from_the_shortcut_table() {
    let (prefix, tab) = letter_chord(POLICY, Shortcut::Tab(TabAction::Open)).unwrap();
    let text = text(Locale::En, POLICY);
    assert!(text.starts_with(&format!("{prefix}: {tab} tab")), "{text}");
    assert!(text.contains("copy/paste"), "{text}");
}

#[test]
fn the_settings_chord_ends_the_line() {
    let linux = text(Locale::En, Platform::Linux);
    assert!(linux.ends_with(" · Ctrl+, settings"), "{linux}");
    let macos = text(Locale::En, Platform::MacOS);
    assert!(macos.ends_with(" · Cmd+, settings"), "{macos}");
}

#[test]
fn the_line_fits_80_columns() {
    for locale in [Locale::En, Locale::ZhTw, Locale::ZhCn, Locale::Ja] {
        for platform in [Platform::Linux, Platform::MacOS] {
            let text = text(locale, platform);
            let width: u32 = text.chars().map(|ch| u32::from(codepoint_width(ch))).sum();
            assert!(width <= 80, "{width} columns: {text}");
        }
    }
}

#[test]
fn an_input_method_commit_dismisses_without_being_consumed() {
    let mut hint = Some("hint".to_owned());
    let commit = Event::ImeCommit {
        text: "あ".into(),
        recipient: 0,
    };
    assert!(!consume(&mut hint, &commit));
    assert!(hint.is_none());
}

#[test]
fn the_settings_file_hint_names_the_file_and_the_editor_chord() {
    let path = "~/.config/sumie/sumie.toml";
    let macos = starter_text(Locale::En, Platform::MacOS, path);
    assert_eq!(
        macos,
        "Settings: ~/.config/sumie/sumie.toml · Cmd+, opens the settings editor"
    );
    let linux = starter_text(Locale::En, Platform::Linux, path);
    assert!(
        linux.ends_with(" · Ctrl+, opens the settings editor"),
        "{linux}"
    );
    for locale in [Locale::En, Locale::ZhTw, Locale::ZhCn, Locale::Ja] {
        for platform in [Platform::Linux, Platform::MacOS] {
            let text = starter_text(locale, platform, path);
            assert!(text.contains(path), "{text}");
            let width: u32 = text.chars().map(|ch| u32::from(codepoint_width(ch))).sum();
            assert!(width <= 80, "{width} columns: {text}");
        }
    }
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
