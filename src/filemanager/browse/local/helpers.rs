use crate::filemanager::security::path_to_display_slash;
use crate::filemanager::types::FmBreadcrumb;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

pub(super) const MAX_STRM_PREVIEW_BYTES: u64 = 4096;

pub(in crate::filemanager) fn build_local_breadcrumbs(dir: &Path) -> Vec<FmBreadcrumb> {
    let mut crumbs = Vec::new();
    let s = path_to_display_slash(dir);
    match crate::path_utils::classify_slash_path_root(&s) {
        crate::path_utils::SlashPathRoot::Unc { root, rest, .. } => {
            crumbs.push(FmBreadcrumb {
                id: root.into(),
                name: root.into(),
                path: root.into(),
            });
            let mut acc = root.to_string();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::Posix { rest } => {
            crumbs.push(FmBreadcrumb {
                id: "/".into(),
                name: "/".into(),
                path: "/".into(),
            });
            let mut acc = String::new();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::WindowsDrive { drive, rest } => {
            let root = format!("{}/", drive);
            crumbs.push(FmBreadcrumb {
                id: root.clone(),
                name: drive.to_string(),
                path: root,
            });
            let mut acc = drive.to_string();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::WindowsDriveRelative { .. }
        | crate::path_utils::SlashPathRoot::Relative { .. } => {
            let mut acc = String::new();
            for (i, seg) in s.split('/').filter(|x| !x.is_empty()).enumerate() {
                if i == 0 {
                    acc = format!("{}/", seg);
                } else {
                    acc = format!("{}/{}", acc.trim_end_matches('/'), seg);
                }
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
    }
    crumbs
}

pub(super) fn read_strm_first_line(p: &Path) -> Option<String> {
    let file = std::fs::File::open(p).ok()?;
    let mut reader = BufReader::with_capacity(
        MAX_STRM_PREVIEW_BYTES as usize,
        file.take(MAX_STRM_PREVIEW_BYTES),
    );
    let mut buf = Vec::new();
    let bytes_read = reader.read_until(b'\n', &mut buf).ok()?;
    if bytes_read == 0 {
        return None;
    }
    let text = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        Err(err) if bytes_read == MAX_STRM_PREVIEW_BYTES as usize && err.error_len().is_none() => {
            std::str::from_utf8(&buf[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
