pub(in super::super) const FIND_FOLDER_CHILD_EXACT_SQL: &str = "SELECT id FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND name = ?3
       AND is_dir = 1 AND trashed = 0
     LIMIT 1";

pub(in super::super) const FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL: &str =
    "SELECT id FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND (name = ?3 OR REPLACE(name, '/', '／') = ?3)
       AND is_dir = 1 AND trashed = 0
     LIMIT 1";

pub(super) const FIND_FOLDER_CHILDREN_BY_PARENT_SQL: &str = "SELECT id, name FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND is_dir = 1 AND trashed = 0";

pub(super) const ACTIVE_DESCENDANTS_SINGLE_DIR_SQL: &str = "WITH RECURSIVE sub(id, is_dir) AS (
        SELECT g.id, g.is_dir
        FROM gd_nodes g
        WHERE g.drive_id = ?1
          AND g.parent_id = ?2
          AND g.trashed = 0
          AND g.id != ?1
        UNION
        SELECT c.id, c.is_dir
        FROM sub s
        CROSS JOIN gd_nodes c
        WHERE s.is_dir = 1
          AND c.drive_id = ?1
          AND c.parent_id = s.id
          AND c.trashed = 0
          AND c.id != ?1
    )
    SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
           n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
    FROM sub s
    CROSS JOIN gd_nodes n
    WHERE n.id = s.id";
