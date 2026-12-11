use std::fmt::Write as _;

const SCHEMES: &[&str] = &[
    "http", "https", "ftp", "file", "mailto", "ssh", "git", "tel", "magnet", "ipfs", "ipns",
    "gemini", "gopher", "news",
];

/// A bounded, control-free URI for the desktop opener, never an option. A path becomes a file
/// URI.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkUri(String);

impl LinkUri {
    /// Admit a local file URI or a URI with a scheme recognized by the pinned matcher.
    #[must_use]
    pub fn parse(raw: &str, local_hostname: &str) -> Option<Self> {
        if raw.len() > 4096 || raw.chars().any(forbidden) {
            return None;
        }
        let (scheme, body) = raw.split_once(':')?;
        if !SCHEMES.iter().any(|s| scheme.eq_ignore_ascii_case(s))
            || body.trim().is_empty()
            || (scheme.eq_ignore_ascii_case("file") && !local_file(body, local_hostname))
        {
            return None;
        }
        Some(Self(raw.to_owned()))
    }

    /// The file URI of an absolute or `~/` path that exists on this machine. A trailing
    /// `:line` or `:line:column` and sentence punctuation are not part of it.
    #[must_use]
    pub fn local_path(raw: &str) -> Option<Self> {
        if raw.len() > 4096 || raw.chars().any(forbidden) {
            return None;
        }
        let home = std::env::home_dir()?;
        let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let position = |text: &str| {
            let (path, number) = text.rsplit_once(':')?;
            (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
                .then(|| path.to_owned())
        };
        let line = position(trimmed);
        let column = line.as_deref().and_then(position);
        [Some(raw.to_owned()), Some(trimmed.to_owned()), line, column]
            .into_iter()
            .flatten()
            .filter_map(|text| match text.strip_prefix("~/") {
                Some(rest) => Some(home.join(rest)),
                None => text.starts_with('/').then(|| text.into()),
            })
            .find(|path: &std::path::PathBuf| path.exists())
            .map(|path| Self(file_uri(&path)))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn file_uri(path: &std::path::Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

fn forbidden(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn local_file(body: &str, hostname: &str) -> bool {
    // Do not let a desktop handler reinterpret a backslash or UNC path as a host.
    if body.contains('\\') || !body.starts_with('/') {
        return false;
    }
    let Some(location) = body.strip_prefix("//") else {
        return true;
    };
    let authority = location.split(['/', '?', '#']).next().unwrap_or("");
    !location[authority.len()..].starts_with("//")
        && (authority.is_empty()
            || authority.eq_ignore_ascii_case("localhost")
            || authority.eq_ignore_ascii_case(hostname))
}

#[cfg(test)]
mod tests {
    use super::LinkUri;

    #[test]
    fn a_path_must_exist_and_drops_its_position_and_punctuation() {
        let uri = |raw: &str| LinkUri::local_path(raw).map(|uri| uri.as_str().to_owned());
        let passwd = Some("file:///etc/passwd".to_owned());
        for raw in [
            "/etc/passwd",
            "/etc/passwd:3",
            "/etc/passwd:3:7",
            "/etc/passwd.",
        ] {
            assert_eq!(uri(raw), passwd, "{raw}");
        }
        for raw in [
            "/no/such/file",
            "etc/passwd",
            "-a",
            "/etc/passwd\u{202e}",
            "/etc/passwd:x",
        ] {
            assert_eq!(uri(raw), None, "{raw}");
        }
        assert_eq!(
            super::file_uri("/a b/中%".as_ref()),
            "file:///a%20b/%E4%B8%AD%25"
        );
    }

    #[test]
    fn admits_only_local_files_and_control_free_uris() {
        for (uri, allowed) in [
            ("file:///tmp/a", true),
            ("file://LOCALHOST/a", true),
            ("file://host/a", true),
            ("file://remote.invalid/a", false),
            ("file://host@remote.invalid/a", false),
            ("file:////remote.invalid/a", false),
            ("https://local/a\u{202e}exe", false),
            ("https://local/a\u{85}b", false),
        ] {
            assert_eq!(LinkUri::parse(uri, "Host").is_some(), allowed, "{uri:?}");
        }
    }
}
