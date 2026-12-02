use ratatui_core::{
    backend::{Backend, ClearType, WindowSize},
    buffer::Cell as Pixel,
    layout::{Position, Size},
    style::{Color, Modifier},
    terminal::Terminal as Display,
};
use std::fmt::Write as _;
use std::{cell::Cell, io, os::unix::net::UnixStream, panic, sync::Once};
use unicode_width::UnicodeWidthStr as _;

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr},
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM, SIGTSTP, SIGWINCH},
    iterator::{backend::SignalDelivery, exfiltrator::SignalOnly},
    low_level::emulate_default_handler,
};

use crate::{
    input::Decoder,
    model::{Mode, Model},
    ui::View,
};

const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h\x1b[>0u\x1b[2J\x1b[H";
const LEAVE: &[u8] = b"\x1b[0m\x1b[<u\x1b[?1006l\x1b[?1000l\x1b[?1049l\x1b[?25h";
const RECORD: &[u8] = b"\x1b[=3u";
const BROWSE: &[u8] = b"\x1b[=0u";
// A lone Esc must be distinguishable from an arrow sequence split by SSH jitter.
const ESC_TIMEOUT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 100_000_000,
};

thread_local! {
    static ORIGINAL: Cell<Option<Termios>> = const { Cell::new(None) };
}

#[derive(Default)]
struct Terminal {
    output: String,
    cursor: Position,
}

impl Terminal {
    fn enter() -> io::Result<Self> {
        install_panic_hook();
        let stdin = io::stdin();
        let original = tcgetattr(&stdin)?;
        let mut raw = original.clone();
        raw.make_raw();
        ORIGINAL.set(Some(original));
        let terminal = Self::default();
        tcsetattr(&stdin, OptionalActions::Now, &raw)?;
        write(ENTER)?;
        Ok(terminal)
    }
}

impl Backend for Terminal {
    type Error = io::Error;
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Pixel)>,
    {
        let mut last = None;
        let mut next = None;
        for (x, y, cell) in content {
            if next != Some((x, y)) {
                write!(self.output, "\x1b[{};{}H", y + 1, x + 1).unwrap();
            }
            let style = (cell.fg, cell.bg, cell.modifier);
            if last != Some(style) {
                self.output.push_str("\x1b[0");
                for (code, color) in [(38, cell.fg), (48, cell.bg)] {
                    if let Color::Rgb(r, g, b) = color {
                        write!(self.output, ";{code};2;{r};{g};{b}").unwrap();
                    }
                }
                for (flag, sgr) in [
                    (Modifier::BOLD, ";1"),
                    (Modifier::DIM, ";2"),
                    (Modifier::UNDERLINED, ";4"),
                ] {
                    if cell.modifier.contains(flag) {
                        self.output.push_str(sgr);
                    }
                }
                self.output.push('m');
                last = Some(style);
            }
            self.output.push_str(cell.symbol());
            let end = x.saturating_add(u16::try_from(cell.symbol().width()).unwrap_or(1));
            next = Some((end, y));
            self.cursor = Position::new(end, y);
        }
        Ok(())
    }
    fn flush(&mut self) -> io::Result<()> {
        write(self.output.as_bytes())?;
        self.output.clear();
        Ok(())
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.output.push_str("\x1b[?25l");
        Ok(())
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.output.push_str("\x1b[?25h");
        Ok(())
    }
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, p: P) -> io::Result<()> {
        self.cursor = p.into();
        let Position { x, y } = self.cursor;
        write!(self.output, "\x1b[{};{}H", y + 1, x + 1).unwrap();
        Ok(())
    }
    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }
    fn clear_region(&mut self, region: ClearType) -> io::Result<()> {
        self.output.push_str(match region {
            ClearType::All => "\x1b[2J",
            ClearType::AfterCursor => "\x1b[J",
            ClearType::BeforeCursor => "\x1b[1J",
            ClearType::CurrentLine => "\x1b[2K",
            ClearType::UntilNewLine => "\x1b[K",
        });
        Ok(())
    }
    fn size(&self) -> io::Result<Size> {
        Ok(window_size()?.columns_rows)
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        window_size()
    }
}
fn window_size() -> io::Result<WindowSize> {
    let s = tcgetwinsize(io::stdout())?;
    let cells = |n, fallback| if n == 0 { fallback } else { n };
    Ok(WindowSize {
        columns_rows: Size::new(cells(s.ws_col, 80), cells(s.ws_row, 24)),
        pixels: Size::new(s.ws_xpixel, s.ws_ypixel),
    })
}

impl Drop for Terminal {
    fn drop(&mut self) {
        restore();
    }
}

fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            restore();
            previous(info);
        }));
    });
}

fn restore() {
    if let Ok(Some(original)) = ORIGINAL.try_with(Cell::take) {
        let _ = tcsetattr(io::stdin(), OptionalActions::Now, &original);
        let _ = write(LEAVE);
    }
}

// Bypass stdout's buffered lock, which may already be borrowed when the panic hook runs.
fn write(mut bytes: &[u8]) -> io::Result<()> {
    let stdout = io::stdout();
    while !bytes.is_empty() {
        match rustix::io::write(&stdout, bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

type Signals = SignalDelivery<UnixStream, SignalOnly>;

pub(crate) fn run(model: &mut Model) -> io::Result<()> {
    let (reader, writer) = UnixStream::pair()?;
    let mut signals = Signals::with_pipe(
        reader,
        writer,
        SignalOnly,
        [SIGINT, SIGTERM, SIGHUP, SIGWINCH, SIGTSTP],
    )?;
    event_loop(model, &mut signals, Display::new(Terminal::enter()?)?)
}

fn event_loop(
    model: &mut Model,
    signals: &mut Signals,
    mut terminal: Display<Terminal>,
) -> io::Result<()> {
    let stdin = io::stdin();
    let mut decoder = Decoder::default();
    let mut view = View::default();
    let mut bytes = [0; 512];
    let mut dirty = true;
    loop {
        if dirty {
            let recording = matches!(model.mode, Mode::Record);
            if recording != decoder.recording {
                write(if recording { RECORD } else { BROWSE })?;
                decoder.recording = recording;
            }
            terminal.draw(|frame| view.draw(model, frame))?;
            dirty = false;
        }
        let mut fds = [
            PollFd::new(signals.get_read(), PollFlags::IN),
            PollFd::new(&stdin, PollFlags::IN),
        ];
        match poll(
            &mut fds,
            decoder.needs_escape_timeout().then_some(&ESC_TIMEOUT),
        ) {
            Ok(0) => {
                if let Some(key) = decoder.escape_timeout() {
                    if !view.key(model, key) {
                        return Ok(());
                    }
                    dirty = true;
                }
                continue;
            }
            Err(Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        if !fds[0].revents().is_empty() {
            let mut suspend = false;
            for signal in signals.pending() {
                match signal {
                    SIGTSTP => suspend = true,
                    SIGWINCH => (),
                    _ => return Ok(()),
                }
            }
            if suspend {
                drop(terminal);
                emulate_default_handler(SIGTSTP)?;
                terminal = Display::new(Terminal::enter()?)?;
                decoder = Decoder::default();
            }
            dirty = true;
            continue;
        }
        let input = fds[1].revents();
        if input.contains(PollFlags::IN) {
            let n = match rustix::io::read(&stdin, &mut bytes) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
            };
            for key in bytes[..n].iter().filter_map(|&byte| decoder.push(byte)) {
                if !view.key(model, key) {
                    return Ok(());
                }
                dirty = true;
            }
        } else if !input.is_empty() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
