pub(super) struct ParsedTag<'a> {
    pub(super) name: String,
    pub(super) orig_attrs: &'a str,
    pub(super) is_closing: bool,
    pub(super) self_closing: bool,
}

/// Scans forward from `open_idx` (`<`) to the matching `>`, respecting quoted attribute values.
pub(super) fn scan_tag_end(bytes: &[u8], open_idx: usize) -> Option<usize> {
    let mut j = open_idx + 1;
    let mut quote: Option<u8> = None;
    while j < bytes.len() {
        let b = bytes[j];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(j);
        } else if b == b'<' {
            return None;
        }
        j += 1;
    }
    None
}

pub(super) fn parse_tag<'a>(raw_inner: &str, orig_inner: &'a str) -> ParsedTag<'a> {
    let is_closing = raw_inner.starts_with('/');
    let self_closing = !is_closing && raw_inner.ends_with('/');
    let body = if is_closing {
        raw_inner[1..].trim()
    } else if self_closing {
        raw_inner[..raw_inner.len() - 1].trim()
    } else {
        raw_inner
    };

    let name: String = body
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    let orig_attrs = if is_closing {
        ""
    } else {
        let trimmed_orig = orig_inner.trim_end_matches('/').trim();
        trimmed_orig.get(name.len()..).map(str::trim).unwrap_or("")
    };

    ParsedTag {
        name,
        orig_attrs,
        is_closing,
        self_closing,
    }
}
