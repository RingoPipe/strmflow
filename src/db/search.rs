use super::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::params;

const VIDEO_EXTS: &[&str] = &[
    ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb", ".webm",
];
const SUB_EXTS: &[&str] = &[".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
const IMG_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
const META_EXTS: &[&str] = &[".nfo", ".xml", ".json", ".txt"];

/// Upper bound on raw keyword byte length so escaped `LIKE` patterns stay well below
/// SQLite's default `SQLITE_MAX_LIKE_PATTERN_LENGTH` (50,000 bytes).
const MAX_SEARCH_KEYWORD_BYTES: usize = 4096;
/// Upper bound on FTS5 trigram query character length to prevent excessive trigram expansion.
const MAX_FTS5_KEYWORD_CHARS: usize = 256;
const FTS5_BROAD_MATCH_THRESHOLD: i64 = 2000;

impl BlockingReadDb {
    fn escape_fts5_trigram_query(kw: &str) -> String {
        format!("\"{}\"", kw.replace('"', "\"\""))
    }

    fn escape_like_pattern(kw: &str) -> String {
        let mut out = String::with_capacity(kw.len() + 2);
        out.push('%');
        for ch in kw.chars() {
            match ch {
                '\\' | '%' | '_' => {
                    out.push('\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        out.push('%');
        out
    }

    fn ends_with_ignore_ascii_case(name: &str, exts: &[&str]) -> bool {
        let bytes = name.as_bytes();
        exts.iter().any(|ext| {
            let ext_bytes = ext.as_bytes();
            bytes.len() >= ext_bytes.len()
                && bytes[bytes.len() - ext_bytes.len()..].eq_ignore_ascii_case(ext_bytes)
        })
    }

    fn query_drive_nodes_like(
        conn: &rusqlite::Connection,
        drive_id: &str,
        pattern: &str,
        dir_only: bool,
        fetch_cap: i64,
    ) -> Result<Vec<CloudNode>> {
        let sql = if dir_only {
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND id != ?1 AND trashed = 0 AND is_dir = 1
               AND name LIKE ?2 ESCAPE '\\'
             ORDER BY is_dir DESC, name ASC
             LIMIT ?3"
        } else {
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
               AND name LIKE ?2 ESCAPE '\\'
             ORDER BY is_dir DESC, name ASC
             LIMIT ?3"
        };
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map(
            params![drive_id, pattern, fetch_cap],
            super::nodes::map_cloud_node_row,
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    fn try_query_drive_nodes_fts5(
        conn: &rusqlite::Connection,
        drive_id: &str,
        kw: &str,
        pattern: &str,
        fetch_cap: i64,
    ) -> Option<Vec<CloudNode>> {
        let candidate = Self::escape_fts5_trigram_query(kw);
        let probe_res = conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts WHERE name MATCH ?1 LIMIT 1 OFFSET ?2)",
            )
            .and_then(|mut probe_stmt| {
                probe_stmt.query_row(params![&candidate, FTS5_BROAD_MATCH_THRESHOLD], |r| {
                    r.get::<_, i64>(0)
                })
            });
        let is_broad = match probe_res {
            Ok(flag) => flag != 0,
            Err(err) => {
                tracing::warn!(
                    drive_id = drive_id,
                    error = %err,
                    "FTS5 search probe failed; falling back to LIKE scan"
                );
                return None;
            }
        };
        if is_broad {
            return None;
        }

        let sql = "SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                          g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                   FROM gd_nodes_fts f
                   CROSS JOIN gd_nodes g ON g.rowid = f.rowid
                   WHERE f.name MATCH ?1
                     AND g.drive_id = ?2 AND g.id != ?2 AND g.trashed = 0
                     AND g.name LIKE ?3 ESCAPE '\\'
                   ORDER BY g.is_dir DESC, g.name ASC
                   LIMIT ?4";
        let query_res = conn.prepare_cached(sql).and_then(|mut stmt| {
            let rows = stmt.query_map(
                params![candidate, drive_id, pattern, fetch_cap],
                super::nodes::map_cloud_node_row,
            )?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
        });
        match query_res {
            Ok(nodes) => Some(nodes),
            Err(err) => {
                tracing::warn!(
                    drive_id = drive_id,
                    error = %err,
                    "FTS5 search query failed; falling back to LIKE scan"
                );
                None
            }
        }
    }

    /// Fast indexed search across `gd_nodes` inside a drive.
    /// `kind_filter`: "all" | "dir" | "video" | "subtitle" | "meta" | "image"
    pub fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        if drive_id.trim().is_empty() {
            return Ok(Vec::new());
        }
        let kw = keyword.trim();
        if kw.is_empty() || kw.len() > MAX_SEARCH_KEYWORD_BYTES {
            return Ok(Vec::new());
        }
        let pattern = Self::escape_like_pattern(kw);
        let cap_usize = limit.clamp(1, 500);
        let cap = cap_usize as i64;
        let dir_only = kind_filter == "dir";
        let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() || dir_only {
            cap
        } else {
            cap.saturating_mul(4).min(2000)
        };
        let kw_chars = kw.chars().count();
        let use_fts5 = self.inner.fts5_trigram_enabled
            && !dir_only
            && (3..=MAX_FTS5_KEYWORD_CHARS).contains(&kw_chars)
            && !kw.chars().any(|c| c == '\0' || c.is_control());

        let conn = self.read_conn()?;
        let nodes = if use_fts5 {
            match Self::try_query_drive_nodes_fts5(&conn, drive_id, kw, &pattern, fetch_cap) {
                Some(nodes) => nodes,
                None => {
                    Self::query_drive_nodes_like(&conn, drive_id, &pattern, dir_only, fetch_cap)?
                }
            }
        } else {
            Self::query_drive_nodes_like(&conn, drive_id, &pattern, dir_only, fetch_cap)?
        };

        let mut matched: Vec<CloudNode> = Vec::with_capacity(nodes.len().min(cap_usize));
        for n in nodes {
            let keep = match kind_filter {
                "dir" => n.is_dir,
                "video" => !n.is_dir && Self::ends_with_ignore_ascii_case(&n.name, VIDEO_EXTS),
                "subtitle" => !n.is_dir && Self::ends_with_ignore_ascii_case(&n.name, SUB_EXTS),
                "image" => !n.is_dir && Self::ends_with_ignore_ascii_case(&n.name, IMG_EXTS),
                "meta" => !n.is_dir && Self::ends_with_ignore_ascii_case(&n.name, META_EXTS),
                _ => true,
            };
            if !keep {
                continue;
            }
            matched.push(n);
            if matched.len() >= cap_usize {
                break;
            }
        }

        if matched.is_empty() {
            return Ok(Vec::new());
        }

        let paths = Self::resolve_nodes_paths_on_conn(&conn, &matched)?;
        Ok(matched.into_iter().zip(paths).collect())
    }
}

impl Database {
    pub async fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let keyword = keyword.to_string();
        let kind_filter = kind_filter.to_string();
        self.run_blocking(move |db| db.search_drive_nodes(&drive_id, &keyword, &kind_filter, limit))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use tempfile::TempDir;

    #[test]
    fn escape_fts5_trigram_query_wraps_and_doubles_embedded_quotes() {
        assert_eq!(BlockingReadDb::escape_fts5_trigram_query(""), "\"\"");
        assert_eq!(
            BlockingReadDb::escape_fts5_trigram_query("Interstellar"),
            "\"Interstellar\""
        );
        assert_eq!(
            BlockingReadDb::escape_fts5_trigram_query("a\"b\"\"c"),
            "\"a\"\"b\"\"\"\"c\""
        );
        assert_eq!(
            BlockingReadDb::escape_fts5_trigram_query("流浪地球"),
            "\"流浪地球\""
        );
    }

    #[test]
    fn search_drive_nodes_handles_empty_nul_unknown_drive_and_limit_clamping() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("search_edges.db")).expect("open db");
        let drive = sample_drive("drv_s", "SearchDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        // Create 510 matching files so upper limit clamping at 500 is exercised.
        let mut nodes: Vec<CloudNode> = (0..510)
            .map(|i| {
                sample_node(
                    &format!("f_{i:04}"),
                    "drv_s",
                    "drv_s",
                    &format!("BatchToken_{i:04}.mkv"),
                    false,
                )
            })
            .collect();
        // Add a directory with a video extension to confirm file filters exclude directories.
        nodes.push(sample_node(
            "d_fake_vid",
            "drv_s",
            "drv_s",
            "FakeVideoDir.MKV",
            true,
        ));
        nodes.push(sample_node(
            "f_upper_vid",
            "drv_s",
            "drv_s",
            "UpperCase.WEBM",
            false,
        ));
        nodes.push(sample_node(
            "f_upper_sub",
            "drv_s",
            "drv_s",
            "UpperCase.VTT",
            false,
        ));
        nodes.push(sample_node(
            "f_upper_img",
            "drv_s",
            "drv_s",
            "UpperCase.WEBP",
            false,
        ));
        nodes.push(sample_node(
            "f_upper_meta",
            "drv_s",
            "drv_s",
            "UpperCase.JSON",
            false,
        ));
        nodes.push(sample_node(
            "f_other_ext",
            "drv_s",
            "drv_s",
            "UpperCase.bin",
            false,
        ));

        db.blocking()
            .replace_drive_tree(&drive, &nodes)
            .expect("replace drive tree");

        let read = db.blocking();
        assert!(read
            .search_drive_nodes("drv_s", "   \t\n ", "all", 10)
            .expect("whitespace keyword")
            .is_empty());
        assert!(read
            .search_drive_nodes("unknown_drive", "BatchToken", "all", 10)
            .expect("unknown drive")
            .is_empty());
        // NUL byte bypasses FTS5 cleanly without SQLite errors.
        assert!(read
            .search_drive_nodes("drv_s", "Batch\0Token", "all", 10)
            .expect("nul keyword fallback")
            .is_empty());

        // limit = 0 clamps to 1; limit > 500 clamps to 500.
        let clamped_low = read
            .search_drive_nodes("drv_s", "BatchToken", "all", 0)
            .expect("limit 0 clamp");
        assert_eq!(clamped_low.len(), 1);

        let clamped_high = read
            .search_drive_nodes("drv_s", "BatchToken", "all", 999)
            .expect("limit 999 clamp");
        assert_eq!(clamped_high.len(), 500);

        // Directories ending with .mkv must not match kind_filter="video".
        let fake_vid = read
            .search_drive_nodes("drv_s", "FakeVideoDir", "video", 10)
            .expect("dir excluded from video");
        assert!(fake_vid.is_empty());
        let fake_vid_dir = read
            .search_drive_nodes("drv_s", "FakeVideoDir", "dir", 10)
            .expect("dir included in dir");
        assert_eq!(fake_vid_dir.len(), 1);

        // Case-insensitive extension matching and unknown kind_filter fallthrough.
        assert_eq!(
            read.search_drive_nodes("drv_s", "UpperCase", "video", 10)
                .expect("video")
                .len(),
            1
        );
        assert_eq!(
            read.search_drive_nodes("drv_s", "UpperCase", "subtitle", 10)
                .expect("subtitle")
                .len(),
            1
        );
        assert_eq!(
            read.search_drive_nodes("drv_s", "UpperCase", "image", 10)
                .expect("image")
                .len(),
            1
        );
        assert_eq!(
            read.search_drive_nodes("drv_s", "UpperCase", "meta", 10)
                .expect("meta")
                .len(),
            1
        );
        assert_eq!(
            read.search_drive_nodes("drv_s", "UpperCase", "unrecognized_kind", 10)
                .expect("unknown kind falls back to all")
                .len(),
            5
        );
    }

    #[tokio::test]
    async fn search_drive_nodes_async_supports_concurrent_queries() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("search_async.db")).expect("open db");
        let drive = sample_drive("drv_async_s", "AsyncSearch");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d1", "drv_async_s", "drv_async_s", "Movies", true),
                    sample_node("f1", "drv_async_s", "d1", "Arrival.2016.mkv", false),
                    sample_node("f2", "drv_async_s", "d1", "Arrival.2016.srt", false),
                ],
            )
            .expect("replace drive tree");

        let mut tasks = Vec::new();
        for kind in ["all", "video", "subtitle", "dir"] {
            let db_clone = db.clone();
            tasks.push(tokio::spawn(async move {
                let kw = if kind == "dir" { "Movies" } else { "Arrival" };
                let res = db_clone
                    .search_drive_nodes("drv_async_s", kw, kind, 10)
                    .await
                    .expect("async search");
                (kind, res.len())
            }));
        }

        let mut counts = std::collections::HashMap::new();
        for task in tasks {
            let (kind, count) = task.await.expect("join search task");
            counts.insert(kind, count);
        }
        assert_eq!(counts["all"], 2);
        assert_eq!(counts["video"], 1);
        assert_eq!(counts["subtitle"], 1);
        assert_eq!(counts["dir"], 1);
    }

    #[test]
    fn search_drive_nodes_escapes_like_and_fts5_metacharacters_and_short_keywords() {
        assert_eq!(
            BlockingReadDb::escape_like_pattern(r"100%_a\b"),
            r"%100\%\_a\\b%"
        );

        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("search_escape.db")).expect("open db");
        let drive = sample_drive("drv_esc", "EscDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("f_pct", "drv_esc", "drv_esc", "100%_raw.mkv", false),
                    sample_node("f_plain", "drv_esc", "drv_esc", "1000Xraw.mkv", false),
                    sample_node("f_slash", "drv_esc", "drv_esc", r"dir\name.mkv", false),
                    sample_node("f_fts", "drv_esc", "drv_esc", "Quote\"AND*(OR).mkv", false),
                    sample_node("f_short", "drv_esc", "drv_esc", "AB.mkv", false),
                ],
            )
            .expect("replace drive tree");

        let read = db.blocking();
        // Wildcard metacharacters must match literally without leaking into f_plain.
        let pct_res = read
            .search_drive_nodes("drv_esc", "100%_", "all", 10)
            .expect("like wildcard search");
        assert_eq!(pct_res.len(), 1);
        assert_eq!(pct_res[0].0.id, "f_pct");

        let slash_res = read
            .search_drive_nodes("drv_esc", r"dir\n", "all", 10)
            .expect("backslash search");
        assert_eq!(slash_res.len(), 1);
        assert_eq!(slash_res[0].0.id, "f_slash");

        // FTS5 operator/quote tokens must not trigger syntax errors.
        let fts_res = read
            .search_drive_nodes("drv_esc", "Quote\"AND*(OR)", "video", 10)
            .expect("fts5 special chars search");
        assert_eq!(fts_res.len(), 1);
        assert_eq!(fts_res[0].0.id, "f_fts");

        // Short (<3 chars) keywords bypass FTS5 trigram and still match via LIKE.
        let short_res = read
            .search_drive_nodes("drv_esc", "AB", "video", 10)
            .expect("short keyword search");
        assert_eq!(short_res.len(), 1);
        assert_eq!(short_res[0].0.id, "f_short");

        // Non-matching filter triggers the empty-match fast path cleanly.
        let empty_res = read
            .search_drive_nodes("drv_esc", "100%_", "subtitle", 10)
            .expect("empty filtered search");
        assert!(empty_res.is_empty());
    }

    #[test]
    fn search_drive_nodes_handles_oversized_control_chars_empty_drive_and_fts5_fallback() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("search_harden.db")).expect("open db");
        let drive = sample_drive("drv_hard", "HardDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        let long_token = "L".repeat(MAX_FTS5_KEYWORD_CHARS + 20);
        let long_name = format!("{long_token}.mkv");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("f_long", "drv_hard", "drv_hard", &long_name, false),
                    sample_node("f_ctrl", "drv_hard", "drv_hard", "Line1\nLine2.mkv", false),
                    sample_node(
                        "f_fallback",
                        "drv_hard",
                        "drv_hard",
                        "FallbackTarget.mkv",
                        false,
                    ),
                ],
            )
            .expect("replace drive tree");

        let read = db.blocking();
        assert!(read
            .search_drive_nodes("   ", "Fallback", "all", 10)
            .expect("empty drive_id")
            .is_empty());

        // Oversized keyword (> MAX_SEARCH_KEYWORD_BYTES) must return empty without SQLite LIKE errors.
        let huge_kw = "%".repeat(MAX_SEARCH_KEYWORD_BYTES + 1);
        assert!(read
            .search_drive_nodes("drv_hard", &huge_kw, "all", 10)
            .expect("oversized keyword")
            .is_empty());

        // Keywords longer than MAX_FTS5_KEYWORD_CHARS bypass FTS5 and still match via LIKE.
        let long_res = read
            .search_drive_nodes("drv_hard", &long_token, "video", 10)
            .expect("long keyword like fallback");
        assert_eq!(long_res.len(), 1);
        assert_eq!(long_res[0].0.id, "f_long");

        // Control characters bypass FTS5 cleanly and match via LIKE.
        let ctrl_res = read
            .search_drive_nodes("drv_hard", "Line1\nLine2", "video", 10)
            .expect("control char search");
        assert_eq!(ctrl_res.len(), 1);
        assert_eq!(ctrl_res[0].0.id, "f_ctrl");

        // Dropping gd_nodes_fts simulates an FTS5 failure; search must fall back to LIKE cleanly.
        {
            let conn = db.lock_writer_raw();
            conn.execute_batch("DROP TABLE IF EXISTS gd_nodes_fts;")
                .expect("drop fts table");
        }
        let fallback_res = read
            .search_drive_nodes("drv_hard", "FallbackTarget", "video", 10)
            .expect("fts5 failure fallback to like");
        assert_eq!(fallback_res.len(), 1);
        assert_eq!(fallback_res[0].0.id, "f_fallback");
    }
}
