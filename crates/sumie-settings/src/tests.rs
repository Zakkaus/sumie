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
    screen::{Layout, Screen},
};

/// Held exclusively while a test spawns a child. A save's lock on its directory is shared with
/// a child forked before it closes and stays held until that child's exec, so a save beside a
/// spawn could find its own directory busy.
pub(crate) static SPAWN: RwLock<()> = RwLock::new(());

pub(crate) struct Scratch {
    dir: PathBuf,
    _spawns: RwLockReadGuard<'static, ()>,
}

impl Scratch {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn file(&self, name: &str, text: &str) -> PathBuf {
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
        model.finish_scheme();
    }
}

fn type_text(model: &mut Model, text: &str) {
    press(model, text.chars().map(Key::Char));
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
        "# Keep this\n[font]\nsize = 13.1 # points\nfamily = 'Fixed'\n"
    );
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
fn color_schemes_cycle_both_ways() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n");
    let mut model = model(&main);
    press(&mut model, [Key::Char('3')]);
    assert_scheme(&model, "Built-in");
    for (key, scheme) in [
        (Key::Right, "Dracula"),
        (Key::Right, "Solarized Light"),
        (Key::Right, "Built-in"),
        (Key::Left, "Solarized Light"),
        (Key::Left, "Dracula"),
        (Key::Left, "Built-in"),
        (Key::Left, "Solarized Light"),
        (Key::Char('r'), "Built-in"),
    ] {
        press(&mut model, [key]);
        assert_scheme(&model, scheme);
    }
    let colors = load(&main).unwrap().colors;
    assert_eq!(colors.background(), [0x0c; 3]);
    assert_eq!(colors.selection_background(), Some([0x44; 3]));
}

fn assert_scheme(model: &Model, name: &str) {
    let mut screen = Screen::default();
    let layout = Layout::new(model, 120, 8);
    screen.render(model, 120, 8, &layout);
    let row = screen.rows[1].split_once("Color scheme").unwrap().1;
    assert_eq!(row.trim_start().split("  ").next(), Some(name));
}

#[test]
fn color_schemes_write_colors_to_their_defining_files() {
    let dir = Scratch::new();
    let earlier_text = "[colors]\nforeground = '#000000'\n";
    let earlier = dir.file("earlier.toml", earlier_text);
    let later = dir.file("later.toml", "[colors]\nforeground = '#CCCCCC' # keep\n");
    let header = "language = 'en'\ninclude = ['earlier.toml', 'later.toml'] # order\n";
    let main = dir.file("sumie.toml", header);
    let mut editor = model(&main);
    press(&mut editor, [Key::Char('3'), Key::Right]);
    let colors = load(&main).unwrap().colors;
    assert_eq!(colors.foreground(), [0xf8, 0xf8, 0xf2]);
    assert_eq!(colors.background(), [0x28, 0x2a, 0x36]);
    assert_eq!(colors.cursor(), Some([0xf8, 0xf8, 0xf2]));
    assert_eq!(colors.selection_background(), Some([0x44, 0x47, 0x5a]));
    assert_eq!(colors.palette()[9], [0xff, 0x6e, 0x6e]);
    assert_eq!(fs::read_to_string(earlier).unwrap(), earlier_text);
    assert_eq!(
        fs::read_to_string(later).unwrap(),
        "[colors]\nforeground = \"#f8f8f2\" # keep\n"
    );
    let text = fs::read_to_string(&main).unwrap();
    assert!(text.starts_with(header));
    assert!(!text.contains("cursor") && text.contains("selection-foreground = \"#ffffff\""));

    let mut reopened = model(&main);
    press(&mut reopened, [Key::Char('3')]);
    assert_scheme(&reopened, "Dracula");
    press(&mut reopened, [Key::Right]);
    let colors = load(&main).unwrap().colors;
    assert_eq!(colors.background(), [0xfd, 0xf6, 0xe3]);
    assert_eq!(colors.cursor(), Some([0x58, 0x6e, 0x75]));
}

#[test]
fn color_schemes_do_not_partially_edit_a_file_on_refusal() {
    let dir = Scratch::new();
    let original = format!(
        "language = 'en'\n[colors]\npalette = [\n  '#000000', # keep this entry\n{}\n]\n",
        "  '#000000',\n".repeat(15).trim_end()
    );
    let main = dir.file("sumie.toml", &original);
    let mut model = model(&main);
    press(&mut model, [Key::Char('3')]);
    assert_scheme(&model, "Custom");
    press(&mut model, [Key::Left]);
    assert!(model.notice().is_some());
    assert_eq!(fs::read_to_string(&main).unwrap(), original);
}

#[test]
fn scheme_reports_a_change_to_an_unwritten_color() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n");
    let mut editor = model(&main);
    fs::write(&main, "language = 'en'\n[colors]\ncursor = '#00ff00'\n").unwrap();
    press(&mut editor, [Key::Char('3'), Key::Right]);
    let colors = load(&main).unwrap().colors;
    assert_eq!(colors.background(), [0x28, 0x2a, 0x36]);
    assert_eq!(colors.cursor(), Some([0, 255, 0]));
    assert_scheme(&editor, "Custom");
    assert_eq!(
        editor.notice().as_deref(),
        Some("The setting changed on disk. Review it and try again.")
    );
}

#[test]
fn scheme_names_the_file_that_refused_a_partial_save() {
    let dir = Scratch::new();
    let include = dir.file("theme.toml", "[colors]\nforeground = '#ffffff'\n");
    let original = format!(
        "language = 'en'\ninclude = ['theme.toml']\n[colors]\npalette = [\n  '#000000', # keep\n{}]\n",
        "  '#000000',\n".repeat(15)
    );
    let main = dir.file("sumie.toml", &original);
    let mut editor = model(&main);
    press(&mut editor, [Key::Char('3'), Key::Left]);
    let colors = load(&include).unwrap().colors;
    assert_eq!(colors.foreground(), [0x65, 0x7b, 0x83]);
    assert_eq!(fs::read_to_string(&main).unwrap(), original);
    assert_eq!(
        editor.notice().as_deref(),
        Some("Some colors saved. Check sumie.toml.")
    );
}

#[test]
fn scheme_reset_restores_cursor_inheritance_unless_shadowed() {
    let dir = Scratch::new();
    dir.file("theme.toml", "[colors]\ncursor = '#00ff00'\n");
    for (config, cursor) in [
        ("language = 'en'\n", [0x12, 0x34, 0x56]),
        (
            "language = 'en'\ninclude = ['theme.toml']\n[colors]\ncursor = '#ffffff'\n",
            [0xcc; 3],
        ),
    ] {
        let main = dir.file("sumie.toml", config);
        let mut editor = model(&main);
        press(&mut editor, [Key::Char('3'), Key::Left, Key::Char('r')]);
        assert_scheme(&editor, "Built-in");
        press(&mut editor, [Key::Down, Key::Down, Key::Enter]);
        assert_eq!(selected(&editor), "colors.foreground");
        press(&mut editor, [Key::Backspace; 7]);
        type_text(&mut editor, "#123456");
        press(&mut editor, [Key::Enter]);
        let colors = load(&main).unwrap().colors;
        assert_eq!(colors.foreground(), [0x12, 0x34, 0x56]);
        assert_eq!(colors.cursor(), Some(cursor));
    }
}

#[test]
fn browse_and_search_handle_pages_and_committed_utf8() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'zh-TW'\n");
    let mut model = model(&main);
    press(&mut model, [Key::Tab, Key::PageDown]);
    assert_eq!(selected(&model), "font.weight");
    press(
        &mut model,
        [
            Key::PageUp,
            Key::Char('j'),
            Key::Char('k'),
            Key::Char('6'),
            Key::Char('7'),
        ],
    );
    assert_eq!(selected(&model), "font.family");
    let mut decoder = Decoder::default();
    for chunk in [
        b"/\xe6".as_slice(),
        b"\xb8\xb8\xe6\xa8",
        b"\x99\xe9\x96\x83\xe7\x88\x8d",
        b"\r",
    ] {
        press(
            &mut model,
            chunk.iter().filter_map(|&byte| decoder.push(byte)),
        );
    }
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
        [
            Key::Char('2'),
            Key::Down,
            Key::Enter,
            Key::Backspace,
            Key::Backspace,
        ],
    );
    type_text(&mut model, "-1");
    press(&mut model, [Key::Enter]);
    assert!(matches!(model.mode, Mode::Edit(_)));
    assert_eq!(model.notice().as_deref(), Some("Expected: Number · > 0"));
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
    press(
        &mut editor,
        b"\x1b[120;7:3u\x1b[120;7:2u"
            .iter()
            .filter_map(|&byte| decoder.push(byte)),
    );
    assert_eq!(fs::read_to_string(&included).unwrap(), initial);
    #[cfg(target_os = "linux")]
    {
        press(
            &mut editor,
            b"\x1b[107;9u".iter().filter_map(|&byte| decoder.push(byte)),
        );
        assert_eq!(fs::read_to_string(&included).unwrap(), initial);
        assert!(matches!(editor.mode, Mode::Record));
    }
    press(
        &mut editor,
        b"\x1b[120;7u".iter().filter_map(|&byte| decoder.push(byte)),
    );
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
    press(
        &mut editor,
        b"\x1b[1;3P".iter().filter_map(|&byte| decoder.push(byte)),
    );
    let modifier = if cfg!(target_os = "macos") {
        "Option"
    } else {
        "Alt"
    };
    assert_eq!(
        editor.notice().unwrap(),
        format!("Paste already uses {modifier}+F1.")
    );
    let mut screen = Screen::default();
    let layout = Layout::new(&editor, 42, 8);
    screen.render(&editor, 42, 8, &layout);
    assert!(
        screen
            .rows
            .iter()
            .any(|row| row == &format!("Paste already uses {modifier}+F1."))
    );
    assert_eq!(fs::read_to_string(&main).unwrap(), initial);
    press(
        &mut editor,
        b"\x1b[27u".iter().filter_map(|&byte| decoder.push(byte)),
    );
    assert!(matches!(editor.mode, Mode::Browse));
    assert!(editor.notice().is_none());
}

#[test]
fn mouse_clicks_select_then_edit() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n[font]\nsize = 15.0\n");
    let mut editor = model(&main);
    let mut decoder = Decoder::default();
    let mut mouse = |editor: &mut Model, report: &[u8]| {
        for key in report.iter().filter_map(|&byte| decoder.push(byte)) {
            assert!(Layout::new(editor, 40, 8).mouse(editor, 40, key));
        }
    };
    mouse(&mut editor, b"\x1b[<0;10;1M");
    mouse(&mut editor, b"\x1b[<0;1;7M"); // Help, not the list.
    assert_eq!(selected(&editor), "font.family");
    mouse(&mut editor, b"\x1b[<0;1;3M\x1b[<0;1;3m");
    assert_eq!(selected(&editor), "font.size");
    assert!(matches!(editor.mode, Mode::Browse));
    mouse(&mut editor, b"\x1b[<0;1;3M");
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
    assert_font_size(&path, 15.1);
}

#[test]
fn two_rows_show_the_selected_setting() {
    let dir = Scratch::new();
    let main = dir.file("sumie.toml", "language = 'en'\n[font]\nsize = 16.0\n");
    let mut model = model(&main);
    press(&mut model, [Key::Char('2'), Key::Down]);
    let mut screen = Screen::default();
    for width in [40, 100] {
        let layout = Layout::new(&model, width, 2);
        screen.render(&model, width, 2, &layout);
        let selected = &screen.rows[1];
        assert!(
            selected.starts_with(">* Size ") && selected.contains(" 16"),
            "{selected:?}"
        );
    }

    press(&mut model, [Key::Enter, Key::Backspace, Key::Char('7')]);
    let layout = Layout::new(&model, 40, 2);
    screen.render(&model, 40, 2, &layout);
    assert!(screen.rows[1].starts_with(">* Size "), "{:?}", screen.rows);
    assert_eq!(screen.rows[0], "Size: 17");
    press(&mut model, [Key::Enter]);
    assert_font_size(&main, 17.0);
}

#[test]
fn render_wide_in_en_and_narrow_in_zh_tw() {
    use unicode_width::UnicodeWidthStr as _;

    let dir = Scratch::new();
    for (language, width, expected) in [("en", 100, EN_WIDE), ("zh-TW", 40, ZH_NARROW)] {
        let main = dir.file(
            "sumie.toml",
            &format!("language = '{language}'\n[font]\nfamily = '甲乙丙丁戊己庚辛壬癸'\n"),
        );
        let mut model = model(&main);
        press(&mut model, [Key::Char('2')]);
        let mut screen = Screen::default();
        let layout = Layout::new(&model, width, 8);
        screen.render(&model, width, 8, &layout);
        assert!(screen.rows.iter().all(|row| row.width() <= width));
        assert_eq!(
            screen.rows.join("\n"),
            expected,
            "{language} at {width} columns"
        );
    }
}

const EN_WIDE: &str = concat!(
    "1 Appearance        2 [Font]            3 Colors            4 Behavior          5 Shortcuts\n",
    ">* Family                   甲乙丙丁戊己庚辛壬癸   Choose a different installed font family for the…\n",
    "   Size                     15                     Default: monospace\n",
    "   Weight                   Automatic              Allowed: Text\n",
    "   Hinting                  Light\n\n\n",
    "↑↓ Select  ←→ Change  Enter Edit  / Search  r Reset  Esc Quit",
);
const ZH_NARROW: &str = concat!(
    "1 外觀  2 [字…  3 配色  4 行為  5 快捷鍵\n",
    ">* 字型家族             甲乙丙丁戊己庚…\n",
    "   字級                 15\n",
    "   字重                 自動\n",
    "選擇已安裝的字型家族，用於終端機文字。…\n",
    "預設值: monospace\n",
    "可用值: 文字\n",
    "↑↓ 選取  ←→ 修改  Enter 編輯  / 搜尋  r…",
);
