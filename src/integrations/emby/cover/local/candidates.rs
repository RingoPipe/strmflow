use std::path::{Path, PathBuf};

pub(super) fn collect_candidate_dirs(trimmed: &str, canon_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    let push_confined_dir = |cand: &Path, out: &mut Vec<PathBuf>| {
        let Ok(canon) = crate::path_utils::canonicalize_clean(cand) else {
            return;
        };
        if !canon.is_dir() {
            return;
        }
        if canon_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canon, root))
            && !out
                .iter()
                .any(|existing| crate::path_utils::path_eq(existing, &canon))
        {
            out.push(canon);
        }
    };

    let direct_path = Path::new(trimmed);
    if let Some(parent) = direct_path.parent() {
        push_confined_dir(parent, &mut candidate_dirs);
        if let Some(grand) = parent.parent() {
            push_confined_dir(grand, &mut candidate_dirs);
        }
    }

    let norm = trimmed.replace('\\', "/");
    let norm_segs: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && *s != "."
                && *s != ".."
                && !(s.len() == 2
                    && s.as_bytes()[0].is_ascii_alphabetic()
                    && s.as_bytes()[1] == b':')
        })
        .collect();
    if norm_segs.len() >= 2 {
        let dir_segs = &norm_segs[..norm_segs.len() - 1];
        for root_path in canon_roots {
            let max_tail = dir_segs.len().min(4);
            for tail_len in (1..=max_tail).rev() {
                if tail_len == 1 {
                    let leaf = dir_segs[dir_segs.len() - 1].to_ascii_lowercase();
                    if leaf.starts_with("season") || leaf == "specials" || leaf == "extras" {
                        continue;
                    }
                }
                let mut cand = root_path.clone();
                for seg in &dir_segs[dir_segs.len() - tail_len..] {
                    cand.push(seg);
                }
                if cand.is_dir() {
                    push_confined_dir(&cand, &mut candidate_dirs);
                    if let Some(parent) = cand.parent() {
                        if !crate::path_utils::path_eq(parent, root_path.as_path()) {
                            push_confined_dir(parent, &mut candidate_dirs);
                        }
                    }
                    break;
                }
            }
        }
    }

    candidate_dirs
}
