//! The helper child: one request on this build's board, then exit.

use std::{
    io::{self, ErrorKind, Read as _, Write as _},
    os::{fd::AsFd as _, unix::net::UnixStream},
    process, thread,
};

use sumie_macos::pasteboard::{self, Board};

#[cfg(any(test, feature = "macos-ci"))]
use super::BOARD_ENV;
use super::LIMIT;
use crate::{
    Result,
    reload::frame::{self, Decoder, Frame, Kind},
};

/// The helper child's entry: serve one request on this build's board.
pub(crate) fn run_child() -> Result<()> {
    #[cfg(feature = "macos-ci")]
    let board = select_board(std::env::var(BOARD_ENV).ok().as_deref())?;
    #[cfg(not(feature = "macos-ci"))]
    let board = Board::General;
    serve_child(&board)
}

/// A `macos-ci` build's board: the one `env`, the value of [`BOARD_ENV`], names. Never the
/// general board: without a name there is no board to serve.
#[cfg(any(test, feature = "macos-ci"))]
pub(super) fn select_board(env: Option<&str>) -> Result<Board> {
    let name = env
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("{BOARD_ENV} must name the pasteboard a macos-ci build serves"))?;
    Ok(Board::named(name)?)
}

/// Serve one request in the helper child. Its stdin is the app's socket.
pub(super) fn serve_child(board: &Board) -> Result<()> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let Some(request) = receive(&socket)? else {
        // Cancelled before the request was whole.
        return Ok(());
    };
    // The app writes nothing more, so a read returns only at its EOF, even while the board
    // waits for a provider.
    let cancel = socket.try_clone()?;
    thread::Builder::new()
        .name("sumie-pasteboard-cancel".into())
        .spawn(move || {
            let _ = (&cancel).read(&mut [0]);
            process::exit(0);
        })?;
    let (kind, body) = match request.kind {
        Kind::Read => match pasteboard::read(board) {
            None => (Kind::Empty, String::new()),
            Some(text) if text.is_empty() => (Kind::Empty, String::new()),
            Some(text) if text.len() > LIMIT => (Kind::TooLarge, String::new()),
            Some(text) => (Kind::Text, text),
        },
        Kind::Write | Kind::Clear => {
            let text = (request.kind == Kind::Write)
                .then(|| String::from_utf8(request.body))
                .transpose()?;
            let written = pasteboard::write(board, text.as_deref());
            (
                if written {
                    Kind::Written
                } else {
                    Kind::Refused
                },
                String::new(),
            )
        }
        kind => return Err(format!("unexpected pasteboard request {kind:?}").into()),
    };
    match (&socket).write_all(&frame::encode(kind, body.as_bytes())) {
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => Ok(result?),
    }
}

/// Read the one request frame; `None` at an EOF before it is whole.
fn receive(mut socket: &UnixStream) -> Result<Option<Frame>> {
    let mut decoder = Decoder::default();
    let mut frames = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        match socket.read(&mut buffer) {
            Ok(0) => return Ok(None),
            Ok(read) => {
                decoder.feed(&buffer[..read], &mut frames)?;
                if let Some(request) = frames.pop() {
                    return Ok(Some(request));
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => (),
            Err(error) => return Err(error.into()),
        }
    }
}
