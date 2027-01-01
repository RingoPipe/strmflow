use crate::engine::emby_delete::EMBY_DEFAULT_ROOT_TASK_ID;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{AppConfig, ApprovalBatchKind, CloudNode, PendingApprovalBatch, SyncTask};
use crate::strm::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set,
    parse_keywords, ScopedRootValidator,
};
use anyhow::{anyhow, bail, Result};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct ApprovalLiveSnapshot {
    expected_strm_keys: HashSet<String>,
    expected_strm_paths: Vec<PathBuf>,
    expected_meta_keys: HashSet<String>,
}

impl ApprovalLiveSnapshot {
    fn normalize_path_key(path: &Path) -> String {
        let key = SyncCoordinator::normalize_strm_dir_key(path);
        #[cfg(target_os = "macos")]
        let key = key.to_lowercase();
        key
    }

    fn insert_expected_strm(&mut self, path: &Path) {
        let key = Self::normalize_path_key(path);
        if !key.is_empty() && self.expected_strm_keys.insert(key) {
            self.expected_strm_paths.push(path.to_path_buf());
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(path) {
            let canon_key = Self::normalize_path_key(&canon);
            if !canon_key.is_empty() && self.expected_strm_keys.insert(canon_key) {
                self.expected_strm_paths.push(canon);
            }
        }
    }

    fn insert_expected_meta(&mut self, path: &Path) {
        let key = Self::normalize_path_key(path);
        if !key.is_empty() {
            self.expected_meta_keys.insert(key);
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(path) {
            let canon_key = Self::normalize_path_key(&canon);
            if !canon_key.is_empty() {
                self.expected_meta_keys.insert(canon_key);
            }
        }
    }

    pub(super) fn is_strm_expected(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_strm_keys
            .contains(&Self::normalize_path_key(raw))
            || self
                .expected_strm_keys
                .contains(&Self::normalize_path_key(canonical))
    }

    pub(super) fn is_meta_expected(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_meta_keys
            .contains(&Self::normalize_path_key(raw))
            || self
                .expected_meta_keys
                .contains(&Self::normalize_path_key(canonical))
    }

    pub(super) fn folder_has_expected_media(&self, raw: &Path, canonical: &Path) -> bool {
        self.expected_strm_paths.iter().any(|exp| {
            crate::path_utils::path_eq_or_starts_with(exp, raw)
                || crate::path_utils::path_eq_or_starts_with(exp, canonical)
        })
    }

    #[cfg(test)]
    pub(super) fn insert_expected_strm_for_test(&mut self, path: &Path) {
        self.insert_expected_strm(path);
    }

    #[cfg(test)]
    pub(super) fn insert_expected_meta_for_test(&mut self, path: &Path) {
        self.insert_expected_meta(path);
    }
}

pub(super) fn is_emby_default_root_approval_batch(batch: &PendingApprovalBatch) -> bool {
    batch.kind == ApprovalBatchKind::DeleteCircuitBreaker
        && batch.task_id == EMBY_DEFAULT_ROOT_TASK_ID
        && batch
            .reason
            .starts_with(crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX)
}

pub(super) fn resolve_default_strm_output_roots(cfg: &AppConfig) -> Result<Vec<PathBuf>> {
    let raw = cfg.strm_defaults.default_strm_output_root.trim();
    if raw.is_empty() {
        bail!("全局默认 STRM 根目录未配置，已拒绝执行挂起删除批次");
    }
    let raw_path = PathBuf::from(raw);
    let mut roots = vec![raw_path.clone()];
    if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_path) {
        if !crate::path_utils::path_eq(&raw_path, &canon) {
            roots.push(canon);
        }
    }
    Ok(roots)
}

pub(super) fn normalized_strm_root_keys(roots: &[PathBuf]) -> BTreeSet<String> {
    roots
        .iter()
        .map(|r| SyncCoordinator::normalize_strm_dir_key(r))
        .filter(|k| !k.is_empty())
        .collect()
}

pub(super) struct ApprovalCloudSubtree {
    strm_root: PathBuf,
    items: Vec<(CloudNode, String)>,
}

pub(super) fn preload_approval_cloud_subtrees(
    db: &crate::db::BlockingReadDb,
    task: &SyncTask,
) -> Result<Vec<ApprovalCloudSubtree>> {
    let drive = db.get_drive(&task.drive_id)?.ok_or_else(|| {
        anyhow!(
            "关联同步任务 '{}' 绑定的网盘 '{}' 不存在，已拒绝执行挂起删除批次",
            task.name,
            task.drive_id
        )
    })?;
    if drive.total_nodes == 0 {
        bail!(
            "网盘 '{}' 本地尚未建立目录树，已拒绝执行挂起删除批次，请先执行全量拉取目录树",
            drive.drive_name
        );
    }
    let mappings = task.effective_mappings();
    if mappings.is_empty() {
        bail!(
            "关联同步任务 '{}' 未配置有效的云端映射目录，已拒绝执行挂起删除批次",
            task.name
        );
    }
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let mut subtrees = Vec::with_capacity(mappings.len());
    for mapping in mappings {
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
        let root_id = if !mapping.cloud_folder_id.trim().is_empty() {
            mapping.cloud_folder_id.trim().to_string()
        } else {
            db.find_folder_id_by_path(&task.drive_id, &mapping.cloud_path)?
                .ok_or_else(|| {
                    anyhow!(
                        "网盘 '{}' 中未找到映射目录 '{}'，已拒绝执行挂起删除批次",
                        drive.drive_name,
                        mapping.cloud_path
                    )
                })?
        };
        let items = db.list_subtree_files_with_rel_path(&task.drive_id, &root_id)?;
        subtrees.push(ApprovalCloudSubtree {
            strm_root: m_strm_root,
            items,
        });
    }
    Ok(subtrees)
}

pub(super) fn build_approval_live_snapshot_from_cloud(
    task: &SyncTask,
    subtrees: Vec<ApprovalCloudSubtree>,
    job_ctrl: &JobControl,
) -> Result<ApprovalLiveSnapshot> {
    let strm_exts = parse_ext_set(&task.strm_exts);
    let meta_exts = parse_ext_set(&task.meta_exts);
    let exclude_kws = parse_keywords(&task.exclude_keywords);
    let min_bytes = (task.min_video_size_mb as i64).saturating_mul(1024 * 1024);
    let mut snapshot = ApprovalLiveSnapshot::default();

    for ApprovalCloudSubtree {
        strm_root: m_strm_root,
        items,
    } in subtrees
    {
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }
        let mut validator = ScopedRootValidator::new(&m_strm_root).map_err(|e| {
            anyhow!(
                "初始化 STRM 输出目录校验器失败 ({}): {}",
                m_strm_root.display(),
                e
            )
        })?;
        for (node, rel_path) in items {
            if job_ctrl.is_cancelled() {
                bail!("任务已取消");
            }
            if node.is_dir
                || is_excluded_by_keywords(&rel_path, &exclude_kws)
                || (task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if strm_exts.contains(&ext) {
                if node.size > 0 && node.size < min_bytes {
                    continue;
                }
                if let Ok(sp) = validator.target_strm_path(&rel_path) {
                    snapshot.insert_expected_strm(&sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(&mp);
                }
            }
        }
    }
    Ok(snapshot)
}

pub(super) fn build_approval_live_snapshot_from_local(
    task: &SyncTask,
    job_ctrl: &JobControl,
) -> Result<ApprovalLiveSnapshot> {
    let mappings = task.effective_mappings();
    if mappings.is_empty() {
        bail!(
            "纯本地同步任务 '{}' 未配置有效的映射目录，已拒绝执行挂起删除批次",
            task.name
        );
    }
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let strm_exts = parse_ext_set(&task.strm_exts);
    let meta_exts = parse_ext_set(&task.meta_exts);
    let exclude_kws = parse_keywords(&task.exclude_keywords);
    let min_bytes = (task.min_video_size_mb as i64).saturating_mul(1024 * 1024);
    let mut snapshot = ApprovalLiveSnapshot::default();

    for mapping in mappings {
        if job_ctrl.is_cancelled() {
            bail!("任务已取消");
        }
        let mount_root_str = SyncCoordinator::resolve_mapping_mount_root(task, "", &mapping);
        if mount_root_str.is_empty() {
            bail!(
                "纯本地同步任务 '{}' 未配置有效的本地挂载目录，已拒绝执行挂起删除批次",
                task.name
            );
        }
        let mount_root = PathBuf::from(&mount_root_str);
        if !mount_root.is_dir() {
            bail!(
                "本地挂载目录 '{}' 不存在或不可访问，已拒绝执行挂起删除批次",
                mount_root.display()
            );
        }
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(&base_strm_root, &mapping.strm_sub_dir);
        let mut validator = ScopedRootValidator::new(&m_strm_root).map_err(|e| {
            anyhow!(
                "初始化 STRM 输出目录校验器失败 ({}): {}",
                m_strm_root.display(),
                e
            )
        })?;
        for entry_res in walkdir::WalkDir::new(&mount_root) {
            if job_ctrl.is_cancelled() {
                bail!("任务已取消");
            }
            let entry = entry_res.map_err(|e| {
                anyhow!(
                    "扫描本地挂载目录 '{}' 时发生 I/O 错误，已拒绝执行挂起删除批次: {}",
                    mount_root.display(),
                    e
                )
            })?;
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(rel_os) = entry.path().strip_prefix(&mount_root) else {
                continue;
            };
            let rel_path = rel_os.to_string_lossy().replace('\\', "/");
            if is_excluded_by_keywords(&rel_path, &exclude_kws)
                || (task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            let ext = file_ext_lower(&fname);
            let fsize = entry
                .metadata()
                .map_err(|e| {
                    anyhow!(
                        "读取本地挂载文件元数据失败 ({})，已拒绝执行挂起删除批次: {}",
                        entry.path().display(),
                        e
                    )
                })?
                .len() as i64;
            if strm_exts.contains(&ext) {
                if fsize > 0 && fsize < min_bytes {
                    continue;
                }
                if let Ok(sp) = validator.target_strm_path(&rel_path) {
                    snapshot.insert_expected_strm(&sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(&mp);
                }
            }
        }
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ApprovalBatchKind, TaskFolderMapping};

    fn make_node(id: &str, name: &str, is_dir: bool, size: i64) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "d1".to_string(),
            parent_id: "root".to_string(),
            name: name.to_string(),
            mime_type: String::new(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn is_emby_default_root_approval_batch_requires_all_three_predicates() {
        let valid = PendingApprovalBatch {
            id: "b1".to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: EMBY_DEFAULT_ROOT_TASK_ID.to_string(),
            task_name: "Emby".to_string(),
            created_at: chrono::Utc::now(),
            reason: format!("{} 触发熔断", crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        assert!(is_emby_default_root_approval_batch(&valid));

        let mut wrong_kind = valid.clone();
        wrong_kind.kind = ApprovalBatchKind::OversizedMeta;
        assert!(!is_emby_default_root_approval_batch(&wrong_kind));

        let mut wrong_task = valid.clone();
        wrong_task.task_id = "other-task".to_string();
        assert!(!is_emby_default_root_approval_batch(&wrong_task));

        let mut wrong_reason = valid;
        wrong_reason.reason = "常规删除熔断".to_string();
        assert!(!is_emby_default_root_approval_batch(&wrong_reason));
    }

    #[test]
    fn resolve_default_strm_output_roots_rejects_blank_and_accepts_existing_dir() {
        let mut cfg = AppConfig::default();
        cfg.strm_defaults.default_strm_output_root = "   ".to_string();
        assert!(resolve_default_strm_output_roots(&cfg).is_err());

        let tmp = tempfile::tempdir().unwrap();
        cfg.strm_defaults.default_strm_output_root = tmp.path().to_string_lossy().to_string();
        let roots = resolve_default_strm_output_roots(&cfg).unwrap();
        assert!(!roots.is_empty());
        assert_eq!(roots[0], tmp.path());
    }

    #[test]
    fn normalized_strm_root_keys_filters_empty_and_deduplicates() {
        let keys = normalized_strm_root_keys(&[
            PathBuf::new(),
            PathBuf::from("/media/strm"),
            PathBuf::from("/media/strm/"),
        ]);
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn build_approval_live_snapshot_from_cloud_applies_filters_and_size_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("strm");
        std::fs::create_dir_all(&root).unwrap();

        let task = SyncTask {
            strm_output_dir: root.to_string_lossy().to_string(),
            strm_exts: ".mkv,.mp4,.m2ts".to_string(),
            meta_exts: ".nfo".to_string(),
            exclude_keywords: "sample".to_string(),
            min_video_size_mb: 50,
            skip_bdmv_fragments: true,
            ..Default::default()
        };

        let subtrees = vec![ApprovalCloudSubtree {
            strm_root: root.clone(),
            items: vec![
                (make_node("d", "Dir", true, 0), "Dir".to_string()),
                (
                    make_node("f1", "big.mkv", false, 60 * 1024 * 1024),
                    "Movie/big.mkv".to_string(),
                ),
                (
                    make_node("f2", "unknown_size.mkv", false, 0),
                    "Movie/unknown_size.mkv".to_string(),
                ),
                (
                    make_node("f3", "tiny.mkv", false, 1024),
                    "Movie/tiny.mkv".to_string(),
                ),
                (
                    make_node("f4", "sample.mkv", false, 80 * 1024 * 1024),
                    "Movie/sample.mkv".to_string(),
                ),
                (
                    make_node("f5", "00001.m2ts", false, 80 * 1024 * 1024),
                    "BDMV/STREAM/00001.m2ts".to_string(),
                ),
                (
                    make_node("m1", "big.nfo", false, 200),
                    "Movie/big.nfo".to_string(),
                ),
            ],
        }];

        let ctrl = JobControl::new();
        let snap = build_approval_live_snapshot_from_cloud(&task, subtrees, &ctrl).unwrap();
        let big_strm = root.join("Movie").join("big.strm");
        let unknown_strm = root.join("Movie").join("unknown_size.strm");
        let tiny_strm = root.join("Movie").join("tiny.strm");
        let sample_strm = root.join("Movie").join("sample.strm");
        let bdmv_strm = root.join("BDMV").join("STREAM").join("00001.strm");
        let big_nfo = root.join("Movie").join("big.nfo");

        assert!(snap.is_strm_expected(&big_strm, &big_strm));
        assert!(snap.is_strm_expected(&unknown_strm, &unknown_strm));
        assert!(!snap.is_strm_expected(&tiny_strm, &tiny_strm));
        assert!(!snap.is_strm_expected(&sample_strm, &sample_strm));
        assert!(!snap.is_strm_expected(&bdmv_strm, &bdmv_strm));
        assert!(snap.is_meta_expected(&big_nfo, &big_nfo));
        assert!(snap.folder_has_expected_media(&root.join("Movie"), &root.join("Movie")));
    }

    #[test]
    fn build_approval_live_snapshot_from_local_validates_errors_and_scans_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mount_root = tmp.path().join("mount");
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(mount_root.join("Show")).unwrap();
        std::fs::create_dir_all(&strm_root).unwrap();
        std::fs::write(mount_root.join("Show").join("ep1.mkv"), vec![0u8; 64]).unwrap();
        std::fs::write(mount_root.join("Show").join("ep1.nfo"), b"<episode/>").unwrap();

        let ctrl = JobControl::new();

        let mut empty_task = SyncTask::default();
        empty_task.folder_mappings.clear();
        empty_task.cloud_monitor_path.clear();
        assert!(build_approval_live_snapshot_from_local(&empty_task, &ctrl).is_err());

        let mut task = SyncTask {
            strm_output_dir: strm_root.to_string_lossy().to_string(),
            strm_exts: ".mkv".to_string(),
            meta_exts: ".nfo".to_string(),
            min_video_size_mb: 0,
            folder_mappings: vec![TaskFolderMapping {
                cloud_path: String::new(),
                cloud_folder_id: String::new(),
                strm_sub_dir: String::new(),
                local_mount_path: tmp
                    .path()
                    .join("missing_mount")
                    .to_string_lossy()
                    .to_string(),
            }],
            ..Default::default()
        };
        assert!(build_approval_live_snapshot_from_local(&task, &ctrl).is_err());

        task.folder_mappings[0].local_mount_path = mount_root.to_string_lossy().to_string();
        let cancelled = JobControl::new();
        cancelled.cancel();
        assert!(build_approval_live_snapshot_from_local(&task, &cancelled).is_err());

        let snap = build_approval_live_snapshot_from_local(&task, &ctrl).unwrap();
        let ep1_strm = strm_root.join("Show").join("ep1.strm");
        let ep1_nfo = strm_root.join("Show").join("ep1.nfo");
        assert!(snap.is_strm_expected(&ep1_strm, &ep1_strm));
        assert!(snap.is_meta_expected(&ep1_nfo, &ep1_nfo));
    }
}
