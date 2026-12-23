use crate::models::SyncExecutionStats;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

fn season_dir_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:season\s*\d+|s\d{1,2}|specials|sp|ova|oad|第\s*\d+\s*季|特别篇)$")
            .expect("valid static season dir regex")
    })
}

pub(crate) fn friendly_sync_mode_label(mode: &str) -> &'static str {
    match mode.trim() {
        "RealtimeWebhook" | "realtime_webhook" => "实时监听",
        "ScheduledIncremental" => "定时增量",
        "WebhookFallbackPoll" => "兜底轮询",
        "ManualIncremental" => "手动增量",
        "TaskIncremental" => "任务增量",
        "QuickActionSyncAll" => "快捷增量",
        "WorkflowIncremental" => "工作流增量",
        "PreTreeSyncCatchup" => "树同步前追平",
        "DedupeCatchup" => "去重后追平",
        "Incremental" | "incremental" | "incremental_api" => "增量同步",
        "full_tree" | "FullTreeSync" | "FullSync" | "TreeSync" | "ManualFull" | "ScheduledFull" => {
            "目录树全量"
        }
        "full_local" | "FullLocal" => "本地全量",
        "TreeRebuildReconcile" => "重建目录树对齐",
        "delete_approved" => "熔断放行",
        "FileManagerSaveContent" => "文件管理保存",
        "FileManagerRename" => "文件管理重命名",
        "FileManagerBatchRename" => "文件管理批量重命名",
        "FileManagerUpload" => "文件管理上传",
        "FileManagerMkdir" => "文件管理建目录",
        "FileManagerDelete" => "文件管理删除",
        "FileManagerMove" => "文件管理移动",
        "FileManagerTransfer" => "文件管理传输",
        "FileManagerMoveDelete" => "文件管理移出清理",
        "FileManagerSync" | "FileManager" => "文件管理同步",
        "Workflow" | "WorkflowRun" => "工作流同步",
        _ => "自动同步",
    }
}

pub(crate) fn format_duration_compact(ms: u128) -> String {
    if ms < 1000 {
        format!("{}ms", ms)
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        let secs = ms / 1000;
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

pub(crate) fn format_sync_folder_label(local_path: &str) -> String {
    let normalized = local_path.replace('\\', "/");
    let p = Path::new(&normalized);
    let Some(parent) = p.parent() else {
        return "根目录".to_string();
    };
    let parent_name = parent
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if parent_name.is_empty() {
        return "根目录".to_string();
    }
    if season_dir_regex().is_match(parent_name.trim()) {
        if let Some(grand_name) = parent
            .parent()
            .and_then(|g| g.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
        {
            return format!("{} / {}", grand_name, parent_name);
        }
    }
    parent_name
}

pub(crate) fn format_compact_stats(stats: &SyncExecutionStats) -> String {
    let mut parts: Vec<String> = Vec::new();
    if stats.strm_created > 0 {
        parts.push(format!("+{} STRM", stats.strm_created));
    }
    if stats.strm_deleted > 0 {
        parts.push(format!("-{} STRM", stats.strm_deleted));
    }
    if stats.folders_fast_deleted > 0 {
        parts.push(format!("整目录删 {}", stats.folders_fast_deleted));
    }
    if stats.meta_downloaded > 0 {
        parts.push(format!("元数据 +{}", stats.meta_downloaded));
    }
    if stats.meta_deleted_or_gc > 0 {
        parts.push(format!("元数据 -{}", stats.meta_deleted_or_gc));
    }
    if parts.is_empty() {
        "无文件数量变更".to_string()
    } else {
        parts.join(" / ")
    }
}

pub(super) fn action_table_label(plain_tag: &str) -> &'static str {
    match plain_tag {
        "[新增]" => "+\u{00A0}新增",
        "[删除]" => "-\u{00A0}删除",
        "[洗版]" => "↻\u{00A0}洗版",
        _ => "~\u{00A0}变更",
    }
}
