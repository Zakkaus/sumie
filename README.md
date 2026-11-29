# sumie

[繁體中文](README.zh-TW.md)

sumie is a preview GPU terminal emulator for Linux Wayland and macOS, written in Rust with libghostty-vt and wgpu.

On Linux Wayland, drag with the left mouse button to select text. When the program does not track the mouse, double-click to select a word or full URL, or triple-click to select a logical line including soft wraps. Drag after a double- or triple-click to extend the selection by words or lines. Releasing the button copies the selection to the clipboard and, if the compositor supports it, to primary selection. Ctrl+Shift+C copies to the clipboard again, and Ctrl+Shift+V pastes from it.

Middle-click in a terminal pane to paste the primary selection. If the program tracks the mouse, it receives the middle click instead. Without the Wayland primary-selection protocol, middle-click paste is disabled.

On Wayland, OSC 8 links have a faint dotted underline unless the terminal program sets its own. Detected URLs get a dotted underline on hover. Hold Ctrl for a hand pointer; the link hint becomes solid across soft wraps, without changing any underline set by the program. Ctrl+click opens the link on release without changing the selection; Ctrl+drag to another cell selects text instead. Both gestures work even when the terminal program tracks the mouse. Sumie passes the URI to `xdg-open` and rejects bare paths, remote `file:` URLs, unrecognized schemes, and URIs containing control characters or bidirectional formatting marks.

If an OSC 8 link's label differs from its target, hold Ctrl over it to see the target URI in the pane's banner row.

Press Ctrl+Shift+F (Cmd+F on macOS) to search the screen and scrollback. Search treats wrapped rows as one line and ignores case unless the query contains an uppercase letter. Matches are numbered from oldest to newest. Enter or F3 selects an older match; hold Shift to select a newer one. Escape closes search without moving the viewport.
New output stays visible when the viewport is at the bottom. Typing in the terminal returns to the bottom.

In the search field, Ctrl+A selects the query. Typing or pasting replaces the selection; Backspace deletes it or removes one grapheme. Left and Right move the caret one grapheme; Home and End move to the start or end of the query. Ctrl+Backspace deletes the previous word. Ctrl+V or Shift+Insert pastes from the clipboard, replacing each line break with a space.

On Wayland, Ctrl+Shift+T opens a tab. Ctrl+Shift+E splits the focused pane to the right; Ctrl+Shift+O splits it down. On both platforms, new tabs and panes inherit the focused pane's last reported local directory (OSC 7) if it still exists, or start in `$HOME` otherwise. The first shell in a window starts in `$HOME`.

Click a pane to focus it. Outside search, Ctrl+Shift+Arrow focuses a neighbour by default. With that binding active, the chord sends no input to the program, even in a single-pane tab. Shortcut recording sends the press to the settings editor instead. In search, the default left and right chords move the caret.

Drag a divider or press Ctrl+Shift+Alt+Arrow to move it. Ctrl+Shift+Z shows the focused pane at the full tab size; press it again to restore the split. Ctrl+Shift+W closes the focused pane, as does exiting its shell. Its sibling takes the freed space. Closing the last pane closes the tab; closing the last tab closes the window.

Ctrl+Tab or Ctrl+PageDown selects the next tab; Ctrl+Shift+Tab or Ctrl+PageUp selects the previous one. Alt+1 through Alt+8 select tabs by position, and Alt+9 selects the last tab. Ctrl+Shift+PageUp and Ctrl+Shift+PageDown move the active tab left and right.

The bar appears when a second tab opens. Click a numbered tab or scroll over the bar to switch tabs. When titles no longer fit at a readable width, the strip scrolls to keep the active tab in view. Click **+** after the last visible tab to open a tab. A dot next to a title means the tab received output in the background; selecting the tab clears the dot. To close a tab, middle-click it or click **×** on the active or hovered tab.

Press Ctrl+= or Ctrl++ to increase the terminal font size by 1 pt, or Ctrl+- to decrease it. The shortcuts clamp zoom to 4–200 pt. All tabs in the window share the size, and the grid reflows without resizing the window. Ctrl+0 restores the configured size, as does changing `[font].size` in the config file.

On macOS, the terminal uses Metal and reads the same `sumie.toml` as on Linux. Use Cmd+C and Cmd+V to copy and paste. Cmd+T opens a tab; Cmd+E splits right and Cmd+O splits down. Cmd+W closes the focused pane. Use Cmd+= and Cmd+- to zoom and Cmd+0 to restore the font size. Cmd+1 through Cmd+8 select tabs by position; Cmd+9 selects the last tab. Cmd+Arrow moves between panes, and Cmd+Shift+Return toggles pane zoom.

Dragging selects without copying; Cmd+click opens a link. When the program tracks the mouse, hold Option to send it a left-button drag instead of selecting. Left Option is Meta for keyboard input; right Option types the layout's characters, including dead keys. Input methods compose in place.

On macOS, the system's Reduce Motion setting switches history scrolling to whole lines without coasting. On Wayland, in-place input method composition and fractional scaling are available when the compositor supports them.

Uncommitted terminal input has an underline. If the input method selects a clause, sumie swaps that clause's foreground and background colors instead. Only committed text reaches the terminal program.

On first launch, sumie uses ncurses `tic` to install `xterm-sumie` under `$XDG_DATA_HOME/sumie/terminfo` (default: `~/.local/share/sumie/terminfo`). It recompiles the entry if it is missing or the bundled source changes. If it cannot install the entry, it starts the shell with `TERM=xterm-256color` instead.

For bash, zsh and fish login shells, sumie installs scripts under `$XDG_DATA_HOME/sumie/shell-integration` without editing your startup files. They mark prompts and commands (OSC 133) and report the working directory (OSC 7). The `ssh` wrapper sets `TERM=xterm-256color` for SSH only and requests `COLORTERM` and `TERM_PROGRAM` forwarding. The server must allow these variables through `AcceptEnv`. Set `integration = false` in `[shell]` to skip injection and leave `ssh` unchanged. Child processes also get `FORCE_HYPERLINK=1` unless it is already set, so tools that detect hyperlink support by terminal name, such as Claude Code, emit OSC 8 links.

On both platforms, the active pane's program can use OSC 52 to write up to 1 MiB of decoded data to the standard clipboard while the window has keyboard focus. On macOS the data must be UTF-8. Sumie denies OSC 52 reads. OSC 0 and OSC 2 update the window title after removing control and Unicode format characters. CSI 22 and CSI 23 save and restore it on a ten-entry stack.

Drop files from your file manager into sumie to paste their paths into the focused terminal pane. Each path is single-quoted for a POSIX shell, with one space between paths and no final newline. The paste follows the pane's bracketed-paste mode. Without bracketed paste, names containing line breaks require confirmation; a drop containing other control characters (except Tab) is ignored.

On Wayland, programs can send desktop notifications from panes that are not visible in a focused window. On both platforms, OSC 9;4 shows progress in the tab bar, or along the top edge of the window if only one tab is open.

The wheel and touchpad scroll history smoothly in whole device pixels, and a touchpad keeps coasting for a moment after you lift your fingers. History scrolls in whole lines when search or a configuration banner is showing in the focused pane, or when `smooth = false` is set in `[scroll]` (default `true`). A wheel notch scrolls `wheel-lines` lines, set in `[scroll]` (default 3). If the program tracks the mouse, it receives wheel reports instead. Otherwise, in alternate-screen programs such as `less`, the wheel sends that many arrow keys per notch when mode 1007 is enabled (the default). Scrolling clears the selection once the view moves by a whole row.

When a program tracks the mouse, click to send it a press and release. Drag to select terminal text without sending mouse reports. Hold Alt (Option on macOS) to send the drag to the program without the Alt modifier.
On Linux, Ctrl+Alt with the left button stays in the terminal, even for a click. On macOS, Ctrl+Option still sends the gesture to the program with Ctrl.

Programs can display PNG, RGB and RGBA images with the Kitty graphics protocol. Direct transfers work on both platforms, including over SSH. Local file transfers (`t=f` and `t=t`) are Linux-only and accept regular files up to 320 MiB on tmpfs, ramfs or devtmpfs under `/tmp` or `/dev/shm`. Paths must be absolute, with no symlinks or hard links. Sumie does not delete the source file for either transfer type; the sender must remove it after the reply. Use a direct transfer for images elsewhere, including on a disk-backed `/tmp`.

On Linux and macOS, Kitty clients can send images in POSIX shared memory (`t=s`). Sumie accepts objects up to 320 MiB and unlinks the name after reading. For local playback with mpv 0.40 or later (0.42 or later on macOS, where earlier versions send the name without its slash), run `mpv --vo=kitty --vo-kitty-use-shm=yes FILE`. Over SSH, use `mpv --vo=kitty --vo-kitty-use-shm=no FILE` to send the pixels directly. Thumbnails and their enlarged viewers show the current animation frame.

On the primary screen, inline images taller than three rows appear as thumbnails. The terminal leaves the size unchanged on the alternate screen or when the program specifies a size, manages the cursor itself, or uses relative placements or Unicode placeholders. Click a thumbnail to fit it to the pane, even when the program tracks the mouse. Press Esc or click the viewer to close it.

Set `thumbnail-rows` in `[images]` to change the limit for new images. Use `thumbnail-rows = 0` with `timg --grid`: on the primary screen, its grid layout assumes natural image sizes even though it uses inline placements.

## Install

Download an archive from the [releases page](https://github.com/Zakkaus/sumie/releases) and
check it against `SHA256SUMS`.

**Linux.** `sumie-VERSION-x86_64-linux.tar.gz` and `sumie-VERSION-aarch64-linux.tar.gz` hold the
binary, the terminfo source, the shell-integration scripts, a desktop entry and the icons.
Unpack the tarball and run `./sumie` from the extracted directory. It needs a Wayland
compositor; there is no X11 backend.

To add sumie to the application menu, run these commands from the extracted directory:

```sh
install -Dm755 sumie "$HOME/.local/bin/sumie"
mkdir -p "${XDG_DATA_HOME:-$HOME/.local/share}"
cp -R share/. "${XDG_DATA_HOME:-$HOME/.local/share}/"
```

Make sure `~/.local/bin` is on the desktop session's `PATH`.

The Linux build needs `libwayland-client.so.0`, `libxkbcommon.so.0` and `libfontconfig.so.1`.
It uses Vulkan by default (`libvulkan.so.1` and a Vulkan driver) and falls back to OpenGL ES 3
(`libEGL.so.1`, `libwayland-egl.so.1` and a driver) if Vulkan cannot create a surface or find a
compatible adapter.
Set `SUMIE_GPU_BACKEND=gl` to use OpenGL ES 3 directly.
Install `tic` from ncurses for `xterm-sumie` support.

**macOS.** `sumie-VERSION-aarch64-macos.dmg` is for Apple silicon only. Open it and drag
`sumie.app` to Applications. The app is signed ad hoc, not with a Developer ID, and is not
notarized, so macOS quarantines it after a download. Do one of the following:

- Open the app once, dismiss the warning, then open System Settings, Privacy & Security and
  choose **Open Anyway** next to sumie.
- Or remove the quarantine flag: `xattr -dr com.apple.quarantine /Applications/sumie.app`.

Only macOS 26 and 27 are tested. The deployment target is macOS 13.0.

## Build and checks

The workspace needs Rust 1.96 or later and Zig 0.17 (on `PATH` or set `ZIG`). The VT crate
uses `curl`, `tar`, and `shasum` to fetch, verify, and unpack Ghostty on the first build.
On Linux, install `pkg-config` and the Wayland and xkbcommon development files
(`libwayland-dev` and `libxkbcommon-dev` on Debian and Ubuntu). On macOS, install the Xcode command line tools.
Run `cargo build --workspace --locked` from the repository root.

With Git, Python 3.11 or newer, rustfmt, and Clippy available, run `scripts/check-all.sh` from the repository root. Use `--fast` to skip the probes that temporarily edit source files. See [ARCHITECTURE.md](ARCHITECTURE.md) for the crate boundaries and hook setup.

## Configure sumie

Create `$XDG_CONFIG_HOME/sumie/sumie.toml` (or `~/.config/sumie/sumie.toml`):

```toml
#:schema ./sumie.schema.json
include = []
minimum-contrast = 1.1 # 1.0 disables text contrast correction
scrollback-limit = 50000000

[window]
padding-x = 4
padding-y = 6

[font]
family = "JetBrains Mono"
size = 15.0 # points at 96 DPI
hinting = "light"

[colors]
foreground = "#ffffff"
background = "#122738"

[cursor]
style = "block"
blink = true
```

On Linux and macOS, saving the main file or an included file applies the changes without
restarting sumie. Invalid settings leave the previous settings in effect and show
the filename, line, and column at the top of the window until the next valid save.
If the font fails to load, the banner shows where `font.family` was set, if present.
If a config symlink points to a missing file, saving at the target path also triggers a reload.

By default, sumie uses the platform's `monospace` font and Windows Terminal's Campbell palette.
Install JetBrains Mono yourself to use the example, which also sets Cobalt2's text and
background colors. To override the ANSI colors, set `colors.palette` to all 16 colors in
index order, in `#rrggbb` notation.

`scrollback-limit` sets the approximate scrollback limit in bytes. Lowering it
can discard history immediately. Set it to `0` to clear and disable scrollback.

| `[window]` setting | Default | Effect |
| --- | ---: | --- |
| `padding-x` | `4` | Left and right padding per pane, in logical pixels. Set to `0` for none. |
| `padding-y` | `6` | Top and bottom padding per pane, in logical pixels. Set to `0` for none. |
| `background-opacity` | `1.0` | Opacity of the default background, padding and split gutters, from `0.0` (transparent) to `1.0` (opaque). Text, the tab bar and backgrounds set by terminal programs keep their colors. |
| `background-blur` | `false` | Blur the background behind a translucent window when the Wayland compositor advertises blur through `ext-background-effect-v1`. Otherwise the background stays translucent without blur. |
| `confirm-close` | `true` | Ask before closing a window, tab, or pane that still has a running foreground program. |

Press `y` to confirm closing. Enter cancels. On macOS this also applies to Cmd+Q and the Quit menu, but not to logout or shutdown.

When bracketed paste is off, pasting text with a line break into the terminal asks for confirmation because the text may run as commands. Press Enter or `y` to confirm the paste. Escape and `n` cancel either prompt.

If a terminal paste does not fit in the input queue, sumie shows a localized banner without the clipboard text and sends none of the paste to the terminal program.

Bold and italic use the font family's matching faces when available. They do not change the grid size. SGR 2 dims the foreground to 50% opacity. Underlines can be single, double, curly, dotted or dashed; SGR 58 sets their color independently of text. Strikethrough and overline can appear together with an underline.

Set `cursor.style` to `block`, `bar`, or `underline`. Terminal applications can
override the shape and blink setting with DECSCUSR until they reset it. An
unfocused window shows a steady outline for a visible cursor.

Set `language` to `en` (English), `zh-TW` (Traditional Chinese), `zh-CN` (Simplified Chinese),
or `ja` (Japanese) to choose the interface language. The default, `auto`, uses the first
nonempty value of `LC_ALL`, `LC_MESSAGES`, or `LANG`, with English as the fallback.
In a Chinese locale tag, `Hans` or `Hant` takes precedence over the region: `zh-Hans-TW`
selects Simplified Chinese.

Run `sumie config` in an existing terminal, or press Ctrl+, on Linux or Cmd+,
on macOS to open settings in a new sumie tab. Use Tab or 1–5 to switch
categories and ↑/↓ to select an option. Click a row to select it and click it
again to edit. Press Enter on a shortcut to
record a key combination. The editor names conflicting actions without
replacing their shortcuts. Set `settings-vim-keys = false` to disable the
`h`, `j`, `k`, and `l` controls.

Conflict checks include active default aliases. On Linux, neither recording nor
Ghostty import accepts shortcuts with Super.

Use ←/→ or Enter to edit other options, `/` to search, and `r` to remove
the selected override and reveal the value from a lower-priority include or
the built-in default. sumie saves each change immediately. Press Esc or `q` to quit.
If another sumie save is in progress, try again after it finishes. If the config
symlink changed targets, reopen the edit before saving.

Run `sumie config import ghostty [PATH]` to copy the font, colors and shortcuts
from Ghostty. With no path, Linux reads the first available file in `$XDG_CONFIG_HOME/ghostty`
(default `~/.config/ghostty`), trying `config.ghostty` before `config`. On macOS it reads both
names in reverse order, `config` then `config.ghostty`, from the XDG directory and then from
`~/Library/Application Support/com.mitchellh.ghostty`. An explicit path reads only that file.
sumie fills only unset settings, skips conflicting shortcuts, and lists each
skipped line. The last scalar, palette color per index, or binding per trigger
wins. For `font-family`, the first family after the last reset wins.
A `theme` is read first, so the config overrides it, from an absolute path or by name from
`$XDG_CONFIG_HOME/ghostty/themes` and then Ghostty's installed themes
(`/Applications/Ghostty.app/Contents/Resources/ghostty/themes` on macOS,
`/usr/share/ghostty/themes` on Linux). A missing theme or a `light:…,dark:…` pair is skipped.
Includes and sequence shortcuts are not read.

Run `sumie config show --defaults` for all options. To enable editor completion,
run `sumie config schema > sumie.schema.json` from the config directory.
For font comparisons, `SUMIE_FONT`, `SUMIE_FONT_PX` (logical pixels),
`SUMIE_FONT_WEIGHT`, and `SUMIE_FONT_HINTING` override the file.

## License

[GNU Affero General Public License v3.0 or later](LICENSE) (`AGPL-3.0-or-later`).
