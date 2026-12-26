use crate::models::{CloudLinkType, SyncTask};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};

/// Characters to percent-encode inside each URL path segment (`#`, `?`, `%`, space, etc.)
const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']');

/// Full encode set for CloudDrive2 `/static/.../False/%2F...` where even `/` is `%2F`
const CD2_FULL_ENCODE_SET: &AsciiSet = &PATH_SEGMENT_ENCODE_SET
    .add(b'/')
    .add(b':')
    .add(b'@')
    .add(b'&')
    .add(b'=')
    .add(b'+')
    .add(b'$')
    .add(b',')
    .add(b';');

/// Encodes each `/`-separated path segment safely without encoding `/` itself
pub fn encode_url_path_preserving_slashes(path: &str) -> String {
    let leading = path.starts_with(['/', '\\']);
    let mut out = String::with_capacity(path.len());
    if leading {
        out.push('/');
    }
    let mut first = true;
    for seg in path.split(['/', '\\']).filter(|s| !s.is_empty()) {
        if !first {
            out.push('/');
        }
        first = false;
        for chunk in utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET) {
            out.push_str(chunk);
        }
    }
    out
}

/// Percent-encoding strategy used by a Cloud STRM protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudUrlEncodeMode {
    /// Full percent-encoding including `/` as `%2F` (CloudDrive2).
    Cd2Full,
    /// Per-segment percent-encoding preserving `/` separators.
    PathSegments,
}

/// Shared formatter and parser for Cloud `.strm` URLs across all [`CloudLinkType`] modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudUrlCodec {
    pub base_url: String,
    pub intermediate_prefix: String,
    pub encode_mode: CloudUrlEncodeMode,
}

impl CloudUrlCodec {
    pub fn new(link_type: CloudLinkType, base_url: &str, url_suffix: &str) -> Self {
        let base = base_url.trim().trim_end_matches('/').to_string();
        let mut suffix = url_suffix.trim().replace('\\', "/");

        let (intermediate_prefix, encode_mode) = match link_type {
            CloudLinkType::Cd2 => {
                if suffix.is_empty() {
                    let scheme_host = base.replacen("://", "/", 1);
                    suffix = format!("/static/{}/False/", scheme_host);
                }
                if !suffix.starts_with('/') {
                    suffix = format!("/{}", suffix);
                }
                if !suffix.ends_with('/') {
                    suffix.push('/');
                }
                (suffix, CloudUrlEncodeMode::Cd2Full)
            }
            CloudLinkType::Alist => {
                if suffix.is_empty() || suffix == "/d/" {
                    suffix = "/d".to_string();
                } else {
                    suffix = suffix.trim_end_matches('/').to_string();
                    if !suffix.is_empty() && !suffix.starts_with('/') {
                        suffix = format!("/{}", suffix);
                    }
                }
                (suffix, CloudUrlEncodeMode::PathSegments)
            }
            CloudLinkType::FastembyRedia | CloudLinkType::Custom => {
                let clean_suffix = suffix.trim_end_matches('/');
                let norm_suffix = if clean_suffix.is_empty() {
                    String::new()
                } else if clean_suffix.starts_with('/') {
                    clean_suffix.to_string()
                } else {
                    format!("/{}", clean_suffix)
                };
                (norm_suffix, CloudUrlEncodeMode::PathSegments)
            }
        };

        Self {
            base_url: base,
            intermediate_prefix,
            encode_mode,
        }
    }

    pub fn from_task(task: &SyncTask) -> Self {
        Self::new(
            task.cloud_link_type,
            &task.cloud_base_url,
            &task.cloud_url_suffix,
        )
    }

    /// Formats a normalized cloud target path (with or without leading `/`) into a Cloud `.strm` URL.
    pub fn format_url(&self, target_path: &str) -> String {
        let mut target = target_path.replace('\\', "/");
        if !target.starts_with('/') {
            target = format!("/{}", target);
        }
        let encoded = match self.encode_mode {
            CloudUrlEncodeMode::Cd2Full => {
                utf8_percent_encode(&target, CD2_FULL_ENCODE_SET).to_string()
            }
            CloudUrlEncodeMode::PathSegments => encode_url_path_preserving_slashes(&target),
        };
        format!("{}{}{}", self.base_url, self.intermediate_prefix, encoded)
    }

    /// Parses a pasted Cloud `.strm` URL back into its decoded, leading-`/` cloud path.
    /// Strips query (`?`) and fragment (`#`) tails before matching `intermediate_prefix`.
    pub fn parse_cloud_path(&self, raw_url: &str) -> Option<String> {
        if self.base_url.is_empty() {
            return None;
        }
        let after_base = raw_url.strip_prefix(self.base_url.as_str())?;
        if !after_base.is_empty()
            && !after_base.starts_with('/')
            && !after_base.starts_with('?')
            && !after_base.starts_with('#')
        {
            return None;
        }
        let path_only = match after_base.split_once(['?', '#']) {
            Some((p, _)) => p,
            None => after_base,
        };
        let encoded_rel = if self.intermediate_prefix.is_empty() {
            path_only
        } else if self.intermediate_prefix.ends_with('/') {
            if path_only == self.intermediate_prefix.trim_end_matches('/') {
                ""
            } else {
                path_only.strip_prefix(self.intermediate_prefix.as_str())?
            }
        } else {
            let rest = path_only.strip_prefix(self.intermediate_prefix.as_str())?;
            if !rest.is_empty() && !rest.starts_with('/') {
                return None;
            }
            rest
        };

        let decoded = percent_decode_str(encoded_rel).decode_utf8_lossy();
        if decoded.contains('\0') || decoded.chars().any(|c| c.is_control()) {
            return None;
        }
        let normalized = decoded.replace('\\', "/");
        if normalized.split('/').any(|seg| seg == "." || seg == "..") {
            return None;
        }
        let trimmed = normalized.trim_matches('/');
        if trimmed.is_empty() {
            Some("/".to_string())
        } else {
            Some(format!("/{}", trimmed))
        }
    }
}
