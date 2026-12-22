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

    fn insert_expected_strm(&mut self, path: PathBuf) {
        let key = Self::normalize_path_key(&path);
        if !key.is_empty() && self.expected_strm_keys.insert(key) {
            self.expected_strm_paths.push(path.clone());
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&path) {
            let canon_key = Self::normalize_path_key(&canon);
            if !canon_key.is_empty() && self.expected_strm_keys.insert(canon_key) {
                self.expected_strm_paths.push(canon);
            }
        }
    }

    fn insert_expected_meta(&mut self, path: PathBuf) {
        let key = Self::normalize_path_key(&path);
        if !key.is_empty() {
            self.expected_meta_keys.insert(key);
        }
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&path) {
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
        let mut validator = ScopedRootValidator::new(&m_strm_root).map_err(|e| {
            anyhow!(
                "初始化 STRM 输出目录校验器失败 ({}): {}",
                m_strm_root.display(),
                e
            )
        })?;
        for (node, rel_path) in items {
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
                    snapshot.insert_expected_strm(sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(mp);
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
                    snapshot.insert_expected_strm(sp);
                }
            } else if meta_exts.contains(&ext) {
                if let Ok(mp) = SyncCoordinator::join_rel(&m_strm_root, &rel_path) {
                    snapshot.insert_expected_meta(mp);
                }
            }
        }
    }
    Ok(snapshot)
}
