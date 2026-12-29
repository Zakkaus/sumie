"""The negative controls that need macOS: the window gates and the macos-ci build."""
import os
import subprocess
import sys
from unittest.mock import patch

from negative.probe import ROOT, append, probe, replace_once

# A default-mode-only performSelector wake. objc2 marks performSelector unsafe, so the
# probe also lifts sumie-macos's unsafe forbid; only this temporary build sees either.
DEFAULT_MODE_WAKE = """    let send = move || {
        let _ = proxy.send_event(event.clone());
    };
    let _ = DEFAULT_MODE_WAKE.set(std::sync::Mutex::new(Box::new(send)));
    || {
        let target: objc2::rc::Retained<DefaultModeWake> =
            unsafe { objc2::msg_send![<DefaultModeWake as objc2::ClassType>::class(), new] };
        let modes = objc2_foundation::NSArray::from_slice(&[objc2_foundation::ns_string!(
            "kCFRunLoopDefaultMode"
        )]);
        let () = unsafe {
            objc2::msg_send![&*target, performSelectorOnMainThread: objc2::sel!(wake),
                withObject: None::<&objc2::runtime::AnyObject>, waitUntilDone: false,
                modes: &*modes]
        };
    }
}

static DEFAULT_MODE_WAKE: std::sync::OnceLock<std::sync::Mutex<Box<dyn Fn() + Send>>> =
    std::sync::OnceLock::new();

objc2::define_class!(
    #[unsafe(super(objc2::runtime::NSObject))]
    #[thread_kind = objc2::AnyThread]
    #[name = "SumieDefaultModeWake"]
    struct DefaultModeWake;

    impl DefaultModeWake {
        #[unsafe(method(wake))]
        fn wake(&self) {
            (DEFAULT_MODE_WAKE.get().unwrap().lock().unwrap())();
        }
    }
);
"""


def macos_quit_controls():
    evidence = os.environ.get("SUMIE_SPIKE_EVIDENCE")
    if not evidence:
        print("macos-quit: set SUMIE_SPIKE_EVIDENCE to an evidence directory", file=sys.stderr)
        return 2
    for case in ("synchronous", "nested-queued", "system-cancel"):
        status = subprocess.call(["bash", ROOT / "scripts/macos-spike/quit.sh", evidence, case])
        if status:
            return 1 if status == 1 else 2
    return 0


def ime_controls():
    """Without a Pinyin input source macos-ime exits 2, so these report "could not run"."""
    ime = "crates/sumie-macos/src/ime.rs"
    late = "ime: late: queued commit reaches the original pane: recorded nothing instead of e68a8a"
    probe("commit keeps its owner", "macos-ime", ime,
          replace_once("                if let Some((_, recipient, _)) = self.owner.take() {\n"
                       "                    out.push(Input::Commit",
                       "                if let Some((_, recipient, _)) = self.owner.clone() {\n"
                       "                    out.push(Input::Commit"),
          "ime: late: pane 2's composition: the overlay shows 0 - - instead of 3 3 3")
    probe("commit without marked text dropped", "macos-ime", ime,
          replace_once("} else if std::mem::take(&mut self.cancelled) {", "} else if true {"),
          "ime: commit: once, then a commit without a composition: recorded e68a8a instead of")
    probe("late commit of a cancelled composition delivered", "test", ime,
          replace_once("        self.cancelled = true;\n", ""),
          "test ime::tests::cancelling_clears_the_overlay_once_and_drops_the_late_commit ... FAILED")
    probe("late commit delivered to the new pane", "macos-ime", ime,
          replace_once("if let Some((_, recipient, _)) = self.owner.take() {\n"
                       "                    out.push(Input::Commit { text, recipient });",
                       "if self.owner.take().is_some() {\n"
                       "                    out.push(Input::Commit { text, recipient: self.recipient });"),
          late)
    probe("late preedit binds the new pane", "macos-ime", ime,
          replace_once("        self.generation = generation;\n        self.owner\n",
                       "        self.generation = generation;\n        self.owner = None;\n        self.owner\n"),
          late)
    probe("the native cancel's Disabled leaves the old composition running", "macos-ime", ime,
          replace_once("            Ime::Disabled => out.extend(self.cancel()),\n", "            Ime::Disabled => (),\n"),
          "ime: late: search's composition after the cancel: the overlay shows 0 - - instead of 3 3 3")
    probe("preedit after Cmd+F converted before the chord", "macos-ime", "src/macos/window.rs",
          replace_once("        self.enqueue(Queued::Ime(ime, Platform::input_source()));\n",
                       "        let mut events = Vec::new();\n"
                       "        self.convert(Queued::Ime(ime, Platform::input_source()), &mut events);\n"
                       "        events.into_iter().for_each(|event| self.push(event));\n"),
          "ime: batch: the preedit right after Cmd+F, in search: the overlay shows 0 - - instead of 3 3 3")
    probe("swallowed Kitty release not sent", "macos-ime", ime,
          replace_once("                out.extend(self.release_held());\n", ""),
          "ime: kitty: release when the composition takes over: recorded 1b5b393775 instead of")
    probe("takeover release sent at every preedit", "test", ime,
          replace_once("self.held.drain(..).map(", "self.held.clone().into_iter().map("),
          "test ime::tests::the_composition_releases_held_presses_once ... FAILED")
    probe("real key-up after the takeover release reaches the PTY", "macos-ime", "src/input.rs",
          replace_once("            _ => return false,\n        }\n        true\n",
                       "            (KeyAction::Release, None) => (),\n            _ => return false,\n        }\n"
                       "        true\n"),
          "ime: kitty: one release, then the commit: recorded 1b5b3937751b5b39373b313a33751b5b39373b313a3375")
    probe("takeover release sent to the new recipient", "macos-ime", "src/app/tabs.rs",
          replace_once("        if let Some(id) = self.routing.release_owner(event)\n",
                       "        if let Some(id) = self.routing.release_owner(event).filter(|_| false)\n"),
          "ime: switch: the takeover release after a pane switch reaches pane 1: recorded 1b5b393775 instead of")
    probe("preedit caret dropped before the overlay", "macos-ime", "src/app/pane_input.rs",
          replace_once("            view.preedit_cursor = cursor;\n", "            view.preedit_cursor = None;\n"),
          "ime: commit: preedit: the overlay shows 3 - - instead of 3 3 3")
    probe("commit kept after an input-source change", "test", ime,
          replace_once(".is_some_and(|(_, _, owner)| *owner != source)", ".is_some_and(|_| false)"),
          "test ime::tests::a_commit_from_another_input_source_is_dropped ... FAILED")
    probe("underline the whole preedit", "test", "src/view/paint.rs",
          replace_once("if !selected && (self.preedit_cursor.is_some() || row != composed.row) {",
                       "if self.preedit_cursor.is_some() || row != composed.row {"),
          "test view::tests::preedit::preedit_reverses_only_the_selected_clause ... FAILED")
    probe("search caret pinned to the preedit's end", "test", "src/view/overlays.rs",
          replace_once("if start == end && start < self.preedit.len() =>", "if false =>"),
          "test view::tests::preedit::the_search_caret_follows_a_collapsed_input_method_caret ... FAILED")
    if os.environ.get("SUMIE_IME_NATIVE") == "skip":
        print("negative controls: no native cancel on a recipient change: NOT CHECKED (SUMIE_IME_NATIVE=skip)")
        return
    probe("no native cancel on a recipient change", "macos-ime", "src/macos/window.rs",
          replace_once("            self.platform.cancel_composition();\n", ""),
          "ime: cancel: a pane split: a continued the old composition")


def macos_controls():
    if sys.platform == "darwin":
        probe("pedantic lint in macos-ci code", "clippy-macos-ci", "crates/sumie-macos/src/runner.rs",
              append("#[must_use]\npub fn narrow_probe(value: u16) -> u8 {\n    value as u8\n}\n"),
              "clippy::cast_possible_truncation")
        probe("default-mode-only performSelector wake", "macos-wake", "crates/sumie-macos/src/lib.rs",
              lambda source: replace_once("#![forbid(unsafe_code)]\n", "")(
                  replace_once("    move || {\n        let _ = proxy.send_event(event.clone());\n    }\n}\n",
                               DEFAULT_MODE_WAKE)(source)),
              "macos-wake: event-tracking: no wake inside the 300 ms interval")
        probe("exit watch removed on the first NOTE_EXIT", "test", "src/macos/sources.rs",
              replace_once("        self.take_ready(id).exit\n",
                           "        let exit = self.take_ready(id).exit;\n"
                           "        if exit {\n"
                           "            self.readiness.remove(Key::new(id, Interest::Exit));\n"
                           "        }\n"
                           "        exit\n"),
              "test macos::sources::tests::an_unreaped_exit_keeps_reporting_until_unregistered ... FAILED")
        probe("wake for a removed key delivered", "test", "crates/sumie-macos/src/readiness.rs",
              replace_once("        !state.ready.is_empty()\n    }\n", "        true\n    }\n"),
              "test macos::sources::tests::a_report_queued_before_unregister_never_surfaces_after_it ... FAILED")
        probe("untaken wake keeps the bridge signalled", "test", "crates/sumie-macos/src/readiness.rs",
              replace_once("        state.signalled = false;\n        !state.ready.is_empty()\n",
                           "        state.signalled &= !state.ready.is_empty();\n        !state.ready.is_empty()\n"),
              "test readiness::tests::a_delivered_wake_nobody_takes_does_not_block_later_wakes ... FAILED")
        probe("no re-watch after an early NOTE_EXIT", "test", "crates/sumie-pty/src/child/macos.rs",
              replace_once("            self.rewatch()?;\n        }\n        Ok(status",
                           "        }\n        Ok(status"),
              "test child::platform::tests::early_note_exit_is_watched_until_reaped ... FAILED")
        probe("straight alpha encoded for Core Animation", "test", "crates/sumie-render/src/surface.rs",
              replace_once('    if cfg!(target_os = "macos") {\n', "    if false {\n"),
              "test only_a_translucent_background_clears_the_layer_opaque_flag ... FAILED")
        probe("opacity 1.0 keeps a translucent layer", "test", "crates/sumie-render/src/surface.rs",
              replace_once("let mode = requested_alpha.unwrap_or(self.opaque_alpha);",
                           "let mode = requested_alpha.or(self.transparent_alpha).unwrap_or(self.opaque_alpha);"),
              "test only_a_translucent_background_clears_the_layer_opaque_flag ... FAILED")
        probe("the view draws the window's translucent backdrop again", "test", "src/app/window_events.rs",
              replace_once('.filter(|_| cfg!(target_os = "macos"))', ".filter(|_| false)"),
              "test app::window_events::tests::a_translucent_window_takes_the_terminal_background_at_the_opacity"
              " ... FAILED")
        probe("default backgrounds keep the opacity under the backdrop", "test", "src/view/paint.rs",
              replace_once("if backdrop == Some(background) {\n        0\n", "if false {\n        0\n"),
              "test view::tests::padding::default_backgrounds_under_the_window_backdrop_stay_clear ... FAILED")
        probe("frame cap checked after allocation", "test", "src/reload/frame.rs",
              lambda source: replace_once(
                  "        if size > MAX_BODY {\n            return Err(FrameError::TooLong(length));\n"
                  "        }\n        Ok((kind, size))", "        Ok((kind, size))")(
                  replace_once("            self.body = Some((kind, Vec::with_capacity(length), length));\n",
                               "            self.body = Some((kind, Vec::with_capacity(length), length));\n"
                               "            if length > MAX_BODY {\n"
                               "                return Err(FrameError::TooLong(u32::try_from(length).unwrap()));\n"
                               "            }\n")(source)),
              "test reload::frame::tests::a_body_over_the_cap_is_rejected_before_allocation ... FAILED")
        probe("config child waited for in Drop", "test", "src/macos/reload.rs",
              replace_once("    fn drop(&mut self) {\n        if let Some((_, key)) = self.kill.take() {",
                           "    fn drop(&mut self) {\n        let _ = self.child.wait();\n"
                           "        if let Some((_, key)) = self.kill.take() {"),
              "test macos::reload::tests::dropping_a_blocked_child_does_not_wait ... FAILED")
        probe("Core Text bypasses every fallback step", "test", "crates/sumie-font/src/discovery/core_text.rs",
              replace_once("let Some(ch) = ch else {", "let Some(ch) = ch.filter(|_| false) else {"),
              "test tests::core_text_loads_the_named_collection_face_and_cjk_fallback ... FAILED")
        probe("Core Text system-wide fallback queries an uncovered character", "test",
              "crates/sumie-font/src/discovery/core_text/descriptors.rs",
              replace_once("location: u32::from(ch).try_into().ok()?,", "location: 0x378,"),
              "test tests::core_text_system_wide_fallback_covers_cjk ... FAILED")
        probe("a missing family keeps Core Text's proportional substitute", "font-test",
              "crates/sumie-font/src/discovery/core_text/primary.rs",
              replace_once("(fixed_pitch(), true)", "(named, true)"),
              "test discovery::core_text::tests::a_missing_family_falls_back_to_a_monospaced_face ... FAILED")
        probe("sans-serif uses the system UI font and its unloadable CJK cascade", "font-test",
              "crates/sumie-font/src/discovery/core_text/primary.rs",
              replace_once('    let family = if family.eq_ignore_ascii_case("sans-serif") {',
                           '    if family.eq_ignore_ascii_case("sans-serif") {\n'
                           '        return (system(CTFontUIFontType::System).unwrap(), false);\n'
                           '    }\n    let family = if false {'),
              "test discovery::core_text::tests::sans_serif_finds_cjk_without_the_system_wide_step ... FAILED")
        probe("Core Text system-wide fallback runs for undrawable characters", "font-test",
              "crates/sumie-font/src/discovery/core_text.rs",
              replace_once("        if !drawable(ch) {\n", "        if !drawable(ch) && false {\n"),
              "test discovery::core_text::tests::undrawable_misses_skip_the_system_wide_step ... FAILED")
        probe("Core Text system-wide fallback waits for the worker without a bound", "test",
              "crates/sumie-font/src/discovery/core_text.rs",
              replace_once("self.answers.recv_timeout(SYSTEM_WIDE_WAIT)", "self.answers.recv()"),
              "test discovery::core_text::tests::a_slow_system_wide_lookup_is_pending_after_the_wait ... FAILED")
        login = "test macos::login::tests::"
        lsof = login + "a_login_shell_inherits_no_parent_descriptor ... "
        probe("spawn passes a framework's stray descriptor", "test", "crates/sumie-pty/src/spawn.rs",
              replace_once(".filter(|&fd| fd > 2)", ".filter(|&fd| fd > 2 && false)"),
              lsof + "FAILED")
        # A spawn marks every descriptor close-on-exec, so the lsof test stays green when the
        # bridge's own flags are wrong; the flag test catches those. XNU never copies a kqueue
        # into a child either.
        probe("bridge duplicate inherited across exec", "test", "crates/sumie-macos/src/readiness.rs",
              replace_once("        let fd = fd.try_clone_to_owned()?;\n",
                           "        let fd = fd.try_clone_to_owned()?;\n"
                           "        fcntl(&fd, FcntlArg::F_SETFD(FdFlag::empty()))?;\n"),
              "test readiness::tests::bridge_descriptors_close_on_exec ... FAILED")
        probe("bridge kqueue without FD_CLOEXEC", "test", "crates/sumie-macos/src/readiness.rs",
              replace_once("fcntl(&queue, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;",
                           "fcntl(&queue, FcntlArg::F_SETFD(FdFlag::empty()))?;"),
              "test readiness::tests::bridge_descriptors_close_on_exec ... FAILED")
        probe("PS0 exported to Bash 3.2", "test", "shell-integration/bash/sumie.bash",
              replace_once("\n_sumie_ran=0\n", "\n_sumie_ran=0\nexport PS0='\\e]133;C\\a'\n"),
              login + "bash_3_2_login_shell_reads_its_profile_once_and_marks_prompts ... FAILED")
        probe("Bash 3.2 bootstrap no-op resets $?", "test", "shell-integration/bash/sumie.bash",
              replace_once("""//"$_sumie_boot"/'${_sumie_ran+_sumie_keep}'}""", """//"$_sumie_boot"/:}"""),
              login + "bash::bash_3_2_profile_appends_after_the_bootstrap ... FAILED")
        probe("Bash 3.2 DEBUG trap not reinstalled", "test", "shell-integration/bash/sumie.bash",
              replace_once('|| eval "${_sumie_trap-}"', "|| :"),
              login + "bash::bash_3_2_reinstalls_its_trap_after_one_set_at_the_prompt ... FAILED")
        probe("stop forwarding keys", "macos-keys", "src/macos/window.rs",
              replace_once("            Native::Key(key) => self.enqueue(Queued::Key(key)),\n",
                           "            Native::Key(_) => (),\n"),
              "keys: plain: recorded nothing instead of")
        probe("skip TIOCSWINSZ on resize", "macos-shell", "crates/sumie-pty/src/lib.rs",
              replace_once("        Ok(tcsetwinsize(self.master()?, size.into())?)\n",
                           "        let _ = (self.master()?, size);\n        Ok(())\n"),
              "size 2: stty size says ")
        probe("no fallback for CJK, kana and Hangul", "macos-shell", "crates/sumie-font/src/discovery/core_text.rs",
              replace_once("            return matched.ok_or_else(|| missing_glyph(ch, rejected, false));\n"
                           "        }\n        if let Some(matched) = self\n",
                           "            return matched.ok_or_else(|| missing_glyph(ch, rejected, false));\n"
                           "        }\n"
                           "        if ch >= '\\u{2e80}' {\n"
                           "            return Err(missing_glyph(ch, rejected, false));\n        }\n"
                           "        if let Some(matched) = self\n"),
              "size 1: a glyph was missing")
        probe("report focus on ModifiersChanged", "macos-keys", "src/app/pane_input.rs",
              replace_once("            pane.pane.pointer_modifiers_changed(modifiers);\n",
                           "            pane.pane.pointer_modifiers_changed(modifiers);\n"
                           "            if modifiers == KeyModifiers::default() {\n"
                           "                input::report_focus(&mut pane.pane, false)?;\n"
                           "            }\n"),
              "keys: focus: 2 focus-out reports for one focus loss")
        probe("leak the release of a consumed shortcut", "macos-keys", "src/input.rs",
              replace_once("                Some(Shortcut::Consume) => return Ok(Effect::None),\n",
                           "                Some(Shortcut::Consume) if !matches!(action, KeyAction::Release) => {\n"
                           "                    return Ok(Effect::None);\n"
                           "                }\n"
                           "                Some(Shortcut::Consume) => (),\n"),
              "keys: command chords: recorded")
        probe("repeat a key held into Command with it", "macos-keys", "crates/sumie-core/src/shortcuts.rs",
              replace_once("                .then_some(Shortcut::Consume));\n",
                           "                .then_some(Shortcut::Consume).filter(|_| false));\n"),
              "keys: a held into Command: recorded")
        probe("right Option sent as Meta", "macos-keys", "crates/sumie-macos/src/window.rs",
              replace_once("        right_alt: state.alt_key() && !left_alt,\n",
                           "        right_alt: state.alt_key() && !left_alt && false,\n"),
              "keys: option: right Option: recorded")
        probe("Option without a side sent as Meta", "macos-keys", "crates/sumie-macos/src/window.rs",
              replace_once("let left_alt = modifiers.lalt_state() == ModifiersKeyState::Pressed;",
                           "let left_alt = modifiers.ralt_state() != ModifiersKeyState::Pressed;"),
              "keys: option: Option without a side: recorded")
        # The unused macos_shortcut is only a warning, so the build runs and left Option+1
        # selects a tab instead of typing ESC 1.
        probe("Linux Alt+digit tab aliases on macOS", "macos-keys", "crates/sumie-core/src/shortcuts.rs",
              replace_once("        Platform::MacOS => macos_shortcut(physical, modifiers, has_splits),\n",
                           "        Platform::MacOS => linux_shortcut(physical, symbol, modifiers, has_splits),\n"),
              "keys: option: left Option: recorded 1b61 instead of 1b611b31")
        probe("Cmd+Z zooms the pane", "macos-keys", "crates/sumie-core/src/shortcuts.rs",
              replace_once("        'w' => Shortcut::Tab(TabAction::Close),\n",
                           "        'w' => Shortcut::Tab(TabAction::Close),\n"
                           "        'z' => Shortcut::Pane(PaneAction::Zoom),\n"),
              "keys: zoom: Cmd+Z resized the focused pane")
        probe("Cmd+Shift+Return unbound", "macos-keys", "crates/sumie-core/src/shortcuts.rs",
              replace_once("    if modifiers.shift && physical == PhysicalKey::Code(KeyCode::Enter) {\n",
                           "    if false && modifiers.shift && physical == PhysicalKey::Code(KeyCode::Enter) {\n"),
              "keys: zoom: after Cmd+Shift+Return: the focused pane stayed")
        probe("open a link released after a drag off it", "macos-keys", "crates/sumie-core/src/mouse.rs",
              replace_once("            self.link_press = None;\n            self.selecting = Some((SelectionUnit::Cell, cell));\n",
                           "            self.selecting = Some((SelectionUnit::Cell, cell));\n"),
              "keys: links: a Cmd drag onto the second and back opened URIs of lengths [21]")
        probe("cancel a Cmd+click that moved along its link", "macos-keys", "crates/sumie-core/src/lib.rs",
              replace_once("        matches!(self, Self::MacOS)\n", "        false\n"),
              "keys: links: a Cmd drag along the first opened URIs of lengths none")
        probe("a tracking drag into the padding beside its cell is a click", "test", "crates/sumie-core/src/mouse.rs",
              replace_once("    event.over_grid && event.cell == cell\n", "    event.cell == cell\n"),
              "test mouse::tests::a_held_back_press_is_a_click_only_inside_its_cell ... FAILED")
        probe("a held-back click after another button's press and release", "test", "crates/sumie-core/src/mouse.rs",
              replace_once("            self.held_back = None;\n            self.handover = None;\n",
                           "            self.handover = None;\n"),
              "test mouse::tests::another_button_drops_a_held_back_press ... FAILED")
        probe("report a tracking press before it becomes a click or a drag", "macos-keys",
              "crates/sumie-core/src/mouse.rs",
              replace_once("self.held_back = Some(event);\n            return Dispatch::Ignore;",
                           "return Dispatch::Press(button);"),
              "keys: tracking: recorded")
        probe("no copy on a drag release", "macos-pasteboard", "crates/sumie-core/src/mouse.rs",
              replace_once("                    copy: self.copy_on_select,\n", "                    copy: false,\n"),
              "pasteboard: copy: after the drag release the board kept the sentinel")
        # A unit test, so no check ever serves the general board.
        probe("select the general board in a macos-ci build", "test", "src/macos/pasteboard/child.rs",
              replace_once("    Ok(Board::named(name)?)\n}", "    let _ = name;\n    Ok(Board::General)\n}"),
              "test macos::pasteboard::tests::a_ci_build_serves_only_a_named_board ... FAILED")
        probe("start a helper for every repeated paste", "test", "src/macos/pasteboard.rs",
              replace_once("            && self.reading(recipient)\n", "            && self.reading(recipient) && false\n"),
              "test macos::pasteboard::tests::a_second_paste_for_the_same_recipient_joins_the_pending_one ... FAILED")
        # A unit test: whether the end-to-end stale case sees the reply arrive after the next
        # request depends on timing it cannot control.
        probe("stamp a paste with the current generation", "test", "src/macos/window/native.rs",
              replace_once("        generation: recipient,\n", "        generation: current,\n"),
              "test macos::window::native::tests::a_paste_keeps_its_request_generation ... FAILED")
        probe("send a paste unframed when the framed one does not fit", "macos-pasteboard", "src/pane.rs",
              replace_once("                self.pty.enqueue_input(&self.terminal.encode_paste(text)?)?;\n",
                           "                let unframed = text.clone().into_bytes();\n"
                           "                if self.pty.enqueue_input(&self.terminal.encode_paste(text)?).is_err() {\n"
                           "                    self.pty.enqueue_input(&unframed)?;\n"
                           "                }\n"),
              "pasteboard: oversized: recorded")
        probe("no pasteboard helper timeout", "macos-pasteboard", "src/macos/pasteboard.rs",
              replace_once("const TIMEOUT: Duration = Duration::from_secs(5);",
                           "const TIMEOUT: Duration = Duration::from_secs(3600);"),
              "pasteboard: stalled: the helper outlived its 5 s timeout")
        retry_reply = "                    // A helper can write its reply between WouldBlock and the reap.\n"
        probe("discard a reply written during reap", "test", "src/macos/pasteboard.rs",
              replace_once(retry_reply, "                    break;\n"),
              "test macos::pasteboard::tests::a_reply_written_during_reap_is_delivered ... FAILED")
        probe("start pasteboard requests in window order", "test", "src/macos/pasteboard.rs",
              replace_once("        fifo.waiting.insert(at.map_or(0, |at| at + 1), entry);\n",
                           "        let _ = at;\n        fifo.waiting.push_back(entry);\n"),
              "test macos::pasteboard::tests::requests_across_windows_start_in_input_order ... FAILED")
        probe("hand the board over at a cancel", "test", "src/macos/pasteboard.rs",
              replace_once("if fifo.holder == Some(self.window) && self.children() == 0 {",
                           "if fifo.holder == Some(self.window) {"),
              "test macos::pasteboard::tests::a_cancelled_helper_holds_the_board_until_it_exits ... FAILED")
        probe("index the context menu's items by position", "test", "src/macos/window/menu.rs",
              replace_once("    let tag = |item| ITEMS.iter().position(|known| *known == item);\n"
                           "    MenuItem::for_selection(selection)\n"
                           "        .iter()\n"
                           "        .map(|&item| {\n"
                           "            (\n"
                           "                locale.text(item.title_key()),\n"
                           "                tag(item).expect(\"every item has a tag\"),\n"
                           "            )\n"
                           "        })\n",
                           "    MenuItem::for_selection(selection)\n"
                           "        .iter()\n"
                           "        .enumerate()\n"
                           "        .map(|(index, item)| (locale.text(item.title_key()), index))\n"),
              "test macos::window::menu::tests::a_choice_names_its_item_whatever_menu_showed_since ... FAILED")
        probe("ask a repeated Quit in the focused window", "test", "src/macos/driver/windows.rs",
              replace_once("    let asking = sessions.iter().find(|(_, asks)| *asks);\n",
                           "    let asking = sessions.iter().find(|_| false);\n"),
              "test macos::driver::windows::tests::a_repeated_quit_brings_back_the_pending_confirmation ... FAILED")
        probe("drop the GPU before a system quit's reply", "test", "src/macos/driver.rs",
              replace_once("    parked.push(gpu);\n    None\n", "    let _ = parked;\n    Some(gpu)\n"),
              "test macos::driver::tests::a_system_quit_replies_before_a_released_gpu_drops ... FAILED")
        probe("OSC 52 write without focus", "macos-pasteboard", "src/macos/window.rs",
              replace_once("        if !self.focused {\n", "        if false && !self.focused {\n"),
              "pasteboard: osc52: a write without focus changed the board")
        # Every signed app goes through the pin check release.yml runs on the mounted app.
        probe("signed with another certificate", "macos-signing", "scripts/gates/macos.py",
              replace_once("        pem, p12 = pinned\n", '        pem, p12 = certificate(tmp, "other")\n'),
              "macos-signing: release: the app does not satisfy the pinned requirement")
        probe("signed ad hoc without the keychain", "macos-signing", "scripts/gates/macos.py",
              replace_once(',\n               "SUMIE_SIGN_KEYCHAIN": str(keychain)}', "}"),
              "macos-signing: release: the app does not satisfy the pinned requirement")
        # The pinned key under a requirement that names only the identifier passes -R; bundle.sh's
        # own check goes too, so the gate's check must catch it.
        probe("signed with an identifier-only requirement", "macos-signing", "scripts/macos/bundle.sh",
              replace_once('        -r "=designated => $req" "$app"\n'
                           '    "$root/scripts/macos/signing.sh" verify "$app"\n',
                           """        -r '=designated => identifier "io.github.zakkaus.sumie"' "$app"\n"""),
              "has the designated requirement")


def macos_process_controls():
    """Every macOS window in one process: Cmd+N stays in it, and a close or Quit reaches exactly
    the windows it should."""
    if sys.platform != "darwin":
        return
    probe("spawn a process for Cmd+N", "macos-new-window", "src/macos/window.rs",
          replace_once("        self.process_requests\n            .push(ProcessRequest::NewWindow(cwd.to_owned()));\n",
                       "        drop(std::process::Command::new(std::env::current_exe().unwrap())\n"
                       "            .arg(\"--working-directory\").arg(cwd)\n"
                       "            .env_remove(\"SUMIE_MACOS_CI_RUNNER\").spawn());\n"),
          "new-window: Cmd+N did not open a window in this process")
    probe("close every window on one close", "macos-close", "src/macos/driver/windows.rs",
          replace_once("                self.deliver(context, id, event)?;\n",
                       "                if let Event::CloseRequested = event {\n"
                       "                    self.broadcast(context, || Event::CloseRequested)?;\n"
                       "                }\n"
                       "                self.deliver(context, id, event)?;\n"),
          "two-close: closing the second window ended the first window's child")
    probe("Quit only the focused window", "macos-repeat", "src/macos/driver/windows.rs",
          replace_once("            return self.drain(context, Quit::Ordinary);\n",
                       "            for (id, driver) in &mut self.drivers {\n"
                       "                if Some(*id) == self.focused {\n"
                       "                    driver.drain(context, &mut self.process)?;\n"
                       "                }\n"
                       "            }\n"
                       "            return Ok(self.finish());\n"),
          "two-quit: 1 of 2 closing children reaped")
    probe("confirm Quit in each window", "macos-repeat", "src/macos/driver/windows.rs",
          replace_once("            let _ = self.quit(context)?;\n",
                       "            for (_, driver) in &mut self.drivers {\n"
                       "                if let State::Open(open) = &mut driver.state {\n"
                       "                    open.window.queue(Event::CloseRequested);\n"
                       "                }\n"
                       "            }\n"),
          "two-quit-cancel: a window closed although Quit was cancelled")
    probe("keep one Cmd+N a batch", "macos-new-window", "src/macos/window.rs",
          replace_once("        self.process_requests\n            .push(ProcessRequest::NewWindow(cwd.to_owned()));\n",
                       "        self.process_requests.clear();\n"
                       "        self.process_requests\n            .push(ProcessRequest::NewWindow(cwd.to_owned()));\n"),
          "new-twice: two Cmd+N in one batch opened 1 windows")
    probe("drop a closing window's Cmd+N", "macos-new-window", "src/macos/driver/windows.rs",
          replace_once("let (State::Open(open) | State::Hiding(open, _)) = &mut driver.state else {",
                       "let State::Open(open) = &mut driver.state else {"),
          "new-close: the process drained while the new window opened")
    probe("drain when the last window hides", "macos-new-window", "src/macos/driver.rs",
          replace_once("        process.open -= 1;\n",
                       "        process.open -= 1;\n        if process.open == 0 {\n"
                       "            process.termination.begin(sumie_macos::termination::Quit::Ordinary)?;\n"
                       "        }\n"),
          "new-close: the process drained while the new window opened")
    probe("panic on a closed stderr", "macos-fatal", "src/main.rs",
          replace_once("        .log_internal_errors(false)\n", ""),
          # The one-process driver may abort (-6) on this panic rather than exit 101.
          ("closed-stderr: the runner exited", "closed-stderr: exited 101"))
    probe("keep the windows at a panic", "macos-fatal", "src/macos/driver/windows.rs",
          replace_once("            windows.drivers.clear();\n", ""),
          "panic: a window was still open when the event loop ended")
    probe("end the loop with a window still hiding", "macos-fatal", "src/macos/driver/windows.rs",
          replace_once("            self.drivers.clear();\n", ""),
          "fatal-twice: a window was still open when the event loop ended")
    # The leak fails cycles-kept right after its warm-up, so 30 cycles are enough.
    with patch.dict(os.environ, SUMIE_TIMING="enforce", SUMIE_LIFETIME_CYCLES="30"):
        probe("leak a descriptor at each close of a second window", "macos-cycles", "src/macos/driver.rs",
              replace_once("        process.open -= 1;\n",
                           "        process.open -= 1;\n        if process.open > 0 {\n"
                           "            std::mem::forget(std::fs::File::open(\"/dev/null\")?);\n        }\n"),
              "cycles: fds ")


def macos_window_controls():
    if sys.platform == "darwin":
        ime_controls()
        probe("configure on Resized", "macos-resize", "src/app/window_events.rs",
              replace_once("session.request_resize(scale, logical, device);\n",
                           "session.request_resize(scale, logical, device);\n"
                           "                    self.gpu.resize(device);\n"),
              "configures ran while GPU work was pending")
        probe("step live resizes by resize increments", "macos-resize", "crates/sumie-macos/src/window.rs",
              replace_once("        self.0.set_resize_snap(Some(ResizeSnap {\n",
                           "        let [width, height] = grid.cell.map(|px| f64::from(px) * 120.0 / f64::from(grid.scale));\n"
                           "        self.0.set_resize_increments(Some(LogicalSize::new(width, height)));\n"
                           "        std::convert::identity(Some(ResizeSnap {\n"),
              "the drag did not snap to whole cells")
        probe("present every turn even when clean", "macos-idle", "src/macos/window.rs",
              replace_once("    fn background_commit_needed(&self) -> bool {\n        false",
                           "    fn background_commit_needed(&self) -> bool {\n        true"),
              "presents within")
        probe("retry 50 ms after a drawable timeout", "macos-timeout", "src/macos/surface.rs",
              replace_once("        self.hold(now + wait)\n",
                           "        self.hold(now + wait.min(Duration::from_millis(50)))\n"),
              "timeout: acquired again")
        probe("free the frame slot on every wake", "macos-flood", "src/macos/driver.rs",
              replace_once("                open.window.watches.dispatch()?;\n",
                           "                open.window.watches.dispatch()?;\n"
                           "                crate::platform::WindowOps::recover_frame_slot(&mut open.window);\n"),
              "flood: more than one present per refresh")
        probe("wait for the first settings without a deadline", "macos-loading", "src/macos/driver.rs",
              replace_once("None if Instant::now() >= *first_by =>", "None if false && Instant::now() >= *first_by =>"),
              "loading: no present within")
        probe("show the window before its first frame", "macos-loading", "crates/sumie-macos/src/window.rs",
              replace_once("        window.set_alpha(0.0);\n", ""),
              "loading: the window was visible")
        probe("never reveal the window", "macos-loading", "src/macos/window.rs",
              replace_once("            self.platform.show();\n", ""),
              "loading: the window stayed transparent after its first frame")
        probe("discard the hot-reload diagnostic", "macos-loading", "src/app/window_events.rs",
              replace_once("if show_error(&mut self.banner, message)",
                           "if !message.is_empty() && false"),
              "loading: no diagnostic frame after saving an invalid config")
        probe("disable readback when reopening", "macos-shell", "src/macos/runner/terminal.rs",
              replace_once("                readback,\n", "                readback: false,\n"),
              "cycle capture: the reopened window did not present a PNG")
        probe("swallow Quit while cycling", "macos-exit", "src/macos/runner/terminal.rs",
              replace_once("                    if matches!(event, Event::Quit(_)) {\n"
                           "                        control.cycle = None;\n                    }\n", ""),
              "cycle-quit: Quit did not finish the drain through AppKit")
        probe("accept an early exit from a screenshot run", "macos-shell", "src/macos/driver.rs",
              replace_once("    if let Some(count) = frames {", "    if let Some(count) = frames.filter(|_| false) {"),
              "exit: early screenshot: expected exit 1 and no PNG")
        # Keep an owner alive so dropping the driver does not hide the window anyway.
        keep_visible = replace_once(
            "        open.window\n            .platform()\n            .order_out(context, move || done.set(true));\n",
            "        std::mem::forget(open.window.platform().window_owner());\n"
            "        let _ = context;\n"
            "        done.set(true);\n",
        )
        probe("keep the window visible until the reap", "macos-close", "src/macos/driver.rs",
              keep_visible,
              "close: the window was still on screen when the child was reaped")
        probe("no SIGKILL at the grace period", "macos-close", "src/app/lifetime.rs",
              replace_once("if watches.take_exit_ready(*id) || pty.close_deadline().is_some_and(|at| at <= now) {",
                           "if watches.take_exit_ready(*id) {"),
              "close: no SIGKILL at the 3 s grace period")
        probe("ordinary Quit skips confirmation", "macos-repeat", "src/macos/driver/windows.rs",
              replace_once("        if !confirm {\n", "        if !confirm || !sessions.is_empty() {\n"),
              "repeat: Quit skipped confirmation")
        probe("system quit waits for confirmation", "macos-system", "src/macos/driver/windows.rs",
              replace_once("(None, Event::Quit(Quit::Ordinary)) if !self.drivers.is_empty()",
                           "(None, Event::Quit(_)) if !self.drivers.is_empty()"),
              "system: no reply within 4 s of the system quit")
        # Hosted CI records the clean run, but every planted leak must fail the gate.
        with patch.dict(os.environ, SUMIE_TIMING="enforce"):
            releasing = "        process.termination.stage(Stage::Releasing, 1);\n"
            for name, leak, marker in (
                ("leak a descriptor at each close", 'std::mem::forget(std::fs::File::open("/dev/null")?);',
                 "cycles: fds "),
                ("leak a thread at each close", "std::thread::spawn(|| loop { std::thread::park(); });",
                 "cycles: threads "),
                ("leave a zombie at each close", 'std::mem::forget(std::process::Command::new("/usr/bin/true").spawn()?);',
                 "cycles: zombies "),
            ):
                probe(name, "macos-cycles", "src/macos/driver.rs",
                      replace_once(releasing, f"{releasing}        {leak}\n"), marker)
            probe("keep the GPU after each close", "macos-cycles", "src/macos/driver.rs",
                  replace_once("    if reply_by.is_none() {\n        return Some(gpu);\n    }\n", ""),
                  # The kept device can also hold a thread, which the per-cycle check reports first.
                  ("cycles: io", "cycles: threads"))
        # macos-routes needs Accessibility; hosted runners skip it.
        if os.environ.get("SUMIE_QUIT_ROUTES") != "skip":
            probe("keep the window visible until the reap (close button)", "macos-routes", "src/macos/driver.rs",
                  keep_visible,
                  "close-button: the window was still on screen when the child was reaped")
            probe("no SIGKILL at the grace period (Cmd+Q)", "macos-routes", "src/app/lifetime.rs",
                  replace_once("if watches.take_exit_ready(*id) || pty.close_deadline().is_some_and(|at| at <= now) {",
                               "if watches.take_exit_ready(*id) {"),
                  "cmd-q: no SIGKILL at the 3 s grace period")
        probe("answer Cancel to a system quit", "macos-system", "crates/sumie-macos/src/lib.rs",
              replace_once("                context.finish_quit();\n",
                           "                context.run_after_handler(|| {\n"
                           "                    objc2_app_kit::NSApplication::sharedApplication(\n"
                           "                        objc2::MainThreadMarker::new().unwrap(),\n"
                           "                    )\n"
                           "                    .replyToApplicationShouldTerminate(false);\n"
                           "                });\n"),
              "system: no reply within 4 s of the system quit")
        probe("no watchdog", "macos-stuck", "crates/sumie-macos/src/termination.rs",
              replace_once(".spawn(move || watch(&watched))?", ".spawn(move || drop(watched))?"),
              "stuck: still running 10.5 s after the quit")
        exit_watchdog = "    signal_hook::low_level::exit(if system { 0 } else { STALLED });\n"
        probe("watchdog logs before exiting", "macos-stuck", "crates/sumie-macos/src/termination.rs",
              replace_once(exit_watchdog, '    tracing::error!("draining missed its deadline");\n' + exit_watchdog),
              "stuck: still running 10.5 s after the quit")
        # Its marker is a rate, which hosted runners only record.
        if os.environ.get("SUMIE_TIMING") != "record":
            probe("an 8-byte PTY read buffer", "macos-throughput", "crates/sumie-pty/src/reader.rs",
                  replace_once("const CHUNK_SIZE: usize = 8192;", "const CHUNK_SIZE: usize = 8;"),
                  "(below 20 MB/s)")
