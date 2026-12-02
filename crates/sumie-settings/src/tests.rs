use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        PoisonError, RwLock, RwLockReadGuard,
        atomic::{AtomicUsize, Ordering},
    },
};

use sumie_config::{CursorStyle, load};

use crate::{
    input::{Decoder, Key},
    model::{Mode, Model},
    ui::View,
};
use ratatui_core::{backend::TestBackend, terminal::Terminal};

/// Held exclusively while a test spawns a child. A save's lock on its directory is shared with
/// a child forked before it closes and stays held until that child's exec, so a save beside a
/// spawn could find its own directory busy.
pub(crate) static SPAWN: RwLock<()> = RwLock::new(());

struct Scratch {
    dir: PathBuf,
    _spawns: RwLockReadGuard<'static, ()>,
}

impl Scratch {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sumie-settings-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self {
            dir,
            _spawns: SPAWN.read().unwrap_or_else(PoisonError::into_inner),
        }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn press(model: &mut Model, keys: impl IntoIterator<Item = Key>) {
    for key in keys {
        assert!(model.key(key, 2));
    }
}

fn type_text(model: &mut Model, text: &str) {
    press(model, text.chars().map(Key::Char));
}
fn feed(model: &mut Model, decoder: &mut Decoder, bytes: &[u8]) {
    press(model, bytes.iter().filter_map(|&b| decoder.push(b)));
}

fn selected(model: &Model) -> &str {
    &model.options[model.current().unwrap()].info.path
}

fn model(main: &Path) -> Model {
    Model::new(main.to_owned())
}

#[test]
fn changes_write_immediately_to_the_defining_file() {
    let dir = Scratch::new();
    let earlier = dir.file("earlier.toml", "[font]\nsize = 12.0\n");
    let later = dir.file(
        "later.toml",
        "# Keep this\n[font]\nsize = 13.0 # points\nfamily = 'Fixed'\n",
    );
    let main = dir.file(
        "sumie.toml",
        "include = ['earlier.toml', 'later.toml'] # order\n",
    );
    let mut model = model(&main);
    press(&mut model, [Key::Char('2'), Key::Down, Key::Right]);
    assert_eq!(
        fs::read_to_string(&later).unwrap(),
        "# Keep this\n[font]\nsize = 13.5 # points\nfamily = 'Fixed'\n"
    );
    assert!(model.notice().unwrap().contains(later.to_str().unwrap()));
    assert_eq!(
        fs::read_to_string(&earlier).unwrap(),
        "[font]\nsize = 12.0\n"
    );
    press(&mut model, [Key::Char('r'), Key::End, Key::Right]);
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "include = ['earlier.toml', 'later.toml'] # order\n\n[font]\nhinting = \"normal\"\n"
    );
    assert_eq!(
        fs::read_to_string(&later).unwrap(),
        "# Keep this\n[font]\nfamily = 'Fixed'\n"
    );
    assert_font_size(&main, 12.0);
    assert_eq!(
        fs::read_to_string(&earlier).unwrap(),
        "[font]\nsize = 12.0\n"
    );
    press(&mut model, [Key::Up, Key::Up, Key::Char('r')]);
    assert_font_size(&main, 15.0);
    assert_eq!(fs::read_to_string(&earlier).unwrap(), "[font]\n");
    assert!(!model.key(Key::Char('q'), 2));
}

#[test]
fn browse_and_search_handle_pages_and_committed_utf8() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'zh-TW'\n");
    let mut model = model(&main);
    press(&mut model, [Key::Tab, Key::PageDown]);
    assert_eq!(selected(&model), "font.weight");
    press(&mut model, [Key::PageUp, Key::Char('j'), Key::Char('k')]);
    assert_eq!(selected(&model), "font.family");
    feed(
        &mut model,
        &mut Decoder::default(),
        "/游標閃爍\r".as_bytes(),
    );
    assert_eq!(selected(&model), "cursor.blink");
    press(&mut model, [Key::Char('h')]);
    assert!(!load(&main).unwrap().cursor.blink());
    press(&mut model, [Key::Char('k'), Key::Left]);
    assert_eq!(load(&main).unwrap().cursor.style(), CursorStyle::Underline);
    assert!(!model.key(Key::Esc, 2));
}

#[test]
fn typed_values_are_validated_and_foreign_saves_are_not_overwritten() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n[font]\nsize = 16.0\n");
    let mut model = model(&main);
    press(
        &mut model,
        [Key::Char('2'), Key::Down, Key::Enter, Key::Control(21)],
    );
    type_text(&mut model, "-1");
    press(&mut model, [Key::Enter]);
    assert!(matches!(model.mode, Mode::Edit(_)));
    assert_eq!(
        model.notice().as_deref(),
        Some("Expected: Number · > 0, ≤ 200")
    );
    assert_font_size(&main, 16.0);
    fs::write(&main, "language = 'en'\n[font]\nsize = 18.0\n").unwrap();
    press(&mut model, [Key::Backspace, Key::Backspace]);
    type_text(&mut model, "20.5");
    press(&mut model, [Key::Enter]);
    assert_eq!(
        model.notice().as_deref(),
        Some("The setting changed on disk. Review it and try again.")
    );
    assert_font_size(&main, 18.0);
    press(&mut model, [Key::Enter, Key::Backspace, Key::Backspace]);
    type_text(&mut model, "20.5");
    press(&mut model, [Key::Enter]);
    assert_font_size(&main, 20.5);
    press(&mut model, [Key::Up, Key::Enter, Key::Home]);
    type_text(&mut model, "新字型 ");
    press(&mut model, [Key::Enter]);
    assert_eq!(load(&main).unwrap().font.family(), "新字型 monospace");
}

fn assert_font_size(main: &Path, points: f32) {
    let expected_px = points * sumie_config::POINT_TO_PX;
    assert_eq!(
        load(main).unwrap().font.logical_px().to_bits(),
        expected_px.to_bits()
    );
}

#[test]
fn reset_leaves_lower_priority_overrides_untouched() {
    let dir = Scratch::new();
    let included = dir.file("fonts.toml", "[font]\nweight = 500\nfamily = 'Fixed'\n");
    let main = dir.file(
        "sumie.toml",
        "include = ['fonts.toml']\n[font]\nweight = 600\n",
    );
    let mut model = model(&main);
    press(&mut model, [Key::Char('2'), Key::PageDown, Key::Char('r')]);
    assert_eq!(load(&main).unwrap().font.weight(), Some(500));
    assert_eq!(
        fs::read_to_string(included).unwrap(),
        "[font]\nweight = 500\nfamily = 'Fixed'\n"
    );
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "include = ['fonts.toml']\n[font]\n"
    );
}

#[test]
fn key_sequences_do_not_turn_into_text_or_accidental_quits() {
    let mut decoder = Decoder::default();
    let keys: Vec<_> = b"\x1b[6~\x1b[5~\x1bOB\x1b[A\x1b[C\x1bOD\t\x1bq\x1b"
        .iter()
        .filter_map(|&byte| decoder.push(byte))
        .collect();
    assert_eq!(
        keys,
        [
            Key::PageDown,
            Key::PageUp,
            Key::Down,
            Key::Up,
            Key::Right,
            Key::Left,
            Key::Tab
        ]
    );
    assert_eq!(decoder.escape_timeout(), Some(Key::Esc));
    assert_eq!(decoder.push(3), Some(Key::Interrupt));
}

#[test]
fn invalid_number_reports_localized_inclusive_range() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'zh-TW'\n");
    let mut model = model(&main);
    press(&mut model, [Key::Char('2'), Key::PageDown, Key::Enter]);
    type_text(&mut model, "99");
    press(&mut model, [Key::Enter]);
    assert_eq!(model.notice().as_deref(), Some("請輸入：整數 · 100–900"));
    assert_eq!(load(&main).unwrap().font.weight(), None);
}

#[test]
fn shortcut_recording_writes_to_the_defining_file() {
    let dir = Scratch::new();
    let initial = "[keybinds]\ncopy = 'Alt+F1' # keep\n";
    let included = dir.file("shortcuts.toml", initial);
    let main = dir.file(
        "sumie.toml",
        "language = 'en'\ninclude = ['shortcuts.toml']\n",
    );
    let mut editor = model(&main);
    let mut decoder = Decoder::default();
    press(&mut editor, [Key::Char('5'), Key::Enter]);
    assert_eq!(selected(&editor), "keybinds.copy");
    decoder.recording = true;
    feed(&mut editor, &mut decoder, b"\x1b[120;7:3u\x1b[120;7:2u");
    assert_eq!(fs::read_to_string(&included).unwrap(), initial);
    #[cfg(target_os = "linux")]
    {
        feed(&mut editor, &mut decoder, b"\x1b[107;9u");
        assert_eq!(fs::read_to_string(&included).unwrap(), initial);
        assert!(matches!(editor.mode, Mode::Record));
    }
    feed(&mut editor, &mut decoder, b"\x1b[120;7u");
    let config = load(&main).unwrap();
    assert_eq!(
        config.keybinds.overrides().collect::<Vec<_>>(),
        [(
            sumie_core::Chord::parse("Ctrl+Alt+X").unwrap(),
            sumie_core::Shortcut::Copy,
        )]
    );
    assert_eq!(
        fs::read_to_string(included).unwrap(),
        "[keybinds]\ncopy = \"Ctrl+Alt+X\" # keep\n"
    );
    assert!(matches!(editor.mode, Mode::Browse));
}

#[test]
fn shortcut_conflict_names_the_other_action_and_can_be_cancelled() {
    let dir = Scratch::new();
    let initial = "language = 'en'\n[keybinds]\npaste = 'Alt+F1'\n";
    let main = dir.file("sumie.toml", initial);
    let mut editor = model(&main);
    press(&mut editor, [Key::Char('5'), Key::Enter]);
    let mut decoder = Decoder::default();
    decoder.recording = true;
    feed(&mut editor, &mut decoder, b"\x1b[1;3P");
    let chord = if cfg!(target_os = "macos") {
        "⌥F1"
    } else {
        "Alt+F1"
    };
    assert_eq!(
        editor.notice().unwrap(),
        format!("Paste already uses {chord}.")
    );
    assert_eq!(fs::read_to_string(&main).unwrap(), initial);
    feed(&mut editor, &mut decoder, b"\x1b[27u");
    assert!(matches!(editor.mode, Mode::Browse));
    assert!(editor.notice().is_none());
}

#[test]
fn mouse_clicks_select_then_edit() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n[font]\nsize = 15.0\n");
    let mut editor = model(&main);
    let mut view = View::default();
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    let mut click = |editor: &mut Model, x, y| {
        term.draw(|f| view.draw(editor, f)).unwrap();
        assert!(view.key(editor, Key::Click { column: x, row: y }));
    };
    click(&mut editor, 33, 4);
    click(&mut editor, 60, 9);
    assert_eq!(selected(&editor), "font.family");
    click(&mut editor, 15, 8);
    assert_eq!(selected(&editor), "font.size");
    assert!(matches!(editor.mode, Mode::Browse));
    click(&mut editor, 15, 9);
    press(&mut editor, [Key::Backspace, Key::Char('6'), Key::Enter]);
    assert_font_size(&main, 16.0);
}

#[test]
fn disabling_vim_keys_leaves_arrow_keys_active() {
    let dir = Scratch::new();
    let path = dir.file("sumie.toml", "settings-vim-keys = false\n");
    let mut editor = model(&path);
    press(&mut editor, [Key::Char('2'), Key::Char('j')]);
    assert_eq!(selected(&editor), "font.family");
    press(&mut editor, [Key::Down, Key::Char('l')]);
    assert_font_size(&path, 15.0);
    press(&mut editor, [Key::Right]);
    assert_font_size(&path, 15.5);
}

#[test]
fn options_frame() {
    let dir = Scratch::new();
    for (lang, tab, value) in [("en", "[Appearance]", "Block"), ("zh-TW", "[外觀]", "方塊")] {
        let editor = model(&dir.file("sumie.toml", &format!("language='{lang}'")));
        for (w, h) in [(100, 30), (80, 24)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            let frame = term.draw(|f| View::default().draw(&editor, f)).unwrap();
            let buf = frame.buffer;
            let row = |y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>();
            let top = (0..h).find(|&y| row(y).contains('╭')).unwrap();
            assert!(row(top).replace(' ', "").contains(tab));
            assert!(row(top).contains('╮'));
            let y = top + 3;
            let x = (0..w).find(|&x| buf[(x, y)].symbol() == "←").unwrap();
            assert_ne!(buf[(x, y)].bg, buf[(x, y + 2)].bg, "focus background");
            assert!(row(y).replace(' ', "").contains(&format!("←{value}→")));
            assert!(row(top + 2).contains('│'));
            assert!((top + 2..h).any(|y| row(y).contains("cursor.style")));
            assert!((top..h).any(|y| {
                let r = row(y);
                r.contains('╰') && r.contains("1/1") && r.contains('╯')
            }));
        }
    }
}

#[test]
fn footer_hints_never_touch_the_page_title() {
    let dir = Scratch::new();
    let editor = model(&dir.file("sumie.toml", "language='en'"));
    // The panel is 80 wide, where the English hints once fitted with no cell to spare.
    let (w, h) = (82, 24);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let frame = term.draw(|f| View::default().draw(&editor, f)).unwrap();
    let buf = frame.buffer;
    let bottom = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .find(|row| row.contains('╰'))
        .unwrap();
    let after = bottom.split("1/1 ↓").nth(1).unwrap();
    assert!(
        !after.contains("Select") || after.starts_with('─'),
        "{bottom}"
    );
}

#[test]
fn english_footer_hints_fit_the_80_column_panel() {
    let dir = Scratch::new();
    let editor = model(&dir.file("sumie.toml", "language='en'"));
    let (w, h) = (80, 24);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let frame = term.draw(|f| View::default().draw(&editor, f)).unwrap();
    let buf = frame.buffer;
    let bottom = (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .find(|row| row.contains('╰'))
        .unwrap();
    assert!(bottom.contains("Esc Quit"), "{bottom}");
}

#[test]
fn changed_marker_survives_a_title_wider_than_the_column() {
    let dir = Scratch::new();
    let mut editor = model(&dir.file("sumie.toml", "language='en'"));
    press(&mut editor, [Key::Right, Key::Char('/')]);
    type_text(&mut editor, "cursor.style");
    let mut term = Terminal::new(TestBackend::new(24, 16)).unwrap();
    let buf = term
        .draw(|f| View::default().draw(&editor, f))
        .unwrap()
        .buffer;
    let marked = (0..16).any(|y| (0..24).any(|x| buf[(x, y)].symbol() == "●"));
    assert!(marked, "{buf:?}");
}
