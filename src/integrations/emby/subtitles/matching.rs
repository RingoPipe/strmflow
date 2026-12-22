const EXTERNAL_SUBTITLE_EXTS: &[&str] = &["ass", "srt", "ssa", "sup", "vtt", "sub", "idx"];

pub(crate) fn is_external_subtitle_path(path: &str) -> bool {
    let Some(ext) = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
    else {
        return false;
    };
    EXTERNAL_SUBTITLE_EXTS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

pub(crate) fn find_paired_strm_paths_for_subtitle(sub_path: &str) -> Vec<String> {
    let p = std::path::Path::new(sub_path);
    let Some(parent) = p.parent() else {
        return Vec::new();
    };
    let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let sub_stem_lower = sub_stem.to_lowercase();
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matched = Vec::new();
    for entry in entries.flatten() {
        let ep = entry.path();
        if !ep
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("strm"))
        {
            continue;
        }
        let Some(strm_stem) = ep.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let strm_stem_lower = strm_stem.to_lowercase();
        if sub_stem_lower == strm_stem_lower
            || sub_stem_lower
                .strip_prefix(&strm_stem_lower)
                .is_some_and(|rest| rest.starts_with('.'))
        {
            matched.push(ep.to_string_lossy().replace('\\', "/"));
        }
    }
    matched.sort();
    matched.dedup();
    matched
}
