/// Normalizes a Google Drive permission role or alias case-insensitively into the canonical
/// Google Drive API role name (or `"remove"` for permission revocation targets).
#[must_use]
pub fn normalize_drive_role_target(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("reader") || trimmed.eq_ignore_ascii_case("viewer") {
        Some("reader")
    } else if trimmed.eq_ignore_ascii_case("commenter") {
        Some("commenter")
    } else if trimmed.eq_ignore_ascii_case("writer") || trimmed.eq_ignore_ascii_case("contributor")
    {
        Some("writer")
    } else if trimmed.eq_ignore_ascii_case("fileorganizer")
        || trimmed.eq_ignore_ascii_case("content_manager")
    {
        Some("fileOrganizer")
    } else if trimmed.eq_ignore_ascii_case("organizer") || trimmed.eq_ignore_ascii_case("manager") {
        Some("organizer")
    } else if trimmed.eq_ignore_ascii_case("remove") {
        Some("remove")
    } else {
        None
    }
}

/// Normalizes a Drive permission role for Service Account provisioning, where `"organizer"` and
/// `"remove"` are not assignable defaults and unknown/empty values safely fall back to `"reader"`.
#[must_use]
pub fn normalize_sa_drive_role(raw: &str) -> &'static str {
    match normalize_drive_role_target(raw) {
        Some("fileOrganizer") => "fileOrganizer",
        Some("writer") => "writer",
        Some("commenter") => "commenter",
        _ => "reader",
    }
}

/// Returns a monotonic privilege rank for comparing Google Drive roles (`0` = no access / unknown).
#[must_use]
pub fn drive_role_rank(role: &str) -> u8 {
    match normalize_drive_role_target(role) {
        Some("organizer") => 5,
        Some("fileOrganizer") => 4,
        Some("writer") => 3,
        Some("commenter") => 2,
        Some("reader") => 1,
        _ => 0,
    }
}

/// Maps a Google Drive role (canonical or alias, case-insensitive) to a Chinese UI label.
#[must_use]
pub fn drive_role_cn_label(role: &str) -> &'static str {
    match normalize_drive_role_target(role) {
        Some("organizer") => "管理员 (manager)",
        Some("fileOrganizer") => "内容管理员 (content_manager)",
        Some("writer") => "贡献者 (contributor)",
        Some("commenter") => "评论者 (commenter)",
        Some("reader") => "查看者 (viewer)",
        Some("remove") => "无访问权限",
        _ if role.trim().eq_ignore_ascii_case("no_access") => "无访问权限",
        _ => "未知",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_drive_role_target_case_insensitive_and_all_roles() {
        assert_eq!(normalize_drive_role_target("reader"), Some("reader"));
        assert_eq!(normalize_drive_role_target("  READER "), Some("reader"));
        assert_eq!(
            normalize_drive_role_target("\t\n Viewer \r\n"),
            Some("reader")
        );
        assert_eq!(normalize_drive_role_target("COMMENTER"), Some("commenter"));
        assert_eq!(normalize_drive_role_target("writer"), Some("writer"));
        assert_eq!(normalize_drive_role_target("Contributor"), Some("writer"));
        assert_eq!(
            normalize_drive_role_target("fileOrganizer"),
            Some("fileOrganizer")
        );
        assert_eq!(
            normalize_drive_role_target("  FILEORGANIZER "),
            Some("fileOrganizer")
        );
        assert_eq!(
            normalize_drive_role_target("Content_Manager"),
            Some("fileOrganizer")
        );
        assert_eq!(normalize_drive_role_target("organizer"), Some("organizer"));
        assert_eq!(normalize_drive_role_target("MANAGER"), Some("organizer"));
        assert_eq!(normalize_drive_role_target("Remove"), Some("remove"));
        assert_eq!(normalize_drive_role_target("owner"), None);
        assert_eq!(normalize_drive_role_target("no_access"), None);
        assert_eq!(normalize_drive_role_target("content-manager"), None);
        assert_eq!(normalize_drive_role_target("rèader"), None);
        assert_eq!(normalize_drive_role_target("   \t\n  "), None);
        assert_eq!(normalize_drive_role_target(""), None);
    }

    #[test]
    fn test_normalize_sa_drive_role_defaults() {
        assert_eq!(normalize_sa_drive_role("fileOrganizer"), "fileOrganizer");
        assert_eq!(normalize_sa_drive_role("  FILEORGANIZER "), "fileOrganizer");
        assert_eq!(normalize_sa_drive_role("content_manager"), "fileOrganizer");
        assert_eq!(normalize_sa_drive_role("CONTENT_MANAGER"), "fileOrganizer");
        assert_eq!(normalize_sa_drive_role("writer"), "writer");
        assert_eq!(normalize_sa_drive_role("Contributor"), "writer");
        assert_eq!(normalize_sa_drive_role("commenter"), "commenter");
        assert_eq!(normalize_sa_drive_role("Commenter"), "commenter");
        assert_eq!(normalize_sa_drive_role("reader"), "reader");
        assert_eq!(normalize_sa_drive_role("viewer"), "reader");
        assert_eq!(normalize_sa_drive_role("organizer"), "reader");
        assert_eq!(normalize_sa_drive_role("manager"), "reader");
        assert_eq!(normalize_sa_drive_role("remove"), "reader");
        assert_eq!(normalize_sa_drive_role("no_access"), "reader");
        assert_eq!(normalize_sa_drive_role("   "), "reader");
        assert_eq!(normalize_sa_drive_role(""), "reader");
        assert_eq!(normalize_sa_drive_role("unknown_role"), "reader");
    }

    #[test]
    fn test_drive_role_rank_exact_values_and_idempotence() {
        let ranked_cases = [
            ("organizer", 5),
            ("manager", 5),
            ("  MANAGER\t", 5),
            ("fileOrganizer", 4),
            ("content_manager", 4),
            ("writer", 3),
            ("contributor", 3),
            ("commenter", 2),
            ("reader", 1),
            ("viewer", 1),
            ("remove", 0),
            ("no_access", 0),
            ("owner", 0),
            ("content-manager", 0),
            ("", 0),
            ("   ", 0),
        ];

        for (input, expected_rank) in ranked_cases {
            assert_eq!(
                drive_role_rank(input),
                expected_rank,
                "unexpected rank for input {input:?}"
            );
            if let Some(canonical) = normalize_drive_role_target(input) {
                assert_eq!(normalize_drive_role_target(canonical), Some(canonical));
                assert_eq!(drive_role_rank(input), drive_role_rank(canonical));
            }
        }
    }

    #[test]
    fn test_drive_role_rank_and_labels() {
        assert!(drive_role_rank("MANAGER") > drive_role_rank("FILEORGANIZER"));
        assert!(drive_role_rank("Content_Manager") > drive_role_rank("WRITER"));
        assert!(drive_role_rank("Contributor") > drive_role_rank("Commenter"));
        assert!(drive_role_rank("commenter") > drive_role_rank("Viewer"));
        assert!(drive_role_rank("viewer") > drive_role_rank("remove"));
        assert_eq!(drive_role_rank("no_access"), 0);
        assert_eq!(drive_role_rank("remove"), 0);

        assert_eq!(drive_role_cn_label("organizer"), "管理员 (manager)");
        assert_eq!(drive_role_cn_label("MANAGER"), "管理员 (manager)");
        assert_eq!(
            drive_role_cn_label("FILEORGANIZER"),
            "内容管理员 (content_manager)"
        );
        assert_eq!(
            drive_role_cn_label("  content_manager  "),
            "内容管理员 (content_manager)"
        );
        assert_eq!(drive_role_cn_label("writer"), "贡献者 (contributor)");
        assert_eq!(drive_role_cn_label("Contributor"), "贡献者 (contributor)");
        assert_eq!(drive_role_cn_label("Commenter"), "评论者 (commenter)");
        assert_eq!(drive_role_cn_label("reader"), "查看者 (viewer)");
        assert_eq!(drive_role_cn_label("VIEWER"), "查看者 (viewer)");
        assert_eq!(drive_role_cn_label("no_access"), "无访问权限");
        assert_eq!(drive_role_cn_label("REMOVE"), "无访问权限");
        assert_eq!(drive_role_cn_label("mystery"), "未知");
        assert_eq!(drive_role_cn_label(""), "未知");
        assert_eq!(drive_role_cn_label("管理员"), "未知");
    }

    #[test]
    fn test_drive_role_oversized_inputs_and_cross_function_invariants() {
        let oversized = "a".repeat(16 * 1024);
        assert_eq!(normalize_drive_role_target(&oversized), None);
        assert_eq!(normalize_sa_drive_role(&oversized), "reader");
        assert_eq!(drive_role_rank(&oversized), 0);
        assert_eq!(drive_role_cn_label(&oversized), "未知");

        // Embedded NUL or whitespace breaks exact role match.
        for bad in ["reader\0", "reader viewer", "file organizer", "no access"] {
            assert_eq!(normalize_drive_role_target(bad), None);
            assert_eq!(normalize_sa_drive_role(bad), "reader");
            assert_eq!(drive_role_rank(bad), 0);
            assert_eq!(drive_role_cn_label(bad), "未知");
        }

        // Every recognized role target produces a non-unknown CN label and idempotent normalization.
        for input in [
            "reader",
            "VIEWER",
            "commenter",
            "writer",
            "CONTRIBUTOR",
            "fileOrganizer",
            "content_manager",
            "organizer",
            "MANAGER",
            "remove",
        ] {
            let canonical = normalize_drive_role_target(input).expect("known role must normalize");
            assert_eq!(normalize_drive_role_target(canonical), Some(canonical));
            assert_eq!(drive_role_cn_label(input), drive_role_cn_label(canonical));
            assert_ne!(drive_role_cn_label(input), "未知");
        }
    }
}
