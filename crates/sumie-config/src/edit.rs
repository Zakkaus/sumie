//! Settings write-back: the file that defines a key, rebasing over foreign saves, validation.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use toml::{Table, Value, de::DeTable, de::DeValue};
use toml_edit::{DocumentMut, Item, TableLike};

use crate::{
    Error, Problem,
    load::{self, MAX_INCLUDE_DEPTH},
    settings,
    write::{self, Refusal, Replaced, Snapshot},
};

mod values;
pub use values::EditValues;

/// Parse an array typed in the settings editor. The loader validates its elements when saved.
#[must_use]
pub fn parse_list(input: &str) -> Option<Value> {
    input.parse().ok().filter(Value::is_array)
}

/// Encode an array for editing with quoted paths or colors.
#[must_use]
pub fn format_list(value: &Value) -> String {
    to_edit(value).to_string()
}

/// Attempts after the first when the file changes between staging and the rename.
const RESTARTS: usize = 3;

/// Why a settings edit did not complete. Only [`WriteError::Unconfirmed`] follows a rename;
/// in every other case the file is unchanged.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// Another program changed `key` after the snapshot was read.
    #[error("{path}: {key} was changed by another program")]
    Conflict { path: PathBuf, key: String },
    /// The files fail to load, or the edit would add a problem; these are the problems.
    #[error("{}", .0.first().map(ToString::to_string).unwrap_or_default())]
    Invalid(Vec<Error>),
    #[error("cannot write {path}: {reason}")]
    Refused { path: PathBuf, reason: Refusal },
    /// Another save is in progress or the file kept changing before replacement.
    #[error("{path} is busy; try saving again")]
    Busy { path: PathBuf },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    /// The file was replaced, but syncing its directory or reading it back failed or read
    /// other bytes, so the edit may not be on disk. Re-read the file before trusting it.
    #[error("{path} was replaced but could not be confirmed: {source}")]
    Unconfirmed { path: PathBuf, source: io::Error },
}

/// The file whose value of `key` the loader uses: `main` if it sets the key, otherwise the last
/// include that does, recursively. A key no file sets belongs to `main`.
#[must_use]
pub fn winner(main: &Path, key: &str) -> PathBuf {
    walk_sources(main, &mut Vec::new(), &mut |snapshot, table| {
        lookup(&table, key).map(|_| snapshot.path)
    })
    .unwrap_or_else(|| main.to_owned())
}

/// [`winner`] and the line in it that sets `key`; no line when no file sets `key`.
#[must_use]
pub fn locate(main: &Path, key: &str) -> (PathBuf, Option<usize>) {
    walk_sources(main, &mut Vec::new(), &mut |snapshot, table| {
        lookup(&table, key)?;
        let line = key_line(&snapshot.bytes, key);
        Some((snapshot.path, line))
    })
    .unwrap_or_else(|| (main.to_owned(), None))
}

/// The line of `key`'s name in a file that sets it.
fn key_line(bytes: &[u8], key: &str) -> Option<usize> {
    let text = std::str::from_utf8(bytes).ok()?;
    let document = DeTable::parse(text).ok()?;
    let mut table = document.get_ref();
    let mut names = key.split('.').peekable();
    while let Some(name) = names.next() {
        let (found, value) = table.iter().find(|(found, _)| found.get_ref() == name)?;
        if names.peek().is_none() {
            return Some(load::line_column(text, found.span().start).0);
        }
        let DeValue::Table(inner) = value.get_ref() else {
            return None;
        };
        table = inner;
    }
    None
}

// The editor needs the same winner for display, conflict detection, and write-back, even
// when a parseable file has a locally invalid setting that the user can repair.
fn walk_sources<T>(
    path: &Path,
    active: &mut Vec<PathBuf>,
    visit: &mut impl FnMut(Snapshot, Table) -> Option<T>,
) -> Option<T> {
    if active.len() == MAX_INCLUDE_DEPTH {
        return None;
    }
    let snapshot = Snapshot::read(path).ok()?;
    if active.contains(&snapshot.real_path) {
        return None;
    }
    let table = parse(&snapshot.bytes).unwrap_or_default();
    let children: Vec<_> = includes(&table)
        .rev()
        .map(|entry| path.with_file_name(entry))
        .collect();
    active.push(snapshot.real_path.clone());
    let found = visit(snapshot, table).or_else(|| {
        children
            .iter()
            .find_map(|child| walk_sources(child, active, visit))
    });
    active.pop();
    found
}

fn includes(table: &Table) -> impl DoubleEndedIterator<Item = &str> {
    table
        .get("include")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn parse(bytes: &[u8]) -> Option<Table> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn lookup<'a>(table: &'a Table, key: &str) -> Option<&'a Value> {
    match key.split_once('.') {
        Some((parent, name)) => table.get(parent)?.as_table()?.get(name),
        None => table.get(key),
    }
}

/// Set `key` to `value`, or remove it with `None`, in the file `snapshot` was read from, keeping
/// its comments and order. Returns the file as written.
///
/// `main` is the primary file. The merged settings must load, and the edit may add no problem
/// and leave none on `key`. A save made since `snapshot` is kept: the edit applies on top of it
/// when it left `key` alone and is refused otherwise, as is a save that set `key` in a file
/// that now overrides this one.
///
/// # Errors
/// Returns why nothing was written.
pub fn save(
    main: &Path,
    snapshot: &Snapshot,
    key: &str,
    value: Option<&Value>,
) -> Result<Snapshot, WriteError> {
    let failed = |source| WriteError::Io {
        path: snapshot.path.clone(),
        source,
    };
    let conflict = || WriteError::Conflict {
        path: snapshot.path.clone(),
        key: key.to_owned(),
    };
    let _lock = write::lock(snapshot)?;
    for _ in 0..=RESTARTS {
        let target = load::resolve_path(&snapshot.path).map_err(failed)?;
        if target != snapshot.real_path {
            return Err(conflict());
        }
        let current = Snapshot::read_resolved(&snapshot.path, target).map_err(failed)?;
        let before = problems(main, &current, &current.bytes);
        if before.iter().any(suspends) {
            return Err(WriteError::Invalid(before));
        }
        // A key another program set since in a file that overrides this one would shadow the
        // edit, so it counts as a change to the key.
        let defining = winner(main, key);
        if !same_file(&defining, &current) {
            return Err(WriteError::Conflict {
                path: defining,
                key: key.to_owned(),
            });
        }
        if current.bytes != snapshot.bytes
            && parse(&current.bytes)
                .as_ref()
                .and_then(|table| lookup(table, key))
                != parse(&snapshot.bytes)
                    .as_ref()
                    .and_then(|table| lookup(table, key))
        {
            return Err(conflict());
        }
        let mut text = edited(&current.bytes, key, value).map_err(failed)?;
        if current.stat.is_none() {
            text.insert_str(0, settings::SCHEMA_HEADER);
        }
        let after = problems(main, &current, text.as_bytes());
        let known = |error: &Error| before.iter().any(|old| same(old, error));
        if !after
            .iter()
            .all(|error| known(error) && !on_key(error, key))
        {
            return Err(WriteError::Invalid(after));
        }
        if let Replaced::Done(written) = write::replace(&current, text.as_bytes())? {
            return Ok(written);
        }
    }
    Err(WriteError::Busy {
        path: snapshot.path.clone(),
    })
}

/// Problems of the merged settings with `text` in place of `current`'s file.
fn problems(main: &Path, current: &Snapshot, text: &[u8]) -> Vec<Error> {
    let mut read = |path: &Path| {
        if same_file(path, current) {
            String::from_utf8(text.to_vec())
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        } else {
            load::read_file(path, None)
        }
    };
    load::check_with(main, &mut |_| {}, &mut read)
        .err()
        .unwrap_or_default()
}

/// Whether `path` names the file `current` was read from.
fn same_file(path: &Path, current: &Snapshot) -> bool {
    path == current.path || fs::canonicalize(path).is_ok_and(|real| real == current.real_path)
}

/// A problem that leaves the merged settings unknown, so no edit can be validated.
fn suspends(error: &Error) -> bool {
    match error {
        Error::Read { .. } => true,
        Error::Invalid { message, .. } => matches!(
            message,
            Problem::Syntax(_)
                | Problem::Read { .. }
                | Problem::IncludeCycle { .. }
                | Problem::IncludeDepth
        ),
    }
}

fn same(old: &Error, new: &Error) -> bool {
    matches!(
        (old, new),
        (Error::Invalid { path, message, .. }, Error::Invalid { path: new_path, message: new_message, .. })
            if path == new_path && message == new_message
    )
}

fn on_key(error: &Error, key: &str) -> bool {
    matches!(error, Error::Invalid { message, .. } if message.key() == Some(key))
}

fn edited(bytes: &[u8], key: &str, value: Option<&Value>) -> io::Result<String> {
    let invalid = |error: &dyn std::fmt::Display| {
        io::Error::new(io::ErrorKind::InvalidData, error.to_string())
    };
    let text = std::str::from_utf8(bytes).map_err(|error| invalid(&error))?;
    let mut document: DocumentMut = text.parse().map_err(|error| invalid(&error))?;
    let root = document.as_table_mut();
    let (parent, name) = key
        .split_once('.')
        .map_or((None, key), |(parent, name)| (Some(parent), name));
    if let Some(value) = value {
        let table = match parent {
            Some(parent) => root
                .entry(parent)
                .or_insert_with(toml_edit::table)
                .as_table_like_mut()
                .ok_or_else(|| invalid(&format_args!("{parent} is not a table")))?,
            None => root,
        };
        if let Some(array) = table.get_mut(name).and_then(Item::as_array_mut)
            && let Some(values) = value.as_array()
            && edit_array(array, values)?
        {
            return Ok(document.to_string());
        }
        let mut new = to_edit(value);
        // Assign in place: the key keeps the comments above it, the value its spacing and
        // trailing comment.
        if let Some(item) = table.get_mut(name) {
            if let Some(old) = item.as_value() {
                *new.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(new);
        } else {
            table.insert(name, Item::Value(new));
        }
    } else if let Some(table) = match parent {
        Some(parent) => root.get_mut(parent).and_then(Item::as_table_like_mut),
        None => Some(root as &mut dyn TableLike),
    } {
        table.remove(name);
    }
    Ok(document.to_string())
}

fn edit_array(array: &mut toml_edit::Array, values: &[Value]) -> io::Result<bool> {
    let refuse = || io::Error::other("the list edit would detach a comment");
    let comment = |part: Option<&toml_edit::RawString>| {
        part.and_then(toml_edit::RawString::as_str)
            .is_some_and(|s| s.contains('#'))
    };
    let commented = |item: &toml_edit::Value| {
        comment(item.decor().prefix())
            || comment(item.decor().suffix())
            || ((item.is_array() || item.is_inline_table()) && item.to_string().contains('#'))
    };
    let shared = array.len().min(values.len());
    let same_prefix = array
        .iter()
        .zip(values)
        .all(|(old, new)| new.as_str().is_some_and(|text| old.as_str() == Some(text)));
    if !same_prefix {
        if comment(Some(array.trailing())) || array.iter().any(commented) {
            return Err(refuse());
        }
        return Ok(false);
    }
    // toml_edit stores the note after the last comma on the array tail.
    let note = array
        .trailing()
        .as_str()
        .and_then(|s| s.split_once('\n'))
        .filter(|(line, _)| line.contains('#'));
    if let Some(value) = values.get(shared) {
        let mut item = to_edit(value);
        if let Some((line, rest)) = note {
            item.decor_mut().set_prefix(format!("{line}\n "));
            array.set_trailing(format!("\n{rest}"));
        }
        array.push_formatted(item);
        for value in &values[shared + 1..] {
            array.push(to_edit(value));
        }
    } else if array.len() > shared {
        if note.is_some() || array.iter().skip(shared).any(commented) {
            return Err(refuse());
        }
        while array.len() > shared {
            array.remove(array.len() - 1);
        }
    }
    Ok(true)
}

fn to_edit(value: &Value) -> toml_edit::Value {
    match value {
        Value::String(text) => text.as_str().into(),
        Value::Integer(number) => (*number).into(),
        Value::Float(number) => (*number).into(),
        Value::Boolean(flag) => (*flag).into(),
        Value::Datetime(datetime) => (*datetime).into(),
        Value::Array(items) => items
            .iter()
            .map(to_edit)
            .collect::<toml_edit::Array>()
            .into(),
        Value::Table(table) => table
            .iter()
            .map(|(key, value)| (key.as_str(), to_edit(value)))
            .collect::<toml_edit::InlineTable>()
            .into(),
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
