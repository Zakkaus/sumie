<img src="assets/icons/hicolor/scalable/apps/sumie.svg" alt="" width="96">

# sumie

[繁體中文](README.zh-TW.md)

sumie is a GPU terminal emulator for Linux Wayland and macOS, written in Rust. It uses
libghostty-vt for terminal emulation and wgpu for rendering: Vulkan or OpenGL ES on Linux,
Metal on macOS.

sumie is a preview. Expect rough edges and changes between versions.

## Download

Version 0.1.3:

| Platform | File |
| --- | --- |
| Linux x86_64 | [sumie-0.1.3-x86_64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-x86_64-linux.tar.gz) |
| Linux aarch64 | [sumie-0.1.3-aarch64-linux.tar.gz](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-aarch64-linux.tar.gz) |
| macOS, Apple silicon | [sumie-0.1.3-aarch64-macos.dmg](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/sumie-0.1.3-aarch64-macos.dmg) |

Check the files against [`SHA256SUMS`](https://github.com/Zakkaus/sumie/releases/download/v0.1.3/SHA256SUMS).
Other versions are on the [releases page](https://github.com/Zakkaus/sumie/releases).
[Install](#install) covers setup and the macOS Gatekeeper warning.

![sumie with two tabs and a vertical split: git log and ls output on the left, Chinese, Japanese and Korean text on the right](docs/images/screenshot.png)

## Features

- Runs your login shell on Linux Wayland and Apple silicon macOS.
- Numbered tabs and split panes with directional focus and zoom; Linux also resizes panes from the keyboard.
- Smooth scrollback and search that matches across soft wraps.
- Text selection, clipboard shortcuts and clickable links, with primary selection on supported Wayland compositors.
- In-place input method composition on both platforms. Fractional scaling on supported Wayland compositors.
- Kitty graphics with direct and local shared-memory transfers, animated images and configurable thumbnails.
- Shell integration for bash, zsh and fish, with working-directory inheritance for new tabs and panes.
- Desktop notifications on Wayland and OSC 9;4 progress on both platforms.
- Live-reloading TOML configuration, a settings editor and import of Ghostty fonts, colors and shortcuts.
- English, Traditional Chinese, Simplified Chinese and Japanese interface languages.
- Configurable background opacity and blur, on macOS and on supported Wayland compositors.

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

## Usage

| Action | Linux | macOS |
| --- | --- | --- |
| Copy, paste | Ctrl+Shift+C, Ctrl+Shift+V | Cmd+C, Cmd+V |
| New tab | Ctrl+Shift+T | Cmd+T |
| New window | Ctrl+Shift+N | Cmd+N |
| Split right, split down | Ctrl+Shift+E, Ctrl+Shift+O | Cmd+E, Cmd+O |
| Focus a neighbouring pane | Ctrl+Shift+Arrow | Cmd+Arrow |
| Close the focused pane | Ctrl+Shift+W | Cmd+W |
| Search | Ctrl+Shift+F | Cmd+F |
| Open settings | Ctrl+, | Cmd+, |

[docs/usage.md](docs/usage.md) describes selection, links, search, tabs and panes, font size,
input methods, shell integration, scrolling, mouse reporting and images.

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
padding-color = "background"

[font]
family = "JetBrains Mono"
size = 15.0 # points: 1 px each on macOS, 96 DPI on Linux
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
| `padding-color` | `"background"` | `"background"` fills the padding with the default background. `"extend"` extends the edge cells' backgrounds into it, as Ghostty's `window-padding-color = extend` does; rows with a default-background cell or a Powerline glyph keep the default background. Either way, the pixels left over after whole cells are split evenly around the grid. |
| `background-opacity` | `1.0` | Opacity of the default background, padding and split gutters, from `0.0` (transparent) to `1.0` (opaque). Text, the tab bar and backgrounds set by terminal programs, including the padding beside them under `padding-color = "extend"`, keep their colors. On macOS, a value below `1.0` also makes the window non-opaque so the desktop shows through. |
| `background-blur` | `false` | Blur the background behind a translucent window. On Linux this needs a Wayland compositor that advertises `ext-background-effect-v1`; otherwise the background stays translucent without blur. macOS uses a private window-server call, as other terminals do. |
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

Run `sumie config import ghostty [PATH]` to copy the font, colors, padding color and shortcuts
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
