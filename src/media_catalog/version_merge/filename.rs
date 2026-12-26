use crate::filemanager::validate_single_name;
use std::path::Path;

pub(in crate::media_catalog) fn replace_release_group_in_filename(
    filename: &str,
    source_groups: &[String],
    target_group: &str,
) -> Option<String> {
    let target = target_group.trim();
    if target.is_empty()
        || validate_single_name(target).is_err()
        || validate_single_name(filename).is_err()
    {
        return None;
    }
    let path = Path::new(filename);
    let stem = path.file_stem()?.to_str()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

    let mut candidates: Vec<&str> = source_groups
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != target)
        .collect();
    candidates.sort_by_key(|a| std::cmp::Reverse(a.len()));
    candidates.dedup();

    let mut new_stem: Option<String> = None;
    for src in &candidates {
        if let Some(pos) = stem.find(src) {
            let mut s = String::with_capacity(stem.len() + target.len());
            s.push_str(&stem[..pos]);
            s.push_str(target);
            s.push_str(&stem[pos + src.len()..]);
            new_stem = Some(s);
            break;
        }
    }
    if new_stem.is_none() {
        let lower_stem = stem.to_ascii_lowercase();
        for src in &candidates {
            let lower_src = src.to_ascii_lowercase();
            if lower_stem.len() == stem.len() {
                if let Some(pos) = lower_stem.find(&lower_src) {
                    let end = pos + lower_src.len();
                    if stem.is_char_boundary(pos) && stem.is_char_boundary(end) {
                        let mut s = String::with_capacity(stem.len() + target.len());
                        s.push_str(&stem[..pos]);
                        s.push_str(target);
                        s.push_str(&stem[end..]);
                        new_stem = Some(s);
                        break;
                    }
                }
            }
        }
    }

    let ns = new_stem?;
    let next_name = if ext.is_empty() {
        ns
    } else {
        format!("{}.{}", ns, ext)
    };
    if next_name == filename {
        return None;
    }
    validate_single_name(&next_name).ok()?;
    Some(next_name)
}
