# Using sumie

[繁體中文](usage.zh-TW.md)

## Selection and clipboard

On Linux Wayland, drag with the left mouse button to select text. When the program does not track the mouse, double-click to select a word or full URL, or triple-click to select a logical line including soft wraps. Drag after a double- or triple-click to extend the selection by words or lines. Releasing the button copies the selection to the clipboard and, if the compositor supports it, to primary selection; set `copy-on-select = false` to copy only with the shortcut. Ctrl+Shift+C copies to the clipboard again, and Ctrl+Shift+V pastes from it.

Middle-click in a terminal pane to paste the primary selection. If the program tracks the mouse, it receives the middle click instead. Without the Wayland primary-selection protocol, middle-click paste is disabled.

When bracketed paste is off, pasting text with a line break into the terminal asks for confirmation because the text may run as commands. Press Enter or `y` to confirm the paste. Escape and `n` cancel either prompt.

If a terminal paste does not fit in the input queue, sumie shows a localized banner without the clipboard text and sends none of the paste to the terminal program.

## Text attributes

SGR 2 dims the foreground to 50% opacity. Underlines can be single, double, curly, dotted or dashed; SGR 58 sets their color independently of text. Strikethrough and overline can appear together with an underline.

## Links

On Wayland, OSC 8 links have a faint dotted underline unless the terminal program sets its own. Detected URLs, and absolute or `~/` paths that exist on this machine, get a dotted underline on hover. Hold Ctrl for a hand pointer; the link hint becomes solid across soft wraps, without changing any underline set by the program. Ctrl+click opens the link on release without changing the selection; Ctrl+drag to another cell selects text instead. Both gestures work even when the terminal program tracks the mouse. Sumie passes the URI, or the path without a trailing `:line`, to `xdg-open` and rejects relative paths, remote `file:` URLs, unrecognized schemes, and URIs containing control characters or bidirectional formatting marks.

If an OSC 8 link's label differs from its target, hold Ctrl over it to see the target URI in the pane's banner row.

## Search

Press Ctrl+Shift+F (Cmd+F on macOS) to search the screen and scrollback. Search treats wrapped rows as one line and ignores case unless the query contains an uppercase letter. Matches are numbered from oldest to newest. Enter or F3 selects an older match; hold Shift to select a newer one. Escape closes search without moving the viewport.
New output stays visible when the viewport is at the bottom. Typing in the terminal returns to the bottom.

In the search field, Ctrl+A selects the query. Typing or pasting replaces the selection; Backspace deletes it or removes one grapheme. Left and Right move the caret one grapheme; Home and End move to the start or end of the query. Ctrl+Backspace deletes the previous word. Ctrl+V or Shift+Insert pastes from the clipboard, replacing each line break with a space.

## Tabs and panes

On Wayland, Ctrl+Shift+T opens a tab. Ctrl+Shift+E splits the focused pane to the right; Ctrl+Shift+O splits it down. On both platforms, new tabs and panes inherit the focused pane's last reported local directory (OSC 7) if it still exists, or start in `$HOME` otherwise.

Ctrl+Shift+N on Wayland and Cmd+N on macOS open a new window. On macOS, choosing New Window from the application menu or from the Dock icon's right-click menu also opens one. On Linux each window is a separate sumie process. On macOS every window belongs to one process, so sumie has one Dock icon, and the Window menu lists every window. Closing a window leaves the others open. Its first shell starts in the directory a new tab would use. Otherwise the first shell in a window starts in `DIR` when sumie starts with `--working-directory DIR`, or else in the directory sumie was started in, so a file manager's Open Terminal Here opens it in that folder. When sumie starts in the root directory, as an app opened from the macOS Finder does, the shell starts in `$HOME`.

Click a pane to focus it. Outside search, Ctrl+Shift+Arrow focuses a neighbour by default. With that binding active, the chord sends no input to the program, even in a single-pane tab. Shortcut recording sends the press to the settings editor instead. In search, the default left and right chords move the caret.

Drag a divider or press Ctrl+Shift+Alt+Arrow to move it. Ctrl+Shift+Z shows the focused pane at the full tab size; press it again to restore the split. Ctrl+Shift+W closes the focused pane, as does exiting its shell. Its sibling takes the freed space. Closing the last pane closes the tab; closing the last tab closes the window.

Ctrl+Tab or Ctrl+PageDown selects the next tab; Ctrl+Shift+Tab or Ctrl+PageUp selects the previous one. Alt+1 through Alt+8 select tabs by position, and Alt+9 selects the last tab. Ctrl+Shift+PageUp and Ctrl+Shift+PageDown move the active tab left and right.

The bar appears when a second tab opens. Click a numbered tab or scroll over the bar to switch tabs. When titles no longer fit at a readable width, the strip scrolls to keep the active tab in view. Click **+** after the last visible tab to open a tab. A dot next to a title means the tab received output in the background; selecting the tab clears the dot. To close a tab, middle-click it or click **×** on the active or hovered tab.

## Font size

Press Ctrl+= or Ctrl++ to increase the terminal font size by 1 pt, or Ctrl+- to decrease it. The shortcuts clamp zoom to 4–200 pt. All tabs in the window share the size, and the grid reflows without resizing the window. Ctrl+0 restores the configured size, as does changing `[font].size` in the config file.

## macOS

On macOS, the terminal uses Metal and reads the same `sumie.toml` as on Linux. Use Cmd+C and Cmd+V to copy and paste. Cmd+T opens a tab and Cmd+N a window; Cmd+E splits right and Cmd+O splits down. Cmd+W closes the focused pane. Use Cmd+= and Cmd+- to zoom and Cmd+0 to restore the font size. Cmd+1 through Cmd+8 select tabs by position; Cmd+9 selects the last tab. Cmd+Arrow moves between panes, and Cmd+Shift+Return toggles pane zoom.

Releasing a drag copies the selection to the clipboard, and Cmd+C copies it again; set `copy-on-select = false` to copy only with Cmd+C. Cmd+click opens a link. When the program tracks the mouse, hold Option to send it a left-button drag instead of selecting. Left Option is Meta for keyboard input; right Option types the layout's characters, including dead keys. Input methods compose in place.

Right-click or Control-click a pane for its context menu. When the pane has a selection, the menu offers Look Up and Translate for the selected text, Copy, Paste, and the Services submenu, as a macOS text view does; otherwise it offers Paste. Sumie titles Copy and Paste in the interface language; macOS titles the rest. When the program tracks the mouse, it receives the right-click instead, and a Control-click reaches it like any other click.

## Motion, scaling and input methods

On macOS, the system's Reduce Motion setting switches history scrolling to whole lines without coasting. On Wayland, in-place input method composition and fractional scaling are available when the compositor supports them.

Uncommitted terminal input has an underline and continues on the next row at the right edge, as the committed text will; on the bottom row the edge cuts it off. If the input method selects a clause, sumie swaps that clause's foreground and background colors instead. Only committed text reaches the terminal program.

## Terminfo and shell integration

On first launch, sumie uses ncurses `tic` to install `xterm-sumie` under `$XDG_DATA_HOME/sumie/terminfo` (default: `~/.local/share/sumie/terminfo`). It recompiles the entry if it is missing or the bundled source changes. If it cannot install the entry, it starts the shell with `TERM=xterm-256color` instead.

For bash, zsh and fish login shells, sumie installs scripts under `$XDG_DATA_HOME/sumie/shell-integration` without editing your startup files. They mark prompts and commands (OSC 133) and report the working directory (OSC 7). Before each prompt they turn off mouse and focus reporting, which a program such as tmux leaves on when an SSH connection drops. The `ssh` wrapper sets `TERM=xterm-256color` for SSH only and requests `COLORTERM` and `TERM_PROGRAM` forwarding. The server must allow these variables through `AcceptEnv`. The `sudo` wrapper passes `TERMINFO`, which sudo otherwise drops, so programs run as root find `xterm-sumie`; `sudo -e` runs unchanged. Set `integration = false` in `[shell]` to skip injection and leave `ssh` and `sudo` unchanged. Child processes also get `FORCE_HYPERLINK=1` unless it is already set, so tools that detect hyperlink support by terminal name, such as Claude Code, emit OSC 8 links.

## Clipboard writes, titles and notifications

On both platforms, the active pane's program can use OSC 52 to write up to 1 MiB of decoded data to the standard clipboard while the window has keyboard focus. On macOS the data must be UTF-8. Sumie denies OSC 52 reads. OSC 0 and OSC 2 update the window title after removing control and Unicode format characters. CSI 22 and CSI 23 save and restore it on a ten-entry stack.

On Wayland, programs can send desktop notifications from panes that are not visible in a focused window. On both platforms, OSC 9;4 shows progress in the tab bar, or along the top edge of the window if only one tab is open.

## Scrolling

The wheel and touchpad scroll history smoothly in whole device pixels, and a touchpad keeps coasting for a moment after you lift your fingers. History scrolls in whole lines when search or a configuration banner is showing in the focused pane, or when `smooth = false` is set in `[scroll]` (default `true`). A wheel notch scrolls `wheel-lines` lines, set in `[scroll]` (default 3). If the program tracks the mouse, it receives wheel reports instead. Otherwise, in alternate-screen programs such as `less`, the wheel sends that many arrow keys per notch when mode 1007 is enabled (the default). The selection stays on its text while you scroll or new output pushes it into the history, so Cmd+C (Ctrl+Shift+C on Linux) still copies it; it clears when output changes that text, when the history limit discards it, when the window resizes, or when you scroll during a drag. A selection made before a full-screen program such as `less` opens is hidden while it runs and returns when it exits.

## Mouse reporting

When a program tracks the mouse, click to send it a press and release. Drag to select terminal text without sending mouse reports. Hold Alt (Option on macOS) to send the drag to the program without the Alt modifier. Only the program can scroll its text, so turning the wheel or dragging above or below the text during a selection drag gives the drag, starting from where you pressed, to a program that takes drags and shows its own text rather than sumie history: tmux, for one, then selects as it scrolls and copies on release, reaching the clipboard through OSC 52 when its `set-clipboard` option allows it.
On Linux, Ctrl+Alt with the left button stays in the terminal, even for a click. On macOS, Ctrl+Option still sends the gesture to the program with Ctrl.

## Images

Programs can display PNG, RGB and RGBA images with the Kitty graphics protocol. Direct transfers work on both platforms, including over SSH. Local file transfers (`t=f` and `t=t`) are Linux-only and accept regular files up to 320 MiB on tmpfs, ramfs or devtmpfs under `/tmp` or `/dev/shm`. Paths must be absolute, with no symlinks or hard links. Sumie does not delete the source file for either transfer type; the sender must remove it after the reply. Use a direct transfer for images elsewhere, including on a disk-backed `/tmp`.

On Linux and macOS, Kitty clients can send images in POSIX shared memory (`t=s`). Sumie accepts objects up to 320 MiB and unlinks the name after reading. For local playback with mpv 0.40 or later (0.42 or later on macOS, where earlier versions send the name without its slash), run `mpv --vo=kitty --vo-kitty-use-shm=yes FILE`. Over SSH, use `mpv --vo=kitty --vo-kitty-use-shm=no FILE` to send the pixels directly. Thumbnails and their enlarged viewers show the current animation frame.

On the primary screen, inline images taller than three rows appear as thumbnails. The terminal leaves the size unchanged on the alternate screen or when the program specifies a size, manages the cursor itself, or uses relative placements or Unicode placeholders. Click a thumbnail to fit it to the pane, even when the program tracks the mouse. Press Esc or click the viewer to close it.

Set `thumbnail-rows` in `[images]` to change the limit for new images. Use `thumbnail-rows = 0` with `timg --grid`: on the primary screen, its grid layout assumes natural image sizes even though it uses inline placements.
