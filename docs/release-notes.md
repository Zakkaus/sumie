This is a preview release. Expect rough edges and changes between versions.

Checksums are in `SHA256SUMS`.

## What's new in 0.1.10

- When a program such as tmux tracks the mouse, turning the wheel or dragging past the top or bottom of a selection drag lets the program scroll and select, so the selection reaches text that was off screen. The text used to scroll away under a selection that stayed in place.

## What's new in 0.1.9

- After an SSH connection drops while tmux runs, moving the mouse no longer types stray characters such as `35;87;20M` at the prompt.

## What's new in 0.1.8

- A file manager's Open Terminal Here, such as Dolphin's, opens sumie in that folder.
- Text being composed with an input method continues on the next row at the right edge instead of being cut off.
- A URL that a program links together with the bracket and words after it, as Claude Code does beside Chinese text, opens at the right address.

## What's new in 0.1.7

- Scrolling while dragging a selection no longer crashes sumie. 0.1.6 crashed when the start of the selection scrolled below the view; the selection now continues, so text longer than the window can be selected in one drag.
- On macOS, input methods stay enabled while another app is in front. This is meant to fix typing that went to a separate input window in the corner of the screen after switching back to sumie.

## What's new in 0.1.6

- Dragging to select keeps the selection while the text under it changes or scrolls, so text can be copied from the bottom of a program that keeps redrawing its status line, such as Claude Code in tmux.
- Absolute and `~/` paths that exist on this machine are links: Ctrl+click on Linux or Cmd+click on macOS opens them, beside Chinese text and with a trailing `:line` too.

## What's new in 0.1.5

- On macOS, the app is signed with sumie's own self-signed certificate instead of ad hoc, so Screen Recording and Accessibility grants survive updates and tools that need them, such as Claude's computer use, work inside sumie. If you granted 0.1.4 or earlier either permission, run `tccutil reset ScreenCapture io.github.zakkaus.sumie` and `tccutil reset Accessibility io.github.zakkaus.sumie` once, then grant them again.
- On macOS, all windows run in one process: sumie has one Dock icon and one Cmd+Tab entry, and Cmd+` moves between its windows.
- On macOS, right-clicking opens a context menu with Look Up, Translate and Services for the selection.
- Releasing the mouse button copies the selection to the clipboard, and on Linux also to the primary selection. Set `copy-on-select = false` to copy only with the shortcut.
- A selection stays on its text while new output scrolls the view.
- On macOS, a Cmd+V right after a program copies through OSC 52 pastes the new text instead of the old clipboard.
- `sumie config` opens the settings editor, now laid out like btop's options menu, with the home directory shown as `~`.

## What's new in 0.1.4

- On macOS, the title bar shares the terminal's background, opacity and blur, with the title centered and dimmed as in native windows. Set `window.titlebar-color = "system"` to keep the system title bar.
- The window is slightly translucent and blurred by default: `background-opacity` is now 0.9 and `background-blur` is on. Linux blurs where the compositor supports it.
- On macOS, a font point is one logical pixel, as in Terminal.app and Ghostty, so a font size matches the same size in other macOS terminals. Configurations written for 0.1.3 render smaller on macOS; raise `font.size` to keep the old look.
- On macOS, a shell started without `LANG` gets the system language and region, such as `en_AU.UTF-8`, instead of the C locale.
- The first start writes a commented settings file listing every option with its default, and the first-start notice names that file and the settings shortcut.
- [docs/configuration.md](https://github.com/Zakkaus/sumie/blob/main/docs/configuration.md) documents every setting.

## What's new in 0.1.3

- On macOS, text has the weight of other macOS apps: glyph outlines widen as Core Text's font smoothing widens them, instead of drawing thin and soft beside Terminal.app.
- On macOS, a prompt with Nerd Font icons appears about 200 ms sooner: icons look in installed Nerd Font faces before scanning every installed font.
- On macOS, the window appears together with its first frame, without an empty window before it.
- On macOS, dragging a window edge lands on whole cells, so the padding no longer grows with each drag, and the first drag after a font size change snaps again.
- When the configured font family is not installed, a banner names the face used in its place.
- The shell integration passes `TERMINFO` through `sudo`, so programs run as root find `xterm-sumie` instead of reporting an unknown terminal.

## What's in 0.1

- A terminal running your login shell on Linux Wayland and Apple silicon macOS.
- Numbered tabs and split panes with directional focus and zoom; Linux also resizes panes from the keyboard.
- Smooth scrollback and search that matches across soft wraps.
- Text selection, clipboard shortcuts and clickable links, with primary selection on supported Wayland compositors. If the input queue cannot fit a paste, a banner reports that nothing was pasted.
- In-place input method composition on both platforms, with the selected clause in reverse video. Fractional scaling on supported Wayland compositors.
- Kitty graphics with direct and local shared-memory transfers, animated images and configurable thumbnails.
- Shell integration for bash, zsh and fish, with working-directory inheritance for new tabs and panes.
- Desktop notifications on Wayland and OSC 9;4 progress on both platforms.
- Live-reloading TOML, a settings editor and import of Ghostty fonts, colors and shortcuts.
- English, Traditional Chinese, Simplified Chinese and Japanese interface languages.
- Configurable background opacity and blur on supported Wayland compositors.

## macOS

- arm64 (Apple silicon) only.
- Drag `sumie.app` to Applications. Releases after 0.1.4 are signed with sumie's own
  self-signed certificate, earlier ones ad hoc; none is notarized. If Gatekeeper blocks the first
  launch, dismiss the warning, then go to System Settings → Privacy & Security and choose
  **Open Anyway**. Or run `xattr -dr com.apple.quarantine /Applications/sumie.app`.
- The app uses the system monospaced font by default and does not bundle fonts.
- The deployment target is macOS 13.0. Only macOS 26 and 27 are tested.

## Linux

- Wayland only; there is no X11 backend.
- x86_64 and aarch64 tarballs. The runtime libraries are listed in the README.
