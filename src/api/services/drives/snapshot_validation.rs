use std::path::{Path, PathBuf};

pub(in crate::api) fn resolve_confined_sqlite_import_path(
    raw_path: &str,
    import_root: &Path,
) -> anyhow::Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        anyhow::bail!("SQLite 路径不能为空");
    }
    if trimmed.contains('\0') {
        anyhow::bail!("SQLite 路径包含非法空字节");
    }

    let req_path = Path::new(trimmed);
    if req_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("SQLite 路径不允许包含相对上级目录遍历 (..)");
    }

    let canonical_root = crate::path_utils::canonicalize_clean(import_root)
        .map_err(|e| anyhow::anyhow!("导入根目录不可用: {}", e))?;

    let candidate = if req_path.is_absolute() {
        req_path.to_path_buf()
    } else {
        let mut joined = canonical_root.clone();
        let mut has_normal = false;
        for component in req_path.components() {
            match component {
                std::path::Component::Normal(seg) => {
                    joined.push(seg);
                    has_normal = true;
                }
                std::path::Component::CurDir => {}
                std::path::Component::Prefix(_)
                | std::path::Component::RootDir
                | std::path::Component::ParentDir => {
                    anyhow::bail!("SQLite 相对路径包含非法路径组件");
                }
            }
        }
        if !has_normal {
            anyhow::bail!("SQLite 路径不能为空");
        }
        joined
    };

    let sym_meta = std::fs::symlink_metadata(&candidate)
        .map_err(|_| anyhow::anyhow!("SQLite 快照文件不存在或不可访问"))?;
    if sym_meta.file_type().is_symlink() || !sym_meta.is_file() {
        anyhow::bail!("仅允许导入位于允许目录内的普通 SQLite 文件（禁止符号链接或目录）");
    }

    let canonical_path = crate::path_utils::canonicalize_clean(&candidate)
        .map_err(|_| anyhow::anyhow!("无法解析 SQLite 快照文件路径"))?;
    if !crate::path_utils::path_strictly_within(&canonical_path, &canonical_root) {
        anyhow::bail!("SQLite 快照文件必须位于允许的导入目录内");
    }

    let meta = std::fs::metadata(&canonical_path)
        .map_err(|_| anyhow::anyhow!("无法读取 SQLite 快照文件元数据"))?;
    if !meta.is_file() {
        anyhow::bail!("SQLite 快照路径不是普通文件");
    }

    let has_valid_ext = canonical_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("db")
                || e.eq_ignore_ascii_case("sqlite")
                || e.eq_ignore_ascii_case("sqlite3")
        })
        .unwrap_or(false);
    if !has_valid_ext {
        anyhow::bail!("仅支持导入 .db / .sqlite / .sqlite3 后缀的 SQLite 快照文件");
    }

    Ok(canonical_path)
}

pub(in crate::api) fn sqlite_sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub(super) fn ensure_external_sqlite_snapshot_checkpointed(db_path: &Path) -> anyhow::Result<()> {
    let wal_path = sqlite_sidecar_path(db_path, "-wal");
    let shm_path = sqlite_sidecar_path(db_path, "-shm");

    match std::fs::symlink_metadata(&wal_path) {
        Ok(meta) => {
            let fname = wal_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-wal");
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 WAL 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    fname
                );
            }
            if meta.len() > 0 {
                anyhow::bail!(
                    "外部 SQLite 快照存在未 checkpoint 的 WAL 文件（{}，{} 字节）；请先对源数据库执行 PRAGMA wal_checkpoint(TRUNCATE) 或正常关闭源数据库后再导入",
                    fname,
                    meta.len()
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            let fname = wal_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-wal");
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 WAL 伴随文件 ({}): {}",
                fname,
                err
            );
        }
    }

    match std::fs::symlink_metadata(&shm_path) {
        Ok(meta) => {
            let fname = shm_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-shm");
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "外部 SQLite 快照的 SHM 伴随路径异常（{}）；请先关闭源数据库并清理符号链接或异常伴随文件后再导入",
                    fname
                );
            }
            if meta.len() > 0 {
                tracing::debug!(
                    shm_bytes = meta.len(),
                    "External SQLite snapshot has a sibling -shm file with an empty or absent -wal file; proceeding with read-only import"
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            let fname = shm_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("-shm");
            anyhow::bail!(
                "无法检查外部 SQLite 快照的 SHM 伴随文件 ({}): {}",
                fname,
                err
            );
        }
    }

    Ok(())
}

pub(super) fn validate_imported_drive_name(name: &str) -> anyhow::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") || name.chars().any(|c| c.is_control()) {
        anyhow::bail!(
            "名称 '{}' 不合法（不能为空、'.'/'..' 或包含 NUL/控制字符）",
            name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_confined_sqlite_import_path_validates_confinement_extensions_and_types() {
        let root = tempfile::TempDir::new().unwrap();
        let outside = tempfile::TempDir::new().unwrap();

        let valid_db = root.path().join("snap.DB");
        std::fs::write(&valid_db, b"sqlite").unwrap();
        let valid_sqlite = root.path().join("nested").join("tree.sqlite3");
        std::fs::create_dir_all(valid_sqlite.parent().unwrap()).unwrap();
        std::fs::write(&valid_sqlite, b"sqlite").unwrap();

        let bad_ext = root.path().join("notes.txt");
        std::fs::write(&bad_ext, b"text").unwrap();
        let outside_db = outside.path().join("escape.db");
        std::fs::write(&outside_db, b"sqlite").unwrap();

        assert!(resolve_confined_sqlite_import_path("  ", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path("snap\0.db", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path("../escape.db", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path(".", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path("missing.db", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path("nested", root.path()).is_err());
        assert!(resolve_confined_sqlite_import_path("notes.txt", root.path()).is_err());
        assert!(
            resolve_confined_sqlite_import_path(outside_db.to_str().unwrap(), root.path()).is_err()
        );

        let rel_resolved = resolve_confined_sqlite_import_path("snap.DB", root.path()).unwrap();
        assert_eq!(
            rel_resolved,
            crate::path_utils::canonicalize_clean(&valid_db).unwrap()
        );

        let nested_resolved =
            resolve_confined_sqlite_import_path("nested/tree.sqlite3", root.path()).unwrap();
        assert_eq!(
            nested_resolved,
            crate::path_utils::canonicalize_clean(&valid_sqlite).unwrap()
        );

        let abs_resolved =
            resolve_confined_sqlite_import_path(valid_db.to_str().unwrap(), root.path()).unwrap();
        assert_eq!(abs_resolved, rel_resolved);

        #[cfg(unix)]
        {
            let link_path = root.path().join("link.db");
            std::os::unix::fs::symlink(&valid_db, &link_path).unwrap();
            assert!(resolve_confined_sqlite_import_path("link.db", root.path()).is_err());
        }
    }

    #[test]
    fn ensure_external_sqlite_snapshot_checkpointed_handles_wal_and_shm_sidecars() {
        let dir = tempfile::TempDir::new().unwrap();
        let db_path = dir.path().join("tree.db");
        std::fs::write(&db_path, b"db").unwrap();

        assert!(ensure_external_sqlite_snapshot_checkpointed(&db_path).is_ok());

        let wal_path = sqlite_sidecar_path(&db_path, "-wal");
        let shm_path = sqlite_sidecar_path(&db_path, "-shm");

        // Empty -wal and non-empty -shm are allowed.
        std::fs::write(&wal_path, b"").unwrap();
        std::fs::write(&shm_path, b"shm-bytes").unwrap();
        assert!(ensure_external_sqlite_snapshot_checkpointed(&db_path).is_ok());

        // Non-empty -wal must be rejected.
        std::fs::write(&wal_path, b"uncheckpointed").unwrap();
        assert!(ensure_external_sqlite_snapshot_checkpointed(&db_path).is_err());

        // Directory in place of -wal or -shm must be rejected.
        std::fs::remove_file(&wal_path).unwrap();
        std::fs::create_dir(&wal_path).unwrap();
        assert!(ensure_external_sqlite_snapshot_checkpointed(&db_path).is_err());
        std::fs::remove_dir(&wal_path).unwrap();

        std::fs::remove_file(&shm_path).unwrap();
        std::fs::create_dir(&shm_path).unwrap();
        assert!(ensure_external_sqlite_snapshot_checkpointed(&db_path).is_err());
    }

    #[test]
    fn validate_imported_drive_name_rejects_empty_dots_and_control_chars() {
        assert!(validate_imported_drive_name("Movies 4K").is_ok());
        assert!(validate_imported_drive_name("..hidden").is_ok());
        for bad in ["", "   ", ".", "..", " . ", "bad\0name", "bad\nname"] {
            assert!(
                validate_imported_drive_name(bad).is_err(),
                "expected invalid name: {:?}",
                bad
            );
        }
    }
}
