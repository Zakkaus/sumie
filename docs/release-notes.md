This is a preview release. Expect rough edges and changes between versions.

Checksums are in `SHA256SUMS`.

## What's new in 0.1.2

- New Window opens a separate sumie window in the focused pane's directory: Ctrl+Shift+N on Linux, Cmd+N on macOS, and on macOS also the application menu and the Dock menu.
- On macOS, `background-opacity` below `1.0` lets the desktop show through, `background-blur` blurs it, and the title bar takes the terminal background at the same opacity.
- A floating window resizes in whole cells, so only the configured padding surrounds the grid. Maximized, fullscreen and tiled windows keep the size the compositor gives them.
- Pane padding takes the terminal background again by default. Set `padding-color = "extend"` under `[window]` to extend the edge cells' backgrounds into the padding, as 0.1.1 did, so full-screen programs such as btop reach the window edge; prompt rows and Powerline status lines keep the background. The pixels left over after whole cells are split evenly around the grid instead of collecting at the right and bottom.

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
- Drag `sumie.app` to Applications. The app is signed ad hoc and not notarized. If Gatekeeper
  blocks the first launch, dismiss the warning, then go to System Settings → Privacy & Security
  and choose **Open Anyway**. Or run `xattr -dr com.apple.quarantine /Applications/sumie.app`.
- The app uses the system monospaced font by default and does not bundle fonts.
- The deployment target is macOS 13.0. Only macOS 26 and 27 are tested.

## Linux

- Wayland only; there is no X11 backend.
- x86_64 and aarch64 tarballs. The runtime libraries are listed in the README.
