const NEUTRAL_MODE_CLS = 'bg-surface-subtle text-ink-secondary border-border-default';

export const EXECUTION_MODE_BADGE_MAP: Record<string, { label: string; cls: string }> = {
  RealtimeWebhook: { label: 'GD 实时推送', cls: NEUTRAL_MODE_CLS },
  realtime_webhook: { label: 'GD 实时推送', cls: NEUTRAL_MODE_CLS },
  ScheduledIncremental: { label: '定时增量', cls: NEUTRAL_MODE_CLS },
  WebhookFallbackPoll: { label: '兜底轮询', cls: NEUTRAL_MODE_CLS },
  ManualIncremental: { label: '手动增量', cls: NEUTRAL_MODE_CLS },
  TaskIncremental: { label: '任务增量', cls: NEUTRAL_MODE_CLS },
  QuickActionSyncAll: { label: '快捷增量', cls: NEUTRAL_MODE_CLS },
  WorkflowIncremental: { label: '工作流增量', cls: NEUTRAL_MODE_CLS },
  PreTreeSyncCatchup: { label: '树同步前追平', cls: NEUTRAL_MODE_CLS },
  DedupeCatchup: { label: '去重后追平', cls: NEUTRAL_MODE_CLS },
  incremental_api: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  incremental: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  Incremental: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  full_tree: { label: '目录树全量', cls: NEUTRAL_MODE_CLS },
  FullTreeSync: { label: '目录树全量', cls: NEUTRAL_MODE_CLS },
  full_local: { label: '本地全量', cls: NEUTRAL_MODE_CLS },
  TreeRebuildReconcile: { label: '重建目录树对齐', cls: NEUTRAL_MODE_CLS },
  delete_approved: { label: '熔断放行', cls: NEUTRAL_MODE_CLS },
  oversized_meta_approved: { label: '超大元数据放行', cls: NEUTRAL_MODE_CLS },
  FileManagerSaveContent: {
    label: '文件管理保存',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerRename: {
    label: '文件管理重命名',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerBatchRename: {
    label: '文件管理批量重命名',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerUpload: {
    label: '文件管理上传',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerMkdir: {
    label: '文件管理建目录',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerDelete: {
    label: '文件管理删除',
    cls: 'bg-surface-danger text-ink-danger border-border-danger',
  },
  FileManagerMove: {
    label: '文件管理移动',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerTransfer: {
    label: '文件管理传输',
    cls: 'bg-surface-info text-ink-info border-border-info',
  },
  FileManagerMoveDelete: {
    label: '文件管理移出清理',
    cls: 'bg-surface-danger text-ink-danger border-border-danger',
  },
};

export const EXECUTION_MODE_FILTER_OPTIONS: { value: string; label: string }[] = [
  { value: 'RealtimeWebhook', label: 'GD 实时推送' },
  { value: 'ScheduledIncremental', label: '定时增量' },
  { value: 'WebhookFallbackPoll', label: '兜底轮询' },
  { value: 'ManualIncremental', label: '手动增量' },
  { value: 'TaskIncremental', label: '任务增量' },
  { value: 'QuickActionSyncAll', label: '快捷增量' },
  { value: 'WorkflowIncremental', label: '工作流增量' },
  { value: 'PreTreeSyncCatchup', label: '树同步前追平' },
  { value: 'DedupeCatchup', label: '去重后追平' },
  { value: 'incremental_api', label: '增量同步' },
  { value: 'full_tree', label: '目录树全量' },
  { value: 'full_local', label: '本地全量' },
  { value: 'TreeRebuildReconcile', label: '重建目录树对齐' },
  { value: 'delete_approved', label: '熔断放行' },
  { value: 'oversized_meta_approved', label: '超大元数据放行' },
  { value: 'FileManagerSaveContent', label: '文件管理保存' },
  { value: 'FileManagerRename', label: '文件管理重命名' },
  { value: 'FileManagerBatchRename', label: '文件管理批量重命名' },
  { value: 'FileManagerUpload', label: '文件管理上传' },
  { value: 'FileManagerMkdir', label: '文件管理建目录' },
  { value: 'FileManagerDelete', label: '文件管理删除' },
  { value: 'FileManagerMove', label: '文件管理移动' },
  { value: 'FileManagerTransfer', label: '文件管理传输' },
  { value: 'FileManagerMoveDelete', label: '文件管理移出清理' },
];

export function getExecutionModeLabel(mode: string): string {
  if (typeof mode !== 'string') return '';
  return Object.prototype.hasOwnProperty.call(EXECUTION_MODE_BADGE_MAP, mode)
    ? EXECUTION_MODE_BADGE_MAP[mode].label
    : mode;
}
