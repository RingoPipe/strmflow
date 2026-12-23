use super::TelegramStudioSample;

pub(super) fn build_alert_samples() -> Vec<TelegramStudioSample> {
    vec![
        TelegramStudioSample {
            scenario: "delete_guard",
            label: "删除熔断",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: None,
            generic_title: "删除保护熔断已触发".into(),
            generic_content: "任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。".into(),
        },
        TelegramStudioSample {
            scenario: "runtime_error",
            label: "同步异常",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: None,
            generic_title: "网盘同步异常告警".into(),
            generic_content: "任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。".into(),
        },
    ]
}
