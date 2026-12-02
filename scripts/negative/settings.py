"""The settings app saves each change at once, restores the terminal and opens from its chord."""
import sys

from negative.probe import probe, replace_once


def settings_controls():
    probe("focused option loses its highlight", "settings-test", "crates/sumie-settings/src/ui.rs",
          replace_once("set_style(area, t.focus)", "set_style(area, t.base)"),
          "test tests::options_frame ... FAILED")
    probe("English text changes without translation review", "locale-test", "crates/sumie-locale/locales/en.toml",
          replace_once('"No override to reset."', '"Already reset."'),
          "test tests::translations_match_source_keys_and_placeholders ... FAILED")
    probe("settings change not written back", "settings-test", "crates/sumie-settings/src/model.rs",
          replace_once("save(&self.main, source, &option.info.path, Some(value))",
                       "Ok(source.clone())"),
          "test tests::changes_write_immediately_to_the_defining_file ... FAILED")
    probe("settings skips termios restore", "settings-test", "crates/sumie-settings/src/terminal.rs",
          replace_once("let _ = tcsetattr(io::stdin(), OptionalActions::Now, &original);",
                       "let _ = original;"),
          "test terminal::tests::restores_after_signal ... FAILED")
    probe("recorded shortcut is not saved", "settings-test", "crates/sumie-settings/src/model.rs",
          replace_once("} else if self.write(index, &Value::String(chord.to_string())) {",
                       "} else {"),
          "test tests::shortcut_recording_writes_to_the_defining_file ... FAILED")
    probe("shortcut conflict misses the other action", "settings-test",
          "crates/sumie-core/src/shortcuts/bindings.rs",
          replace_once("binding.action != target.action", "binding.action == target.action"),
          "test tests::shortcut_conflict_names_the_other_action_and_can_be_cancelled ... FAILED")
    probe("settings mouse edits on the first click", "settings-test", "crates/sumie-settings/src/model.rs",
          replace_once("if second {", "if !second {"),
          "test tests::mouse_clicks_select_then_edit ... FAILED")
    probe("settings ignores the Vim key switch", "settings-test", "crates/sumie-settings/src/model.rs",
          replace_once("Key::Char('j') if self.vim_keys", "Key::Char('j')"),
          "test tests::disabling_vim_keys_leaves_arrow_keys_active ... FAILED")
    probe("settings chord is not dispatched", "settings-app-test", "src/input.rs",
          replace_once("Some(Shortcut::Settings) => return Ok(Effect::Settings),",
                       "Some(Shortcut::Settings) => return Ok(Effect::None),"),
          "test input::tests::settings_chord_opens_a_tab_unless_it_is_being_recorded ... FAILED")
    probe("starter file leaves the defaults set", "test", "crates/sumie-config/src/settings.rs",
          replace_once('example(&format!("{SCHEMA_HEADER}{STARTER_INTRO}"), "# ")',
                       'example(&format!("{SCHEMA_HEADER}{STARTER_INTRO}"), "")'),
          "test settings::tests::the_starter_comments_out_each_default_line_for_line ... FAILED")
    probe("starter file replaces an existing file", "test", "crates/sumie-config/src/write.rs",
          lambda source: replace_once("    if fs::symlink_metadata(path).is_ok() {\n        return Ok(false);\n    }\n",
                                      "")(replace_once("fs::hard_link(&staged, path)", "fs::rename(&staged, path)")(source)),
          "test tests::a_starter_file_is_written_once_and_never_replaces_a_file ... FAILED")
    probe("first top-level key lands above the schema line", "test", "crates/sumie-config/src/edit.rs",
          replace_once("                keep_leading_comments(document.as_table_mut(), name);\n", ""),
          "test tests::a_starter_file_keeps_its_header_first_when_edited ... FAILED")
    probe("opaque title bar keeps the system material", "test", "src/app/window_events.rs",
          replace_once("(None, TitlebarColor::Background) => Some(u8::MAX),",
                       "(None, TitlebarColor::Background) => None,"),
          "test app::window_events::tests::a_translucent_window_takes_the_terminal_background_at_the_opacity"
          " ... FAILED")
    if sys.platform.startswith("linux"):
        probe("settings tab starts the wrong command", "settings-app-test", "src/pane.rs",
              replace_once('let args = ["config".into()];', 'let args = ["schema".into()];'),
              "test tests::settings_child_receives_config_argument ... FAILED")
