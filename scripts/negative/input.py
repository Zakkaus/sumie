"""The negative controls for key encoding, page scrolling, search repeats, focusing clicks and query replies."""
import re
import sys

from negative.probe import probe, replace_once

BUILD = "crates/sumie-vt/build.rs"
LEVEL = re.compile(r"const GHOSTTY_PATCH_LEVEL: u32 = (\d+);")


def without_key_patch(call, offset):
    """Skip one Ghostty key patch on a patch level of its own, so no patched extraction is reused."""
    def change(source):
        level = LEVEL.search(source)
        if level is None:
            raise RuntimeError("expected GHOSTTY_PATCH_LEVEL in build.rs")
        source = replace_once(f"    keys_patch::{call}(&source);\n", "")(source)
        probe_level = int(level.group(1)) * 1000 + offset
        return source.replace(level.group(0), f"const GHOSTTY_PATCH_LEVEL: u32 = {probe_level};", 1)
    return change


def shortcut_controls():
    probe("physical arrows override Linux layout shortcuts", "test", "crates/sumie-core/src/shortcuts.rs",
          replace_once("letter.or_else(|| directional_shortcut(physical, false))",
                       "directional_shortcut(physical, false).or(letter)"),
          "test shortcuts::tests::linux_layout_shortcut_wins_on_a_remapped_arrow ... FAILED")
    if not sys.platform.startswith("linux"):
        return
    probe("single-pane focus chord reaches the PTY", "test", "crates/sumie-core/src/shortcuts.rs",
          replace_once("if !has_splits => Shortcut::Consume,", "if !has_splits => return Ok(None),"),
          "test tests::keyboard::single_pane_focus_chord_never_reaches_the_pty ... FAILED")
    probe("single-pane Ctrl+Alt+Arrow is swallowed", "test", "crates/sumie-core/src/shortcuts.rs",
          replace_once("        (true, true, true) if has_splits => directional_shortcut(physical, true),\n",
                       "        (true, true, true) if has_splits => directional_shortcut(physical, true),\n"
                       "        (true, true, false) if !has_splits => directional_shortcut(physical, false),\n"),
          "test tests::keyboard::single_pane_focus_chord_never_reaches_the_pty ... FAILED")
    probe("a default focus chord overrides the search caret", "test", "crates/sumie-core/src/shortcuts/bindings.rs",
          replace_once("        if searching\n", "        if searching && false\n"),
          "test tests::keyboard::default_focus_chord_moves_the_search_caret ... FAILED")


def kitty_controls():
    probe("VT ignores the Kitty thumbnail row cap", "test", "crates/sumie-vt/src/graphics.rs",
          replace_once("sumie_set_thumbnail_rows(self.raw, rows)",
                       "sumie_set_thumbnail_rows(self.raw, rows.min(0))"),
          "test tests::kitty_thumbnails_size_and_advance_before_rendering ... FAILED")
    if sys.platform.startswith("linux"):
        probe("Kitty file transfer accepts hard links", "test", "crates/sumie-vt/src/image_file.zig",
              replace_once(" or stat.nlink != 1", ""), "Kitty hard-link query returned OK")
    if sys.platform == "darwin":
        probe("macOS Kitty shared memory adds a slash", "test", "crates/sumie-vt/src/image_file.zig",
              replace_once('printSentinel(buf, "{s}", .{path}, 0)', 'printSentinel(buf, "/{s}", .{base}, 0)'),
              "kitty_shared_memory_checks_range_pixels_and_unlink ... FAILED")
    probe("Kitty shared memory remains named", "test", "crates/sumie-vt/build/kitty.rs",
          replace_once("_ = std.c.shm_unlink(name);", ""),
          "kitty_shared_memory_checks_range_pixels_and_unlink ... FAILED")


def file_drop_controls():
    probe("a drop breaks out of POSIX quoting", "test", "src/input.rs",
          replace_once(r"out.extend_from_slice(&[b'\'', b'\\', byte, b'\'']);", "out.push(byte);"),
          "test input::tests::file_drop_quotes_posix_paths_without_replacing_bytes ... FAILED")
    probe("a drop leaves a backslash inside fish single quotes", "test", "src/input.rs",
          replace_once(r"if matches!(byte, b'\'' | b'\\') {", r"if byte == b'\'' {"),
          "test input::tests::file_drop_paths_round_trip_as_shell_arguments ... FAILED")
    probe("a drop can exceed the quoted size limit", "test", "src/input.rs",
          replace_once("base + 3 * escaped >", "base >"),
          "test input::tests::file_drop_discards_the_prefix_if_quoting_exceeds_the_limit ... FAILED")
    probe("a file drop reaches the PTY during search", "test", "src/app/pane_input.rs",
          replace_once("pane.search.is_some() || bytes.contains", "bytes.contains"),
          "test app::tabs::tests::confirm::file_drop_search_neither_pastes_nor_confirms ... FAILED")
    probe("a drop with Tab can trigger shell completion", "test", "src/app/pane_input.rs",
          replace_once(r"bytes.contains(&b'\t')", r"bytes.contains(&b'\0')"),
          "test app::tabs::tests::confirm::file_drop_with_tab_requires_bracketed_paste ... FAILED")
    if sys.platform.startswith("linux"):
        probe("a drop uses focus from before its event", "test", "src/app/window_events.rs",
              replace_once("window.read_file_drop(recipient);",
                           "window.read_file_drop(self.tabs.as_slice()[0].focused().text_recipient.unwrap_or(recipient));"),
              "test app::tabs::tests::confirm::file_drop_uses_focus_at_delivery_before_the_read_completes ... FAILED")
        probe("a drop accepts a remote file URI", "test", "src/app/directory.rs",
              replace_once("|| authority.eq_ignore_ascii_case(host)",
                           '|| (authority != b"user@localhost" && !host.is_empty())'),
              "test app::directory::tests::file_drop_uri_list_accepts_only_local_file_paths ... FAILED")
        probe("a drop ignores local file URIs without an authority", "test", "src/app/directory.rs",
              replace_once('else if location.starts_with(b"/") {', 'else if location.is_empty() {'),
              "test app::directory::tests::file_drop_uri_list_accepts_only_local_file_paths ... FAILED")
        probe("a drop ignores bracketed paste", "test", "src/pane.rs",
              replace_once("self.terminal.encode_paste_bytes(bytes)?", "bytes"),
              "test app::tabs::tests::confirm::file_drop_pastes_once_into_its_original_pane ... FAILED")
    elif sys.platform == "darwin":
        probe("consecutive dropped files arrive as separate pastes", "test", "src/macos/window.rs",
              replace_once("Some(Self::DroppedFiles(paths)) = batch.back_mut()",
                           "Some(Self::DroppedFiles(paths)) = None::<&mut Self>"),
              "test macos::window::native::tests::file_drop_batch_combines_consecutive_paths ... FAILED")


def input_controls():
    probe("legacy Shift+Enter sends CSI 27", "test", BUILD, without_key_patch("install_plain_enter", 1),
          "test tests::keys::modified_enter_is_cr_until_a_mode_asks_for_more ... FAILED")
    probe("legacy Ctrl+[ sends nothing", "test", BUILD, without_key_patch("install_control_bytes", 2),
          "test tests::keys::legacy_control_keys_send_their_c0_byte ... FAILED")
    probe("modifyOtherKeys 2 sends Ctrl+[ as ESC", "test", BUILD,
          without_key_patch("install_other_keys_without_text", 3),
          "test tests::keys::modify_other_keys_2_encodes_control_keys_without_text ... FAILED")
    probe("OSC 52 read goes unanswered", "test", "crates/sumie-vt/src/effects.rs",
          replace_once("        (\n            ffi::TERMINAL_OPT_CLIPBOARD_READ,\n"
                       "            deny_clipboard_read as *const c_void,\n        ),\n", ""),
          "test effects::tests::osc52_queues_only_bounded_standard_writes ... FAILED")
    probe("size and color-scheme queries go unanswered", "test", "crates/sumie-vt/src/lib.rs",
          replace_once("            check(reports::register(terminal.raw))?;\n", ""),
          "test tests::reports::size_and_color_scheme_queries_get_replies ... FAILED")
    probe("a search key held into Command repeats with it", "test", "src/input.rs",
          replace_once("\n                    && !self.shortcuts.command_repeat(modifiers, action) =>", " =>"),
          "test input::tests::a_search_key_held_into_command_repeats_only_without_it_on_macos ... FAILED")
    probe("a key over the input limit is dropped without the bell", "test", "src/input.rs",
          replace_once("PaneCommand::Key { .. } | PaneCommand::Text(_) => Effect::InputBell,",
                       "PaneCommand::Text(_) => Effect::InputBell,"),
          "test app::tabs::tests::rejected_key_and_ime_commit_ring_the_input_bell ... FAILED")
    probe("a refused paste only flashes", "test", "src/input.rs",
          replace_once("PaneCommand::Paste(_) | PaneCommand::PasteBytes(_) => Effect::PasteRejected,",
                       "PaneCommand::Paste(_) | PaneCommand::PasteBytes(_) => Effect::InputBell,"),
          "test app::tabs::tests::confirm::rejected_paste_shows_a_localized_banner_without_the_clipboard_payload"
          " ... FAILED")
    shortcut_controls()
    file_drop_controls()
    # These marker tests are cfg(target_os = "linux"), so a Mac never prints them.
    if sys.platform.startswith("linux"):
        probe("paste without a recipient panics", "test", "src/app/pane_input.rs",
              replace_once("window.read_clipboard(*pane.text_recipient.get_or_insert(routing.generation));",
                           'window.read_clipboard(pane.text_recipient.expect("focused text recipient"));'),
              "test app::tabs::tests::paste_shortcut_restores_a_missing_recipient ... FAILED")
        probe("close ignores a running foreground job", "test", "src/app/window_events.rs",
              replace_once("None => local.pty.has_foreground_job(),", "None => false,"),
              "test app::tabs::tests::confirm::window_close_uses_osc133_before_foreground_group ... FAILED")
        probe("Enter confirms a close", "test", "src/app/window_events.rs",
              replace_once(" || (enter && !paste)", " || (enter && paste)"),
              "test app::tabs::tests::confirm::window_close_uses_osc133_before_foreground_group ... FAILED")
        probe("unbracketed multiline paste skips confirmation", "test", "src/app/pane_input.rs",
              replace_once("text.contains(['\\n', '\\r'])", "text.contains('\\0')"),
              "test app::tabs::tests::confirm::multiline_paste_waits_unless_bracketed ... FAILED")
    probe("a timed-out frame publishes its scroll offset", "test", "src/app.rs",
          replace_once("if !matches!(frame, SurfaceFrame::Presented { .. }) {",
                       "if !matches!(frame, SurfaceFrame::Presented { .. } | SurfaceFrame::Timeout) {"),
          "test app::tabs::tests::scroll::pointer_hits_use_the_old_scroll_offset_until_presented ... FAILED")
    probe("an unzoomed but unpresented pane suppresses notifications", "test", "src/app/tabs.rs",
          replace_once("window_visible && self.pane_pointer.visible_panes.contains(&pane.id)",
                       "window_visible && index == active_index "
                       "&& (tab.layout.hidden.is_empty() || pane.id == focused)"),
          "test app::tabs::tests::zoomed_out_pane_can_notify_from_the_active_tab ... FAILED")
    probe("terminal preedit ignores mode 2027", "test", "src/view/paint.rs",
          replace_once("let (len, width) = if codepoints.is_empty() {",
                       "let (len, width) = if true {"),
          "test view::tests::preedit::terminal_preedit_fits_the_whole_emoji_in_grapheme_mode ... FAILED")
    probe("skip reverse video for the selected preedit clause", "test", "src/view/paint.rs",
          replace_once("let selected = run == 1 && cells > 0;", "let selected = false;"),
          "test view::tests::preedit::preedit_reverses_only_the_selected_clause ... FAILED")
    if sys.platform.startswith("linux"):
        probe("Wayland drops preedit cursor offsets", "test", "src/linux/events.rs",
              replace_once(".map(|(begin, end)| (begin as usize, end as usize))",
                           ".and(None::<(usize, usize)>)"),
              "test linux::events::tests::preedit_keeps_only_valid_utf8_cursor_offsets ... FAILED")
        probe("old Wayland IME recipients never expire without done", "test", "crates/sumie-wayland/src/ime.rs",
              replace_once("        if self.previous_recipients.len() == 4 {\n"
                           "            self.previous_recipients.pop_front();\n        }\n", ""),
              "test ime::tests::old_done_keeps_only_the_last_four_recipients ... FAILED")
        probe("Shift+PageUp leaves the history in place", "test", "src/input.rs",
              replace_once("return send_input(pane, routing, id, PaneCommand::ScrollPage { up });",
                           "return Ok(Effect::None);"),
              "test input::tests::shift_page_keys_scroll_the_primary_screen_and_reach_the_alternate_one"
              " ... FAILED")
        # The primary screen still scrolls, so only the alternate screen's rows can fail.
        probe("Shift+PageUp scrolls the alternate screen", "test", "crates/sumie-core/src/shortcuts.rs",
              replace_once("Some(Shortcut::ScrollPage { up }) if primary_screen()? =>",
                           "Some(Shortcut::ScrollPage { up }) if primary_screen().map(|_| true)? =>"),
              "Shift+PageUp on the alternate screen")
        probe("a focusing click reaches the pane", "test", "src/app/pane_input.rs",
              replace_once("        !(button == Button::Left && moved_focus)\n", "        true\n"),
              "test app::pane_input::tests::a_left_click_that_moves_focus_stays_out_of_the_pane ... FAILED")
