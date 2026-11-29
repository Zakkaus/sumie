use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};

pub(super) struct Directory {
    uri: Vec<u8>,
    pub(super) path: Option<PathBuf>,
    pub(super) label: String,
}

impl Directory {
    pub(super) fn at_spawn(cwd: &Path) -> Self {
        Self {
            uri: Vec::new(),
            path: None,
            label: basename(cwd),
        }
    }

    pub(super) fn update(&mut self, uri: &[u8], host: &[u8]) -> bool {
        if self.uri == uri {
            return false;
        }
        self.uri.clear();
        self.uri.extend_from_slice(uri);
        self.path = local_path(uri, host);
        self.label = self.path.as_deref().map_or_else(String::new, basename);
        true
    }
}

fn basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn local_path(uri: &[u8], host: &[u8]) -> Option<PathBuf> {
    let location = uri.strip_prefix(b"file://")?;
    decode_local_path(location, host)
}

#[cfg(target_os = "linux")]
pub(super) fn uri_list_paths<'a>(
    data: &'a [u8],
    host: &'a [u8],
) -> impl Iterator<Item = PathBuf> + 'a {
    data.split(|&byte| byte == b'\n').filter_map(move |line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let (scheme, location) = line.split_at_checked(b"file:".len())?;
        if !scheme.eq_ignore_ascii_case(b"file:") {
            return None;
        }
        let location = if let Some(authority_and_path) = location.strip_prefix(b"//") {
            authority_and_path
        } else if location.starts_with(b"/") {
            location
        } else {
            return None;
        };
        decode_local_path(location, host)
    })
}

fn decode_local_path(location: &[u8], host: &[u8]) -> Option<PathBuf> {
    let slash = location.iter().position(|byte| *byte == b'/')?;
    let authority = &location[..slash];
    if !(authority.is_empty()
        || authority.eq_ignore_ascii_case(b"localhost")
        || authority.eq_ignore_ascii_case(host))
    {
        return None;
    }
    let mut bytes = location[slash..].iter().copied();
    let mut path = Vec::with_capacity(bytes.len());
    while let Some(byte) = bytes.next() {
        let byte = match byte {
            b'%' => {
                let hex = |b| u8::try_from(char::from(b).to_digit(16)?).ok();
                hex(bytes.next()?)? * 16 + hex(bytes.next()?)?
            }
            b'#' | b'?' => return None,
            b => b,
        };
        if byte == 0 {
            return None;
        }
        path.push(byte);
    }
    Some(PathBuf::from(OsString::from_vec(path)))
}

pub(super) fn shell_name() -> String {
    std::env::var_os("SHELL")
        .as_deref()
        .and_then(|shell| Path::new(shell).file_name())
        .map_or_else(
            || "shell".into(),
            |name| name.to_string_lossy().into_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherits_only_local_file_paths() {
        for (uri, expected) in [
            ("file://workstation/a%20b", Some("/a b")),
            ("file:///", Some("/")),
            ("file://remote/tmp", None),
            ("file://localhost/a%00b", None),
            ("file:///bad%2", None),
        ] {
            assert_eq!(
                local_path(uri.as_bytes(), b"workstation").as_deref(),
                expected.map(Path::new)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn file_drop_uri_list_accepts_only_local_file_paths() {
        use std::os::unix::ffi::OsStrExt as _;

        let data = b"# comment\r\n\r\nfile:///a%20b+z\r\nfile://LOCALHOST/c%27d%0A%ff\n\
                     FILE://workstation/a%23b%3f\r\nhttps://localhost/no\r\nfile://remote/no\n\
                     file:///nul%00\nfile:///bad%2\nfile:///bad%xy\nfile:///query?x\nfile:///fragment#x\n\
                     file://localhost\nfile://user@localhost/no\nfile:relative/no\nfile:/local%20path\nfile:///last";
        let paths: Vec<_> = uri_list_paths(data, b"Workstation").collect();
        let expected = [
            b"/a b+z".as_slice(),
            b"/c'd\n\xff",
            b"/a#b?",
            b"/local path",
            b"/last",
        ];
        assert!(paths.iter().map(|p| p.as_os_str().as_bytes()).eq(expected));
    }
}
