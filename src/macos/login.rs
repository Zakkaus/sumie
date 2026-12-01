//! Resolves the macOS login shell and character locale for a pane's environment.
//!
//! The shell is the requester's `SHELL` when that is an absolute path to an executable file,
//! else the account's shell from the user database; with neither, no pane can start. Unless
//! A requester without `LANG`, such as an app opened from the Finder, gets the system's language
//! and region in UTF-8 as `LANG`, or `en_US.UTF-8` when this system lacks that locale, as Ghostty
//! sets it. Unless the requester set `LC_ALL`, a character locale that is not UTF-8 (`C` and
//! `POSIX` included) or does not exist gets a UTF-8 `LC_CTYPE` that exists on this system: the
//! terminal speaks UTF-8. Everything else passes through unchanged, including agent sockets
//! and a `ZDOTDIR`.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use nix::unistd::{AccessFlags, User, access, getuid};

use crate::{Result, login::Environment};

/// Darwin's locale database; `setlocale` reads `<name>/LC_CTYPE` below it.
const LOCALES: &str = "/usr/share/locale";
/// `en_US.UTF-8` shares the `UTF-8` character table and is also known to Linux hosts over SSH.
const UTF8_LOCALES: [&str; 2] = ["en_US.UTF-8", "UTF-8"];

/// Resolve the login shell and install terminfo and shell integration, before the window
/// opens: these can wait on the user database, file locks and `tic`.
///
/// # Errors
/// Returns an error when no usable login shell exists.
pub(crate) fn prepare() -> Result<Environment> {
    crate::login::install();
    Environment::new(std::env::vars_os())
}

/// Name the login shell and, if needed, a character locale in a child environment.
///
/// # Errors
/// Returns an error when neither `SHELL` nor the account names an executable shell.
pub(crate) fn apply(mut env: BTreeMap<OsString, OsString>) -> Result<BTreeMap<OsString, OsString>> {
    let shell = shell(env.get(OsStr::new("SHELL")), account_shell)?;
    env.insert("SHELL".into(), shell.into());
    if let Some(lang) = missing_lang(&env, sumie_macos::system_locale, locale_exists) {
        env.insert("LANG".into(), lang.into());
    }
    if let Some(locale) = missing_locale(&env, locale_exists) {
        env.insert("LC_CTYPE".into(), locale.into());
    }
    Ok(env)
}

fn shell(
    requested: Option<&OsString>,
    account: impl FnOnce() -> Result<Option<PathBuf>>,
) -> Result<PathBuf> {
    if let Some(shell) = requested.map(PathBuf::from).filter(|path| executable(path)) {
        return Ok(shell);
    }
    let account = account()?;
    if let Some(shell) = account.as_deref().filter(|path| executable(path)) {
        if requested.is_some() {
            tracing::warn!("SHELL is not an absolute executable path; using the account's shell");
        }
        return Ok(shell.to_owned());
    }
    Err("no login shell: SHELL is not an absolute executable path and the account has none".into())
}

fn executable(path: &Path) -> bool {
    path.is_absolute() && path.is_file() && access(path, AccessFlags::X_OK).is_ok()
}

fn account_shell() -> Result<Option<PathBuf>> {
    Ok(User::from_uid(getuid())?.map(|user| user.shell))
}

/// `LANG` for a requester that set none: the system's language and region in UTF-8 when this
/// system has that locale, else `en_US.UTF-8`.
fn missing_lang(
    env: &BTreeMap<OsString, OsString>,
    system: impl FnOnce() -> Option<String>,
    exists: impl Fn(&str) -> bool,
) -> Option<String> {
    if env
        .get(OsStr::new("LANG"))
        .is_some_and(|lang| !lang.is_empty())
    {
        return None;
    }
    system()
        .map(|name| format!("{name}.UTF-8"))
        .filter(|name| utf8(name, &exists))
        .or_else(|| exists(UTF8_LOCALES[0]).then(|| UTF8_LOCALES[0].to_owned()))
}

/// The locale to set as `LC_CTYPE`, or `None` if the requester's character locale is UTF-8.
/// `LC_ALL` overrides every category, so a requester who set it keeps it.
fn missing_locale(
    env: &BTreeMap<OsString, OsString>,
    exists: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let named = |key: &str| env.get(OsStr::new(key)).filter(|value| !value.is_empty());
    if named("LC_ALL").is_some() {
        return None;
    }
    let requested = named("LC_CTYPE").or_else(|| named("LANG"));
    if requested.is_some_and(|name| name.to_str().is_some_and(|name| utf8(name, &exists))) {
        return None;
    }
    UTF8_LOCALES.into_iter().find(|name| exists(name))
}

/// Darwin names its UTF-8 character locales `UTF-8` and `<language>_<region>.UTF-8`.
fn utf8(name: &str, exists: impl Fn(&str) -> bool) -> bool {
    (name == "UTF-8" || name.ends_with(".UTF-8"))
        && !name.contains('/')
        && !name.starts_with('.')
        && exists(name)
}

fn locale_exists(name: &str) -> bool {
    Path::new(LOCALES).join(name).join("LC_CTYPE").is_file()
}

#[cfg(test)]
mod tests;
