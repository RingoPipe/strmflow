use super::super::SyncCoordinator;
use crate::strm::file_ext_lower;
use std::collections::HashSet;
use uuid::Uuid;

impl SyncCoordinator {
    pub(in crate::engine) fn format_human_bytes(bytes: i64) -> String {
        if bytes <= 0 {
            return "0 B".to_string();
        }
        let units = ["B", "KB", "MB", "GB", "TB"];
        let mut val = bytes as f64;
        let mut idx = 0usize;
        while val >= 1024.0 && idx < units.len() - 1 {
            val /= 1024.0;
            idx += 1;
        }
        if idx >= 2 {
            format!("{:.2} {}", val, units[idx])
        } else {
            format!("{:.0} {}", val, units[idx])
        }
    }

    pub(in crate::engine) fn make_conflict_rename(
        orig_name: &str,
        existing_names: &HashSet<String>,
    ) -> String {
        let (stem, ext) = match orig_name.rfind('.') {
            Some(pos) if pos > 0 => (&orig_name[..pos], &orig_name[pos..]),
            _ => (orig_name, ""),
        };
        for n in 2..1000usize {
            let cand = format!("{} (conflict-{}){}", stem, n, ext);
            if !existing_names.contains(&cand) {
                return cand;
            }
        }
        format!(
            "{} (conflict-{}){}",
            stem,
            &Uuid::new_v4().simple().to_string()[..6],
            ext
        )
    }

    pub(in crate::engine) fn is_video_filename_for_dedupe(name: &str) -> bool {
        let ext = file_ext_lower(name);
        matches!(
            ext.as_str(),
            ".mkv"
                | ".mp4"
                | ".avi"
                | ".ts"
                | ".m2ts"
                | ".iso"
                | ".mov"
                | ".wmv"
                | ".flv"
                | ".rmvb"
                | ".webm"
                | ".mpg"
                | ".mpeg"
                | ".m4v"
                | ".bdmv"
        )
    }

    pub(in crate::engine) fn format_unix_ts_short(ts: i64) -> String {
        if ts <= 0 {
            return "未知时间".to_string();
        }
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| ts.to_string())
    }
}
