# Configuring sumie

sumie reads one TOML file, the same on Linux and macOS. This page lists every setting, its
type and default, and the commands that read or write the file.

## Where the settings file lives

| Platform | Path |
| --- | --- |
| Linux and macOS | `$XDG_CONFIG_HOME/sumie/sumie.toml` |
| Either, without an absolute `XDG_CONFIG_HOME` | `~/.config/sumie/sumie.toml` |

macOS uses the same path as Linux, not `~/Library/Application Support`.

On a start that finds no file at that path, sumie writes one before it reads its settings.
The file lists every setting with a one-line description and its default, commented out.
The first window then names the file on its top row, with the chord that opens the
settings editor:

```text
Settings: ~/.config/sumie/sumie.toml · ⌘, opens the settings editor
```

sumie never replaces an existing file, even an empty one or a symlink to a missing target.
If it cannot write the file, as on a read-only home directory, it logs a warning and runs
with the defaults.

## Change a setting

Use either entry point:

- **Settings editor.** Press Cmd+, on macOS or Ctrl+, on Linux to open it in a new tab, or
  run `sumie config` in any terminal. Each change is saved to the file at once.
- **The file.** Uncomment a line in `sumie.toml`, change its value and save.

Saving the main file or an included file applies the change without restarting sumie.
Invalid settings leave the previous settings in effect and show the file, line and column
at the top of the window until the next valid save. If the font fails to load, the banner
shows where `font.family` was set. If the settings file is a symlink to a missing file,
creating the target also reloads.

An example that changes the font, the colors and the opacity:

```toml
[font]
family = "JetBrains Mono"
size = 14.0

[colors]
foreground = "#ffffff"
background = "#122738"

[window]
background-opacity = 0.8
```

### The settings editor

The left column shows each setting above its value. An asterisk marks a non-default value. The description shows the TOML key, default and allowed values.
Use Tab, Shift+Tab or 1–5 to switch categories. Select with ↑/↓ or the wheel; PgUp/PgDn move a page. Click once to select and again to edit. Use ←/→ to change a value or Enter to edit inline. Press `/` to search all categories by label, description or TOML key, and `r` to remove
the selected override and reveal the value from a lower-priority include or the built-in
default. Press Esc or `q` to quit. Set `settings-vim-keys = false` to disable the `h`, `j`,
`k` and `l` controls.

Press Enter on a shortcut to record a key combination. The editor names conflicting actions,
including active default aliases, without replacing their shortcuts. On Linux, neither
recording nor Ghostty import accepts shortcuts with Super.

If another sumie save is in progress, try again after it finishes. If the settings symlink
changed targets, reopen the edit before saving.

### Commands

| Command | Result |
| --- | --- |
| `sumie config` | Open the settings editor in this terminal. |
| `sumie config show --defaults` | Print every setting with its default for the installed version. |
| `sumie config schema` | Print the JSON Schema. Save it as `sumie.schema.json` next to `sumie.toml` to get completion in editors that use Taplo; the file's first line, `#:schema ./sumie.schema.json`, points there. |
| `sumie config import ghostty [PATH]` | Copy settings from Ghostty; see [Import from Ghostty](#import-from-ghostty). |

## Settings

Types: *bool* is `true` or `false`; *color* is a string in `#rrggbb` notation; *choice* is one
of the listed strings. A setting that is not in the file takes its default.

### Top level

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `copy-on-select` | bool | `true` | Copy a selection to the clipboard when the mouse button is released; on Linux, also to the primary selection. With `false`, only the copy shortcut copies it. |
| `include` | list of paths | none | Files to read before this one, relative to the file that lists them. Later includes override earlier ones; the including file overrides all of them per key. |
| `language` | choice: `auto`, `en`, `zh-TW`, `zh-CN`, `ja` | `"auto"` | Language of the settings editor and window messages. `auto` uses the first nonempty value of `LC_ALL`, `LC_MESSAGES` or `LANG`, with English as the fallback; in a Chinese tag, `Hans` or `Hant` takes precedence over the region. |
| `minimum-contrast` | number, 1.0–21.0 | `1.1` | Minimum WCAG contrast ratio for text. `1.0` disables the correction. |
| `scrollback-limit` | integer, bytes | `50000000` | Approximate scrollback limit. Lowering it can discard history immediately; `0` clears and disables scrollback. |
| `settings-vim-keys` | bool | `true` | Use `h`, `j`, `k` and `l` in the settings editor in addition to the arrow keys. |

### `[font]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `family` | string | `"monospace"` | Font family of the terminal grid. On macOS, a family that is not installed falls back to the system monospaced font, and a banner names the substitute. |
| `size` | number, above 0 and at most 200 | `15.0` | Text size in points; see [Font size units](#font-size-units). |
| `weight` | integer, 100–900 | platform matching | CSS weight for the primary and fallback fonts. |
| `hinting` | choice: `off`, `light`, `normal` | `"light"` | Glyph grid fitting, which helps legibility on low-DPI displays. |

Bold and italic use the family's matching faces when available and do not change the grid
size.

### `[cursor]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `style` | choice: `block`, `bar`, `underline` | `"block"` | Cursor shape. |
| `blink` | bool | `true` | Blink while the window is focused. |

Terminal programs can override the shape and blink setting with DECSCUSR until they reset
it. An unfocused window shows a steady outline for a visible cursor.

### `[colors]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `foreground` | color | `"#cccccc"` | Default text color. On macOS it also colors the window title. |
| `background` | color | `"#0c0c0c"` | Default terminal background color. |
| `cursor` | color | `"#cccccc"` | Cursor color. Without it, the cursor takes the foreground color. |
| `selection-foreground` | color | `"#cccccc"` | Selected text color. |
| `selection-background` | color | `"#444444"` | Selection background color. |
| `palette` | list of 16 colors | Campbell | ANSI colors 0 through 15, in index order. Set all 16. |

The defaults are Windows Terminal's Campbell palette.

### `[images]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `thumbnail-rows` | integer, 0–65535 | `3` | Maximum height of new natural-size image placements, in rows. `0` disables thumbnails. |

### `[shell]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `integration` | bool | `true` | Report prompts and working directories, and use `xterm-256color` for SSH. |

### `[window]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `padding-x` | integer, 0–65535 | `4` | Left and right padding per pane, in logical pixels. |
| `padding-y` | integer, 0–65535 | `6` | Top and bottom padding per pane, in logical pixels. |
| `padding-color` | choice: `background`, `extend` | `"background"` | `background` fills the padding with the default background. `extend` extends the edge cells' backgrounds into it, as Ghostty's `window-padding-color = extend` does; rows with a default-background cell or a Powerline glyph keep the default background. Either way, the pixels left over after whole cells are split evenly around the grid. |
| `background-opacity` | number, 0.0–1.0 | `0.9` | Opacity of the default background, the padding and the split gutters. Text, the tab bar and backgrounds set by terminal programs keep their colors. Below `1.0` the desktop shows through the window. |
| `titlebar-color` | choice: `background`, `system` | `"background"` | macOS only; see [Title bar](#title-bar-macos). Linux accepts and ignores it. |
| `background-blur` | bool | `true` | Blur what is behind a translucent window. On Linux this needs a Wayland compositor that advertises `ext-background-effect-v1`; otherwise the window stays translucent without blur. macOS uses a private window-server call, as other terminals do. |
| `confirm-close` | bool | `true` | Ask before closing a window, tab or pane that still runs a foreground program; on macOS, Quit asks once for all windows. |

Press `y` to confirm closing; Enter cancels. On macOS this also applies to Cmd+Q and the Quit
menu, but not to logout or shutdown.

### `[scroll]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `smooth` | bool | `true` | Scroll history by pixels with kinetic touchpad motion. `false` scrolls whole rows. |
| `wheel-lines` | integer, 1–255 | `3` | Lines a wheel notch scrolls the history, or arrow keys it sends to programs such as `less`. |

### `[keybinds]`

Each key names an action, and its value is one chord such as `"Ctrl+Shift+T"`. Modifiers are
`Ctrl`, `Alt`, `Shift` and `Super`; `Super` is Command on macOS. Write `+` as `Plus`.
Setting an action replaces all of its built-in chords.

The actions are `copy`, `paste`, `search`, `settings`, `new-tab`, `new-window`, `close-pane`,
`next-tab`, `previous-tab`, `move-tab-left`, `move-tab-right`, `tab-1` to `tab-8`, `last-tab`,
`split-right`, `split-down`, `focus-left`, `focus-right`, `focus-up`, `focus-down`,
`resize-left`, `resize-right`, `resize-up`, `resize-down`, `zoom-pane`, `font-increase`,
`font-decrease`, `font-reset`, `page-up` and `page-down`. `sumie config show --defaults`
lists each with its default chord on the current platform.

## Title bar (macOS)

`window.titlebar-color` sets how the title bar looks:

- `"background"`, the default, paints the title bar with the terminal background at the
  window's opacity and blur, so the title bar and the terminal read as one surface with no
  separator line. The title is centered in the `colors.foreground` color, and the window
  controls take the light or dark appearance that suits the background, whatever the system
  appearance.
- `"system"` keeps the system title bar. On an opaque window it follows the system
  appearance, which is white in light mode. On a translucent window it takes the light or
  dark appearance that suits the background.

Linux leaves window decorations to the compositor and ignores this setting. Changes apply on
save.

## Font size units

`font.size` is in points. On macOS a point is one logical pixel, as in Terminal.app and
Ghostty, so `size = 13` matches 13 pt there. On Linux a point is 1/72 inch at 96 DPI, so
`size = 15` draws 20 logical pixels. Zoom shortcuts change the size by 1 pt and clamp it to
4–200 pt; see [usage](usage.md#font-size).

## Import from Ghostty

`sumie config import ghostty [PATH]` copies the font, colors, padding color and shortcuts
from Ghostty. With no path, Linux reads the first available file in
`$XDG_CONFIG_HOME/ghostty` (default `~/.config/ghostty`), trying `config.ghostty` before
`config`. macOS reads both names in reverse order, `config` then `config.ghostty`, from the
XDG directory and then from `~/Library/Application Support/com.mitchellh.ghostty`. An
explicit path reads only that file.

sumie fills only unset settings, skips conflicting shortcuts and lists each skipped line. The
last scalar, palette color per index or binding per trigger wins. For `font-family`, the
first family after the last reset wins. A `theme` is read first, so the config overrides it,
from an absolute path or by name from `$XDG_CONFIG_HOME/ghostty/themes` and then Ghostty's
installed themes (`/Applications/Ghostty.app/Contents/Resources/ghostty/themes` on macOS,
`/usr/share/ghostty/themes` on Linux). A missing theme or a `light:…,dark:…` pair is skipped.
Includes and sequence shortcuts are not read.

## Environment overrides

For font comparisons, `SUMIE_FONT`, `SUMIE_FONT_PX` (logical pixels), `SUMIE_FONT_WEIGHT`
and `SUMIE_FONT_HINTING` override the file.
