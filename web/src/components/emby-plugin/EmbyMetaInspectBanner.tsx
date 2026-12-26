import { Cloud, Loader2 } from 'lucide-react';
import type { EmbyForceRefreshInspectResp } from '../../api/integrations';

export function EmbyMetaInspectBanner({
  inspect,
  loading,
  error,
  compact = false,
}: {
  inspect: EmbyForceRefreshInspectResp | null;
  loading: boolean;
  error: string;
  compact?: boolean;
}) {
  if (loading) {
    return (
      <div
        role="status"
        className="flex items-center gap-1.5 rounded-md border border-border-default bg-surface-subtle/60 px-2.5 py-1.5 text-xs text-ink-muted"
      >
        <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" aria-hidden="true" />
        <span>正在探测网盘与本地元数据状态...</span>
      </div>
    );
  }

  if (error) {
    return (
      <div
        role="alert"
        className="rounded-md border border-border-danger/40 bg-surface-danger/40 px-2.5 py-1.5 text-xs text-ink-danger"
      >
        元数据状态探测失败：{error}
      </div>
    );
  }

  if (!inspect) return null;

  const task = inspect.matched_task;
  const missingSamples = Array.isArray(inspect.sample_missing_names)
    ? inspect.sample_missing_names
    : [];
  const diffSamples = Array.isArray(inspect.sample_diff_names) ? inspect.sample_diff_names : [];

  return (
    <div
      role="status"
      className="rounded-md border border-border-default bg-surface-subtle/60 px-3 py-2 text-xs space-y-1.5"
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-ink-secondary">
        <Cloud className="h-3.5 w-3.5 text-ink-info shrink-0" aria-hidden="true" />
        {task ? (
          <>
            <span className="font-medium text-ink-primary">
              关联任务「{task.task_name}」{task.drive_name ? ` · ${task.drive_name}` : ''}
            </span>
            <span className="text-ink-muted">
              网盘元数据{' '}
              <strong className="font-mono text-ink-primary">{inspect.cloud_meta_count}</strong>
            </span>
            <span
              className={
                inspect.missing_local_count > 0 ? 'text-ink-warning font-medium' : 'text-ink-muted'
              }
            >
              本地缺失 <strong className="font-mono">{inspect.missing_local_count}</strong>
            </span>
            <span
              className={
                inspect.diff_local_count > 0 ? 'text-ink-info font-medium' : 'text-ink-muted'
              }
            >
              本地差异 <strong className="font-mono">{inspect.diff_local_count}</strong>
            </span>
            <span className="text-ink-muted">
              已一致{' '}
              <strong className="font-mono text-ink-success">
                {inspect.synced_identical_count}
              </strong>
            </span>
            {inspect.oversized_count > 0 && (
              <span className="text-ink-warning">
                超限跳过 <strong className="font-mono">{inspect.oversized_count}</strong>
              </span>
            )}
          </>
        ) : (
          <span className="text-ink-muted">
            {inspect.reason || '未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）'}
          </span>
        )}
      </div>

      {task && inspect.reason && <div className="text-[11px] text-ink-muted">{inspect.reason}</div>}

      {!compact && missingSamples.length > 0 && (
        <div className="text-[11px] text-ink-muted truncate" title={missingSamples.join('、')}>
          缺失样例：{missingSamples.join('、')}
          {inspect.missing_local_count > missingSamples.length ? ' 等' : ''}
        </div>
      )}

      {!compact && diffSamples.length > 0 && (
        <div className="text-[11px] text-ink-muted truncate" title={diffSamples.join('、')}>
          差异样例：{diffSamples.join('、')}
          {inspect.diff_local_count > diffSamples.length ? ' 等' : ''}
        </div>
      )}
    </div>
  );
}
