use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use std::path::{Path, PathBuf};

impl SyncCoordinator {
    fn normalize_strm_dir_key_with_options(
        dir: &Path,
        is_windows: bool,
        case_insensitive: bool,
    ) -> String {
        let raw_trimmed = dir.to_string_lossy().trim().to_string();
        if raw_trimmed.is_empty() {
            return String::new();
        }
        let explicit_unc = crate::path_utils::has_windows_unc_device_prefix(&raw_trimmed)
            || raw_trimmed.starts_with(r"\\");
        let stripped = crate::path_utils::strip_windows_verbatim_prefix_str(&raw_trimmed);
        let s = stripped.replace('\\', "/");

        fn normalize_comps(rest: &str, is_rooted: bool) -> Vec<&str> {
            let mut comps: Vec<&str> = Vec::new();
            for seg in rest.split('/') {
                if seg.is_empty() || seg == "." {
                    continue;
                }
                if seg == ".." {
                    if let Some(&last) = comps.last() {
                        if last != ".." {
                            comps.pop();
                            continue;
                        }
                    }
                    if !is_rooted {
                        comps.push("..");
                    }
                } else {
                    comps.push(seg);
                }
            }
            comps
        }

        let mut normalized = match crate::path_utils::classify_slash_path_root(&s) {
            crate::path_utils::SlashPathRoot::Unc { root, rest, .. }
                if is_windows || explicit_unc =>
            {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    root.to_string()
                } else {
                    format!("{}/{}", root, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Unc { .. } => {
                let comps = normalize_comps(s.trim_start_matches('/'), true);
                if comps.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Posix { rest } => {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::WindowsDrive { drive, rest } => {
                let comps = normalize_comps(rest, true);
                if comps.is_empty() {
                    format!("{}/", drive)
                } else {
                    format!("{}/{}", drive, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::WindowsDriveRelative { drive, rest } => {
                let comps = normalize_comps(rest, false);
                if comps.is_empty() {
                    drive.to_string()
                } else {
                    format!("{}{}", drive, comps.join("/"))
                }
            }
            crate::path_utils::SlashPathRoot::Relative { rest } => {
                let comps = normalize_comps(rest, false);
                if comps.is_empty() {
                    ".".to_string()
                } else {
                    comps.join("/")
                }
            }
        };

        if case_insensitive {
            normalized = normalized.to_lowercase();
        }
        normalized
    }

    #[cfg(test)]
    pub(in crate::engine) fn normalize_strm_dir_key_for_platform(
        dir: &Path,
        is_windows: bool,
    ) -> String {
        Self::normalize_strm_dir_key_with_options(dir, is_windows, is_windows)
    }

    pub(in crate::engine) fn normalize_strm_dir_key(dir: &Path) -> String {
        Self::normalize_strm_dir_key_with_options(
            dir,
            cfg!(windows),
            cfg!(any(windows, target_os = "macos")),
        )
    }

    /// Collects all effective local STRM root directories for a task, including `task.strm_output_dir`
    /// and every `folder_mappings[*].strm_sub_dir` resolved via `resolve_mapping_strm_root`
    /// (covering absolute `strm_sub_dir` overrides).
    pub(crate) fn collect_task_strm_roots(task: &SyncTask) -> Vec<PathBuf> {
        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let mut roots = Vec::new();
        if !task.strm_output_dir.trim().is_empty() {
            roots.push(base_strm_root.clone());
        }
        for m in task.effective_mappings() {
            let m_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            if !m_root.as_os_str().is_empty() {
                roots.push(m_root);
            }
        }
        roots
    }
}
