use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize as _;
use toml::de::{DeTable, DeValue, Deserializer};

use crate::{Config, Problem, problem};

pub(crate) const MAX_INCLUDE_DEPTH: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    /// `message` is typed; its `Display` is the English diagnostic.
    #[error("{path}:{line}:{column}: {message}")]
    Invalid {
        path: PathBuf,
        line: usize,
        column: usize,
        message: Problem,
    },
}

/// Path of the primary configuration, if the environment identifies a config directory.
#[must_use]
pub fn user_config_path() -> Option<PathBuf> {
    fn absolute_var(name: &str) -> Option<PathBuf> {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    absolute_var("XDG_CONFIG_HOME")
        .or_else(|| absolute_var("HOME").map(|home| home.join(".config")))
        .map(|dir| dir.join("sumie/sumie.toml"))
}

/// `path` with the home directory written as `~`.
#[must_use]
pub fn shown(path: &Path) -> String {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .and_then(|home| {
            path.strip_prefix(home)
                .ok()
                .map(|rest| Path::new("~").join(rest))
        })
        .unwrap_or_else(|| path.to_owned())
        .display()
        .to_string()
}

/// Load the primary settings and its includes. An absent main file uses defaults.
///
/// # Errors
/// Returns the path of an unreadable file or the first problem in the first invalid file.
pub fn load(path: &Path) -> Result<Config, Error> {
    check(path).map_err(first_error)
}

/// Load like [`load`], but report every problem in the first invalid file, in file order.
///
/// # Errors
/// Returns one or more errors, all from the same file.
pub fn check(path: &Path) -> Result<Config, Vec<Error>> {
    check_visited(path, &mut |_| {})
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn load_visited(path: &Path, visit: &mut impl FnMut(&Path)) -> Result<Config, Error> {
    // The macOS watch child isolates a stalled filesystem read from the GUI.
    #[cfg(target_os = "macos")]
    let result = check_with(path, visit, &mut |path| fs::read_to_string(path));
    #[cfg(target_os = "linux")]
    let result = check_visited(path, visit);
    result.map_err(first_error)
}

fn first_error(errors: Vec<Error>) -> Error {
    errors.into_iter().next().expect("errors are never empty")
}

fn check_visited(path: &Path, visit: &mut impl FnMut(&Path)) -> Result<Config, Vec<Error>> {
    check_with(path, visit, &mut |path| read_file(path, None))
}

/// Read a UTF-8 configuration file, optionally with a byte limit.
/// On Unix, open nonblocking and require a regular file, so a FIFO cannot block the caller.
///
/// # Errors
/// Returns an error if opening or reading fails, the file is not UTF-8, or it exceeds the limit.
pub fn read_file(path: &Path, max_bytes: Option<u64>) -> io::Result<String> {
    use io::Read as _;

    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};

        // Check the opened file, so a replacement FIFO cannot block between stat and open.
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
        fs::File::from(open(path, flags, Mode::empty())?)
    };
    #[cfg(not(unix))]
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let Some(max_bytes) = max_bytes else {
        return io::read_to_string(file);
    };
    let mut reader = file.take(max_bytes.saturating_add(1));
    let text = io::read_to_string(&mut reader);
    if reader.limit() == 0 {
        return Err(io::Error::other(format!(
            "configuration exceeds {max_bytes} bytes"
        )));
    }
    text
}

#[cfg(unix)]
pub(super) fn resolve_path(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => absent(path),
        result => result,
    }
}

/// Where a missing file will be created. A link to a missing target is followed, so saving
/// creates the target and the link stays a link.
#[cfg(unix)]
fn absent(path: &Path) -> io::Result<PathBuf> {
    // Linux's symlink traversal limit also bounds a loop here.
    const MAX_LINKS: usize = 40;
    let mut path = std::path::absolute(path)?;
    for _ in 0..MAX_LINKS {
        let target = match fs::read_link(&path) {
            Ok(target) => target,
            // Not a link, or nothing there: this is the file to create.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                ) =>
            {
                return match (path.parent(), path.file_name()) {
                    (Some(parent), Some(name)) => Ok(resolve_path(parent)?.join(name)),
                    _ => Ok(path),
                };
            }
            Err(error) => return Err(error),
        };
        // A relative target is relative to the link's directory; joining keeps an absolute one.
        path = path.parent().unwrap_or(Path::new("")).join(target);
    }
    Err(io::Error::other(format!(
        "{}: more than {MAX_LINKS} symbolic links",
        path.display()
    )))
}

/// Reads a settings file; the editor substitutes the text it is about to write.
pub(crate) type Read<'a> = &'a mut dyn FnMut(&Path) -> io::Result<String>;

pub(crate) fn check_with(
    path: &Path,
    visit: &mut impl FnMut(&Path),
    read: Read<'_>,
) -> Result<Config, Vec<Error>> {
    visit(path);
    match read(path) {
        Ok(text) => load_document(path, &text, &mut Vec::new(), visit, read),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(source) => Err(vec![Error::Read {
            path: path.to_owned(),
            source,
        }]),
    }
}

fn load_document(
    path: &Path,
    text: &str,
    active: &mut Vec<PathBuf>,
    visit: &mut impl FnMut(&Path),
    read: Read<'_>,
) -> Result<Config, Vec<Error>> {
    let syntax = |error: toml::de::Error| {
        let offset = error.span().map_or(0, |span| span.start);
        vec![invalid(
            path,
            text,
            offset,
            Problem::Syntax(error.message().into()),
        )]
    };
    let document = DeTable::parse(text).map_err(syntax)?;
    let problems = problem::audit(document.get_ref());
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|(offset, problem)| invalid(path, text, offset, problem))
            .collect());
    }
    let font_source = font_source(document.get_ref(), path, text);
    let mut file = Config::deserialize(Deserializer::from(document)).map_err(syntax)?;
    file.font_source = font_source;
    let include = std::mem::take(&mut file.include);
    if include.is_empty() {
        return Ok(file);
    }

    if active.is_empty() {
        let identity = fs::canonicalize(path).map_err(|source| {
            vec![Error::Read {
                path: path.to_owned(),
                source,
            }]
        })?;
        active.push(identity);
    }
    let mut merged = Config::default();
    for entry in include {
        let included = path.with_file_name(entry.get_ref());
        visit(&included);
        let at_entry = |problem| vec![invalid(path, text, entry.span().start, problem)];
        let unreadable = |error: io::Error| {
            at_entry(Problem::Read {
                path: included.clone(),
                detail: error.to_string(),
            })
        };
        let identity = fs::canonicalize(&included).map_err(unreadable)?;
        if active.contains(&identity) {
            return Err(at_entry(Problem::IncludeCycle { path: included }));
        }
        if active.len() == MAX_INCLUDE_DEPTH {
            return Err(at_entry(Problem::IncludeDepth));
        }
        let source = read(&included).map_err(unreadable)?;
        active.push(identity);
        merged.overlay(load_document(&included, &source, active, visit, read)?);
        active.pop();
    }
    merged.overlay(file);
    Ok(merged)
}

fn font_source(document: &DeTable<'_>, path: &Path, text: &str) -> Option<(String, usize)> {
    let (_, font) = document.iter().find(|(key, _)| key.get_ref() == "font")?;
    let DeValue::Table(font) = font.get_ref() else {
        return None;
    };
    let (family, _) = font.iter().find(|(key, _)| key.get_ref() == "family")?;
    let file = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    Some((file.into_owned(), line_column(text, family.span().start).0))
}

fn invalid(path: &Path, text: &str, offset: usize, message: Problem) -> Error {
    let (line, column) = line_column(text, offset);
    Error::Invalid {
        path: path.to_owned(),
        line,
        column,
        message,
    }
}

/// The 1-based line and column, in characters, of a byte offset into `text`.
pub(crate) fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let (mut line, mut column) = (1, 1);
    for byte in text.bytes().take(offset) {
        if byte == b'\n' {
            line += 1;
            column = 1;
        } else if byte & 0b1100_0000 != 0b1000_0000 {
            column += 1;
        }
    }
    (line, column)
}
