This is a preview release. Expect rough edges and changes between versions.

Checksums are in `SHA256SUMS`.

## What's new in 0.1.5

- On macOS, the app is signed with sumie's own self-signed certificate instead of ad hoc. If you granted 0.1.4 or earlier Screen Recording or Accessibility, run `tccutil reset ScreenCapture io.github.zakkaus.sumie` and `tccutil reset Accessibility io.github.zakkaus.sumie` once, then grant them again.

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
