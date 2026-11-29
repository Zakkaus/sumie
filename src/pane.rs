mod mouse;

use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::time::Instant;

use sumie_core::{KeyAction, KeyModifiers, Pane, PaneCommand, PaneEffect};
use sumie_pty::{Pty, Size, SpawnOptions};
use sumie_vt::{KeyEncoder, KeyEvent, Snapshot, Terminal};

use crate::Result;
use crate::login::Environment;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use crate::login::request_environment;

const XTVERSION: &str = concat!("sumie ", env!("CARGO_PKG_VERSION"));

pub(crate) struct LocalPane {
    pub(crate) terminal: Terminal,
    encoder: KeyEncoder,
    mouse: mouse::Mouse,
    pub(crate) pty: Pty,
}

impl LocalPane {
    pub(crate) fn login(
        environment: &Environment,
        size: Size,
        cell: [u32; 2],
        config: &sumie_config::Config,
        cwd: &std::path::Path,
    ) -> Result<Self> {
        let login = environment.login(config.shell.integration());
        let mut options = SpawnOptions::new(login.command(), &login.env, size);
        options.cwd = Some(cwd);
        Self::spawn(options, cell, config)
    }

    pub(crate) fn settings(
        program: &std::ffi::OsStr,
        environment: &Environment,
        size: Size,
        cell: [u32; 2],
        config: &sumie_config::Config,
        cwd: &std::path::Path,
    ) -> Result<Self> {
        let args = ["config".into()];
        let command = sumie_pty::Command::Argv {
            program,
            args: &args,
        };
        let mut options = SpawnOptions::new(command, environment.vars(), size);
        options.cwd = Some(cwd);
        Self::spawn(options, cell, config)
    }

    pub(crate) fn spawn(
        options: SpawnOptions<'_>,
        cell: [u32; 2],
        config: &sumie_config::Config,
    ) -> Result<Self> {
        let size = options.size;
        let mut terminal = Terminal::new(size.cols, size.rows)?;
        let term = options.env.get(std::ffi::OsStr::new("TERM"));
        terminal.set_identity(XTVERSION, term.map_or(&[], |term| term.as_encoded_bytes()))?;
        terminal.set_scrollback_bytes(config.scrollback_limit())?;
        terminal.set_thumbnail_rows(config.images.thumbnail_rows());
        set_colors(&mut terminal, &config.colors)?;
        set_cursor_defaults(&mut terminal, config.cursor)?;
        terminal.resize_pixels(size.cols, size.rows, cell)?;
        let mouse = mouse::Mouse::new(&terminal, [size.cols, size.rows], cell)?;
        Ok(Self {
            terminal,
            encoder: KeyEncoder::new()?,
            mouse,
            pty: Pty::spawn(options)?,
        })
    }

    /// Returns the bytes written to the terminal (non-zero means the snapshot needs refreshing)
    /// and whether output reached EOF. With `until`, waits for EOF until then.
    pub(crate) fn drain_output(&mut self, until: Option<Instant>) -> Result<(usize, bool)> {
        self.pty.clear_output_wake()?;
        let mut drained = 0;
        let mut eof = false;
        // Any chunks beyond the queue's initial capacity were sent after clear_output_wake
        // and come with a fresh wake. Yield to other panes even if this writer never stops.
        let mut slots = 0..=sumie_pty::OUTPUT_SLOTS;
        loop {
            let next = match until {
                Some(at) if Instant::now() < at => self
                    .pty
                    .recv_output_until(at)
                    .map_err(|end| end == RecvTimeoutError::Disconnected),
                None if slots.next().is_some() => self
                    .pty
                    .try_recv_output()
                    .map_err(|end| end == TryRecvError::Disconnected),
                _ => break,
            };
            match next {
                Ok(chunk) => {
                    if !chunk.is_empty() {
                        self.terminal.write(&chunk);
                        drained += chunk.len();
                    }
                }
                Err(end) => {
                    eof = end;
                    break;
                }
            }
        }
        if drained > 0 {
            self.mouse.sync(&self.terminal)?;
        }
        self.drain_replies();
        Ok((drained, eof))
    }

    /// Apply reloaded default colors and send a mode 2031 notification at once.
    pub(crate) fn recolor(&mut self, colors: &sumie_config::Colors) -> Result<()> {
        set_colors(&mut self.terminal, colors)?;
        self.drain_replies();
        Ok(())
    }

    fn drain_replies(&mut self) {
        self.terminal.drain_replies(|bytes| {
            if let Err(error) = self.pty.enqueue_input(bytes) {
                tracing::warn!(%error, "dropped terminal protocol reply");
            }
        });
    }

    fn follow_input(&mut self) -> Result<PaneEffect> {
        if self.terminal.at_bottom()? {
            return Ok(PaneEffect::None);
        }
        self.terminal.scroll_bottom()?;
        self.mouse.state.reset_clicks();
        Ok(PaneEffect::ViewportChanged)
    }
}

pub(crate) fn set_colors(terminal: &mut Terminal, colors: &sumie_config::Colors) -> Result<()> {
    terminal.set_colors(
        colors.foreground(),
        colors.background(),
        colors.cursor(),
        &colors.palette(),
    )?;
    Ok(())
}

pub(crate) fn set_cursor_defaults(
    terminal: &mut Terminal,
    cursor: sumie_config::Cursor,
) -> Result<()> {
    let style = match cursor.style() {
        sumie_config::CursorStyle::Block => sumie_vt::CursorStyle::Block,
        sumie_config::CursorStyle::Bar => sumie_vt::CursorStyle::Bar,
        sumie_config::CursorStyle::Underline => sumie_vt::CursorStyle::Underline,
    };
    terminal.set_cursor_defaults(style, cursor.blink())?;
    Ok(())
}

impl Pane for LocalPane {
    type Snapshot = Snapshot;
    type Error = crate::Error;

    fn command(&mut self, command: PaneCommand<'_>) -> Result<PaneEffect> {
        match command {
            PaneCommand::Key {
                physical,
                modifiers,
                action,
                text,
                unshifted,
            } => {
                let event = KeyEvent {
                    key: physical.ghostty_key(),
                    modifiers: modifier_bits(modifiers),
                    consumed_modifiers: consumed_bits(modifiers),
                    action: match action {
                        KeyAction::Press => sumie_vt::KeyAction::Press,
                        KeyAction::Repeat => sumie_vt::KeyAction::Repeat,
                        KeyAction::Release => sumie_vt::KeyAction::Release,
                    },
                    text,
                    unshifted,
                };
                let bytes = self.encoder.encode(&self.terminal, &event)?;
                if !bytes.is_empty() {
                    self.pty.enqueue_input(bytes)?;
                    if matches!(action, KeyAction::Release) {
                        return Ok(PaneEffect::None);
                    }
                    // Ghostty emits printable text literally and Kitty key reports as CSI.
                    let reported = matches!(action, KeyAction::Press)
                        && bytes.starts_with(b"\x1b[")
                        && self.terminal.reports_key_events()?;
                    let effect = self.follow_input()?;
                    return Ok(if reported {
                        PaneEffect::ReportedPress {
                            viewport_changed: matches!(effect, PaneEffect::ViewportChanged),
                        }
                    } else {
                        effect
                    });
                }
            }
            PaneCommand::Mouse(event) => return self.pointer(event),
            PaneCommand::ScrollPage { up } => return self.scroll_page(up),
            PaneCommand::Focus(focused) => {
                let report = self.terminal.encode_focus(focused)?;
                if !report.is_empty() {
                    self.pty.enqueue_input(&report)?;
                }
            }
            PaneCommand::Text(bytes) if !bytes.is_empty() => {
                self.pty.enqueue_input(bytes)?;
                return self.follow_input();
            }
            PaneCommand::Text(_) => (),
            PaneCommand::Paste(text) => {
                self.pty.enqueue_input(&self.terminal.encode_paste(text)?)?;
                return self.follow_input();
            }
            PaneCommand::Copy(range) => {
                return Ok(PaneEffect::Copied(self.terminal.selection_text(range)?));
            }
            PaneCommand::Resize {
                cols,
                rows,
                px: [width_px, height_px],
                cell_px,
            } => {
                self.terminal.resize_pixels(cols, rows, cell_px)?;
                self.mouse.resize([cols, rows], cell_px);
                self.pty.resize(Size {
                    cols,
                    rows,
                    width_px,
                    height_px,
                })?;
                self.drain_replies();
            }
            PaneCommand::Close => self.pty.close()?,
        }
        Ok(PaneEffect::None)
    }

    fn snapshot(&mut self) -> Result<Snapshot> {
        Ok(self.terminal.render_snapshot()?)
    }

    fn primary_screen(&self) -> Result<bool> {
        Ok(!self.terminal.alternate_screen()?)
    }
}

/// `GhosttyMods`: the six modifiers in bits 0 to 5, then `GHOSTTY_MODS_ALT_SIDE` (right).
fn modifier_bits(modifiers: KeyModifiers) -> u16 {
    [
        modifiers.shift,
        modifiers.control,
        modifiers.alt,
        modifiers.super_key,
        modifiers.caps_lock,
        modifiers.num_lock,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |bits, (index, active)| {
        bits | (u16::from(active) << index)
    }) | (u16::from(modifiers.alt && modifiers.right_alt) << 8)
}

/// The modifiers the layout already applied to the key's text: right Option on macOS.
fn consumed_bits(modifiers: KeyModifiers) -> u16 {
    u16::from(modifiers.alt && modifiers.alt_consumed) << 2
}
