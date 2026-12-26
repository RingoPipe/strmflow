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
        chrono::DateTime::from_timestamp(ts, 0).map_or_else(
            || ts.to_string(),
            |dt| dt.format("%Y-%m-%d %H:%M").to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_human_bytes_covers_boundaries_and_units() {
        assert_eq!(SyncCoordinator::format_human_bytes(-42), "0 B");
        assert_eq!(SyncCoordinator::format_human_bytes(0), "0 B");
        assert_eq!(SyncCoordinator::format_human_bytes(512), "512 B");
        assert_eq!(SyncCoordinator::format_human_bytes(1024), "1 KB");
        assert_eq!(SyncCoordinator::format_human_bytes(1024 * 1024), "1.00 MB");
        assert_eq!(
            SyncCoordinator::format_human_bytes(1024 * 1024 * 1024),
            "1.00 GB"
        );
        assert_eq!(
            SyncCoordinator::format_human_bytes(1024i64.pow(4)),
            "1.00 TB"
        );
        assert_eq!(
            SyncCoordinator::format_human_bytes(2 * 1024i64.pow(4)),
            "2.00 TB"
        );
    }

    #[test]
    fn make_conflict_rename_handles_extensions_dotfiles_collisions_and_exhaustion() {
        let mut existing = HashSet::new();
        assert_eq!(
            SyncCoordinator::make_conflict_rename("movie.mkv", &existing),
            "movie (conflict-2).mkv"
        );
        assert_eq!(
            SyncCoordinator::make_conflict_rename(".env", &existing),
            ".env (conflict-2)"
        );
        assert_eq!(
            SyncCoordinator::make_conflict_rename("README", &existing),
            "README (conflict-2)"
        );

        existing.insert("movie (conflict-2).mkv".to_string());
        existing.insert("movie (conflict-3).mkv".to_string());
        assert_eq!(
            SyncCoordinator::make_conflict_rename("movie.mkv", &existing),
            "movie (conflict-4).mkv"
        );

        let all_numbered: HashSet<String> = (2..1000)
            .map(|n| format!("clip (conflict-{n}).mp4"))
            .collect();
        let fallback = SyncCoordinator::make_conflict_rename("clip.mp4", &all_numbered);
        assert!(fallback.starts_with("clip (conflict-"));
        assert!(fallback.ends_with(").mp4"));
        assert!(!all_numbered.contains(&fallback));
    }

    #[test]
    fn is_video_filename_for_dedupe_matches_video_extensions_case_insensitively() {
        for name in [
            "ep01.mkv",
            "EP02.MP4",
            "disc.M2TS",
            "index.bdmv",
            "movie.ISO",
            "clip.WebM",
        ] {
            assert!(
                SyncCoordinator::is_video_filename_for_dedupe(name),
                "{name} should be recognized as video"
            );
        }
        for name in ["movie.nfo", "sub.srt", "poster.jpg", "ep01.strm", "README"] {
            assert!(
                !SyncCoordinator::is_video_filename_for_dedupe(name),
                "{name} should not be recognized as video"
            );
        }
    }

    #[test]
    fn format_unix_ts_short_handles_non_positive_valid_and_overflow_timestamps() {
        assert_eq!(SyncCoordinator::format_unix_ts_short(-10), "未知时间");
        assert_eq!(SyncCoordinator::format_unix_ts_short(0), "未知时间");
        assert_eq!(
            SyncCoordinator::format_unix_ts_short(1_700_000_000),
            "2023-11-14 22:13"
        );
        assert_eq!(
            SyncCoordinator::format_unix_ts_short(i64::MAX),
            i64::MAX.to_string()
        );
    }
}
