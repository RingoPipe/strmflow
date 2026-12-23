use super::super::windows_io::strip_windows_verbatim_prefix_str;
use std::borrow::Cow;

pub(super) fn is_windows_drive_prefix_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Structural root classification for a forward-slash-normalized path string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashPathRoot<'a> {
    /// POSIX root `/` with the remainder after all leading slashes.
    Posix { rest: &'a str },
    /// Windows drive root such as `C:/` or `C:/Media` (`drive` is `"C:"`, `rest` is after leading slashes).
    WindowsDrive { drive: &'a str, rest: &'a str },
    /// Windows drive-relative path such as `C:` or `C:foo/bar`.
    WindowsDriveRelative { drive: &'a str, rest: &'a str },
    /// Windows UNC root such as `//server/share` or `//server/share/Movies`.
    Unc {
        root: &'a str,
        server: &'a str,
        share: &'a str,
        rest: &'a str,
    },
    /// Relative path with no root prefix (e.g. `Movies/2024`, `Re:Zero`, `""`).
    Relative { rest: &'a str },
}

/// Classifies the root of a forward-slash path string into POSIX root, Windows drive root,
/// Windows drive-relative, UNC (`//server/share`), or relative.
pub fn classify_slash_path_root(path: &str) -> SlashPathRoot<'_> {
    if let Some(after_unc) = path.strip_prefix("//") {
        if !after_unc.starts_with('/') {
            if let Some(server_end) = after_unc.find('/') {
                let server = &after_unc[..server_end];
                let after_server = &after_unc[server_end + 1..];
                if !server.is_empty() && !after_server.starts_with('/') {
                    let (share, rest) = match after_server.find('/') {
                        Some(share_end) => (
                            &after_server[..share_end],
                            after_server[share_end + 1..].trim_start_matches('/'),
                        ),
                        None => (after_server, ""),
                    };
                    if !share.is_empty() {
                        let root_len = 2 + server.len() + 1 + share.len();
                        return SlashPathRoot::Unc {
                            root: &path[..root_len],
                            server,
                            share,
                            rest,
                        };
                    }
                }
            }
        }
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    if path.starts_with('/') {
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = &path[..2];
        let after = &path[2..];
        if let Some(after_slash) = after.strip_prefix('/') {
            return SlashPathRoot::WindowsDrive {
                drive,
                rest: after_slash.trim_start_matches('/'),
            };
        }
        return SlashPathRoot::WindowsDriveRelative { drive, rest: after };
    }

    SlashPathRoot::Relative { rest: path }
}

/// Returns `true` if `raw` represents an absolute POSIX, Windows drive-rooted, or UNC path
/// (after stripping any Windows verbatim/device prefix and normalizing backslashes).
/// Relative names containing colons (e.g. `Re:Zero`) and drive-relative paths (`C:foo`) return `false`.
pub fn is_absolute_path_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let stripped = strip_windows_verbatim_prefix_str(trimmed);
    let slash_path = if stripped.as_bytes().contains(&b'\\') {
        Cow::Owned(stripped.replace('\\', "/"))
    } else {
        Cow::Borrowed(stripped.as_str())
    };
    matches!(
        classify_slash_path_root(&slash_path),
        SlashPathRoot::Posix { .. }
            | SlashPathRoot::WindowsDrive { .. }
            | SlashPathRoot::Unc { .. }
    )
}
